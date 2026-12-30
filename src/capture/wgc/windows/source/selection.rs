//! Hold the user's item across focus changes. No capture session starts during enumeration.
use super::super::apartment::WinrtApartment;
use super::{
    CaptureItemSource, CaptureTarget, CaptureTargets, PhysicalRect,
    ScreenshotCaptureError as Error,
    desktop::{Identity, WindowFacts},
    placement::Restore,
};
use crate::capture::wgc::{
    WindowBinding, WindowPreset,
    window::{content_region, video_frame},
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use windows::Graphics::Capture::GraphicsCaptureItem;

pub(in crate::capture::wgc) struct PinnedWindow {
    pub(super) target: Identity,
    foreground: bool,
    item: GraphicsCaptureItem,
    closed: Arc<AtomicBool>,
    subscription: i64,
}

impl PinnedWindow {
    fn attach(target: Identity, facts: WindowFacts, foreground: bool) -> Result<Self, Error> {
        let item = CaptureTarget {
            source: CaptureItemSource::Window(target.handle(), Some(target)),
            bounds: facts.bounds,
        }
        .create_item()?;
        let closed = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&closed);
        let subscription = item
            .Closed(&windows::Foundation::TypedEventHandler::new(move |_, _| {
                flag.store(true, Ordering::Release);
                Ok(())
            }))
            .map_err(|_| Error::CaptureUnavailable)?;
        Ok(Self {
            target,
            foreground,
            item,
            closed,
            subscription,
        })
    }

    pub(super) fn facts(&self) -> Option<WindowFacts> {
        let facts = self.target.inspect(self.foreground)?;
        (!self.closed.load(Ordering::Acquire)).then_some(facts)
    }

    pub(in crate::capture::wgc) fn available(&self, preset: WindowPreset) -> bool {
        self.facts()
            .is_some_and(|facts| preset.supported(facts.resizable, facts.maximizable))
    }
}

impl Drop for PinnedWindow {
    fn drop(&mut self) {
        // The delegate owns just an Arc to a flag, even if an event races with revocation.
        let _ = self.item.RemoveClosed(self.subscription);
    }
}

#[cfg(not(test))]
pub(crate) struct WindowEntry {
    pub(crate) label: String,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) resizable: bool,
    pub(crate) maximizable: bool,
}

#[cfg(not(test))]
pub(crate) fn recordable_windows(
    selected: &[WindowBinding],
) -> Result<Vec<(WindowBinding, WindowEntry)>, Error> {
    let _winrt = WinrtApartment::initialize()?;
    let mut entries = Vec::new();
    for target in super::desktop::top_level_windows()? {
        let Some(facts) = target.facts() else {
            continue;
        };
        let Some(label) = target.label() else {
            continue;
        };
        let choice = if let Some(selected) = selected
            .iter()
            .find(|entry| entry.identity.target == target && entry.identity.facts().is_some())
        {
            selected.clone()
        } else {
            let Ok(pin) = PinnedWindow::attach(target, facts, false) else {
                continue;
            };
            let mut token = [0; 32];
            getrandom::fill(&mut token).map_err(|_| Error::CaptureUnavailable)?;
            WindowBinding {
                token,
                identity: Arc::new(pin),
                preset: WindowPreset::Current,
            }
        };
        if choice.identity.facts().is_none() || target.label().as_ref() != Some(&label) {
            continue;
        }
        let Some(video) = video_frame(facts.visible) else {
            continue;
        };
        let entry = WindowEntry {
            label,
            width: video.width,
            height: video.height,
            resizable: facts.resizable,
            maximizable: facts.maximizable,
        };
        entries.push((choice, entry));
        if entries.len() == 64 {
            break;
        }
    }
    Ok(entries)
}

/// Shared by the lifecycle owner and the worker. The last drop restores the original placement.
#[derive(Clone)]
pub(crate) struct PreparedWindow(Arc<Active>);

struct Active {
    pin: Arc<PinnedWindow>,
    outer: PhysicalRect,
    visible: PhysicalRect,
    bounds: PhysicalRect,
    ended: AtomicBool,
    _restore: Option<Restore>,
}

