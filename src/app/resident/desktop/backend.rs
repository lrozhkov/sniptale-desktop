//! Typed UI requests share the resident tray queue and owner projections.

#[cfg(any(windows, test))]
mod batch;
mod capabilities;
#[cfg(all(windows, not(test)))]
mod recording_set;
#[cfg(all(windows, not(test)))]
mod results;
mod session;
mod sources;
use super::super::WorkerCommand;
use super::projection::CaptureProjection;
use crate::{
    settings::ActiveSettings,
    tray::desktop::model::{
        CaptureCapabilities, CaptureQuality, CaptureRequest, CaptureSetup, CaptureSnapshot,
        DesktopBackend, DesktopError, PreferencesPatch, UiPreferences,
    },
};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, SyncSender, TrySendError},
};

pub(super) struct ResidentDesktopBackend {
    settings: ActiveSettings,
    projection: CaptureProjection,
    tray: SyncSender<WorkerCommand>,
    operational: bool,
    capabilities: CaptureCapabilities,
    window_available: AtomicBool,
    frame: Mutex<session::Frame>,
    admission: Mutex<()>,
    #[cfg(all(windows, not(test)))]
    result_admission: Mutex<()>,
    #[cfg(all(windows, not(test)))]
    recovery_admission: Mutex<()>,
    #[cfg(all(windows, not(test)))]
    count_admission: Mutex<()>,
    preferences_path: Option<std::path::PathBuf>,
    preference_updates: Mutex<Option<UiPreferences>>,
}

impl ResidentDesktopBackend {
    #[cfg(not(test))]
    pub(super) fn new(
        settings: ActiveSettings,
        projection: CaptureProjection,
        tray: SyncSender<WorkerCommand>,
        operational: bool,
    ) -> Self {
        Self::with_capabilities(
            settings,
            projection,
            tray,
            operational,
            capabilities::from_runtime(
                crate::capture::runtime_capture_availability(),
                crate::capture::runtime_region_overlay_availability(),
                crate::recording::recording_runtime_availability(),
            ),
        )
    }

    fn with_capabilities(
        settings: ActiveSettings,
        projection: CaptureProjection,
        tray: SyncSender<WorkerCommand>,
        operational: bool,
        capabilities: CaptureCapabilities,
    ) -> Self {
        Self {
            settings,
            projection,
            tray,
            operational,
            capabilities,
            window_available: AtomicBool::new(false),
            frame: Mutex::default(),
            admission: Mutex::new(()),
            #[cfg(all(windows, not(test)))]
            result_admission: Mutex::new(()),
            #[cfg(all(windows, not(test)))]
            recovery_admission: Mutex::new(()),
            #[cfg(all(windows, not(test)))]
            count_admission: Mutex::new(()),
            preferences_path: crate::app::platform::ui_preferences_path(),
            preference_updates: Mutex::new(None),
        }
    }
    pub(super) fn observe_window_available(&self, available: bool) {
        self.window_available.store(available, Ordering::Release);
    }

    fn setup(
        profile: &crate::settings::LocalProfile,
        registry: &crate::settings::BrowserTargetRegistry,
    ) -> Option<CaptureSetup> {
        use crate::protocol::recording::{NativeAudioSourceMode, NativeVideoFrameRate};
        use crate::tray::desktop::model::{SessionAudio, SessionMicrophone};
        let recording = profile.manual_recording_settings()?;
        let target_label = registry.destinations().find_map(|(id, label)| {
            (registry.default_target_id() == Some(id.as_str())).then_some(label)
        });
        Some(CaptureSetup {
            audio: match recording.requested_quality.audio_source_mode {
                NativeAudioSourceMode::Microphone => SessionAudio::Microphone,
                NativeAudioSourceMode::Mixed => SessionAudio::Mixed,
                NativeAudioSourceMode::System => SessionAudio::System,
            },
            microphone: recording
                .microphone_device_id
                .as_deref()
                .map_or(SessionMicrophone::Default, |id| {
                    SessionMicrophone::Device(crate::audio::microphone_key(id))
                }),
            inputs: None,
            cameras: None,
            fps: match recording.requested_quality.frame_rate {
                NativeVideoFrameRate::Fps24 => 24,
                NativeVideoFrameRate::Fps30 => 30,
                NativeVideoFrameRate::Fps60 => 60,
                NativeVideoFrameRate::Auto => return None,
            },
            pointer: crate::tray::desktop::model::PointerSetup {
                video_cursor: recording.include_cursor,
                screenshot_cursor: profile.manual_screenshot_include_cursor()?,
                collect_pointer_events: recording.collect_pointer_events,
            },
            max_duration_seconds: recording.max_duration_ms / 1_000,
            ask: registry.ask_after_capture(),
            target_label,
        })
    }

