//! First-party Manual tray action dispatch.

#[cfg(any(windows, test))]
#[path = "dispatch/settings.rs"]
mod settings;
#[cfg(any(windows, test))]
pub(super) use settings::dispatch_desktop_settings;
mod extension_intent;
pub(super) mod mode;
pub(super) use mode::{open_extension_managed, open_manual_setup};
pub(super) mod quit;
mod safety;

use crate::{
    app::resident::{
        AgentEventHub, AgentShutdownSignal, control::manual_dispatch::ManualActionDispatcher,
    },
    protocol::{RecordingControl, ScreenshotMode, VideoMode},
    tray::{
        ShellActionId, TrayActionKind, TrayCommandSource, TrayMenuCommand, TrayNoticeKind,
        plan_open_settings_fallback,
    },
};

use super::super::events::AgentEventPublishResult;

pub(super) struct TrayDispatchContext<'a> {
    pub(super) active_settings: &'a crate::settings::ActiveSettings,
    pub(super) manual_dispatcher: Option<&'a mut ManualActionDispatcher>,
    pub(super) registry: Option<&'a crate::tray::TrayActionRegistry>,
    pub(super) manual_senders: &'a super::ManualWorkerSenders,
    pub(super) connected: bool,
    pub(super) events: &'a AgentEventHub,
    pub(super) shutdown_sender: &'a std::sync::mpsc::SyncSender<AgentShutdownSignal>,
}

pub(super) fn open_settings(
    active_settings: &crate::settings::ActiveSettings,
    model: &mut crate::tray::settings_window::model::SettingsWindowModel,
    source: &mut impl TrayCommandSource,
) {
    if model.visible() {
        let _ = source.show_settings_window(model.presentation());
        return;
    }
    let result = model
        .show(
            active_settings,
            crate::settings::ui_preferences_health_from_path(
                crate::app::platform::ui_preferences_path(),
            ),
        )
        .map_err(|_| crate::tray::TrayRuntimeError::RenderFailed)
        .map(|_| {
            model.refresh_audio_capabilities(crate::audio::runtime_audio_capability_summary());
            model.presentation()
        })
        .and_then(|presentation| source.show_settings_window(presentation));
    if result.is_err() {
        let _ = source.show_notice(TrayNoticeKind::ActionRejected);
    }
}

pub(super) fn dispatch_command(
    command: &TrayMenuCommand,
    context: TrayDispatchContext<'_>,
    source: &mut impl TrayCommandSource,
) {
    let TrayDispatchContext {
        active_settings,
        manual_dispatcher,
        registry,
        manual_senders,
        connected,
        events,
        shutdown_sender,
    } = context;
    if command.action_id == ShellActionId::OpenSaveFolder.as_str() {
        open_save_folder(active_settings, source);
        return;
    }
    if let Some(dispatcher) = manual_dispatcher
        && dispatch_manual_command(&command.action_id, dispatcher, source)
    {
        return;
    }
    if let Some(control) = safety::control_for_action(&command.action_id) {
        safety::dispatch(control, manual_senders, source);
        return;
    }
    if let (Some(registry), Some(shell_action)) = (
        registry,
        ShellActionId::from_extension_action_id(&command.action_id),
    ) {
        extension_intent::dispatch(shell_action, registry, connected, events, source);
        return;
    }
    match command.action_kind {
        TrayActionKind::OpenSettings => {
            show_notice_if_not_queued(source, events.publish_open_settings(), true);
        }
        TrayActionKind::OpenSaveFolder
        | TrayActionKind::OpenCapturePanel
        | TrayActionKind::OpenResults => {}
        TrayActionKind::Quit => {
            let _ = shutdown_sender.try_send(AgentShutdownSignal::Stop);
        }
        TrayActionKind::CaptureScreenshot
        | TrayActionKind::StartRecording
        | TrayActionKind::StopRecording
        | TrayActionKind::PauseRecording
        | TrayActionKind::ResumeRecording
        | TrayActionKind::OpenGallery
        | TrayActionKind::OpenVideoEditor => {
            show_notice_if_not_queued(
                source,
                events.publish_tray_menu_action(&command.action_id),
                false,
            );
        }
    }
}

fn open_save_folder(
    active_settings: &crate::settings::ActiveSettings,
    source: &mut impl TrayCommandSource,
) {
    let result = active_settings
        .profile_snapshot()
        .ok()
        .and_then(|profile| profile.manual_destination())
        .and_then(|destination| {
            crate::assets::ManualDestination::open(destination.id, destination.root).ok()
        })
        .map_or(
            Err(crate::tray::TrayRuntimeError::RenderFailed),
            |destination| source.open_save_folder(destination.root()),
        );
    if result.is_err() {
        let _ = source.show_notice(TrayNoticeKind::ActionRejected);
    }
}

