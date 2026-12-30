//! Windows Graphics Capture frame provider.

mod apartment;
#[cfg(test)]
mod live_tests;
mod readback;
pub(super) mod source;

use super::super::ScreenshotCaptureRequest;
use super::super::screenshot::{
    CapturedScreenshotFrame, ScreenshotCaptureError, ScreenshotFrameProvider,
    composite::{composite_bgra_frames, crop_bgra_frame},
};
use super::recording_owner::{RecordingBorderCheck, RecordingCaptureOwners};
use crate::protocol::NativeRecordingSource;

pub(crate) use source::recording_source_bounds;
pub(crate) use source::selection::PreparedWindow;
#[cfg(all(windows, not(test)))]
pub(crate) use source::selection::recordable_windows;

#[derive(Debug)]
pub(crate) struct CapturedRecordingFrame {
    pub(crate) frame: CapturedScreenshotFrame,
    pub(crate) system_relative_time_100ns: i64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WgcRecordingFrameError {
    State,
    Poll(i32),
    Timestamp(i32),
    Surface(i32),
    Interface(i32),
    Readback,
    Composite,
}

#[derive(Debug)]
struct ActiveRecordingTarget {
    // Drop the markers before releasing the corresponding WGC session.
    _indicator: Option<source::outline::Indicator>,
    bounds: super::super::coordinates::PhysicalRect,
    session: readback::CaptureSession,
    pending_frame: Option<readback::ReadbackFrame>,
}

#[derive(Debug)]
pub(crate) struct WindowsWgcRecordingSession {
    owners: RecordingCaptureOwners<
        Vec<ActiveRecordingTarget>,
        readback::D3dDevice,
        apartment::WinrtApartment,
    >,
    capture_bounds: super::super::coordinates::PhysicalRect,
    output_bounds: super::super::coordinates::PhysicalRect,
    window: Option<PreparedWindow>,
}

fn matches_window(frame: &readback::ReadbackFrame, window: &PreparedWindow) -> bool {
    let bounds = window.bounds();
    frame.width == bounds.width && frame.height == bounds.height
}

impl WindowsWgcRecordingSession {
    pub(crate) fn start(
        source: &NativeRecordingSource,
        window: Option<PreparedWindow>,
        include_cursor: bool,
    ) -> Result<Self, ScreenshotCaptureError> {
        let winrt = apartment::WinrtApartment::initialize()?;
        let device = readback::D3dDevice::new()?;
        let targets = match &window {
            Some(selected) => selected.targets()?,
            None => source::recording_targets(source)?,
        };
        let mut border = RecordingBorderCheck::default();
        let active_targets = targets
            .items
            .iter()
            .map(|target| {
                let item = target.create_item()?;
                let mut session = readback::CaptureSession::start(
                    &device,
                    &item,
                    2,
                    Some(&mut border),
                    include_cursor,
                    window.clone(),
                )?;
                // A recording source is ready only after WGC has delivered a real frame.
                // Preserve that frame for the pump, even if the desktop stays unchanged.
                let first_frame = session.next_frame(&device)?;
                if window
                    .as_ref()
                    .is_some_and(|w| w.ended() || !matches_window(&first_frame, w))
                {
                    return Err(ScreenshotCaptureError::InvalidFrame);
                }
                let indicator = if border.show_window_marks() {
                    target.indicator(item)
                } else {
                    None
                };
                Ok(ActiveRecordingTarget {
                    _indicator: indicator,
                    bounds: target.bounds,
                    session,
                    pending_frame: Some(first_frame),
                })
            })
            .collect::<Result<Vec<_>, ScreenshotCaptureError>>()?;
        Ok(Self {
            owners: RecordingCaptureOwners::new(active_targets, device, winrt),
            capture_bounds: targets.capture_bounds,
            output_bounds: targets.output_bounds,
            window,
        })
    }

