use super::*;
use crate::tray::desktop::model::{CaptureOptions, CaptureTarget, Permission, WindowSelection};

fn backend(sender: SyncSender<WorkerCommand>) -> ResidentDesktopBackend {
    ResidentDesktopBackend::with_capabilities(
        ActiveSettings::extension_managed_default(),
        CaptureProjection::default(),
        sender,
        true,
        crate::app::resident::desktop::projection::tests::capabilities(),
    )
}
fn request(expected_session: u64) -> CaptureRequest {
    CaptureRequest::Start {
        expected_session,
        options: CaptureOptions::Screenshot {
            target: CaptureTarget::Region,
            session: None,
        },
        expected_epoch: 0,
    }
}

fn configured(
    sender: SyncSender<WorkerCommand>,
) -> Result<(ResidentDesktopBackend, CaptureRequest, tempfile::TempDir), String> {
    let panel = backend(sender);
    let dir = tempfile::tempdir().map_err(|_| "temporary directory")?;
    manual_panel(&panel, dir.path())?;
    let view = panel.snapshot().map_err(|_| "snapshot")?;
    Ok((panel, request(view.toolbar.revision), dir))
}

#[test]
fn ui_request_uses_existing_queue_and_returns_owner_refusal() -> Result<(), String> {
    let (sender, receiver) = mpsc::sync_channel(1);
    let (panel, start, _dir) = configured(sender)?;
    let backend = std::sync::Arc::new(panel);
    let caller = backend.clone();
    let submitted = start.clone();
    let join = std::thread::spawn(move || caller.command(submitted));
    let command = receiver.recv().map_err(|_| "missing request")?;
    let WorkerCommand::DesktopCapture {
        request: actual,
        sources: None,
        result_sender,
    } = command
    else {
        return Err("wrong command".into());
    };
    assert_eq!(actual, start);
    assert_eq!(backend.command(start), Err(DesktopError::Busy));
    result_sender
        .send(Err(DesktopError::Rejected))
        .map_err(|_| "missing caller")?;
    assert_eq!(
        join.join().map_err(|_| "caller panicked")?,
        Err(DesktopError::Rejected)
    );
    Ok(())
}

#[test]
fn full_or_closed_queue_refuses_without_deferred_capture() -> Result<(), String> {
    let (sender, receiver) = mpsc::sync_channel(1);
    sender
        .send(WorkerCommand::Stop)
        .map_err(|_| "queue closed")?;
    let (backend, start, _dir) = configured(sender)?;
    assert_eq!(backend.command(start.clone()), Err(DesktopError::Busy));
    assert!(matches!(receiver.recv(), Ok(WorkerCommand::Stop)));
    assert!(matches!(
        receiver.try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));
    drop(receiver);
    assert_eq!(backend.command(start), Err(DesktopError::Unavailable));
    Ok(())
}

#[test]
fn lost_owner_reply_does_not_report_success() -> Result<(), String> {
    let (sender, receiver) = mpsc::sync_channel(1);
    let (backend, start, _dir) = configured(sender)?;
    let owner = std::thread::spawn(move || {
        drop(receiver.recv());
    });
    assert_eq!(backend.command(start), Err(DesktopError::Unavailable));
    owner.join().map_err(|_| "owner panicked")?;
    Ok(())
}

#[test]
fn preference_save_persists_and_retries_only_the_latest_failed_event() -> Result<(), String> {
    use crate::settings::{AppearanceThemePreference, UiLocale};
    let directory = tempfile::tempdir().map_err(|_| "temporary directory unavailable")?;
    let (sender, _receiver) = mpsc::sync_channel(1);
    let mut backend = backend(sender);
    backend.preferences_path = Some(directory.path().join("ui-preferences.json"));
    backend
        .save_preferences(PreferencesPatch {
            theme: None,
            locale: Some(UiLocale::Russian),
        })
        .map_err(|_| "locale save failed")?;
    assert_eq!(
        backend.flush_preferences_update(|_| Err(DesktopError::Unavailable)),
        Err(DesktopError::Unavailable)
    );
    backend
        .save_preferences(PreferencesPatch {
            theme: Some(AppearanceThemePreference::Dark),
            locale: None,
        })
        .map_err(|_| "theme save failed")?;
    let saved = backend
        .preferences()
        .map_err(|_| "preferences unavailable")?;
    assert_eq!(saved.locale, UiLocale::Russian);
    assert_eq!(saved.theme, AppearanceThemePreference::Dark);
    let mut published = Vec::new();
    backend
        .flush_preferences_update(|value| {
            published.push(value);
            Ok(())
        })
        .map_err(|_| "publication failed")?;
    backend
        .flush_preferences_update(|_| Err(DesktopError::Rejected))
        .map_err(|_| "update was replayed")?;
    assert_eq!(published, vec![saved]);
    Ok(())
}