impl std::fmt::Debug for PreparedWindow {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PreparedWindow")
            .finish_non_exhaustive()
    }
}

impl PreparedWindow {
    pub(crate) fn new(choice: &WindowBinding) -> Result<Self, Error> {
        let _winrt = WinrtApartment::initialize()?;
        let pin = &choice.identity;
        let restore = Restore::apply(pin, choice.preset)?;
        let facts = pin.facts().ok_or(Error::CaptureUnavailable)?;
        if !choice.preset.matches(facts.visible, facts.maximized) {
            return Err(Error::InvalidFrame);
        }
        Self::prepare(Arc::clone(pin), facts, restore)
    }

    pub(in crate::capture::wgc::windows) fn screenshot() -> Result<Self, Error> {
        let snapshot = super::NativeSourceSnapshot::current()?;
        let window = snapshot
            .active_window
            .as_ref()
            .ok_or(Error::CaptureUnavailable)?;
        let target = Identity::from_window(window.handle).ok_or(Error::CaptureUnavailable)?;
        let facts = target.inspect(true).ok_or(Error::CaptureUnavailable)?;
        if window.snapshot.bounds != facts.bounds {
            return Err(Error::InvalidFrame);
        }
        crate::capture::sources::resolve_window_screenshot(
            snapshot.context(Some(window.snapshot.clone()), None),
            facts.visible,
        )
        .map_err(|_| Error::CaptureUnavailable)?;
        let pin = PinnedWindow::attach(target, facts, true)?;
        if super::desktop::active_window().is_none_or(|active| active.handle != window.handle) {
            return Err(Error::CaptureUnavailable);
        }
        Self::prepare(Arc::new(pin), facts, None)
    }

    fn prepare(
        pin: Arc<PinnedWindow>,
        facts: WindowFacts,
        restore: Option<Restore>,
    ) -> Result<Self, Error> {
        let bounds = video_frame(facts.visible).ok_or(Error::InvalidFrame)?;
        Ok(Self(Arc::new(Active {
            pin,
            outer: facts.bounds,
            visible: facts.visible,
            bounds,
            ended: AtomicBool::new(false),
            _restore: restore,
        })))
    }

    pub(crate) fn bounds(&self) -> PhysicalRect {
        self.0.bounds
    }

    pub(in crate::capture::wgc::windows) fn visible(&self) -> PhysicalRect {
        self.0.visible
    }

    pub(in crate::capture::wgc::windows) fn region(
        &self,
        size: (u32, u32),
    ) -> Option<PhysicalRect> {
        content_region(self.0.outer, self.0.visible, size)
    }

    pub(crate) fn ended(&self) -> bool {
        if self.0.pin.facts().is_none_or(|current| {
            current.bounds != self.0.outer || current.visible != self.0.visible
        }) {
            self.finish();
        }
        self.ending()
    }

    pub(in crate::capture::wgc::windows) fn ending(&self) -> bool {
        self.0.ended.load(Ordering::Acquire) || self.0.pin.closed.load(Ordering::Acquire)
    }

    pub(in crate::capture::wgc::windows) fn finish(&self) {
        self.0.ended.store(true, Ordering::Release);
    }

    pub(in crate::capture::wgc::windows) fn targets(&self) -> Result<CaptureTargets, Error> {
        let size = self
            .0
            .pin
            .item
            .Size()
            .map_err(|_| Error::CaptureUnavailable)?;
        let bounds = self.bounds();
        let dimensions = (
            u32::try_from(size.Width).map_err(|_| Error::InvalidFrame)?,
            u32::try_from(size.Height).map_err(|_| Error::InvalidFrame)?,
        );
        if self.ended() || self.region(dimensions).is_none() {
            return Err(Error::InvalidFrame);
        }
        Ok(CaptureTargets {
            capture_bounds: bounds,
            output_bounds: bounds,
            items: vec![CaptureTarget {
                source: CaptureItemSource::Selected(self.0.pin.item.clone(), self.0.pin.target),
                bounds,
            }],
        })
    }
}
