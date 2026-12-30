//! Tray command selection and current-state revalidation.

use std::sync::mpsc::SyncSender;

use crate::tray::{ShellActionId, TrayActionKind, TrayCommandSource, TrayConnectionStatus};

use super::{
    super::{AgentEventHub, AgentShutdownSignal},
    TrayWorker, dispatch,
};

#[derive(Debug)]
pub(super) struct PendingDiscard {
    epoch: u64,
    response: std::sync::mpsc::Receiver<Option<u8>>,
}

impl TrayWorker {
    fn begin_discard(
        &mut self,
        events: &AgentEventHub,
        source: &mut impl TrayCommandSource,
    ) -> Result<(), crate::tray::TrayRuntimeError> {
        if self.pending_discard.is_some() || self.manual_dispatcher.is_none() {
            return Err(crate::tray::TrayRuntimeError::RenderFailed);
        }
        let epoch = events
            .desktop
            .active_recording_epoch()
            .ok_or(crate::tray::TrayRuntimeError::RenderFailed)?;
        self.pending_discard = Some(PendingDiscard {
            epoch,
            response: source.request_recording_discard()?,
        });
        Ok(())
    }

    pub(super) fn poll_discard(
        &mut self,
        events: &AgentEventHub,
        source: &mut impl TrayCommandSource,
    ) {
        let Some(pending) = &self.pending_discard else {
            return;
        };
        let expected_epoch = pending.epoch;
        let response = pending.response.try_recv();
        if matches!(response, Err(std::sync::mpsc::TryRecvError::Empty)) {
            return;
        }
        self.pending_discard = None;
        let accepted = match response {
            Ok(Some(0)) => true,
            Ok(Some(1)) => super::super::desktop::dispatch::dispatch_capture_request(
                crate::tray::desktop::model::CaptureRequest::Discard { expected_epoch },
                self.manual_dispatcher.as_mut(),
                &events.desktop,
                self.recording_state.status(),
                source,
            )
            .is_ok(),
            _ => false,
        };
        if !accepted {
            let _ = source.show_notice(crate::tray::TrayNoticeKind::ActionRejected);
        }
    }

    pub(super) fn dispatch_command(
        &mut self,
        command_id: u32,
        events: &AgentEventHub,
        shutdown_sender: &SyncSender<AgentShutdownSignal>,
        source: &mut impl TrayCommandSource,
    ) {
        let Some(command) = self
            .commands
            .iter()
            .find(|command| command.command_id == command_id)
        else {
            return;
        };
        if command.action_kind == crate::tray::TrayActionKind::Quit {
            match dispatch::quit::dispatch(self.icon_state.recording, &self.manual_senders, source)
            {
                dispatch::quit::QuitDisposition::ShutdownNow => {
                    if dispatch::quit::prepare_user_quit(events, source) {
                        let _ = shutdown_sender.try_send(AgentShutdownSignal::Stop);
                    }
                }
                dispatch::quit::QuitDisposition::WaitForRecordingIdle => {
                    self.exit_after_recording = dispatch::quit::prepare_user_quit(events, source);
                }
                dispatch::quit::QuitDisposition::Continue => {}
            }
            return;
        }
        if command.action_id == ShellActionId::RecordingCancel.as_str() {
            if self.begin_discard(events, source).is_err() {
                let _ = source.show_notice(crate::tray::TrayNoticeKind::ActionRejected);
            }
            return;
        }
        // An extension label or action ID grants no native window access.
        let local = match command.action_kind {
            TrayActionKind::OpenCapturePanel if self.manual_dispatcher.is_some() => {
                Some(source.open_capture_panel())
            }
            TrayActionKind::OpenResults if self.manual_dispatcher.is_some() => {
                Some(source.open_results())
            }
            _ => None,
        };
        if let Some(result) = local {
            if result.is_err() {
                let _ = source.show_notice(crate::tray::TrayNoticeKind::ActionRejected);
            }
            return;
        }
        if command.action_id == ShellActionId::RetryPendingSaves.as_str() {
            if self.manual_senders.recover_pending_assets(None).is_err() {
                let _ = source.show_notice(crate::tray::TrayNoticeKind::ActionRejected);
            }
            return;
        }
        if command.action_kind == crate::tray::TrayActionKind::OpenSettings
            && command.action_id != ShellActionId::OpenExtensionSettings.as_str()
        {
            if command.action_id == ShellActionId::ModeExtensionManaged.as_str() {
                dispatch::open_extension_managed(
                    &self.active_settings,
                    &mut self.settings_window,
                    source,
                );
                return;
            }
            if command.action_id == ShellActionId::ModeManual.as_str() {
                dispatch::open_manual_setup(
                    &self.active_settings,
                    &mut self.settings_window,
                    source,
                );
                return;
            }
            dispatch::open_settings(&self.active_settings, &mut self.settings_window, source);
            return;
        }
        dispatch::dispatch_command(
            command,
            dispatch::TrayDispatchContext {
                active_settings: &self.active_settings,
                manual_dispatcher: self.manual_dispatcher.as_mut(),
                registry: self.registry.as_ref(),
                manual_senders: &self.manual_senders,
                connected: self.icon_state.connection == TrayConnectionStatus::Connected,
                events,
                shutdown_sender,
            },
            source,
        );
    }
}