#[test]
fn failed_preference_save_neither_overwrites_file_nor_publishes_success() -> Result<(), String> {
    use crate::settings::UiLocale;
    let directory = tempfile::tempdir().map_err(|_| "temporary directory unavailable")?;
    let path = directory.path().join("ui-preferences.json");
    std::fs::write(&path, b"corrupt").map_err(|_| "fixture write failed")?;
    let (sender, _receiver) = mpsc::sync_channel(1);
    let mut backend = backend(sender);
    backend.preferences_path = Some(path.clone());
    assert_eq!(
        backend.save_preferences(PreferencesPatch {
            theme: None,
            locale: Some(UiLocale::Russian)
        }),
        Err(DesktopError::Unavailable)
    );
    backend
        .flush_preferences_update(|_| Err(DesktopError::Rejected))
        .map_err(|_| "false publication")?;
    assert_eq!(
        std::fs::read(path).map_err(|_| "fixture read failed")?,
        b"corrupt"
    );
    Ok(())
}

#[test]
fn settings_request_returns_owner_rejection_over_the_existing_bounded_queue() -> Result<(), String>
{
    use crate::tray::desktop::settings::SettingsRequest;
    let (sender, receiver) = mpsc::sync_channel(1);
    let backend = std::sync::Arc::new(backend(sender));
    let caller = backend.clone();
    let join = std::thread::spawn(move || caller.settings(SettingsRequest::Open {}));
    let WorkerCommand::DesktopSettings {
        request: actual,
        result_sender,
    } = receiver.recv().map_err(|_| "missing request")?
    else {
        return Err("wrong queue command".into());
    };
    assert_eq!(actual, SettingsRequest::Open {});
    assert_eq!(backend.command(request(0)), Err(DesktopError::Busy));
    result_sender
        .send(Err(DesktopError::Rejected))
        .map_err(|_| "missing caller")?;
    assert_eq!(
        join.join().map_err(|_| "caller failed")?,
        Err(DesktopError::Rejected)
    );
    Ok(())
}

#[test]
fn capture_readiness_requires_a_folder_and_preserves_active_safety_controls() -> Result<(), String>
{
    use crate::tray::desktop::model::{CaptureCommand, CaptureKind, CapturePhase};
    let (sender, _receiver) = mpsc::sync_channel(0);
    let mut backend = backend(sender);
    let unconfigured = backend.snapshot().map_err(|_| "snapshot unavailable")?;
    assert!(unconfigured.setup_required);
    assert!(!unconfigured.commands.contains(&CaptureCommand::Start));
    assert!(
        !unconfigured
            .capabilities
            .screenshot
            .availability
            .source_available
    );
    assert_eq!(backend.command(request(0)), Err(DesktopError::Rejected));
    let directory = tempfile::tempdir().map_err(|_| "temporary directory unavailable")?;
    let draft = crate::settings::LocalProfileDraft::manual(
        crate::settings::ManualProfileDraft::with_defaults(
            "destination".to_owned(),
            directory.path().to_string_lossy().into_owned(),
        ),
    );
    let profile = crate::settings::apply_local_profile_draft_from_path(
        Some(directory.path().join("local-profile.json")),
        &backend.settings,
        &draft,
    )
    .map_err(|_| "profile creation failed")?;
    backend.settings = ActiveSettings::from_profile(&profile);
    let configured = backend
        .snapshot()
        .map_err(|_| "configured snapshot unavailable")?;
    assert!(!configured.setup_required);
    assert!(configured.revision > unconfigured.revision);
    backend.projection.begin(
        "recording",
        None,
        CaptureKind::Video,
        CapturePhase::Starting,
        Some("recording-id"),
    );
    backend
        .projection
        .recording("recording-id", CapturePhase::Recording, 0);
    backend.operational = false;
    let recording = backend
        .snapshot()
        .map_err(|_| "recording snapshot unavailable")?;
    assert!(recording.commands.contains(&CaptureCommand::Stop));
    assert!(recording.commands.contains(&CaptureCommand::Discard));
    Ok(())
}

