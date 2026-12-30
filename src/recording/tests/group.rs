use super::{
    FinalizedRecordingArtifact, OperationAuthority, RecordingMediaMetadata, RecordingStartRequest,
    VideoMode, recording_start_command, recording_transfer_store,
};
use crate::{
    recording::{
        runtime::{FinishedSource, RecordingRuntimeStartRequest},
        source_set::{CameraInput, CameraMode, ExtraInput, Member, SourceSet},
        transfer_store::LocalSet,
    },
    transfer::identity::{TransferMediaFileKind, media_filename},
};
use std::{
    fs,
    io::{self, Error},
    path::Path,
};

mod delivery;
mod history;
mod lifecycle;
pub(crate) use delivery::complete as completed_set_store;

fn failure(error: impl std::fmt::Debug) -> Error {
    Error::other(format!("{error:?}"))
}

fn camera(key: u8) -> ExtraInput {
    ExtraInput::Camera(CameraInput {
        key: [key; 32],
        mode: None,
        preview: false,
    })
}

fn request() -> io::Result<RecordingStartRequest> {
    let mut request = recording_start_command(VideoMode::Screen);
    let mut set = SourceSet::new(&request.source.mode, vec![camera(8)])
        .ok_or_else(|| Error::other("no set"))?;
    assert!(set.bind_destination([9; 32]));
    assert!(!set.bind_destination([7; 32]));
    request.operation_id = set.primary().key.operation();
    request.authority = OperationAuthority::Manual {
        profile_revision: "1".to_owned(),
    };
    request.delivery_session.controller_lease_id = None;
    request.audio_levels = None;
    request.open_editor = false;
    request.delivery_route = set.primary().local_route();
    request.set = Some(set);
    Ok(request)
}

fn seal(set: &LocalSet, item: Member) -> io::Result<()> {
    let metadata = RecordingMediaMetadata {
        filename: media_filename(&item.key.recording(), TransferMediaFileKind::Mp4)
            .map_err(failure)?,
        recording_events: None,
        cursor_trajectory: None,
        duration_ms: 500,
        width: 100,
        height: 100,
        fps: 30,
        open_editor: false,
    };
    let source = FinishedSource {
        artifact: FinalizedRecordingArtifact {
            duration_ms: 500,
            width: 100,
            height: 100,
            fps: 30,
        },
        interrupted: false,
        offset_100ns: Some(9155),
    };
    set.stage_member(item, source, None, metadata, None, 4500)
        .map_err(failure)?;
    set.commit_staged(item).map_err(failure)
}

fn sealed(path: &Path, request: &RecordingStartRequest) -> io::Result<LocalSet> {
    let active = recording_transfer_store(path)
        .map_err(failure)?
        .start_set(request)
        .map_err(failure)?;
    let (main, extras) = active.paths();
    fs::write(main, b"main")?;
    fs::write(&extras[0], b"camera")?;
    let set = active.finish();
    for item in set.members() {
        seal(&set, *item)?;
    }
    Ok(set)
}

#[test]
fn runtime_needs_exactly_one_path_per_selected_source() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let command = request()?;
    let active = recording_transfer_store(temp.path())
        .map_err(failure)?
        .start_set(&command)
        .map_err(failure)?;
    let (main, mut extras) = active.paths();
    let id = command
        .set
        .as_ref()
        .ok_or_else(|| Error::other("set"))?
        .primary()
        .key
        .recording();
    let matches = |request: &RecordingStartRequest, additional: &[std::path::PathBuf]| {
        RecordingRuntimeStartRequest {
            request,
            recording_id: &id,
            media_path: &main,
            additional,
        }
        .sources_match()
    };
    assert!(matches(&command, &extras));
    assert!(!matches(&command, &[]));
    let single = recording_start_command(VideoMode::Screen);
    assert!(matches(&single, &[]));
    assert!(!matches(&single, &extras));
    extras.push(temp.path().join("unselected.mp4"));
    assert!(!matches(&command, &extras));
    active.cancel().map_err(failure)
}

