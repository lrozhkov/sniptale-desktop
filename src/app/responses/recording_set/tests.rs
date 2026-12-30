use super::*;
use crate::{
    app::responses::{
        NativeHostSharedState, effects::NoopNativeHostSideEffects,
        responses_for_message_with_effects,
    },
    protocol::{parse_wire_message, recording_set::recording_set_cases},
    settings::ActiveSettings,
};
use std::error::Error;

fn send(session: &mut NativeHostSession, value: &Value) -> Result<Vec<Value>, Box<dyn Error>> {
    let message = parse_wire_message(&serde_json::to_vec(value)?)?;
    Ok(responses_for_message_with_effects(
        session,
        &message,
        value,
        &mut NoopNativeHostSideEffects,
    ))
}
#[test]
fn expired_leases_cannot_receive_recording_sets() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let settings = ActiveSettings::extension_managed_default()
        .with_browser_target_store(temp.path().join("targets.json"))
        .map_err(|_| "store")?;
    let mut session = NativeHostSession::with_shared_state(
        NativeHostSharedState::with_desktop_settings(settings.clone()),
    );
    session.bind_authenticated_origin("chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/");
    session.handshake_accepted = true;
    session.extension_id = Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into());
    session.recording_formats.sets = true;
    let cases = recording_set_cases()?;
    let acquired = send(&mut session, &cases["ExtensionControllerAcquireMessage"])?;
    assert_eq!(acquired[0]["selectionStatus"], "selection-required");
    assert!(session.set_target("lease:observer").is_none());
    let id = settings.browser_targets().map_err(|_| "store")?.targets()[0]
        .id
        .clone();
    settings
        .select_browser_target(Some(&id), false)
        .map_err(|_| "select")?;
    let ping = send(&mut session, &cases["ExtensionPingMessage"])?;
    let lease = ping[0]["controllerLeaseId"].as_str().ok_or("lease")?;
    assert_eq!(session.set_target(lease).as_ref(), Some(&id));
    assert!(session.set_target("lease:other").is_none());
    session.recording_formats.sets = false;
    assert!(session.set_target(lease).is_none());
    session.recording_formats.sets = true;
    session.trusted_epoch_ms(session.current_epoch_ms() + 86_400_000);
    assert!(session.set_target(lease).is_none());
    for name in [
        "ExtensionRecordingSetRequestMessage",
        "ExtensionRecordingSetAckMessage",
        "ExtensionRecordingSetRejectMessage",
        "ExtensionRecordingSetHistoryMessage",
    ] {
        let mut command = cases[name].clone();
        command["controllerLeaseId"] = lease.into();
        if let Some(inner) = command.get_mut("message") {
            inner["controllerLeaseId"] = lease.into();
        }
        assert_eq!(send(&mut session, &command)?, Vec::<Value>::new());
    }
    Ok(())
}

#[test]
fn new_hello_resets_set_support_and_ordinary_clients_never_receive_an_offer()
-> Result<(), Box<dyn Error>> {
    let mut session = NativeHostSession::default();
    let mut hello = recording_set_cases()?["ExtensionHelloMessage"].clone();
    let plain = send(&mut session, &hello)?;
    assert_eq!(plain[0]["type"], "app.hello");
    assert!(plain[0]["capabilities"].get("recordingSets").is_none());
    let plain = hello.clone();
    hello["capabilities"]
        .as_array_mut()
        .ok_or("capabilities")?
        .push("recording-set-v10".into());
    assert!(
        send(&mut session, &hello)?[0]["capabilities"]
            .get("recordingSets")
            .is_none()
    );
    hello = plain;
    hello["capabilities"]
        .as_array_mut()
        .ok_or("capabilities")?
        .push("recording-set-v1".into());
    let negotiated = send(&mut session, &hello)?;
    assert_eq!(
        negotiated[0]["capabilities"]["recordingSets"],
        serde_json::json!({
            "version": 1,
            "maxMembers": 4,
            "maxSegmentsPerStream": 256,
            "maxSessionUs": 43_200_000_000_u64,
            "maxTotalBytes": 8_589_934_592_u64
        })
    );
    assert!(session.recording_formats.sets);
    hello["capabilities"]
        .as_array_mut()
        .ok_or("capabilities")?
        .pop();
    let reset = send(&mut session, &hello)?;
    assert!(reset[0]["capabilities"].get("recordingSets").is_none());
    assert!(!session.recording_formats.sets);
    Ok(())
}