#[test]
fn permission_revocation_keeps_stop_on_the_real_control_queue() -> Result<(), String> {
    use crate::tray::desktop::model::{CaptureCommand, CaptureKind, CapturePhase};
    let (sender, receiver) = mpsc::sync_channel(1);
    let (mut panel, _, _dir) = configured(sender)?;
    panel.projection.begin(
        "operation",
        None,
        CaptureKind::Video,
        CapturePhase::Starting,
        Some("active"),
    );
    panel
        .projection
        .recording("active", CapturePhase::Recording, 0);
    panel.capabilities.video.availability.permission = Permission::Denied;
    let view = panel.snapshot().map_err(|_| "snapshot")?;
    assert!(view.commands.contains(&CaptureCommand::Stop));
    let owner = std::thread::spawn(move || {
        if let Ok(WorkerCommand::DesktopCapture {
            request: CaptureRequest::Stop { .. },
            result_sender,
            ..
        }) = receiver.recv()
        {
            let _ = result_sender.send(Ok(()));
        }
    });
    let result = panel.command(CaptureRequest::Stop {
        expected_epoch: view.operation_epoch,
    });
    drop(panel);
    owner.join().map_err(|_| "control worker")?;
    assert_eq!(result, Ok(()));
    Ok(())
}

#[test]
fn start_rechecks_mode_and_target_without_changing_the_other_mode() -> Result<(), String> {
    use crate::tray::desktop::model::CaptureCommand;
    // A mistakenly forwarded request returns Busy instead of blocking the test.
    let (sender, receiver) = mpsc::sync_channel(0);
    let (mut panel, start, _dir) = configured(sender)?;
    let before = panel.snapshot().map_err(|_| "snapshot")?;
    assert!(before.commands.contains(&CaptureCommand::Start));
    panel.capabilities.screenshot.targets.region.permission = Permission::Denied;
    let changed = panel.snapshot().map_err(|_| "snapshot")?;
    assert!(changed.revision > before.revision);
    assert_eq!(changed.operation_epoch, before.operation_epoch);
    assert_eq!(changed.capabilities.video, before.capabilities.video);
    assert_eq!(
        panel.command(start.clone()),
        Err(DesktopError::SourceUnavailable)
    );
    panel.capabilities.screenshot.targets.region.permission = Permission::Granted;
    panel.capabilities.screenshot.availability.permission = Permission::Denied;
    assert_eq!(panel.command(start), Err(DesktopError::SourceUnavailable));
    assert!(
        panel
            .snapshot()
            .map_err(|_| "snapshot")?
            .commands
            .contains(&CaptureCommand::Start)
    );
    panel.capabilities.video.availability.supported = false;
    let disabled = panel.snapshot().map_err(|_| "snapshot")?;
    assert_eq!(disabled.commands, Vec::<CaptureCommand>::new());
    assert_eq!(
        panel.command(CaptureRequest::Inputs {}),
        Err(DesktopError::Unavailable)
    );
    assert_eq!(
        panel.command(CaptureRequest::Cameras {}),
        Err(DesktopError::Unavailable)
    );
    assert!(matches!(
        receiver.try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));
    Ok(())
}

