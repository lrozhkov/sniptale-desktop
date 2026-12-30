//! Local UI admission before existing Manual coordination and recording-owner controls.

use super::projection::CaptureProjection;
use crate::{
    app::resident::control::manual_dispatch::{ManualActionDispatcher, ManualDispatchError},
    protocol::{RecordingControl, ScreenshotMode, VideoMode, recording::NativeVideoQuality},
    recording::source_set::{ExtraInput, PreviewSender},
    tray::{
        ShellActionId, TrayCommandSource, TrayRecordingStatus,
        desktop::model::{
            CaptureOptions, CapturePhase, CaptureQuality, CaptureRequest, CaptureTarget,
            DesktopError,
        },
    },
};

pub(crate) fn dispatch_capture_request(
    request: CaptureRequest,
    dispatcher: Option<&mut ManualActionDispatcher>,
    projection: &CaptureProjection,
    recording: TrayRecordingStatus,
    source: &mut impl TrayCommandSource,
) -> Result<(), DesktopError> {
    dispatch_bound_capture(request, None, dispatcher, projection, recording, source)
}

#[derive(Default)]
pub(crate) struct BoundSources {
    pub(super) primary: Option<crate::capture::WindowBinding>,
    pub(super) extra: Vec<ExtraInput>,
}

pub(crate) fn dispatch_bound_capture(
    request: CaptureRequest,
    sources: Option<BoundSources>,
    dispatcher: Option<&mut ManualActionDispatcher>,
    projection: &CaptureProjection,
    recording: TrayRecordingStatus,
    source: &mut impl TrayCommandSource,
) -> Result<(), DesktopError> {
    let expected = match request {
        CaptureRequest::OpenFolder { expected_epoch } => {
            let job = projection
                .saved_job(expected_epoch)
                .ok_or(DesktopError::Rejected)?;
            let id = crate::assets::AssetJobId::parse(job).map_err(|_| DesktopError::Rejected)?;
            let folder = super::super::assets_worker::default_asset_publish_service()
                .and_then(|service| service.published_destination(&id))
                .ok_or(DesktopError::Unavailable)?;
            return source
                .open_save_folder(folder.root())
                .map_err(|_| DesktopError::Unavailable);
        }
        CaptureRequest::Configure { .. }
        | CaptureRequest::Cameras {}
        | CaptureRequest::Formats { .. }
        | CaptureRequest::Inputs {}
        | CaptureRequest::Windows {} => {
            return Err(DesktopError::Rejected);
        }
        CaptureRequest::Start { expected_epoch, .. }
        | CaptureRequest::Pause { expected_epoch }
        | CaptureRequest::Resume { expected_epoch }
        | CaptureRequest::Stop { expected_epoch }
        | CaptureRequest::Discard { expected_epoch } => expected_epoch,
    };
    if !projection.epoch_matches(expected) {
        return Err(DesktopError::Rejected);
    }
    let phase = projection.phase()?;
    let dispatcher = dispatcher.ok_or(DesktopError::Unavailable)?;
    dispatcher.observe_with(projection.clone());
    match request {
        CaptureRequest::Start { options, .. } => {
            if recording != TrayRecordingStatus::Idle
                || !matches!(
                    phase,
                    CapturePhase::Idle | CapturePhase::Complete | CapturePhase::Failed
                )
            {
                return Err(DesktopError::Busy);
            }
            start(options, sources, dispatcher, source)
        }
        CaptureRequest::Pause { .. }
            if recording == TrayRecordingStatus::Recording && phase == CapturePhase::Recording =>
        {
            control(dispatcher, projection, expected, &RecordingControl::Pause)
        }
        CaptureRequest::Resume { .. }
            if recording == TrayRecordingStatus::Paused && phase == CapturePhase::Paused =>
        {
            control(dispatcher, projection, expected, &RecordingControl::Resume)
        }
        CaptureRequest::Stop { .. } | CaptureRequest::Discard { .. }
            if matches!(
                recording,
                TrayRecordingStatus::Recording | TrayRecordingStatus::Paused
            ) && matches!(phase, CapturePhase::Recording | CapturePhase::Paused) =>
        {
            control(
                dispatcher,
                projection,
                expected,
                &if matches!(request, CaptureRequest::Stop { .. }) {
                    RecordingControl::Stop
                } else {
                    RecordingControl::Cancel
                },
            )
        }
        _ => Err(DesktopError::Rejected),
    }
}

fn control(
    dispatcher: &mut ManualActionDispatcher,
    projection: &CaptureProjection,
    expected_epoch: u64,
    control: &RecordingControl,
) -> Result<(), DesktopError> {
    let recording_id = projection.recording_identity(expected_epoch)?;
    dispatcher
        .control_observed_recording(control, recording_id)
        .map_err(dispatch_error)
}