    pub(super) fn flush_preferences_update(
        &self,
        publish: impl FnOnce(UiPreferences) -> Result<(), DesktopError>,
    ) -> Result<(), DesktopError> {
        let mut pending = self
            .preference_updates
            .lock()
            .map_err(|_| DesktopError::Unavailable)?;
        if let Some(value) = *pending {
            publish(value)?;
            *pending = None;
        }
        Ok(())
    }
}

impl DesktopBackend for ResidentDesktopBackend {
    #[cfg(all(windows, not(test)))]
    fn windows(&self) -> Result<Vec<crate::tray::desktop::model::PanelWindow>, DesktopError> {
        let _admission = self.admission.try_lock().map_err(|_| DesktopError::Busy)?;
        let view = self.snapshot()?;
        if view.setup.is_none() || !capabilities::can_list_windows(&view.capabilities.video) {
            return Err(DesktopError::Unavailable);
        }
        let selected = self
            .frame
            .lock()
            .map_err(|_| DesktopError::Unavailable)?
            .pinned()
            .cloned()
            .collect::<Vec<_>>();
        let windows =
            crate::capture::recordable_windows(&selected).map_err(|_| DesktopError::Unavailable)?;
        let (choices, entries) = windows
            .into_iter()
            .map(|(choice, view)| {
                let entry = crate::tray::desktop::model::PanelWindow {
                    key: choice.key(),
                    label: view.label,
                    width: view.width,
                    height: view.height,
                    resizable: view.resizable,
                    maximizable: view.maximizable,
                };
                (choice, entry)
            })
            .unzip();
        self.frame
            .lock()
            .map_err(|_| DesktopError::Unavailable)?
            .windows = choices;
        Ok(entries)
    }
    #[cfg(all(windows, not(test)))]
    fn pending_count(&self) -> Option<u32> {
        let _admission = self.count_admission.try_lock().ok()?;
        results::pending_count()
    }
    #[cfg(all(windows, not(test)))]
    fn result_snapshot(
        &self,
    ) -> Result<crate::tray::desktop::result::ResultSnapshot, DesktopError> {
        ResidentDesktopBackend::result_snapshot(self)
    }
    #[cfg(all(windows, not(test)))]
    fn result_image(&self, id: &str, thumbnail: bool) -> Result<Vec<u8>, DesktopError> {
        ResidentDesktopBackend::result_image(self, id, thumbnail)
    }
    #[cfg(all(windows, not(test)))]
    fn result_action(
        &self,
        id: &str,
        action: crate::tray::desktop::result::ResultAction,
    ) -> Result<(), DesktopError> {
        ResidentDesktopBackend::result_action(self, id, action)
    }

    fn snapshot(&self) -> Result<CaptureSnapshot, DesktopError> {
        // Serialize the entire read so a late request cannot regress metadata at an equal revision.
        let mut frame = self.frame.lock().map_err(|_| DesktopError::Unavailable)?;
        let profile = self
            .settings
            .profile_snapshot()
            .map_err(|_| DesktopError::Unavailable)?;
        let quality = profile
            .manual_recording_settings()
            .map(|settings| settings.requested_quality.quality);
        let quality = match quality {
            Some(crate::protocol::recording::NativeVideoQuality::Low) => CaptureQuality::Low,
            Some(crate::protocol::recording::NativeVideoQuality::Medium) => {
                CaptureQuality::Balanced
            }
            Some(crate::protocol::recording::NativeVideoQuality::Ultra) => CaptureQuality::Ultra,
            _ => CaptureQuality::High,
        };
        let setup_required = profile.manual_destination().is_none();
        let registry = self.settings.browser_targets();
        let capabilities = capabilities::project(
            &self.capabilities,
            self.operational && !setup_required && registry.is_ok(),
            self.window_available.load(Ordering::Acquire),
        );
        let mut next = self.projection.snapshot(capabilities, quality)?;
        next.setup_required = setup_required;
        if let Ok(registry) = registry {
            next.setup = Self::setup(&profile, &registry);
            frame.observe(&mut next, registry.default_target_id().map(str::to_owned));
        }
        if !capabilities::offers_start(&next.capabilities) {
            next.commands
                .retain(|command| *command != crate::tray::desktop::model::CaptureCommand::Start);
        }
        if let Some(previous) = frame.previous.as_ref() {
            next.revision = previous.revision;
            if next != *previous {
                next.revision = previous
                    .revision
                    .saturating_add(1)
                    .min(9_007_199_254_740_991);
            }
        }
        frame.previous = Some(next.clone());
        Ok(next)
    }