#[test]
fn system_picker_refuses_explicit_bindings_before_opening_a_source() -> Result<(), String> {
    use crate::tray::desktop::model::{SessionWindow, WindowMode, WindowSize};
    let (sender, _receiver) = mpsc::sync_channel(0);
    let (mut panel, _, _dir) = configured(sender)?;
    panel.capabilities.video.window_selection = WindowSelection::System;
    let toolbar = panel.snapshot().map_err(|_| "snapshot")?.toolbar;
    let mut overrides = toolbar.overrides.clone();
    overrides.video.window = Some(SessionWindow {
        key: [4; 32],
        size: WindowSize::Mode(WindowMode::Current),
    });
    assert_eq!(
        panel.command(CaptureRequest::Configure {
            expected_session: toolbar.revision,
            overrides,
        }),
        Err(DesktopError::Unavailable)
    );
    assert_eq!(panel.snapshot().map_err(|_| "snapshot")?.toolbar, toolbar);
    Ok(())
}

#[test]
fn window_availability_is_an_owner_fact_not_platform_or_recording_identity() -> Result<(), String> {
    let (sender, _receiver) = mpsc::sync_channel(1);
    let backend = backend(sender);
    let directory = tempfile::tempdir().map_err(|_| "temporary directory unavailable")?;
    let draft = crate::settings::LocalProfileDraft::manual(
        crate::settings::ManualProfileDraft::with_defaults(
            "destination".to_owned(),
            directory.path().to_string_lossy().into_owned(),
        ),
    );
    crate::settings::apply_local_profile_draft_from_path(
        Some(directory.path().join("profile.json")),
        &backend.settings,
        &draft,
    )
    .map_err(|_| "profile creation failed")?;
    let before = backend.snapshot().map_err(|_| "snapshot unavailable")?;
    let setup = before.setup.as_ref().ok_or("missing capture summary")?;
    assert_eq!(
        setup.audio,
        crate::tray::desktop::model::SessionAudio::Mixed
    );
    assert_eq!(setup.fps, 30);
    assert!(setup.pointer.video_cursor && setup.pointer.screenshot_cursor);
    assert!(!setup.pointer.collect_pointer_events);
    let wire = serde_json::to_value(setup).map_err(|_| "capture summary serialization failed")?;
    assert_eq!(wire["videoCursor"], true);
    assert_eq!(wire["screenshotCursor"], true);
    assert_eq!(wire["collectPointerEvents"], false);
    assert_eq!(wire["audio"], "mixed");
    assert_eq!(setup.max_duration_seconds, 3_600);
    assert!(!setup.ask && setup.target_label.is_none());
    assert!(
        !before
            .capabilities
            .screenshot
            .targets
            .window
            .source_available
    );
    assert!(!before.capabilities.video.targets.window.source_available);
    backend.observe_window_available(true);
    let ready = backend.snapshot().map_err(|_| "snapshot unavailable")?;
    assert!(
        ready
            .capabilities
            .screenshot
            .targets
            .window
            .source_available
    );
    assert!(ready.capabilities.video.targets.window.source_available);
    assert_eq!(ready.operation_epoch, before.operation_epoch);
    assert!(ready.revision > before.revision);
    backend.observe_window_available(false);
    let lost = backend.snapshot().map_err(|_| "snapshot unavailable")?;
    assert!(!lost.capabilities.screenshot.targets.window.source_available);
    assert!(!lost.capabilities.video.targets.window.source_available);
    assert!(lost.revision > ready.revision);
    Ok(())
}

fn manual_panel(
    backend: &ResidentDesktopBackend,
    dir: &std::path::Path,
) -> Result<crate::settings::ManualProfileDraft, String> {
    let draft = crate::settings::ManualProfileDraft::with_defaults(
        "destination".to_owned(),
        dir.to_string_lossy().into_owned(),
    );
    save_panel_defaults(backend, dir, &draft)?;
    Ok(draft)
}

fn save_panel_defaults(
    backend: &ResidentDesktopBackend,
    dir: &std::path::Path,
    draft: &crate::settings::ManualProfileDraft,
) -> Result<(), String> {
    crate::settings::apply_local_profile_draft_from_path(
        Some(dir.join("profile.json")),
        &backend.settings,
        &crate::settings::LocalProfileDraft::manual(draft.clone()),
    )
    .map_err(|_| "profile save failed")?;
    Ok(())
}