struct Assigned {
    store: RecordingTransferStore,
    target: String,
}
impl NativeHostSideEffects for Assigned {
    fn set_store(&self, target: &str) -> Option<&RecordingTransferStore> {
        (target == self.target).then_some(&self.store)
    }
    fn apply_hotkey_plan(
        &mut self,
        _: crate::hotkeys::HotkeyRegistrationPlan,
    ) -> Result<(), crate::app::responses::NativeHostSideEffectError> {
        Ok(())
    }
}

fn live(shared: NativeHostSharedState) -> NativeHostSession {
    let mut session = NativeHostSession::with_shared_state(shared);
    session.bind_authenticated_origin("chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/");
    session.handshake_accepted = true;
    session.extension_id = Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into());
    session.recording_formats.sets = true;
    session
}
#[test]
fn stale_lease_and_replaced_connection_refuse_delivery() -> Result<(), Box<dyn Error>> {
    use crate::protocol::recording_set::BlockRequest;
    use crate::recording::{SetChoice, completed_set_store};
    let temp = tempfile::tempdir()?;
    let settings = ActiveSettings::extension_managed_default()
        .with_browser_target_store(temp.path().join("targets.json"))
        .map_err(|_| "store")?;
    let shared = NativeHostSharedState::with_desktop_settings(settings.clone());
    let mut old = live(shared.clone());
    let mut acquire = recording_set_cases()?["ExtensionControllerAcquireMessage"].clone();
    send(&mut old, &acquire)?;
    let target = settings.browser_targets().map_err(|_| "targets")?.targets()[0]
        .id
        .clone();
    settings
        .select_browser_target(Some(&target), false)
        .map_err(|_| "select")?;
    let lease = send(&mut old, &acquire)?[0]["controllerLeaseId"]
        .as_str()
        .ok_or("lease")?
        .to_owned();
    let store = completed_set_store(temp.path())?;
    let row = store.set_reviews().map_err(|_| "reviews")?.remove(0);
    store
        .choose_set(
            &row.id,
            SetChoice::Send {
                target: &target,
                open_editor: true,
            },
        )
        .map_err(|_| "assign")?;
    let effects = Assigned { store, target };
    old.recording_formats.sets = false;
    assert!(pending(&mut old, &effects, &lease).is_none());
    old.recording_formats.sets = true;
    let value = pending(&mut old, &effects, &lease).ok_or("offer")?;
    let offer = ReadGrant::parse(&serde_json::to_vec(&value)?).ok_or("offer grant")?;
    assert!(old.can_send_set(&offer, &effects));
    assert!(pending(&mut old, &effects, &lease).is_none());
    let active = old.active_set.as_ref().ok_or("active")?;
    let mut id = active.identity.clone();
    id.accept_id = Some("da".repeat(16));
    let body = BlockRequest {
        key: offer.primary,
        chunk_index: 1,
        request_id: "ed".repeat(16),
    };
    let read = WireMessage::ExtensionSetRequest(Box::new(Envelope::new(&lease, &id, body)));
    let response = responses(&mut old, &read, &effects)
        .ok_or("response")?
        .remove(0);
    let grant = ReadGrant::parse(&serde_json::to_vec(&response)?).ok_or("grant")?;
    assert!(old.can_send_set(&grant, &effects));
    old.trusted_epoch_ms(old.current_epoch_ms() + 29_999);
    assert!(pending(&mut old, &effects, &lease).is_none());
    old.trusted_epoch_ms(old.current_epoch_ms() + 1);
    let retry = pending(&mut old, &effects, &lease).ok_or("stalled set")?;
    assert_eq!(
        retry["query"]["manifestJson"],
        value["query"]["manifestJson"]
    );
    assert_eq!(
        retry["query"]["acceptId"],
        id.accept_id.as_deref().ok_or("accept")?
    );
    let replay = ReadGrant::parse(&serde_json::to_vec(&retry)?).ok_or("retry grant")?;
    assert!(old.can_send_set(&replay, &effects));
    assert!(pending(&mut old, &effects, &lease).is_none());
    let mut current = live(shared);
    acquire["connectionId"] = "replacement-connection".into();
    acquire["documentId"] = "replacement-document".into();
    let lease = send(&mut current, &acquire)?[0]["controllerLeaseId"]
        .as_str()
        .ok_or("lease")?
        .to_owned();
    assert!(!old.can_send_set(&grant, &effects));
    assert_eq!(
        responses(&mut old, &read, &effects).ok_or("stale")?,
        Vec::<Value>::new()
    );
    assert!(pending(&mut current, &effects, &lease).is_some());
    assert_eq!(current.active_set.as_ref().ok_or("retry")?.identity, id);
    assert!(!current.can_send_set(&grant, &effects));
    let row = effects.store.set_reviews().map_err(|_| "review")?.remove(0);
    effects
        .store
        .choose_set(&row.id, SetChoice::Withdraw)
        .map_err(|_| "withdraw")?;
    let withdrawn = pending(&mut current, &effects, &lease).ok_or("withdrawn")?;
    assert_eq!(withdrawn["type"], "app.recording.set.withdraw");
    assert!(current.active_set.is_none());
    assert!(pending(&mut current, &effects, &lease).is_none());
    Ok(())
}

