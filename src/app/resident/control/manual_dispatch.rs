//! Tray-owned Manual operation admission after durable asset binding.

use std::{
    sync::mpsc::{self, SyncSender, TrySendError},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use crate::{
    app::resident::{WorkerCommand, control::manual_binding},
    assets::AssetFormat,
    capture::ScreenshotCaptureRequest,
    protocol::{DeliveryRoute, RecordingControl, ScreenshotMode, VideoMode},
    recording::{RecordingStartPolicy, RecordingStartRequest},
    settings::ActiveSettings,
    transfer::identity::derived_media_id,
    tray::desktop::model::{ScreenshotSession, SessionDelivery, SessionFps, VideoSession},
};

const ASSET_PREPARE_TIMEOUT: Duration = Duration::from_millis(500);

#[cfg(test)]
#[path = "manual_dispatch/tests.rs"]
mod tests;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ManualDispatchError {
    DestinationRequired,
    MicrophoneUnavailable,
    #[cfg(windows)]
    RegionCancelled,
    ModeUnavailable,
    WorkerUnavailable,
    WorkerBusy,
    AssetPrepareFailed,
    EntropyUnavailable,
}

#[derive(Debug)]
pub(crate) struct ManualActionDispatcher {
    settings: ActiveSettings,
    capture: Option<SyncSender<WorkerCommand>>,
    recording: Option<SyncSender<WorkerCommand>>,
    assets: Option<SyncSender<WorkerCommand>>,
    sequence: u64,
    projection: Option<crate::app::resident::desktop::projection::CaptureProjection>,
}

impl ManualActionDispatcher {
    pub(crate) fn new(
        settings: ActiveSettings,
        capture: Option<SyncSender<WorkerCommand>>,
        recording: Option<SyncSender<WorkerCommand>>,
        assets: Option<SyncSender<WorkerCommand>>,
    ) -> Self {
        Self {
            settings,
            capture,
            recording,
            assets,
            sequence: 0,
            projection: None,
        }
    }

    pub(crate) fn observe_with(
        &mut self,
        projection: crate::app::resident::desktop::projection::CaptureProjection,
    ) {
        self.projection = Some(projection);
    }

    pub(crate) fn enqueue_screenshot(
        &mut self,
        mode: ScreenshotMode,
    ) -> Result<(), ManualDispatchError> {
        self.enqueue_screenshot_with_session(mode, ScreenshotSession::default())
    }

    pub(crate) fn enqueue_screenshot_with_session(
        &mut self,
        mode: ScreenshotMode,
        session: ScreenshotSession,
    ) -> Result<(), ManualDispatchError> {
        let operation_id = self.next_operation_id("screenshot")?;
        let mut binding =
            manual_binding::bind_manual_operation(&self.settings, &operation_id, AssetFormat::Png)
                .map_err(map_binding_error)?;
        apply_delivery(&mut binding.delivery_route, session.delivery)?;
        let include_cursor = self
            .settings
            .profile_snapshot()
            .map_err(|_| ManualDispatchError::ModeUnavailable)?
            .manual_screenshot_include_cursor()
            .ok_or(ManualDispatchError::ModeUnavailable)?;
        if let Some(projection) = &self.projection {
            projection.begin(
                &operation_id,
                Some(binding.job.id().as_str()),
                crate::tray::desktop::model::CaptureKind::Screenshot,
                if mode == ScreenshotMode::Region {
                    crate::tray::desktop::model::CapturePhase::Selecting
                } else {
                    crate::tray::desktop::model::CapturePhase::Starting
                },
                None,
            );
        }
        if let Err(error) = self.prepare_asset(binding.job.clone()) {
            if let Some(projection) = &self.projection {
                projection.fail(&operation_id);
            }
            return Err(error);
        }
        let request = ScreenshotCaptureRequest {
            operation_id: operation_id.clone(),
            mode,
            authority: binding.authority,
            delivery_route: binding.delivery_route,
            include_cursor: session.cursor.unwrap_or(include_cursor),
            open_editor: false,
            requested_at_epoch_ms: now_epoch_ms(),
        };
        let result = send_worker(
            self.capture.as_ref(),
            WorkerCommand::CaptureScreenshot {
                request: Box::new(request),
                extension_controller_lease_id: None,
            },
        );
        if result.is_err()
            && let Some(projection) = &self.projection
        {
            projection.fail(&operation_id);
        }
        result
    }

    pub(crate) fn enqueue_recording(&mut self, mode: VideoMode) -> Result<(), ManualDispatchError> {
        self.enqueue_recording_with_session(mode, None, None)
    }

    pub(crate) fn enqueue_recording_with_session(
        &mut self,
        mode: VideoMode,
        panel: Option<(crate::protocol::recording::NativeVideoQuality, VideoSession)>,
        window: Option<crate::capture::WindowBinding>,
    ) -> Result<(), ManualDispatchError> {
        self.enqueue_sources(mode, panel, window, Vec::new(), None)
    }

    pub(crate) fn enqueue_sources(
        &mut self,
        mode: VideoMode,
        panel: Option<(crate::protocol::recording::NativeVideoQuality, VideoSession)>,
        window: Option<crate::capture::WindowBinding>,
        additional: Vec<crate::recording::source_set::ExtraInput>,
        preview: Option<crate::recording::source_set::PreviewSender>,
    ) -> Result<(), ManualDispatchError> {
        use crate::recording::source_set::SourceSet;
        let set = if additional.is_empty() {
            None
        } else {
            if panel.is_none() {
                return Err(ManualDispatchError::ModeUnavailable);
            }
            Some(SourceSet::new(&mode, additional).ok_or(ManualDispatchError::ModeUnavailable)?)
        };
        let operation_id = if let Some(set) = &set {
            set.primary().key.operation()
        } else {
            self.next_operation_id("recording")?
        };
        let requested_at_epoch_ms = now_epoch_ms();
        let (binding, mut request, mut policy) = manual_binding::bind_manual_recording(
            &self.settings,
            &operation_id,
            mode,
            requested_at_epoch_ms,
        )
        .map_err(map_binding_error)?;
        request.window = window;
        if let Some((quality, session)) = panel {
            request.requested_quality.quality = quality;
            apply_video_session(
                &mut request,
                &mut policy,
                &session,
                crate::audio::runtime_audio_capability_summary,
            )?;
        }
        if let Some(mut set) = set {
            set.preview = preview;
            // Each member stays local. Only a choice for the entire set can start delivery.
            set.ask = matches!(
                &request.delivery_route,
                DeliveryRoute::DesktopDelivery {
                    ask_after_capture: true,
                    ..
                }
            );
            if !set.bind_destination(binding.job.destination_stamp()) {
                return Err(ManualDispatchError::AssetPrepareFailed);
            }
            request.delivery_route = set.primary().local_route();
            request.open_editor = false;
            if !set.valid_for(&request) {
                return Err(ManualDispatchError::ModeUnavailable);
            }
            request.set = Some(set);
        }
        let recording_id = derived_media_id("recording", &operation_id);
        if let Some(projection) = &self.projection {
            projection.begin(
                &operation_id,
                Some(binding.job.id().as_str()),
                crate::tray::desktop::model::CaptureKind::Video,
                if request.source.mode == VideoMode::Region {
                    crate::tray::desktop::model::CapturePhase::Selecting
                } else {
                    crate::tray::desktop::model::CapturePhase::Starting
                },
                Some(&recording_id),
            );
        }
        #[cfg(windows)]
        if request.source.mode == VideoMode::Region {
            request.source.region =
                Some(crate::capture::choose_recording_region().map_err(|_| {
                    if let Some(projection) = &self.projection {
                        projection.cancel(&operation_id);
                    }
                    ManualDispatchError::RegionCancelled
                })?);
        }
        if let Err(error) = self.prepare_recording_assets(binding.job, &request) {
            if let Some(projection) = &self.projection {
                projection.fail(&operation_id);
            }
            return Err(error);
        }
        // Source selection and asset preparation do not consume the recording's active duration.
        request.requested_at_epoch_ms = now_epoch_ms();
        let result = send_worker(
            self.recording.as_ref(),
            WorkerCommand::StartRecording {
                request: Box::new(request),
                policy,
            },
        );
        if result.is_err()
            && let Some(projection) = &self.projection
        {
            projection.fail(&operation_id);
        }
        result?;
        Ok(())
    }

    pub(crate) fn control_recording(
        &mut self,
        control: &RecordingControl,
    ) -> Result<(), ManualDispatchError> {
        // The recording worker owns the active recording identity and admission state.
        send_worker(
            self.recording.as_ref(),
            WorkerCommand::ControlActiveRecording {
                control: control.clone(),
            },
        )
    }

    pub(crate) fn control_observed_recording(
        &mut self,
        control: &RecordingControl,
        recording_id: String,
    ) -> Result<(), ManualDispatchError> {
        send_worker(
            self.recording.as_ref(),
            WorkerCommand::ControlObservedRecording {
                control: control.clone(),
                recording_id,
            },
        )
    }

    fn prepare_recording_assets(
        &self,
        job: crate::assets::AssetJob,
        request: &RecordingStartRequest,
    ) -> Result<(), ManualDispatchError> {
        let Some(set) = &request.set else {
            return self.prepare_asset(job);
        };
        let primary = set.primary().key;
        if job.id().as_str() != primary.job() {
            return Err(ManualDispatchError::AssetPrepareFailed);
        }
        for (index, member) in set.members().enumerate() {
            let id = crate::assets::AssetJobId::parse(member.key.job())
                .map_err(|_| ManualDispatchError::AssetPrepareFailed)?;
            let task = job
                .for_recording_member(id, member.filename(primary, index))
                .map_err(|_| ManualDispatchError::AssetPrepareFailed)?;
            self.prepare_asset(task)?;
        }
        Ok(())
    }

    fn prepare_asset(&self, job: crate::assets::AssetJob) -> Result<(), ManualDispatchError> {
        let (result_sender, result_receiver) = mpsc::sync_channel(1);
        send_worker(
            self.assets.as_ref(),
            WorkerCommand::PrepareManualAsset {
                job: Box::new(job),
                result_sender,
            },
        )?;
        match result_receiver.recv_timeout(ASSET_PREPARE_TIMEOUT) {
            Ok(Ok(())) => Ok(()),
            Ok(Err(_)) | Err(_) => Err(ManualDispatchError::AssetPrepareFailed),
        }
    }

    fn next_operation_id(&mut self, kind: &str) -> Result<String, ManualDispatchError> {
        self.sequence = self.sequence.saturating_add(1);
        let mut nonce = [0_u8; 16];
        getrandom::fill(&mut nonce).map_err(|_| ManualDispatchError::EntropyUnavailable)?;
        Ok(derived_media_id(
            "manual",
            &format!("{kind}:{}:{}:{nonce:x?}", now_epoch_ms(), self.sequence),
        ))
    }
}

fn apply_delivery(
    route: &mut DeliveryRoute,
    selection: Option<SessionDelivery>,
) -> Result<(), ManualDispatchError> {
    let Some(selection) = selection else {
        return Ok(());
    };
    let DeliveryRoute::DesktopDelivery {
        target_id,
        ask_after_capture,
        ..
    } = route
    else {
        return Err(ManualDispatchError::ModeUnavailable);
    };
    // Neither explicit choice permits automatic delivery to the saved browser.
    *target_id = None;
    *ask_after_capture = selection == SessionDelivery::Ask;
    Ok(())
}

fn apply_video_session(
    request: &mut RecordingStartRequest,
    policy: &mut RecordingStartPolicy,
    session: &VideoSession,
    inputs: impl FnOnce() -> crate::audio::AudioCapabilitySummary,
) -> Result<(), ManualDispatchError> {
    use crate::protocol::recording::{NativeAudioSourceMode, NativeVideoFrameRate};
    use crate::tray::desktop::model::{SessionAudio, SessionMicrophone};

    apply_delivery(&mut request.delivery_route, session.delivery)?;
    if session.audio == Some(SessionAudio::Silent) {
        request.audio_levels = None;
        request.source.microphone_device_id = None;
    } else {
        request.audio_levels = Some(crate::audio::RecordingLevels {
            microphone: session.microphone_level.unwrap_or(100),
            system: session.system_level.unwrap_or(100),
        });
        let mode = &mut request.requested_quality.audio_source_mode;
        match session.audio {
            Some(SessionAudio::Microphone) => *mode = NativeAudioSourceMode::Microphone,
            Some(SessionAudio::System) => *mode = NativeAudioSourceMode::System,
            Some(SessionAudio::Mixed) => *mode = NativeAudioSourceMode::Mixed,
            Some(SessionAudio::Silent) | None => {}
        }
        request.source.microphone_device_id = if *mode == NativeAudioSourceMode::System {
            None
        } else {
            let key = match session.microphone {
                Some(SessionMicrophone::Default) => None,
                Some(SessionMicrophone::Device(key)) => Some(key),
                None => request
                    .source
                    .microphone_device_id
                    .as_deref()
                    .map(crate::audio::microphone_key),
            };
            Some(
                crate::audio::resolve_microphone(key.as_ref(), &inputs())
                    .ok_or(ManualDispatchError::MicrophoneUnavailable)?,
            )
        };
    }
    if let Some(fps) = session.fps {
        request.requested_quality.frame_rate = match fps {
            SessionFps::Fps24 => NativeVideoFrameRate::Fps24,
            SessionFps::Fps30 => NativeVideoFrameRate::Fps30,
            SessionFps::Fps60 => NativeVideoFrameRate::Fps60,
        };
    }
    if let Some(cursor) = session.cursor {
        request.include_cursor = cursor;
    }
    if let Some(collect) = session.collect_pointer_events {
        policy.telemetry.collect_cursor = collect;
        policy.telemetry.collect_clicks = collect;
    }
    if let Some(seconds) = session.max_duration_seconds {
        policy.max_duration_ms = u64::from(seconds) * 1_000;
    }
    Ok(())
}

fn map_binding_error(error: manual_binding::ManualOperationBindError) -> ManualDispatchError {
    match error {
        manual_binding::ManualOperationBindError::DestinationUnavailable => {
            ManualDispatchError::DestinationRequired
        }
        _ => ManualDispatchError::ModeUnavailable,
    }
}

fn send_worker(
    sender: Option<&SyncSender<WorkerCommand>>,
    command: WorkerCommand,
) -> Result<(), ManualDispatchError> {
    let sender = sender.ok_or(ManualDispatchError::WorkerUnavailable)?;
    match sender.try_send(command) {
        Ok(()) => Ok(()),
        Err(TrySendError::Full(_)) => Err(ManualDispatchError::WorkerBusy),
        Err(TrySendError::Disconnected(_)) => Err(ManualDispatchError::WorkerUnavailable),
    }
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(1, |duration| {
            duration.as_millis().try_into().unwrap_or(u64::MAX)
        })
        .max(1)
}