#[test]
fn parallel_group_publication_sees_only_committed_members() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let command = request()?;
    let store = recording_transfer_store(root).map_err(failure)?;
    let active = store.start_set(&command).map_err(failure)?;
    let (main, rest) = active.paths();
    fs::write(&main, b"first")?;
    fs::write(&rest[0], b"second")?;
    let set = active.finish();
    let token = set.token();
    seal(&set, set.members()[0])?;
    // The writer holds the directory until the second member commits.
    let other = std::thread::spawn({
        let root = root.to_path_buf();
        move || -> io::Result<()> {
            let neighbor = recording_transfer_store(&root).map_err(failure)?;
            assert_eq!(neighbor.pending_sets().map_err(failure)?, []);
            assert!(neighbor.open_set(token).is_err());
            Ok(())
        }
    });
    other.join().map_err(|_| Error::other("reader stopped"))??;
    seal(&set, set.members()[1])?;
    assert!(!main.exists() && !rest[0].exists());
    drop(set);
    assert_eq!(store.pending_sets().map_err(failure)?, vec![token]);
    let set = store.open_set(token).map_err(failure)?;
    assert_eq!(
        store
            .pending_recordings_for_reconnect_at(5_000)
            .map_err(failure)?,
        []
    );
    for (member, expected) in set
        .members()
        .iter()
        .zip([b"first".as_slice(), b"second".as_slice()])
    {
        let id = member.key.recording();
        assert!(!store.ack_recording_at(&id, 5_000).unwrap_or(false));
        assert!(
            store
                .recording_chunk_at(&id, 0, 5_000)
                .unwrap_or(None)
                .is_none()
        );
        assert!(store.manual_asset_reader(&id, &member.key.job()).is_err());
        let track = set.track(*member).map_err(failure)?;
        let mut reader = set.reader(&track).map_err(failure)?;
        assert_eq!(
            reader.read_next_plaintext(64).map_err(failure)?.as_deref(),
            Some(expected)
        );
    }
    Ok(())
}

#[test]
fn failed_set_reservation_keeps_existing_record() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let cmd = request()?;
    let store = recording_transfer_store(temp.path()).map_err(failure)?;
    let set = sealed(temp.path(), &cmd)?;
    let token = set.token();
    drop(set);
    assert!(store.start_set(&cmd).is_err());
    let set = store.open_set(token).map_err(failure)?;
    let track = set.track(set.members()[1]).map_err(failure)?;
    assert!(set.reader(&track).is_ok());
    let mut invalid = request()?;
    invalid.delivery_session.controller_lease_id = Some("test".to_owned());
    assert!(store.start_set(&invalid).is_err());
    invalid.delivery_session.controller_lease_id = None;
    invalid.delivery_route = crate::protocol::DeliveryRoute::ExtensionTransfer;
    assert!(store.start_set(&invalid).is_err());
    Ok(())
}

#[test]
fn late_group_completion_cannot_recreate_deleted_or_replaced_members() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let store = recording_transfer_store(temp.path()).map_err(failure)?;
    let cmd = request()?;
    let original = sealed(temp.path(), &cmd)?;
    let first = original.token();
    let track = original.track(original.members()[0]).map_err(failure)?;
    drop(original);
    let group = temp.path().join("groups").join(first.primary().text());
    fs::rename(&group, temp.path().join("saved"))?;
    assert!(store.open_set(first).is_err());
    assert!(!group.exists());
    let next = sealed(temp.path(), &cmd)?;
    assert_ne!(first, next.token());
    assert!(next.reader(&track).is_err());
    let (n, digest) = track.facts().map_err(failure)?;
    assert!(
        next.release(&track, &first.primary().job(), n, digest)
            .is_err()
    );
    let second = next.token();
    drop(next);
    assert!(store.open_set(first).is_err());
    assert!(store.open_set(second).is_ok());
    Ok(())
}

