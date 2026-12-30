use super::*;

#[test]
fn resident_agent_duplex_session_marks_tray_disconnected_only_after_controller_release()
-> Result<(), Box<dyn Error>> {
    let challenge = pipe_challenge();
    let response = build_auth_response(&challenge, &pipe_secret()?)?;
    let mut input = frame_json(&bridge_hello())?;
    input.extend(frame_json(&response)?);
    input.extend(framed(extension_hello())?);
    input.extend(framed(extension_controller_acquire())?);
    let (release_eof, wait_for_eof) = mpsc::sync_channel(1);
    let written = Arc::new(Mutex::new(Vec::new()));
    let pipe = ThreadedSplitPipe::new(input, Arc::clone(&written), wait_for_eof);
    let mut auth = pipe_auth(2, 8)?;
    let mut effects = ConnectionProjectionEffects::default();
    let events = AgentEventHub::default();

    let _ = release_eof.send(());
    run_agent_pipe_session_with_effects_events_and_state(
        pipe,
        &mut auth,
        &pipe_session_config(),
        &mut effects,
        events.subscribe(),
        NativeHostSharedState::default(),
    )?;

    assert_eq!(effects.disconnects, 1);
    assert!(effects.connected_generation.is_some());
    Ok(())
}

#[test]
fn resident_agent_duplex_session_without_controller_does_not_change_tray_connection()
-> Result<(), Box<dyn Error>> {
    let challenge = pipe_challenge();
    let response = build_auth_response(&challenge, &pipe_secret()?)?;
    let mut input = frame_json(&bridge_hello())?;
    input.extend(frame_json(&response)?);
    input.extend(framed(extension_hello())?);
    let (release_eof, wait_for_eof) = mpsc::sync_channel(1);
    let written = Arc::new(Mutex::new(Vec::new()));
    let pipe = ThreadedSplitPipe::new(input, written, wait_for_eof);
    let mut auth = pipe_auth(2, 8)?;
    let mut effects = ConnectionProjectionEffects::default();
    let events = AgentEventHub::default();

    let _ = release_eof.send(());
    run_agent_pipe_session_with_effects_events_and_state(
        pipe,
        &mut auth,
        &pipe_session_config(),
        &mut effects,
        events.subscribe(),
        NativeHostSharedState::default(),
    )?;

    assert_eq!(effects.disconnects, 0);
    Ok(())
}

#[test]
fn native_host_reports_missing_pipe_after_one_unsuccessful_launch() {
    let mut starts = 0;
    let result = connect_pipe_with_typed_agent_startup(
        3,
        || Err::<(), _>(()),
        || {
            starts += 1;
            Ok(())
        },
        || {},
        |()| true,
    );
    assert_eq!(starts, 1);
    assert_eq!(result, Err(BridgeStartupError::PipeUnavailable));
}

#[test]
fn assigned_screenshot_reaches_observing_pipe_without_a_browser_ping() -> Result<(), Box<dyn Error>>
{
    let settings = crate::settings::ActiveSettings::extension_managed_default();
    let shared = NativeHostSharedState::with_desktop_settings(settings.clone());
    let response = build_auth_response(&pipe_challenge(), &pipe_secret()?)?;
    let mut input = frame_json(&bridge_hello())?;
    input.extend(frame_json(&response)?);
    let mut hello: Value = serde_json::from_slice(extension_hello())?;
    hello["extensionId"] = Value::from(
        ALLOWED_NATIVE_ORIGIN
            .strip_prefix("chrome-extension://")
            .and_then(|id| id.strip_suffix('/'))
            .ok_or("origin")?,
    );
    input.extend(framed(&serde_json::to_vec(&hello)?)?);
    input.extend(framed(extension_controller_acquire())?);
    let (release, wait) = mpsc::sync_channel(1);
    let written = Arc::new(Mutex::new(Vec::new()));
    let pipe = ThreadedSplitPipe::new(input, Arc::clone(&written), wait);
    let mut auth = pipe_auth(2, 8)?;
    let mut effects = PendingScreenshotEffects {
        pending: vec![pending_screenshot_transfer()],
    };
    let events = AgentEventHub::default();
    let receiver = events.subscribe();
    let worker = thread::spawn(move || {
        run_agent_pipe_session_with_effects_events_and_state(
            pipe,
            &mut auth,
            &pipe_session_config(),
            &mut effects,
            receiver,
            shared,
        )
    });
    wait_for_written_type(&written, "app.controller.lease")?;
    let registry = settings.browser_targets().map_err(|_| "registry")?;
    let target = &registry.targets().first().ok_or("observer")?.id;
    settings
        .activate_browser_delivery(target)
        .map_err(|_| "activate")?;
    let delivered = wait_for_written_type(&written, "app.screenshot.start");
    let _ = release.send(());
    worker.join().map_err(|_| "pipe")??;
    delivered?;
    let values = read_framed_json_values(&written.lock().map_err(|_| "writer")?)?;
    let grant = values
        .iter()
        .position(|v| v["status"] == "granted")
        .ok_or("grant")?;
    let starts: Vec<_> = values
        .iter()
        .enumerate()
        .filter(|(_, v)| v["type"] == "app.screenshot.start")
        .collect();
    assert_eq!(starts.len(), 1);
    assert!(grant < starts[0].0);
    assert_eq!(
        starts[0].1["controllerLeaseId"],
        values[grant]["controllerLeaseId"]
    );
    Ok(())
}