fn start(
    options: CaptureOptions,
    sources: Option<BoundSources>,
    dispatcher: &mut ManualActionDispatcher,
    source: &mut impl TrayCommandSource,
) -> Result<(), DesktopError> {
    let target = match options {
        CaptureOptions::Screenshot { target, .. } | CaptureOptions::Video { target, .. } => target,
    };
    let action = match options {
        CaptureOptions::Screenshot {
            target: CaptureTarget::Region,
            ..
        } => ShellActionId::ScreenshotRegion,
        CaptureOptions::Screenshot {
            target: CaptureTarget::Window,
            ..
        } => ShellActionId::ScreenshotActiveWindow,
        CaptureOptions::Screenshot { .. } => ShellActionId::ScreenshotScreen,
        CaptureOptions::Video {
            target: CaptureTarget::Region,
            ..
        } => ShellActionId::RecordingStartRegion,
        CaptureOptions::Video {
            target: CaptureTarget::Window,
            ..
        } => ShellActionId::RecordingStartActiveWindow,
        CaptureOptions::Video { .. } => ShellActionId::RecordingStartScreen,
    };
    let BoundSources {
        primary: window,
        extra,
    } = sources.unwrap_or_default();
    let video = match &options {
        CaptureOptions::Video { session, .. } => session.as_ref(),
        CaptureOptions::Screenshot { .. } => None,
    };
    let additional = video.and_then(|session| session.additional.as_ref());
    if additional.map_or(0, |list| list.iter().count()) != extra.len() {
        return Err(DesktopError::Rejected);
    }
    let selected = video.and_then(|session| session.window);
    if window.as_ref().map(crate::capture::WindowBinding::key) != selected.map(|choice| choice.key)
        || (window.is_some() && target != CaptureTarget::Window)
    {
        return Err(DesktopError::Rejected);
    }
    let prepared = if window.is_some() {
        source.prepare_selected_window()
    } else {
        source.prepare_capture(action)
    };
    prepared.map_err(|error| {
        if error == crate::tray::TrayRuntimeError::NoCaptureWindow {
            DesktopError::SourceUnavailable
        } else {
            DesktopError::Unavailable
        }
    })?;
    match options {
        CaptureOptions::Screenshot { session, .. } => dispatcher
            .enqueue_screenshot_with_session(
                match target {
                    CaptureTarget::Region => ScreenshotMode::Region,
                    CaptureTarget::Window => ScreenshotMode::ActiveWindow,
                    CaptureTarget::Display => ScreenshotMode::Screen,
                },
                session.unwrap_or_default(),
            )
            .map_err(dispatch_error),
        CaptureOptions::Video {
            quality, session, ..
        } => {
            let quality = match quality {
                CaptureQuality::Low => NativeVideoQuality::Low,
                CaptureQuality::Balanced => NativeVideoQuality::Medium,
                CaptureQuality::High => NativeVideoQuality::High,
                CaptureQuality::Ultra => NativeVideoQuality::Ultra,
            };
            let preview = open_preview(&extra, source)?;
            dispatcher
                .enqueue_sources(
                    match target {
                        CaptureTarget::Region => VideoMode::Region,
                        CaptureTarget::Window => VideoMode::ActiveWindow,
                        CaptureTarget::Display => VideoMode::Screen,
                    },
                    Some((quality, session.unwrap_or_default())),
                    window,
                    extra,
                    preview,
                )
                .map_err(dispatch_error)
        }
    }
}

fn open_preview(
    inputs: &[ExtraInput],
    source: &mut impl TrayCommandSource,
) -> Result<Option<PreviewSender>, DesktopError> {
    if !inputs
        .iter()
        .any(|item| matches!(item, ExtraInput::Camera(camera) if camera.preview))
    {
        return Ok(None);
    }
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    source
        .open_camera_preview(rx)
        .map_err(|_| DesktopError::PreviewUnavailable)?;
    Ok(Some(PreviewSender::new(tx)))
}

fn dispatch_error(error: ManualDispatchError) -> DesktopError {
    match error {
        ManualDispatchError::MicrophoneUnavailable => DesktopError::MicrophoneUnavailable,
        ManualDispatchError::WorkerBusy => DesktopError::Busy,
        ManualDispatchError::WorkerUnavailable
        | ManualDispatchError::AssetPrepareFailed
        | ManualDispatchError::EntropyUnavailable => DesktopError::Unavailable,
        ManualDispatchError::DestinationRequired | ManualDispatchError::ModeUnavailable => {
            DesktopError::Rejected
        }
        #[cfg(windows)]
        ManualDispatchError::RegionCancelled => DesktopError::Rejected,
    }
}