#[test]
fn reused_source_has_new_members_and_rejects_stale_receipt() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let first = sealed(temp.path(), &request()?)?;
    let next = sealed(temp.path(), &request()?)?;
    let camera = next.members()[1];
    let track = next.track(camera).map_err(failure)?;
    let (n, digest) = track.facts().map_err(failure)?;
    let stale = first.members()[1].key.job();
    assert_ne!(stale, camera.key.job());
    assert!(next.release(&track, &stale, n, digest).is_err());
    assert!(
        next.release(&track, &camera.key.job(), n + 1, digest)
            .is_err()
    );
    assert!(next.reader(&track).is_ok());
    next.release(&track, &camera.key.job(), n, digest)
        .map_err(failure)?;
    assert!(next.track(camera).is_err());
    assert!(next.track(next.members()[0]).is_ok());
    Ok(())
}

#[test]
fn cancelled_set_removes_only_the_assigned_temporary_files() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let store = recording_transfer_store(temp.path()).map_err(failure)?;
    let active = store.start_set(&request()?).map_err(failure)?;
    let (primary, extra) = active.paths();
    let untouched = primary.with_file_name("unrelated");
    for path in [&primary, &extra[0], &untouched] {
        fs::write(path, b"sample")?;
    }
    active.cancel().map_err(failure)?;
    assert!(!primary.exists() && !extra[0].exists() && untouched.exists());
    assert_eq!(store.pending_sets().map_err(failure)?, []);
    Ok(())
}

#[test]
fn automatic_mode_is_a_supported_native_pair() {
    let normal = CameraMode {
        width: 1280,
        height: 720,
        fps: 30,
    };
    let small = CameraMode {
        width: 640,
        height: 480,
        fps: 30,
    };
    let modes = [
        small,
        CameraMode { fps: 60, ..normal },
        CameraMode {
            width: 1279,
            ..normal
        },
    ];
    assert_eq!(CameraMode::preferred(modes.into_iter()), Some(small));
    assert_eq!(
        CameraMode::preferred([small, normal].into_iter()),
        Some(normal)
    );
    assert!(CameraMode::preferred(std::iter::empty()).is_none());
}

fn recover_interrupted_seal(replaced: bool) -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let store = recording_transfer_store(root).map_err(failure)?;
    let active = store.start_set(&request()?).map_err(failure)?;
    let (main, _) = active.paths();
    fs::write(&main, b"first")?;
    let set = active.finish();
    let token = set.token();
    let item = set.members()[0];
    let obstacle = root
        .join("groups")
        .join(token.primary().text())
        .join(format!("{}.track.partial", item.key.text()));
    fs::create_dir(&obstacle)?;
    assert!(seal(&set, item).is_err());
    assert_eq!(fs::read(&main)?, b"first");
    assert!(set.track(item).is_err());
    fs::remove_dir(&obstacle)?;
    drop(set);
    if replaced {
        fs::write(&main, b"other")?;
    }
    let fresh = recording_transfer_store(root).map_err(failure)?;
    fresh.startup_recovery_summary_at(5500).map_err(failure)?;
    let reopened = fresh.open_set(token).map_err(failure)?;
    if replaced {
        assert!(reopened.track(item).is_err());
        assert_eq!(fs::read(main)?, b"other");
    } else {
        let track = reopened.track(item).map_err(failure)?;
        assert!(!main.exists());
        let mut reader = reopened.reader(&track).map_err(failure)?;
        assert_eq!(
            reader.read_next_plaintext(64).map_err(failure)?.as_deref(),
            Some(b"first".as_slice())
        );
    }
    Ok(())
}

#[test]
fn interrupted_sealing_recovers_only_the_same_completed_bytes() -> io::Result<()> {
    recover_interrupted_seal(false)
}

#[test]
fn stale_sealing_cannot_replace_a_different_file() -> io::Result<()> {
    recover_interrupted_seal(true)
}

#[test]
fn maintenance_never_touches_an_active_set() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let store = recording_transfer_store(temp.path()).map_err(failure)?;
    let active = store.start_set(&request()?).map_err(failure)?;
    let (main, _) = active.paths();
    fs::write(&main, b"open")?;
    store.cleanup_expired_at(u64::MAX).map_err(failure)?;
    assert_eq!(fs::read(&main)?, b"open");
    drop(active);
    store.cleanup_expired_at(u64::MAX).map_err(failure)?;
    assert!(!main.exists());
    Ok(())
}