fn show_notice_if_not_queued(
    source: &mut impl TrayCommandSource,
    publish_result: AgentEventPublishResult,
    open_settings: bool,
) {
    let notice = match publish_result {
        AgentEventPublishResult::Queued => None,
        AgentEventPublishResult::NoSubscriber if open_settings => {
            plan_open_settings_fallback(None).notice
        }
        AgentEventPublishResult::NoSubscriber => Some(TrayNoticeKind::ExtensionDisconnected),
        AgentEventPublishResult::QueueFull => Some(TrayNoticeKind::ActionRejected),
    };
    if let Some(notice) = notice {
        let _ = source.show_notice(notice);
    }
}

pub(super) fn dispatch_manual_command(
    action_id: &str,
    dispatcher: &mut ManualActionDispatcher,
    source: &mut impl TrayCommandSource,
) -> bool {
    if let Some(action) = ShellActionId::from_extension_action_id(action_id)
        && source.prepare_capture(action).is_err()
    {
        let _ = source.show_notice(TrayNoticeKind::ActionRejected);
        return true;
    }
    let result = match action_id {
        id if id == ShellActionId::ScreenshotScreen.as_str() => {
            Some(dispatcher.enqueue_screenshot(ScreenshotMode::Screen))
        }
        id if id == ShellActionId::ScreenshotActiveWindow.as_str() => {
            Some(dispatcher.enqueue_screenshot(ScreenshotMode::ActiveWindow))
        }
        id if id == ShellActionId::ScreenshotAllScreens.as_str() => {
            Some(dispatcher.enqueue_screenshot(ScreenshotMode::AllScreens))
        }
        id if id == ShellActionId::ScreenshotRegion.as_str() => {
            Some(dispatcher.enqueue_screenshot(ScreenshotMode::Region))
        }
        id if id == ShellActionId::RecordingStartScreen.as_str() => {
            Some(dispatcher.enqueue_recording(VideoMode::Screen))
        }
        id if id == ShellActionId::RecordingStartActiveWindow.as_str() => {
            Some(dispatcher.enqueue_recording(VideoMode::ActiveWindow))
        }
        id if id == ShellActionId::RecordingStartRegion.as_str() => {
            Some(dispatcher.enqueue_recording(VideoMode::Region))
        }
        id if id == ShellActionId::RecordingPause.as_str() => {
            Some(dispatcher.control_recording(&RecordingControl::Pause))
        }
        id if id == ShellActionId::RecordingResume.as_str() => {
            Some(dispatcher.control_recording(&RecordingControl::Resume))
        }
        id if id == ShellActionId::RecordingStop.as_str() => {
            Some(dispatcher.control_recording(&RecordingControl::Stop))
        }
        id if id == ShellActionId::Quit.as_str() => None,
        _ => {
            let _ = source.show_notice(TrayNoticeKind::ActionRejected);
            return true;
        }
    };
    if let Some(Err(error)) = result {
        let notice = if error == crate::app::resident::control::manual_dispatch::ManualDispatchError::DestinationRequired { TrayNoticeKind::DestinationRequired } else { TrayNoticeKind::ActionRejected };
        let _ = source.show_notice(notice);
    }
    result.is_some()
}

#[cfg(test)]
mod tests {
    use std::{path::Path, sync::mpsc};

    use tempfile::tempdir;

    use super::super::{
        AgentEventHub, AgentStartupStatus, ManualWorkerSenders, TrayWorker, WorkerCommand,
    };
    use super::open_save_folder;
    use crate::{
        settings::{
            ActiveSettings, LocalProfileDraft, ManualProfileDraft,
            apply_local_profile_draft_from_path, ensure_local_profile_from_path,
        },
        tray::{
            TrayCommandSource, TrayIconVariant, TrayMenuRenderPlan, TrayNoticeKind,
            TrayRuntimeError, TrayRuntimeEvent,
        },
    };

    #[derive(Default)]
    struct Source {
        opened: bool,
        results_opened: bool,
        discard: Option<mpsc::Receiver<Option<u8>>>,
        notices: Vec<TrayNoticeKind>,
        blocked_capture: bool,
        prepared: Vec<crate::tray::ShellActionId>,
    }

