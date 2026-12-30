//! Change a decision after the offer is prepared, before the first byte.
use super::*;
use crate::{
    app::responses::{
        NativeHostSession, NativeHostSharedState, NativeHostSideEffectError,
        responses_for_message_with_effects,
    },
    protocol::{parse_wire_message, recording_set::recording_set_cases},
    recording::{RecordingTransferStore, SetChoice, completed_set_store},
    settings::ActiveSettings,
};
use std::error::Error;

enum Change {
    WithdrawSet,
    Deselect,
}

struct Pending {
    store: RecordingTransferStore,
    selection: ActiveSettings,
    change: Option<Change>,
}

impl NativeHostSideEffects for Pending {
    fn set_store(&self, _: &str) -> Option<&RecordingTransferStore> {
        Some(&self.store)
    }

    fn apply_hotkey_plan(
        &mut self,
        _: crate::hotkeys::HotkeyRegistrationPlan,
    ) -> Result<(), NativeHostSideEffectError> {
        Ok(())
    }

    fn pending_screenshots_for_reconnect(
        &mut self,
    ) -> Result<Vec<crate::capture::PendingScreenshotTransfer>, NativeHostSideEffectError> {
        let failure = || NativeHostSideEffectError::ScreenshotTransferState;
        match self.change.take() {
            Some(Change::WithdrawSet) => {
                let row = self.store.set_reviews().map_err(|_| failure())?.remove(0);
                self.store
                    .choose_set(&row.id, SetChoice::Withdraw)
                    .map_err(|_| failure())?;
            }
            Some(Change::Deselect) => self
                .selection
                .select_browser_target(None, false)
                .map_err(|_| failure())?,
            None => return Ok(Vec::new()),
        }
        Ok(Vec::new())
    }
}

fn prepared_delivery(change: Change) -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let selection = ActiveSettings::extension_managed_default()
        .with_browser_target_store(dir.path().join("targets.json"))
        .map_err(|_| "registry")?;
    let mut session = NativeHostSession::with_shared_state(
        NativeHostSharedState::with_desktop_settings(selection.clone()),
    );
    let mut effects = Pending {
        store: completed_set_store(dir.path())?,
        selection,
        change: None,
    };
    let cases = recording_set_cases()?;
    let mut hello = cases["ExtensionHelloMessage"].clone();
    hello["extensionId"] = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into();
    session.bind_authenticated_origin("chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/");
    hello["capabilities"]
        .as_array_mut()
        .ok_or("capabilities")?
        .push("recording-set-v1".into());
    for value in [&hello, &cases["ExtensionControllerAcquireMessage"]] {
        let request = parse_wire_message(&serde_json::to_vec(value)?)?;
        let reply = responses_for_message_with_effects(&mut session, &request, value, &mut effects);
        if value == &hello {
            assert_eq!(reply[0]["capabilities"]["recordingSets"]["version"], 1);
        } else {
            assert_eq!(reply[0]["selectionStatus"], "selection-required");
        }
    }
    let id = effects
        .selection
        .browser_targets()
        .map_err(|_| "registry")?
        .targets()[0]
        .id
        .clone();
    let row = effects
        .store
        .set_reviews()
        .map_err(|_| "reviews")?
        .remove(0);
    effects
        .store
        .choose_set(
            &row.id,
            SetChoice::Send {
                target: &id,
                open_editor: false,
            },
        )
        .map_err(|_| "send")?;
    effects
        .selection
        .activate_browser_delivery(&id)
        .map_err(|_| "select")?;
    let withdrawn = matches!(change, Change::WithdrawSet);
    effects.change = Some(change);
    let connection = Mutex::new(Connection {
        session,
        effects: &mut effects,
        writer: Vec::new(),
    });
    let result = forward(None, &connection, None, None);
    let state = connection.into_inner().map_err(|_| "connection")?;
    assert!(state.effects.change.is_none());
    assert!(state.writer.is_empty(), "A revoked batch reached the pipe");
    if withdrawn {
        assert!(matches!(
            result,
            Err(AgentPipeSessionError::ResponseQueueClosed)
        ));
    } else {
        assert!(result.is_ok());
        assert!(state.session.controller_lease_id().is_none());
    }
    Ok(())
}

#[test]
fn outbound_requires_the_set_to_still_be_assigned() -> Result<(), Box<dyn Error>> {
    prepared_delivery(Change::WithdrawSet)
}

#[test]
fn observer_activation_rechecks_the_destination_after_scanning() -> Result<(), Box<dyn Error>> {
    prepared_delivery(Change::Deselect)
}

#[test]
fn broken_outbound_pipe_does_not_confirm_a_write() -> Result<(), Box<dyn Error>> {
    struct Closed;
    impl Write for Closed {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let dir = tempfile::tempdir()?;
    let mut effects = Pending {
        store: completed_set_store(dir.path())?,
        selection: ActiveSettings::extension_managed_default(),
        change: None,
    };
    let hub = crate::app::resident::AgentEventHub::default();
    let events = hub.subscribe();
    let (receipt, expected) = hub.publish_connection_closed();
    assert_eq!(expected, 1);
    let state = Mutex::new(Connection {
        session: NativeHostSession::default(),
        effects: &mut effects,
        writer: Closed,
    });
    let error = forward(Some(events.try_recv()?), &state, None, None)
        .err()
        .ok_or("closed")?;
    assert!(super::super::writer::is_closed_transport(&error));
    assert!(!receipt.completed(expected));
    Ok(())
}
