//! In-memory choices for this resident. Destruction of a panel does not end the session.
use crate::tray::desktop::model::{
    CaptureQuality, CaptureSetup, CaptureSnapshot, DesktopError, PanelInputs, PanelMicrophone,
    SessionDelivery, SessionFps, SessionMicrophone, ToolbarOverrides, ToolbarSession, VideoSession,
};

#[derive(Default)]
pub(super) struct Frame {
    pub(super) extra_windows: Vec<crate::capture::WindowBinding>,
    pub(super) cameras: Option<Vec<crate::tray::desktop::model::CameraChoice>>,
    pub(super) previous: Option<CaptureSnapshot>,
    pub(super) inputs: Option<PanelInputs>,
    pub(super) windows: Vec<crate::capture::WindowBinding>,
    pub(super) selected: Option<crate::capture::WindowBinding>,
    defaults: Option<Defaults>,
    toolbar: ToolbarSession,
}

#[derive(PartialEq)]
struct Defaults {
    values: ToolbarOverrides,
    // Labels can change or coincide. This identity never enters a panel message.
    destination: Option<String>,
}

impl Defaults {
    fn new(quality: CaptureQuality, setup: &CaptureSetup, destination: Option<String>) -> Self {
        let delivery = if setup.ask {
            Some(SessionDelivery::Ask)
        } else if destination.is_none() {
            Some(SessionDelivery::Local)
        } else {
            None
        };
        let video = VideoSession {
            additional: None,
            window: None,
            audio: Some(setup.audio),
            microphone: Some(setup.microphone),
            microphone_level: Some(100),
            system_level: Some(100),
            fps: match setup.fps {
                24 => Some(SessionFps::Fps24),
                30 => Some(SessionFps::Fps30),
                60 => Some(SessionFps::Fps60),
                _ => None,
            },
            max_duration_seconds: u32::try_from(setup.max_duration_seconds).ok(),
            cursor: Some(setup.pointer.video_cursor),
            collect_pointer_events: Some(setup.pointer.collect_pointer_events),
            delivery,
        };
        Self {
            values: ToolbarOverrides {
                video,
                quality: Some(quality),
                screenshot_cursor: Some(setup.pointer.screenshot_cursor),
                screenshot_delivery: delivery,
            },
            destination,
        }
    }

    fn reconcile(&self, old: &Self, overrides: &mut ToolbarOverrides) {
        let before = &old.values;
        let after = &self.values;
        retain(&mut overrides.quality, before.quality, after.quality);
        retain(
            &mut overrides.screenshot_cursor,
            before.screenshot_cursor,
            after.screenshot_cursor,
        );
        retain(
            &mut overrides.screenshot_delivery,
            before.screenshot_delivery,
            after.screenshot_delivery,
        );
        let (before, after, video) = (&before.video, &after.video, &mut overrides.video);
        retain(&mut video.audio, before.audio, after.audio);
        retain(&mut video.microphone, before.microphone, after.microphone);
        retain(
            &mut video.microphone_level,
            before.microphone_level,
            after.microphone_level,
        );
        retain(
            &mut video.system_level,
            before.system_level,
            after.system_level,
        );
        retain(&mut video.fps, before.fps, after.fps);
        retain(&mut video.cursor, before.cursor, after.cursor);
        retain(
            &mut video.collect_pointer_events,
            before.collect_pointer_events,
            after.collect_pointer_events,
        );
        retain(
            &mut video.max_duration_seconds,
            before.max_duration_seconds,
            after.max_duration_seconds,
        );
        retain(&mut video.delivery, before.delivery, after.delivery);
        if self.destination != old.destination {
            video.delivery = None;
            overrides.screenshot_delivery = None;
        }
    }
}

fn retain<T: Copy + Eq>(choice: &mut Option<T>, before: Option<T>, after: Option<T>) {
    if before != after || *choice == after {
        *choice = None;
    }
}

impl Frame {
    pub(super) fn observe(&mut self, next: &mut CaptureSnapshot, destination: Option<String>) {
        let defaults = next
            .setup
            .as_ref()
            .map(|setup| Defaults::new(next.default_quality, setup, destination));
        if defaults != self.defaults {
            if let (Some(old), Some(new)) = (&self.defaults, &defaults) {
                new.reconcile(old, &mut self.toolbar.overrides);
            } else {
                self.toolbar.overrides = ToolbarOverrides::default();
                self.selected = None;
                self.windows.clear();
                self.extra_windows.clear();
                self.cameras = None;
            }
            self.defaults = defaults;
            self.toolbar.revision = self.toolbar.revision.saturating_add(1);
        }
        next.toolbar.clone_from(&self.toolbar);
        if let Some(setup) = &mut next.setup {
            setup.inputs.clone_from(&self.inputs);
            setup.cameras.clone_from(&self.cameras);
        }
    }

    pub(super) fn configure(
        &mut self,
        expected: u64,
        mut overrides: ToolbarOverrides,
    ) -> Result<(), DesktopError> {
        let defaults = self.defaults.as_ref().ok_or(DesktopError::Unavailable)?;
        if expected != self.toolbar.revision || expected >= 9_007_199_254_740_991 {
            return Err(DesktopError::Rejected);
        }
        defaults.reconcile(defaults, &mut overrides);
        if let Some(SessionMicrophone::Device(key)) = overrides.video.microphone
            && overrides.video.microphone != self.toolbar.overrides.video.microphone
            && !self
                .inputs
                .as_ref()
                .is_some_and(|inputs| inputs.microphones.iter().any(|item| item.key == key))
        {
            return Err(DesktopError::MicrophoneUnavailable);
        }
        let prior = self.toolbar.overrides.video.clone();
        self.choose(&overrides.video, &prior)?;
        self.toolbar = ToolbarSession {
            revision: expected + 1,
            overrides,
        };
        Ok(())
    }
}

pub(super) fn panel_inputs(summary: &crate::audio::AudioCapabilitySummary) -> PanelInputs {
    let microphones = summary
        .microphone_devices
        .iter()
        .filter(|item| item.available)
        .take(64)
        .map(|item| PanelMicrophone {
            key: crate::audio::microphone_key(&item.id),
            label: item
                .label
                .chars()
                .filter(|ch| !ch.is_control())
                .take(128)
                .collect(),
            default: item.is_default,
        })
        .collect();
    PanelInputs {
        system: summary.supports_system_audio,
        microphones,
    }
}