    impl TrayCommandSource for Source {
        fn request_recording_discard(
            &mut self,
        ) -> Result<mpsc::Receiver<Option<u8>>, TrayRuntimeError> {
            self.discard.take().ok_or(TrayRuntimeError::RenderFailed)
        }

        fn open_results(&mut self) -> Result<(), TrayRuntimeError> {
            self.results_opened = true;
            Ok(())
        }

        fn prepare_capture(
            &mut self,
            action: crate::tray::ShellActionId,
        ) -> Result<(), TrayRuntimeError> {
            self.prepared.push(action);
            if self.blocked_capture {
                Err(TrayRuntimeError::RenderFailed)
            } else {
                Ok(())
            }
        }

        fn apply_render_plan(
            &mut self,
            _plan: &TrayMenuRenderPlan,
            _tooltip: &str,
            _icon: TrayIconVariant,
        ) -> Result<(), TrayRuntimeError> {
            Ok(())
        }

        fn drain_events(&mut self) -> Result<Vec<TrayRuntimeEvent>, TrayRuntimeError> {
            Ok(Vec::new())
        }

        fn show_notice(&mut self, kind: TrayNoticeKind) -> Result<(), TrayRuntimeError> {
            self.notices.push(kind);
            Ok(())
        }

        fn show_settings_window(
            &mut self,
            _view: crate::tray::settings_window::model::SettingsWindowPresentation,
        ) -> Result<(), TrayRuntimeError> {
            Ok(())
        }

        fn hide_settings_window(&mut self) -> Result<(), TrayRuntimeError> {
            Ok(())
        }

        #[cfg(windows)]
        fn pick_settings_destination(
            &mut self,
        ) -> Result<Option<std::path::PathBuf>, TrayRuntimeError> {
            Ok(None)
        }

        fn open_save_folder(&mut self, _destination: &Path) -> Result<(), TrayRuntimeError> {
            self.opened = true;
            Ok(())
        }
    }

    fn manual_worker(senders: ManualWorkerSenders) -> TrayWorker {
        let settings = ActiveSettings::extension_managed_default();
        let dispatcher = senders.dispatcher(settings.clone());
        TrayWorker::new(
            AgentStartupStatus::Operational,
            settings,
            Some(dispatcher),
            senders,
        )
    }