#[test]
fn unknown_window_cannot_change_the_selected_source_or_enqueue_a_start() -> Result<(), String> {
    use crate::tray::desktop::model::{SessionWindow, WindowSize};
    let (sender, receiver) = mpsc::sync_channel(1);
    let panel = backend(sender);
    let dir = tempfile::tempdir().map_err(|_| "temp")?;
    manual_panel(&panel, dir.path())?;
    let before = panel.snapshot().map_err(|_| "snapshot")?.toolbar;
    let mut overrides = before.overrides.clone();
    overrides.video.window = Some(SessionWindow {
        key: [8; 32],
        size: WindowSize::Exact {
            width: 1920,
            height: 1080,
        },
    });
    assert_eq!(
        panel.command(CaptureRequest::Configure {
            expected_session: before.revision,
            overrides: overrides.clone()
        }),
        Err(DesktopError::WindowLost)
    );
    assert_eq!(panel.snapshot().map_err(|_| "snapshot")?.toolbar, before);
    assert_eq!(
        panel.command(CaptureRequest::Start {
            expected_session: before.revision,
            expected_epoch: 0,
            options: CaptureOptions::Video {
                target: CaptureTarget::Window,
                quality: CaptureQuality::High,
                session: Some(overrides.video)
            }
        }),
        Err(DesktopError::Rejected)
    );
    assert!(receiver.try_recv().is_err());
    Ok(())
}

#[test]
fn input_selection_is_bound_to_the_current_list_and_the_resident_session() -> Result<(), String> {
    use crate::tray::desktop::model::{SessionMicrophone, ToolbarOverrides, VideoSession};
    let (sender, receiver) = mpsc::sync_channel(1);
    let panel = backend(sender);
    let dir = tempfile::tempdir().map_err(|_| "temp")?;
    let mut defaults = manual_panel(&panel, dir.path())?;
    let read = || {
        panel
            .snapshot()
            .map(|view| view.toolbar)
            .map_err(|_| "snapshot")
    };
    let key = crate::audio::microphone_key("first-input");
    let microphone = Some(SessionMicrophone::Device(key));
    let video = VideoSession {
        microphone,
        system_level: Some(50),
        ..VideoSession::default()
    };
    let edit = CaptureRequest::Configure {
        expected_session: read()?.revision,
        overrides: ToolbarOverrides {
            video: video.clone(),
            ..ToolbarOverrides::default()
        },
    };
    assert_eq!(
        panel.command(edit.clone()),
        Err(DesktopError::MicrophoneUnavailable)
    );
    let inputs = session::panel_inputs(&crate::audio::AudioCapabilitySummary {
        microphone_devices: vec![crate::audio::MicrophoneDeviceDescriptor {
            id: "first-input".into(),
            label: "USB".into(),
            is_default: true,
            available: true,
        }],
        supports_microphone: true,
        supports_system_audio: true,
        supports_mixed_audio: true,
        unavailable_reasons: vec![],
    });
    assert!(
        !serde_json::to_string(&inputs)
            .map_err(|_| "serialize")?
            .contains("first-input")
    );
    panel.frame.lock().map_err(|_| "frame")?.inputs = Some(inputs);
    panel.command(edit).map_err(|_| "edit")?;
    assert_eq!(read()?.overrides.video, video);
    let stale = CaptureRequest::Start {
        expected_session: read()?.revision,
        expected_epoch: 0,
        options: CaptureOptions::Video {
            target: CaptureTarget::Display,
            quality: CaptureQuality::High,
            session: None,
        },
    };
    assert_eq!(panel.command(stale), Err(DesktopError::Rejected));
    assert!(receiver.try_recv().is_err());
    defaults.set_microphone_device_id(Some("another-input".into()));
    save_panel_defaults(&panel, dir.path(), &defaults)?;
    assert_eq!(read()?.overrides.video.microphone, None);
    assert_eq!(read()?.overrides.video.system_level, Some(50));
    Ok(())
}