    pub(crate) fn try_next_frame(
        &mut self,
    ) -> Result<Option<CapturedRecordingFrame>, WgcRecordingFrameError> {
        if self.window.as_ref().is_some_and(PreparedWindow::ending) {
            return Ok(None);
        }
        let mut timestamp = None;
        let (targets, device) = self
            .owners
            .sessions_and_device()
            .ok_or(WgcRecordingFrameError::State)?;
        for target in targets.iter_mut() {
            if let Some(frame) = target
                .session
                .try_next_recording_frame(device)
                .map_err(map_recording_frame_error)?
            {
                if let Some(window) = &self.window
                    && !matches_window(&frame, window)
                {
                    window.finish();
                    return Ok(None);
                }
                target.pending_frame = Some(frame);
            }
        }
        if targets.iter().any(|target| target.pending_frame.is_none()) {
            return Ok(None);
        }
        let mut frames = Vec::with_capacity(targets.len());
        for target in targets.iter_mut() {
            let frame = target
                .pending_frame
                .take()
                .ok_or(WgcRecordingFrameError::State)?;
            timestamp = Some(
                timestamp.map_or(frame.system_relative_time_100ns, |current: i64| {
                    current.max(frame.system_relative_time_100ns)
                }),
            );
            frames.push(CapturedScreenshotFrame {
                bounds: target.bounds,
                width: frame.width,
                height: frame.height,
                stride: frame.stride,
                bgra_pixels: frame.bgra_pixels,
            });
        }
        Ok(Some(CapturedRecordingFrame {
            frame: finish_targets_frame(frames, self.capture_bounds, self.output_bounds)
                .map_err(|_| WgcRecordingFrameError::Composite)?,
            system_relative_time_100ns: timestamp.ok_or(WgcRecordingFrameError::State)?,
        }))
    }
}

const fn map_recording_frame_error(
    error: readback::RecordingFrameReadError,
) -> WgcRecordingFrameError {
    match error {
        readback::RecordingFrameReadError::Poll(code) => WgcRecordingFrameError::Poll(code),
        readback::RecordingFrameReadError::Timestamp(code) => {
            WgcRecordingFrameError::Timestamp(code)
        }
        readback::RecordingFrameReadError::Surface(code) => WgcRecordingFrameError::Surface(code),
        readback::RecordingFrameReadError::Interface(code) => {
            WgcRecordingFrameError::Interface(code)
        }
        readback::RecordingFrameReadError::Readback => WgcRecordingFrameError::Readback,
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct WindowsWgcFrameProvider;

impl WindowsWgcFrameProvider {
    pub(in crate::capture) fn freeze_desktop(
        include_cursor: bool,
    ) -> Result<CapturedScreenshotFrame, ScreenshotCaptureError> {
        let targets =
            source::CaptureTargets::resolve(&crate::protocol::ScreenshotMode::AllScreens, None)?;
        capture_targets_frame(&targets, include_cursor, None)
    }
}

impl ScreenshotFrameProvider for WindowsWgcFrameProvider {
    fn capture_frame(
        &mut self,
        request: &ScreenshotCaptureRequest,
    ) -> Result<CapturedScreenshotFrame, ScreenshotCaptureError> {
        if request.mode == crate::protocol::ScreenshotMode::ActiveWindow {
            let _winrt = apartment::WinrtApartment::initialize()?;
            let window = PreparedWindow::screenshot()?;
            let mut targets = window.targets()?;
            // Read only WGC's defined content, then remove any even-size video padding.
            targets.output_bounds = window.visible();
            return capture_targets_frame(&targets, request.include_cursor, Some(&window));
        }
        let targets = source::CaptureTargets::resolve(&request.mode, None)?;
        capture_targets_frame(&targets, request.include_cursor, None)
    }
}

fn capture_targets_frame(
    targets: &source::CaptureTargets,
    include_cursor: bool,
    window: Option<&PreparedWindow>,
) -> Result<CapturedScreenshotFrame, ScreenshotCaptureError> {
    let _winrt = apartment::WinrtApartment::initialize()?;
    let device = readback::D3dDevice::new()?;
    let mut frames = Vec::with_capacity(targets.items.len());
    for target in &targets.items {
        let item = target.create_item()?;
        let frame = readback::capture_item_frame(&device, &item, include_cursor, window.cloned())?;
        if window.is_some_and(|pin| pin.ended() || !matches_window(&frame, pin)) {
            return Err(ScreenshotCaptureError::InvalidFrame);
        }
        frames.push(CapturedScreenshotFrame {
            bounds: target.bounds,
            width: frame.width,
            height: frame.height,
            stride: frame.stride,
            bgra_pixels: frame.bgra_pixels,
        });
    }
    finish_targets_frame(frames, targets.capture_bounds, targets.output_bounds)
}

fn finish_targets_frame(
    mut frames: Vec<CapturedScreenshotFrame>,
    capture_bounds: super::super::coordinates::PhysicalRect,
    output_bounds: super::super::coordinates::PhysicalRect,
) -> Result<CapturedScreenshotFrame, ScreenshotCaptureError> {
    let frame = if frames.len() == 1 {
        frames
            .pop()
            .ok_or(ScreenshotCaptureError::CaptureUnavailable)
    } else {
        composite_bgra_frames(&frames, capture_bounds)
    }?;
    if frame.bounds == output_bounds {
        Ok(frame)
    } else {
        crop_bgra_frame(&frame, output_bounds)
    }
}