    fn command_id(worker: &TrayWorker, name: &str) -> Result<u32, &'static str> {
        worker
            .commands
            .iter()
            .find(|c| c.action_id == name)
            .map(|c| c.command_id)
            .ok_or("command")
    }

    #[test]
    fn tray_discard_waits_for_confirmation_and_rejects_replaced_recordings()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::tray::{
            TrayRecordingStatus,
            desktop::model::{CaptureKind, CapturePhase},
        };
        for (answer, replace) in [
            (None, false),
            (Some(0), false),
            (Some(1), true),
            (Some(1), false),
        ] {
            let (recording, commands) = mpsc::sync_channel(1);
            let mut worker = manual_worker(ManualWorkerSenders::new(
                None,
                Some(recording),
                None,
                None,
                None,
            ));
            let events = AgentEventHub::default();
            let start = |id| {
                events.desktop.begin(
                    id,
                    None,
                    CaptureKind::Video,
                    CapturePhase::Recording,
                    Some(id),
                );
            };
            start("first");
            let (shutdown, _) = mpsc::sync_channel(1);
            let (send, receive) = mpsc::sync_channel(1);
            let mut source = Source {
                discard: Some(receive),
                ..Source::default()
            };
            worker.recording_state.set(TrayRecordingStatus::Recording);
            worker.sync_recording_status(&shutdown, &mut source);
            let id = command_id(&worker, "recording-cancel")?;
            let observed = worker.menu_recording(&events);
            worker.dispatch_command(id, &events, &shutdown, &mut source);
            worker.poll_discard(&events, &mut source);
            assert!(commands.try_recv().is_err());
            events
                .desktop
                .recording("first", CapturePhase::Recording, 100);
            assert_eq!(observed, worker.menu_recording(&events));
            if replace {
                events.desktop.advance("first", CapturePhase::Saving);
                start("second");
                assert_ne!(observed, worker.menu_recording(&events));
            }
            send.send(answer)?;
            worker.poll_discard(&events, &mut source);
            if answer == Some(1) && !replace {
                assert!(
                    matches!(commands.try_recv()?, WorkerCommand::ControlObservedRecording {
                    recording_id, control: crate::protocol::RecordingControl::Cancel,
                } if recording_id == "first")
                );
            }
            worker.poll_discard(&events, &mut source);
            assert!(commands.try_recv().is_err());
        }
        Ok(())
    }

    #[test]
    fn opening_results_never_retries_and_changed_menu_ids_are_ambiguous()
    -> Result<(), Box<dyn std::error::Error>> {
        let (assets, commands) = mpsc::sync_channel(1);
        let mut worker = manual_worker(ManualWorkerSenders::new(
            None,
            None,
            Some(assets),
            None,
            None,
        ));
        let events = AgentEventHub::default();
        let (shutdown, _) = mpsc::sync_channel(1);
        let mut source = Source::default();
        worker.render_fallback_menu(&mut source)?;
        let view = command_id(&worker, "open-results")?;
        worker.dispatch_command(view, &events, &shutdown, &mut source);
        assert!(source.results_opened);
        assert!(commands.try_recv().is_err());
        let retry = command_id(&worker, "retry-pending-saves")?;
        worker.dispatch_command(retry, &events, &shutdown, &mut source);
        assert!(commands.try_recv().is_ok());
        let previous = worker.menu_recording(&events);
        worker
            .recording_state
            .set(crate::tray::TrayRecordingStatus::Recording);
        worker.sync_recording_status(&shutdown, &mut source);
        assert_ne!(previous, worker.menu_recording(&events));
        assert_ne!(view, command_id(&worker, "open-results")?);
        Ok(())
    }

    #[test]
    fn unconfirmed_tray_discard_cannot_control_an_active_recording() {
        let (recording, commands) = std::sync::mpsc::sync_channel(1);
        let mut dispatcher = super::ManualActionDispatcher::new(
            ActiveSettings::extension_managed_default(),
            None,
            Some(recording),
            None,
        );
        let mut source = Source::default();
        let cancel = crate::tray::ShellActionId::RecordingCancel.as_str();
        super::dispatch_manual_command(cancel, &mut dispatcher, &mut source);
        assert!(commands.try_recv().is_err());
        assert!(super::safety::control_for_action(cancel).is_none());
    }

    #[test]
    fn manual_destination_opens_without_emitting_its_path() -> Result<(), Box<dyn std::error::Error>>
    {
        let directory = tempdir()?;
        let profile_path = directory.path().join("local-profile.json");
        let profile = ensure_local_profile_from_path(Some(profile_path.clone()))
            .map_err(|error| std::io::Error::other(format!("{error:?}")))?;
        let settings = ActiveSettings::from_profile(&profile);
        let draft = LocalProfileDraft::manual(ManualProfileDraft::with_defaults(
            "destination".to_owned(),
            directory.path().to_string_lossy().into_owned(),
        ));
        apply_local_profile_draft_from_path(Some(profile_path), &settings, &draft)
            .map_err(|error| std::io::Error::other(format!("{error:?}")))?;
        let mut source = Source::default();

        open_save_folder(&settings, &mut source);

        assert!(source.opened);
        assert_eq!(source.notices.len(), 0);
        Ok(())
    }
    #[test]
    fn rejected_capture_presentation_cannot_prepare_assets_or_enqueue_media()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let settings = ActiveSettings::extension_managed_default();
        let draft = LocalProfileDraft::manual(ManualProfileDraft::with_defaults(
            "fixture-destination".to_owned(),
            directory.path().to_string_lossy().into_owned(),
        ));
        let prepared = settings
            .prepare_profile_transition(&draft)
            .map_err(|error| format!("{error:?}"))?;
        settings
            .commit_profile_transition(&prepared)
            .map_err(|error| format!("{error:?}"))?;
        let (assets, asset_commands) = std::sync::mpsc::sync_channel(1);
        let (capture, capture_commands) = std::sync::mpsc::sync_channel(1);
        let mut dispatcher =
            crate::app::resident::control::manual_dispatch::ManualActionDispatcher::new(
                settings,
                Some(capture),
                None,
                Some(assets),
            );
        let mut source = Source {
            blocked_capture: true,
            ..Source::default()
        };
        assert!(super::dispatch_manual_command(
            crate::tray::ShellActionId::ScreenshotActiveWindow.as_str(),
            &mut dispatcher,
            &mut source
        ));
        assert_eq!(
            source.prepared,
            vec![crate::tray::ShellActionId::ScreenshotActiveWindow]
        );
        assert_eq!(source.notices, vec![TrayNoticeKind::ActionRejected]);
        assert!(matches!(
            asset_commands.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Empty)
        ));
        assert!(matches!(
            capture_commands.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Empty)
        ));
        Ok(())
    }
}