#[test]
fn current_revision_cannot_substitute_a_different_screenshot_route() -> Result<(), String> {
    use crate::tray::desktop::model::{ScreenshotSession, SessionDelivery};
    let (sender, receiver) = mpsc::sync_channel(1);
    let panel = backend(sender);
    let dir = tempfile::tempdir().map_err(|_| "temp")?;
    manual_panel(&panel, dir.path())?;
    let current = panel.snapshot().map_err(|_| "snapshot")?;
    assert_eq!(current.toolbar.overrides.screenshot_delivery, None);
    let mismatched = CaptureRequest::Start {
        expected_session: current.toolbar.revision,
        expected_epoch: current.operation_epoch,
        options: CaptureOptions::Screenshot {
            target: CaptureTarget::Region,
            session: Some(ScreenshotSession {
                cursor: current.toolbar.overrides.screenshot_cursor,
                delivery: Some(SessionDelivery::Local),
            }),
        },
    };
    assert_eq!(panel.command(mismatched), Err(DesktopError::Rejected));
    assert!(matches!(
        receiver.try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));
    Ok(())
}

#[test]
fn toolbar_reopens_with_valid_choices_and_forgets_only_changed_defaults() -> Result<(), String> {
    use crate::settings::{ManualAudioSource, ManualFps};
    use crate::tray::desktop::model::{
        SessionDelivery, SessionFps, ToolbarOverrides, VideoSession,
    };
    let (sender, receiver) = mpsc::sync_channel(1);
    let panel = backend(sender);
    let dir = tempfile::tempdir().map_err(|_| "temp")?;
    let mut defaults = manual_panel(&panel, dir.path())?;
    let read = || {
        panel
            .snapshot()
            .map(|view| view.toolbar)
            .map_err(|_| "snapshot")
    };
    let edit = ToolbarOverrides {
        screenshot_delivery: Some(SessionDelivery::Ask),
        quality: Some(CaptureQuality::Low),
        screenshot_cursor: Some(false),
        video: VideoSession {
            additional: None,
            window: None,
            audio: Some(crate::tray::desktop::model::SessionAudio::System),
            microphone: None,
            microphone_level: None,
            system_level: None,
            fps: Some(SessionFps::Fps24),
            cursor: Some(false),
            collect_pointer_events: Some(true),
            max_duration_seconds: Some(6),
            delivery: Some(SessionDelivery::Ask),
        },
    };
    let change = CaptureRequest::Configure {
        expected_session: read()?.revision,
        overrides: edit.clone(),
    };
    panel.command(change.clone()).map_err(|_| "edit")?;
    let reopened = read()?;
    assert_eq!(reopened.overrides, edit);
    assert_eq!(panel.command(change), Err(DesktopError::Rejected));
    defaults.set_audio_bitrate_kbps(192);
    save_panel_defaults(&panel, dir.path(), &defaults)?;
    assert_eq!(read()?, reopened);
    defaults.set_video_fps(ManualFps::Fps60);
    assert!(
        crate::settings::apply_local_profile_draft_from_path(
            None,
            &panel.settings,
            &crate::settings::LocalProfileDraft::manual(defaults.clone())
        )
        .is_err()
    );
    assert_eq!(read()?, reopened);
    save_panel_defaults(&panel, dir.path(), &defaults)?;
    let mut expected = edit.clone();
    expected.video.fps = None;
    assert_eq!(read()?.overrides, expected);
    defaults.set_video_fps(ManualFps::Fps30);
    save_panel_defaults(&panel, dir.path(), &defaults)?;
    let restored = read()?;
    assert_eq!(restored.overrides, expected);
    assert!(restored.revision > reopened.revision);
    let stale = CaptureRequest::Configure {
        expected_session: reopened.revision,
        overrides: edit,
    };
    assert_eq!(panel.command(stale), Err(DesktopError::Rejected));
    let stale_start = CaptureRequest::Start {
        expected_session: reopened.revision,
        expected_epoch: 0,
        options: CaptureOptions::Screenshot {
            target: CaptureTarget::Region,
            session: None,
        },
    };
    assert_eq!(panel.command(stale_start), Err(DesktopError::Rejected));
    assert!(matches!(
        receiver.try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));
    defaults.set_screenshot_include_cursor(false);
    defaults.set_audio_source_mode(ManualAudioSource::Microphone);
    defaults.set_video_quality(crate::settings::ManualVideoQuality::Ultra);
    defaults.set_video_max_duration_seconds(30);
    save_panel_defaults(&panel, dir.path(), &defaults)?;
    expected.quality = None;
    expected.screenshot_cursor = None;
    expected.video.audio = None;
    expected.video.max_duration_seconds = None;
    assert_eq!(read()?.overrides, expected);
    panel
        .command(CaptureRequest::Configure {
            expected_session: read()?.revision,
            overrides: ToolbarOverrides::default(),
        })
        .map_err(|_| "reset")?;
    assert_eq!(read()?.overrides, ToolbarOverrides::default());
    Ok(())
}