#[test]
fn withdrawn_set_retired_before_ping_does_not_block_the_next_offer() -> Result<(), Box<dyn Error>> {
    use crate::recording::{SetChoice, completed_set_store};
    let temp = tempfile::tempdir()?;
    let settings = ActiveSettings::extension_managed_default()
        .with_browser_target_store(temp.path().join("targets.json"))
        .map_err(|_| "store")?;
    let mut active = live(NativeHostSharedState::with_desktop_settings(
        settings.clone(),
    ));
    let acquire = recording_set_cases()?["ExtensionControllerAcquireMessage"].clone();
    send(&mut active, &acquire)?;
    let target = settings.browser_targets().map_err(|_| "targets")?.targets()[0]
        .id
        .clone();
    settings
        .select_browser_target(Some(&target), false)
        .map_err(|_| "select")?;
    let lease = send(&mut active, &acquire)?[0]["controllerLeaseId"]
        .as_str()
        .ok_or("lease")?
        .to_owned();
    let effects = Assigned {
        store: completed_set_store(&temp.path().join("temp-media"))?,
        target,
    };
    let choose = |action| -> Result<(), Box<dyn Error>> {
        let row = effects.store.set_reviews().map_err(|_| "row")?.remove(0);
        effects
            .store
            .choose_set(&row.id, action)
            .map_err(|_| "choose".into())
    };
    let send_to_target = || SetChoice::Send {
        target: &effects.target,
        open_editor: true,
    };
    choose(send_to_target())?;
    let first = pending(&mut active, &effects, &lease).ok_or("initial")?;
    let previous = active.active_set.as_ref().ok_or("active")?.token;
    let writing = effects.store.open_set(previous).map_err(|_| "writer")?;
    assert!(pending(&mut active, &effects, &lease).is_none());
    assert!(active.active_set.is_some());
    drop(writing);
    choose(SetChoice::Withdraw)?;
    choose(SetChoice::Keep)?;
    effects
        .store
        .cleanup_expired_at(u64::MAX)
        .map_err(|e| format!("cleanup {e:?}"))?;
    assert!(effects.store.open_set(previous).is_err());
    drop(completed_set_store(&temp.path().join("temp-media"))?);
    choose(send_to_target())?;
    let revoked =
        pending(&mut active, &effects, &lease).ok_or("missing withdrawal after retirement")?;
    assert_eq!(revoked["type"], "app.recording.set.withdraw");
    assert_eq!(revoked["deliveryId"], first["query"]["deliveryId"]);
    let next = pending(&mut active, &effects, &lease).ok_or("next set")?;
    assert_ne!(next["query"]["deliveryId"], revoked["deliveryId"]);
    Ok(())
}
