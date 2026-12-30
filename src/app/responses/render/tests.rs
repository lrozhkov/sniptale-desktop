use std::error::Error;

use super::*;
use crate::app::responses::responses_for_message;
use crate::protocol::parse_wire_message;

fn dispatch(session: &mut NativeHostSession, raw: &Value) -> Result<Value, Box<dyn Error>> {
    let message = parse_wire_message(&serde_json::to_vec(raw)?)?;
    let results = responses_for_message(session, &message, raw);
    let first = results.first().ok_or("missing response")?;
    if raw["type"] == "extension.render.request" {
        assert_eq!(results.len(), 1);
        parse_wire_message(&serde_json::to_vec(first)?)?;
    }
    Ok(first.clone())
}

fn fixtures() -> Result<(Value, Value), Box<dyn Error>> {
    use crate::protocol::render::{examples, native_examples};
    Ok((native_examples()?, examples()?))
}

#[test]
fn render_requests_never_inherit_media_authority() -> Result<(), Box<dyn Error>> {
    let (native, render) = fixtures()?;
    let mut session = NativeHostSession::default();
    let mut hello = native["ExtensionHelloMessage"].clone();
    let mut acquire = native["ExtensionControllerAcquireMessage"].clone();
    let pairs = render["pairs"].as_array().ok_or("missing pairs")?;
    let request = &pairs[0]["request"];
    acquire["connectionId"] = request["connectionId"].clone();
    assert_eq!(
        dispatch(&mut session, request)?["type"],
        "app.operation.failed"
    );

    let legacy = dispatch(&mut session, &hello)?;
    assert_eq!(legacy["type"], "app.hello");
    assert!(legacy["capabilities"].get("renderJobs").is_none());
    assert_eq!(
        dispatch(&mut session, request)?["type"],
        "app.operation.failed"
    );

    hello["capabilities"]
        .as_array_mut()
        .ok_or("missing capabilities")?
        .push(json!(RENDER_JOBS_CAPABILITY));
    let current = dispatch(&mut session, &hello)?;
    assert_eq!(current["type"], "app.hello");
    assert_eq!(current["capabilities"], legacy["capabilities"]);
    assert_eq!(dispatch(&mut session, request)?["reply"]["code"], "stale");
    let registered = dispatch(&mut session, &acquire)?;
    assert_eq!(registered["status"], "granted");
    let lease = session.controller_lease_id.clone();
    assert!(lease.is_some());
    for case in pairs {
        let input = &case["request"];
        let refusal = dispatch(&mut session, input)?;
        assert_eq!(refusal["type"], "app.render.reply");
        assert_eq!(refusal["requestId"], input["requestId"]);
        assert_eq!(refusal["connectionId"], input["connectionId"]);
        assert_eq!(
            refusal["reply"],
            json!({"op":"error", "code":"unsupported", "retryable":false})
        );
        assert_eq!(dispatch(&mut session, input)?, refusal);
        assert_eq!(session.controller_lease_id, lease);
    }
    let pong = dispatch(&mut session, &native["ExtensionPingMessage"])?;
    assert_eq!(pong["type"], "app.pong");
    Ok(())
}

#[test]
fn render_negotiation_expires_with_the_hello_identity_and_connection() -> Result<(), Box<dyn Error>>
{
    let (native, render) = fixtures()?;
    let mut session = NativeHostSession::default();
    let mut hello = native["ExtensionHelloMessage"].clone();
    hello["capabilities"]
        .as_array_mut()
        .ok_or("missing capabilities")?
        .push(json!(RENDER_JOBS_CAPABILITY));
    let acquire = &native["ExtensionControllerAcquireMessage"];
    let mut request = render["pairs"][1]["request"].clone();
    dispatch(&mut session, &hello)?;
    dispatch(&mut session, acquire)?;
    assert_eq!(dispatch(&mut session, &request)?["reply"]["code"], "stale");
    request["connectionId"] = acquire["connectionId"].clone();
    let owner = session
        .registered_controller
        .as_mut()
        .ok_or("registration")?;
    owner.profile_key = "wrong-profile".to_owned();
    assert_eq!(dispatch(&mut session, &request)?["reply"]["code"], "denied");
    session.connection_retired = true;
    assert_eq!(dispatch(&mut session, &request)?["reply"]["code"], "stale");
    session.connection_retired = false;
    dispatch(&mut session, &hello)?;
    assert_eq!(dispatch(&mut session, &request)?["reply"]["code"], "stale");
    hello["minAppVersion"] = json!("999.0.0");
    assert_eq!(
        dispatch(&mut session, &hello)?["type"],
        "app.operation.failed"
    );
    assert_eq!(
        dispatch(&mut session, &request)?["type"],
        "app.operation.failed"
    );
    assert!(matches!(session.render, Negotiation::Legacy));
    Ok(())
}