    fn command(&self, request: CaptureRequest) -> Result<(), DesktopError> {
        // One UI operation may wait for selection; reject excess requests before queueing.
        let _admission = self.admission.try_lock().map_err(|_| DesktopError::Busy)?;
        if !self.operational {
            return Err(DesktopError::Unavailable);
        }
        let mut sources = None;
        match request {
            CaptureRequest::Windows {} => return Err(DesktopError::Rejected),
            CaptureRequest::Cameras {} => return self.camera_choices(None),
            CaptureRequest::Formats { key } => return self.camera_choices(Some(key)),
            CaptureRequest::Inputs {} => {
                if !capabilities::ready(&self.snapshot()?.capabilities.video) {
                    return Err(DesktopError::Unavailable);
                }
                let inputs =
                    session::panel_inputs(&crate::audio::runtime_audio_capability_summary());
                self.frame
                    .lock()
                    .map_err(|_| DesktopError::Unavailable)?
                    .inputs = Some(inputs);
                return Ok(());
            }
            CaptureRequest::Configure {
                expected_session,
                overrides,
            } => {
                let view = self.snapshot()?;
                let prior = &view.toolbar.overrides.video;
                let video = &overrides.video;
                // A stale pin must not prevent unrelated screenshot edits or removal.
                let bind = video.window.is_some()
                    && (video.window != prior.window || video.additional != prior.additional);
                if view.setup.is_none()
                    || (bind && !capabilities::can_list_windows(&view.capabilities.video))
                {
                    return Err(DesktopError::Unavailable);
                }
                return self
                    .frame
                    .lock()
                    .map_err(|_| DesktopError::Unavailable)?
                    .configure(expected_session, overrides);
            }
            CaptureRequest::Start {
                expected_session,
                ref options,
                ..
            } => {
                use crate::tray::desktop::model::CaptureOptions;
                let current = self.snapshot()?;
                if current.toolbar.revision != expected_session || current.setup.is_none() {
                    return Err(DesktopError::Rejected);
                }
                if !capabilities::admits(&current.capabilities, options) {
                    return Err(DesktopError::SourceUnavailable);
                }
                if let CaptureOptions::Screenshot { session, .. } = options {
                    let overrides = &current.toolbar.overrides;
                    let actual = session.unwrap_or_default();
                    if actual.cursor != overrides.screenshot_cursor
                        || actual.delivery != overrides.screenshot_delivery
                    {
                        return Err(DesktopError::Rejected);
                    }
                }
                if let CaptureOptions::Video {
                    session, target, ..
                } = options
                {
                    let default = crate::tray::desktop::model::VideoSession::default();
                    let video = session.as_ref().unwrap_or(&default);
                    if video != &current.toolbar.overrides.video {
                        return Err(DesktopError::Rejected);
                    }
                    sources = self
                        .frame
                        .lock()
                        .map_err(|_| DesktopError::Unavailable)?
                        .resolve(*target, video)?;
                }
            }
            _ => {}
        }
        let (result_sender, result_receiver) = mpsc::sync_channel(1);
        self.tray
            .try_send(WorkerCommand::DesktopCapture {
                request,
                sources,
                result_sender,
            })
            .map_err(|error| match error {
                TrySendError::Full(_) => DesktopError::Busy,
                TrySendError::Disconnected(_) => DesktopError::Unavailable,
            })?;
        result_receiver
            .recv()
            .map_err(|_| DesktopError::Unavailable)?
    }

    fn settings(
        &self,
        request: crate::tray::desktop::settings::SettingsRequest,
    ) -> Result<crate::tray::desktop::settings::SettingsSnapshot, DesktopError> {
        let _admission = self.admission.try_lock().map_err(|_| DesktopError::Busy)?;
        let (result_sender, receiver) = mpsc::sync_channel(1);
        self.tray
            .try_send(WorkerCommand::DesktopSettings {
                request,
                result_sender,
            })
            .map_err(|error| match error {
                TrySendError::Full(_) => DesktopError::Busy,
                TrySendError::Disconnected(_) => DesktopError::Unavailable,
            })?;
        let saved = receiver.recv().map_err(|_| DesktopError::Unavailable)??;
        // Observe each successful transition before another save can restore the old value.
        // A projection failure cannot undo an already committed settings change.
        let _ = self.snapshot();
        Ok(saved)
    }

    fn preferences(&self) -> Result<UiPreferences, DesktopError> {
        crate::settings::load_ui_preferences_from_path(self.preferences_path.clone())
            .map_err(|_| DesktopError::Unavailable)
    }

    fn save_preferences(&self, patch: PreferencesPatch) -> Result<(), DesktopError> {
        if patch.theme.is_none() && patch.locale.is_none() {
            return Err(DesktopError::InvalidPreferences);
        }
        // Keep commit and pending-event order together. A failed event remains retryable.
        let mut pending = self
            .preference_updates
            .lock()
            .map_err(|_| DesktopError::Unavailable)?;
        let saved = crate::settings::update_ui_preferences_from_path(
            self.preferences_path.clone(),
            patch.theme,
            patch.locale,
        )
        .map_err(|_| DesktopError::Unavailable)?;
        *pending = Some(saved);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