#[test]
fn toolbar_refuses_conflicting_writes_and_tracks_destinations_by_identity() -> Result<(), String> {
    use crate::tray::desktop::model::{SessionDelivery, ToolbarOverrides, VideoSession};
    let (sender, _receiver) = mpsc::sync_channel(1);
    let panel = backend(sender.clone());
    let dir = tempfile::tempdir().map_err(|_| "temp")?;
    manual_panel(&panel, dir.path())?;
    let mut view = panel.snapshot().map_err(|_| "snapshot")?;
    let edit = ToolbarOverrides {
        screenshot_delivery: Some(SessionDelivery::Ask),
        quality: Some(CaptureQuality::High),
        screenshot_cursor: Some(false),
        video: VideoSession {
            delivery: Some(SessionDelivery::Ask),
            ..VideoSession::default()
        },
    };
    let change = CaptureRequest::Configure {
        expected_session: view.toolbar.revision,
        overrides: edit.clone(),
    };
    let guard = panel.admission.lock().map_err(|_| "lock")?;
    assert_eq!(panel.command(change.clone()), Err(DesktopError::Busy));
    drop(guard);
    panel.command(change).map_err(|_| "retry")?;
    let accepted = panel.snapshot().map_err(|_| "snapshot")?;
    assert_eq!(accepted.toolbar.overrides.quality, None);
    assert_eq!(
        accepted.toolbar.overrides.video.delivery,
        Some(SessionDelivery::Ask)
    );
    let mut restarted = backend(sender);
    restarted.settings = panel.settings.clone();
    assert_eq!(
        restarted
            .snapshot()
            .map_err(|_| "restart")?
            .toolbar
            .overrides,
        ToolbarOverrides::default()
    );
    let mut frame = session::Frame::default();
    let setup = view.setup.as_mut().ok_or("setup")?;
    setup.target_label = Some("Browser".to_owned());
    frame.observe(&mut view, Some("first".to_owned()));
    frame
        .configure(view.toolbar.revision, edit)
        .map_err(|_| "configure")?;
    frame.observe(&mut view, Some("second".to_owned()));
    assert_eq!(view.toolbar.overrides.video.delivery, None);
    assert_eq!(view.toolbar.overrides.screenshot_delivery, None);
    assert_eq!(view.toolbar.overrides.screenshot_cursor, Some(false));
    Ok(())
}

#[test]
fn unavailable_cameras_can_only_be_kept_or_removed() {
    use crate::tray::desktop::model::{CameraChoice, SessionSources, VideoSession};
    let video = |keys| VideoSession {
        additional: Some(SessionSources::test_cameras(keys)),
        ..VideoSession::default()
    };
    let both = video(&[1, 2]);
    let one = video(&[2]);
    let prior = VideoSession::default();
    let mut frame = session::Frame::default();
    assert_eq!(
        frame.choose(&both, &prior),
        Err(DesktopError::CameraUnavailable)
    );
    frame.cameras = Some(vec![CameraChoice {
        key: [2; 32],
        label: "Example".into(),
        formats: None,
    }]);
    assert_eq!(
        frame.choose(&both, &prior),
        Err(DesktopError::CameraUnavailable)
    );
    assert_eq!(frame.choose(&one, &prior), Ok(()));
    frame.cameras = Some(Vec::new());
    assert_eq!(frame.choose(&one, &both), Ok(()));
    assert_eq!(frame.choose(&prior, &one), Ok(()));
    assert_eq!(
        frame.choose(&one, &prior),
        Err(DesktopError::CameraUnavailable)
    );
}