#[test]
fn desktop_observer_cannot_use_project_commands_or_select_itself() -> Result<(), Box<dyn Error>> {
    use crate::app::responses::NativeHostSharedState;
    use crate::settings::ActiveSettings;

    let (native, render) = fixtures()?;
    let directory = tempfile::tempdir()?;
    let settings = ActiveSettings::extension_managed_default()
        .with_browser_target_store(directory.path().join("targets.json"))
        .map_err(|_| "registry")?;
    let mut session = NativeHostSession::with_shared_state(
        NativeHostSharedState::with_desktop_settings(settings.clone()),
    );
    let mut hello = native["ExtensionHelloMessage"].clone();
    hello["extensionId"] = json!("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
    hello["capabilities"]
        .as_array_mut()
        .ok_or("missing capabilities")?
        .push(json!(RENDER_JOBS_CAPABILITY));
    session.bind_authenticated_origin("chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/");
    dispatch(&mut session, &hello)?;
    let acquire = &native["ExtensionControllerAcquireMessage"];
    assert_eq!(
        dispatch(&mut session, acquire)?["selectionStatus"],
        "selection-required"
    );
    let mut request = render["pairs"][1]["request"].clone();
    request["connectionId"] = acquire["connectionId"].clone();
    assert_eq!(
        dispatch(&mut session, &request)?["reply"]["code"],
        "unsupported"
    );
    assert!(session.controller_lease_id.is_none());
    assert!(
        settings
            .browser_targets()
            .map_err(|_| "registry")?
            .selected_target_id()
            .is_none()
    );
    session.bind_authenticated_origin("chrome-extension://bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb/");
    assert_eq!(dispatch(&mut session, &request)?["reply"]["code"], "denied");
    Ok(())
}

#[test]
fn active_lease_and_project_consent_are_separate_and_revocable() -> Result<(), Box<dyn Error>> {
    use crate::{
        app::responses::NativeHostSharedState, protocol::render::sample_job,
        settings::ActiveSettings,
    };
    let (native, render) = fixtures()?;
    let root = tempfile::tempdir()?;
    let settings = ActiveSettings::extension_managed_default();
    let shared = NativeHostSharedState::with_desktop_settings(settings.clone());
    let mut session = NativeHostSession::with_shared_state(shared.clone());
    let mut hello = native["ExtensionHelloMessage"].clone();
    let mut acquire = native["ExtensionControllerAcquireMessage"].clone();
    let mut request = render["pairs"][1]["request"].clone();
    let origin = format!(
        "chrome-extension://{}/",
        hello["extensionId"].as_str().ok_or("origin")?
    );
    session.bind_authenticated_origin(&origin);
    let path = root.path().join("render");
    let configure = |allow| {
        shared
            .render
            .configure(path.clone(), allow)
            .map_err(|_| "configure")
    };
    configure(false)?;
    assert!(
        dispatch(&mut session, &hello)?["capabilities"]
            .get("renderJobs")
            .is_none()
    );
    hello["capabilities"]
        .as_array_mut()
        .ok_or("capabilities")?
        .push(json!(RENDER_JOBS_CAPABILITY));
    let accepted = dispatch(&mut session, &hello)?;
    let offer = &accepted["capabilities"]["renderJobs"];
    assert_eq!(offer["profiles"][0]["profileId"], "avc-mf");
    assert_eq!(offer["maxChunkBytes"], 1_048_576);
    assert_eq!(offer["maxBytes"], 16_777_216);
    parse_wire_message(&serde_json::to_vec(&accepted)?)?;
    acquire["requestedAtEpochMs"] = json!(super::super::clock::system_epoch_ms());
    request["connectionId"] = acquire["connectionId"].clone();
    let (prepare, _) = sample_job(b"source").map_err(|_| "prepare")?;
    request["request"] = serde_json::to_value(&prepare)?;
    dispatch(&mut session, &acquire)?;
    assert_eq!(dispatch(&mut session, &request)?["reply"]["code"], "denied");
    let target = settings
        .browser_targets()
        .map_err(|_| "registry")?
        .targets()
        .first()
        .ok_or("target")?
        .id
        .clone();
    let select = |selected| {
        settings
            .select_browser_target(selected, false)
            .map_err(|_| "selection")
    };
    select(Some(&target))?;
    assert_eq!(dispatch(&mut session, &acquire)?["status"], "granted");
    assert_eq!(dispatch(&mut session, &request)?["reply"]["code"], "denied");
    assert!(!path.exists());
    configure(true)?;
    let response = dispatch(&mut session, &request)?;
    let reply = &response["reply"];
    assert_eq!(reply["op"], "prepared");
    let id = reply["jobId"].clone();
    configure(false)?;
    assert_eq!(dispatch(&mut session, &request)?["reply"], *reply);
    session.release_controller_lease();
    assert_eq!(dispatch(&mut session, &request)?["reply"]["code"], "denied");
    let mut restored = NativeHostSession::with_shared_state(shared.clone());
    restored.bind_authenticated_origin(&origin);
    dispatch(&mut restored, &hello)?;
    acquire["connectionId"] = json!("replacement");
    assert_eq!(dispatch(&mut restored, &acquire)?["status"], "granted");
    assert_eq!(dispatch(&mut restored, &request)?["reply"]["code"], "stale");
    request["connectionId"] = acquire["connectionId"].clone();
    assert_eq!(dispatch(&mut restored, &request)?["reply"]["jobId"], id);
    select(None)?;
    select(Some(&target))?;
    shared.poll_render_runtime();
    assert_eq!(
        dispatch(&mut restored, &request)?["reply"]["code"],
        "denied"
    );
    configure(true)?;
    assert_eq!(dispatch(&mut restored, &request)?["reply"]["jobId"], id);
    shared.stop_render_runtime();
    assert_eq!(
        dispatch(&mut restored, &request)?["reply"]["code"],
        "unsupported"
    );
    Ok(())
}
