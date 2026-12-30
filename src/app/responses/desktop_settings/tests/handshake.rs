use super::{
    ActiveSettings, NativeHostSession, NativeHostSharedState, Value,
    responses_for_message_with_effects,
};
use crate::{
    app::responses::{NativeHostSideEffectError, NativeHostSideEffects},
    capture::PendingScreenshotTransfer,
    protocol::{ScreenshotMode, parse_browser_message},
};

#[derive(Default)]
struct Queue {
    pending: Vec<PendingScreenshotTransfer>,
    disconnected: Vec<u64>,
}

impl NativeHostSideEffects for Queue {
    fn apply_hotkey_plan(
        &mut self,
        _: crate::hotkeys::HotkeyRegistrationPlan,
    ) -> Result<(), NativeHostSideEffectError> {
        Ok(())
    }

    fn pending_screenshots_for_reconnect(
        &mut self,
    ) -> Result<Vec<PendingScreenshotTransfer>, NativeHostSideEffectError> {
        Ok(self.pending.clone())
    }

    fn ack_screenshot_transfer(&mut self, id: &str) -> Result<bool, NativeHostSideEffectError> {
        let count = self.pending.len();
        self.pending.retain(|entry| entry.capture_id != id);
        Ok(self.pending.len() < count)
    }

    fn mark_tray_connection_disconnected(
        &mut self,
        generation: u64,
    ) -> Result<(), NativeHostSideEffectError> {
        self.disconnected.push(generation);
        Ok(())
    }
}

fn send(
    session: &mut NativeHostSession,
    queue: &mut Queue,
    value: &Value,
) -> Result<Vec<Value>, Box<dyn std::error::Error>> {
    let message = parse_browser_message(&serde_json::to_vec(value)?)?;
    Ok(responses_for_message_with_effects(
        session, &message, value, queue,
    ))
}

fn screenshot(ack: &Value) -> Result<PendingScreenshotTransfer, Box<dyn std::error::Error>> {
    Ok(PendingScreenshotTransfer {
        delivery_route: None,
        capture_id: ack["captureId"].as_str().ok_or("captureId")?.to_owned(),
        mode: ScreenshotMode::Screen,
        filename: "capture.png".to_owned(),
        total_bytes: ack["receipt"]["totalBytes"].as_u64().ok_or("size")?,
        width: 1,
        height: 1,
        sha256: ack["receipt"]["sha256"]
            .as_str()
            .ok_or("digest")?
            .to_owned(),
        chunk_count: 1,
        open_editor: false,
        captured_at_epoch_ms: 1,
        review_rejected: false,
        review: None,
    })
}

#[test]
fn handshake_compatibility_revokes_delivery_before_ping_and_late_ack()
-> Result<(), Box<dyn std::error::Error>> {
    for repeat in ["invalid-minimum", "wrong-origin", "compatible"] {
        repeat_during_delivery(repeat)?;
    }
    Ok(())
}

fn repeat_during_delivery(repeat: &str) -> Result<(), Box<dyn std::error::Error>> {
    let data = crate::protocol::native_handshake_fixture()?;
    let hello = &data["extensionHello"];
    let scenario = &data["repeatHello"];
    let acquire = scenario["acquire"].clone();
    let mut ack = scenario["oldAck"].clone();
    let settings = ActiveSettings::extension_managed_default();
    let shared = NativeHostSharedState::with_desktop_settings(settings.clone());
    let mut session = NativeHostSession::with_shared_state(shared);
    session.bind_authenticated_origin("chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/");
    let mut queue = Queue::default();
    queue.pending.push(screenshot(&ack)?);
    assert_eq!(
        send(&mut session, &mut queue, hello)?[0]["type"],
        "app.hello"
    );
    assert_eq!(
        send(&mut session, &mut queue, &acquire)?[0]["selectionStatus"],
        "selection-required"
    );
    let registry = settings.browser_targets().map_err(|_| "registry")?;
    settings
        .activate_browser_delivery(&registry.targets()[0].id)
        .map_err(|_| "select")?;
    let granted = session.delivery_ready(&mut queue);
    assert_eq!(granted[0]["status"], "granted");
    assert!(granted.iter().any(|v| v["type"] == "app.screenshot.start"));
    ack["controllerLeaseId"] = granted[0]["controllerLeaseId"].clone();
    let mut next = hello.clone();
    if repeat == "invalid-minimum" || repeat == "wrong-origin" {
        next["minAppVersion"] = "65535.65535.65535".into();
    }
    if repeat == "wrong-origin" {
        next["extensionId"] = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into();
    }
    let response = send(&mut session, &mut queue, &next)?;
    match repeat {
        "wrong-origin" => assert_eq!(response[0]["error"]["code"], "malformed-message"),
        "compatible" => assert_eq!(response[0]["type"], "app.hello"),
        _ => assert_eq!(response[0], data["failures"]["app-upgrade-required"]),
    }
    assert_eq!(session.delivery_ready(&mut queue).len(), 0);
    let ping = send(&mut session, &mut queue, &scenario["ping"])?;
    let late = send(&mut session, &mut queue, &ack)?;
    assert_eq!(
        queue.pending.len(),
        1,
        "late ACK removed a retained screenshot"
    );
    assert!(!ping.iter().any(|v| v["type"] == "app.controller.lease"));
    assert_eq!(late[0]["type"], "app.operation.failed");
    assert_eq!(queue.disconnected.len(), 1);
    assert!(session.registered_controller.is_none());
    assert!(session.controller_lease_id().is_none());
    assert!(session.announced_media.is_empty());
    assert_eq!(
        send(&mut session, &mut queue, hello)?[0]["type"],
        "app.hello"
    );
    assert_eq!(session.delivery_ready(&mut queue).len(), 0);
    assert!(
        !send(&mut session, &mut queue, &scenario["ping"])?
            .iter()
            .any(|v| v["type"] == "app.controller.lease")
    );
    assert_eq!(
        send(&mut session, &mut queue, &ack)?[0]["type"],
        "app.operation.failed"
    );
    assert_eq!(queue.pending.len(), 1);
    // Reusing the client ID must still rotate the Desktop-issued lease.

    let fresh = send(&mut session, &mut queue, &acquire)?;
    assert_ne!(fresh[0]["controllerLeaseId"], ack["controllerLeaseId"]);
    assert!(fresh.iter().any(|v| v["type"] == "app.screenshot.start"));
    assert_eq!(
        send(&mut session, &mut queue, &ack)?[0]["type"],
        "app.operation.failed"
    );
    assert_eq!(queue.pending.len(), 1);
    ack["controllerLeaseId"] = fresh[0]["controllerLeaseId"].clone();
    assert_eq!(send(&mut session, &mut queue, &ack)?.len(), 0);
    assert_eq!(queue.pending.len(), 0);
    Ok(())
}
