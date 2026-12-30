//! Exercise the real publication, protected read and acknowledgement paths.
use super::{
    FinalizedRecordingArtifact, FinishedSource, RecordingMediaMetadata, TransferMediaFileKind,
    failure, media_filename, recording_transfer_store, request,
};
use crate::{
    protocol::recording_set::{BlockRequest, Identity, Manifest, Receipt},
    recording::{
        RecordingTransferStore, SetChoice, SetOffer, SetReview,
        set_clock::{FileClock, Span},
    },
};
use std::{
    fs,
    io::{self, Error},
    path::Path,
};

pub(super) const TARGET: &str = "abababababababababababababababababababababababababababababababab";
const OTHER: &str = "babababababababababababababababababababababababababababababababa";

pub(crate) fn complete(root: &Path) -> io::Result<RecordingTransferStore> {
    let mut req = request()?;
    req.set.as_mut().ok_or_else(missing)?.ask = true;
    complete_with(root, &req, |_, _| Ok(()))
}

pub(super) fn complete_with(
    root: &Path,
    req: &super::RecordingStartRequest,
    prepare: impl FnOnce(super::Member, &mut RecordingMediaMetadata) -> io::Result<()>,
) -> io::Result<RecordingTransferStore> {
    let store = recording_transfer_store(root).map_err(failure)?;
    let active = store.start_set(req).map_err(failure)?;
    let mut prepare = Some(prepare);
    let (path, others) = active.paths();
    fs::write(path, vec![3u8; 524_293])?;
    fs::write(&others[0], b"camera")?;
    let set = active.finish();
    for (i, &member) in set.members().iter().enumerate() {
        let artifact = FinalizedRecordingArtifact {
            duration_ms: 500,
            width: 640,
            height: 480,
            fps: 30,
        };
        let mut metadata = RecordingMediaMetadata {
            filename: media_filename(&member.key.recording(), TransferMediaFileKind::Mp4)
                .map_err(failure)?,
            recording_events: None,
            cursor_trajectory: None,
            duration_ms: 500,
            width: 640,
            height: 480,
            fps: 30,
            open_editor: false,
        };
        if let Some(setup) = prepare.take() {
            setup(member, &mut metadata)?;
        }
        let source = FinishedSource {
            artifact,
            interrupted: false,
            offset_100ns: Some(if i == 0 { 1_109_111 } else { 2_000_000 }),
        };
        let clock = FileClock {
            audio: vec![],
            video: vec![Span {
                start: 0,
                end: 500_000,
            }],
            duration_us: 500_000,
        };
        set.stage_member(member, source, Some(clock), metadata, None, 4500)
            .map_err(failure)?;
        set.commit_staged(member).map_err(failure)?;
        let track = set.track(member).map_err(failure)?;
        let (bytes, sha) = track.facts().map_err(failure)?;
        assert!(
            set.release(&track, &member.key.job(), bytes + 1, sha)
                .is_err()
        );
        assert!(!set.published(&track).map_err(failure)?);
        set.release(&track, &member.key.job(), bytes, sha)
            .map_err(failure)?;
        assert!(set.published(&track).map_err(failure)?);
    }
    drop(set);
    assert_eq!(store.pending_sets().map_err(failure)?, []);
    assert!(
        store
            .set_offer(TARGET, true, true)
            .map_err(failure)?
            .is_none()
    );
    Ok(store)
}

pub(super) fn missing() -> Error {
    Error::other("expected pending recording set")
}

pub(super) fn review(store: &RecordingTransferStore) -> io::Result<SetReview> {
    let mut rows = store.set_reviews().map_err(failure)?;
    assert_eq!(rows.len(), 1);
    rows.pop().ok_or_else(missing)
}
fn assign(store: &RecordingTransferStore) -> io::Result<SetOffer> {
    let row = review(store)?;
    assert!(row.ready);
    assert_eq!(row.roles.len(), 2);
    assert_eq!(row.created_ms, 4000);
    assert_eq!(row.stage, crate::recording::SetStage::Waiting);
    assert!(row.target_id.is_none() && !row.open_editor);
    store
        .choose_set(
            &row.id,
            SetChoice::Send {
                target: TARGET,
                open_editor: true,
            },
        )
        .map_err(failure)?;
    assert!(store.choose_set(&row.id, SetChoice::Keep).is_err());
    assert!(
        store
            .set_offer(OTHER, true, true)
            .map_err(failure)?
            .is_none()
    );
    store
        .set_offer(TARGET, false, false)
        .map_err(failure)?
        .ok_or_else(missing)
}
pub(super) fn accept(offer: &SetOffer) -> Identity {
    let mut id = offer.identity.clone();
    id.accept_id = Some("ab".repeat(16));
    id
}
pub(super) fn block(offer: &SetOffer) -> BlockRequest {
    BlockRequest {
        key: offer.token.primary().text(),
        chunk_index: 1,
        request_id: "cd".repeat(16),
    }
}
pub(super) fn receipt(m: &Manifest) -> io::Result<Receipt> {
    let bytes: u64 = m.members.iter().map(|member| member.total_bytes).sum();
    let members=m.members.iter().map(|member|serde_json::json!({"key":member.key,"totalBytes":member.total_bytes,"sha256":member.sha256})).collect::<Vec<_>>();
    serde_json::from_value(
        serde_json::json!({"version":1,"durable":true,"totalBytes":bytes,"members":members}),
    )
    .map_err(failure)
}

#[test]
fn first_request_freezes_acceptance_until_all_files_have_a_matching_receipt() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let store = complete(temp.path())?;
    let offer = assign(&store)?;
    let mut manifest = Manifest::parse(&offer.manifest_json).ok_or_else(missing)?;
    assert_eq!(manifest.duration_us, 700_000);
    assert_eq!(manifest.members[0].runs, [[110_911, 610_911, 0, 500_000]]);
    let id = accept(&offer);
    let req = block(&offer);
    let set = store.open_set(offer.token).map_err(failure)?;
    assert!(set.read_set_chunk(TARGET, &id, &req).is_err());
    assert!(set.authorize_chunk(OTHER, &id, &req).is_err());
    assert!(
        set.authorize_chunk(
            TARGET,
            &id,
            &BlockRequest {
                chunk_index: 2,
                ..req.clone()
            }
        )
        .is_err()
    );
    assert!(
        set.acknowledge_set(TARGET, &id, &receipt(&manifest)?)
            .is_err()
    );
    set.authorize_chunk(TARGET, &id, &req).map_err(failure)?;
    let chunk = set.read_set_chunk(TARGET, &id, &req).map_err(failure)?;
    assert_eq!((chunk.byte_offset, chunk.raw_bytes), (524_288, 5));
    assert_eq!(chunk.base64, "AwMDAwM=");
    drop(set);
    let again = recording_transfer_store(temp.path()).map_err(failure)?;
    let restored = again
        .set_offer(TARGET, true, true)
        .map_err(failure)?
        .ok_or_else(missing)?;
    assert_eq!(restored.identity, id);
    assert_eq!(restored.manifest_json, offer.manifest_json);
    let set = again.open_set(offer.token).map_err(failure)?;
    let mut stale = id.clone();
    stale.accept_id = Some("ef".repeat(16));
    assert!(set.authorize_chunk(TARGET, &stale, &req).is_err());
    assert!(set.read_set_chunk(OTHER, &id, &req).is_err());
    let valid = receipt(&manifest)?;
    manifest.members.swap(0, 1);
    assert!(
        set.acknowledge_set(TARGET, &id, &receipt(&manifest)?)
            .is_err()
    );
    assert!(set.acknowledge_set(OTHER, &id, &valid).is_err());
    assert!(set.acknowledge_set(TARGET, &stale, &valid).is_err());
    for &m in set.members() {
        assert!(set.track(m).is_ok());
    }
    set.acknowledge_set(TARGET, &id, &valid).map_err(failure)?;
    set.acknowledge_set(TARGET, &id, &valid).map_err(failure)?;
    for &m in set.members() {
        assert!(set.track(m).is_err());
    }
    assert!(set.read_set_chunk(TARGET, &id, &req).is_err());
    drop(set);
    assert_eq!(again.set_reviews().map_err(failure)?.len(), 0);
    assert!(
        again
            .set_offer(TARGET, true, true)
            .map_err(failure)?
            .is_none()
    );
    Ok(())
}

#[test]
fn withdrawal_fences_a_delayed_read_and_an_old_receipt() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let store = complete(temp.path())?;
    let first = assign(&store)?;
    let req = block(&first);
    let id = accept(&first);
    let row = review(&store)?;
    let set = store.open_set(first.token).map_err(failure)?;
    set.authorize_chunk(TARGET, &id, &req).map_err(failure)?;
    assert!(store.choose_set(&row.id, SetChoice::Withdraw).is_err());
    drop(set);
    store
        .choose_set(&row.id, SetChoice::Withdraw)
        .map_err(failure)?;
    assert!(store.choose_set(&row.id, SetChoice::Withdraw).is_err());
    let second = assign(&store)?;
    assert_ne!(first.identity.delivery_id, second.identity.delivery_id);
    let set = store.open_set(first.token).map_err(failure)?;
    assert!(!set.authorizes(TARGET, &id));
    assert!(set.authorize_chunk(TARGET, &id, &req).is_err());
    assert!(set.read_set_chunk(TARGET, &id, &req).is_err());
    assert!(
        set.acknowledge_set(
            TARGET,
            &id,
            &receipt(&Manifest::parse(&first.manifest_json).ok_or_else(missing)?)?
        )
        .is_err()
    );
    set.reject_set(TARGET, &second.identity).map_err(failure)?;
    drop(set);
    let rejected = review(&store)?;
    assert_eq!(rejected.stage, crate::recording::SetStage::Rejected);
    assert!(
        store
            .choose_set(
                &rejected.id,
                SetChoice::Send {
                    target: OTHER,
                    open_editor: true
                }
            )
            .is_err()
    );
    store
        .choose_set(
            &rejected.id,
            SetChoice::Send {
                target: TARGET,
                open_editor: true,
            },
        )
        .map_err(failure)?;
    assert_eq!(
        store
            .set_offer(TARGET, false, false)
            .map_err(failure)?
            .ok_or_else(missing)?
            .identity,
        second.identity
    );
    store
        .choose_set(&review(&store)?.id, SetChoice::Withdraw)
        .map_err(failure)?;
    store
        .choose_set(&review(&store)?.id, SetChoice::Keep)
        .map_err(failure)?;
    assert_eq!(store.set_reviews().map_err(failure)?.len(), 0);
    Ok(())
}

#[test]
fn competing_accept_ids_bind_once() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let store = complete(temp.path())?;
    let other = recording_transfer_store(temp.path()).map_err(failure)?;
    let offer = assign(&store)?;
    let token = offer.token;
    let id = accept(&offer);
    let req = block(&offer);
    let first = store.open_set(token).map_err(failure)?;
    std::thread::scope(|scope| {
        scope
            .spawn(|| assert!(other.open_set(token).is_err()))
            .join()
            .map_err(|_| missing())
    })?;
    first.authorize_chunk(TARGET, &id, &req).map_err(failure)?;
    drop(first);
    let second = other.open_set(token).map_err(failure)?;
    let wrong = Identity {
        accept_id: Some("12".repeat(16)),
        ..id.clone()
    };
    assert!(second.authorize_chunk(TARGET, &wrong, &req).is_err());
    assert!(second.authorizes(TARGET, &id));
    Ok(())
}

#[test]
fn recreated_set_does_not_inherit_grant() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let mut req = request()?;
    req.set.as_mut().ok_or_else(missing)?.ask = true;
    let store = complete_with(temp.path(), &req, |_, _| Ok(()))?;
    let first = assign(&store)?;
    let directory = temp
        .path()
        .join("groups")
        .join(first.token.primary().text());
    let saved = temp.path().join("saved");
    fs::rename(&directory, &saved)?;
    assert!(store.open_set(first.token).is_err());
    assert!(!directory.exists());
    let again = complete_with(temp.path(), &req, |_, _| Ok(()))?;
    assert!(store.open_set(first.token).is_err());
    fs::copy(saved.join("delivery"), directory.join("delivery"))?;
    assert!(
        again
            .set_offer(TARGET, true, true)
            .map_err(failure)?
            .is_none()
    );
    fs::remove_file(directory.join("delivery"))?;
    let current = assign(&again)?;
    assert_ne!(current.token, first.token);
    let set = again.open_set(current.token).map_err(failure)?;
    assert!(
        set.authorize_chunk(TARGET, &accept(&first), &block(&first))
            .is_err()
    );
    Ok(())
}

#[test]
fn retry_after_commit_failure_preserves_members() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let store = complete(temp.path())?;
    let offer = assign(&store)?;
    let record = temp
        .path()
        .join("groups")
        .join(offer.token.primary().text())
        .join("delivery");
    let prior = temp.path().join("saved");
    let id = accept(&offer);
    let req = block(&offer);
    let expected = receipt(&Manifest::parse(&offer.manifest_json).ok_or_else(missing)?)?;
    for ack in [false, true] {
        let set = store.open_set(offer.token).map_err(failure)?;
        fs::rename(&record, &prior)?;
        fs::create_dir(&record)?;
        assert!(set.authorize_chunk(TARGET, &id, &req).is_err());
        assert!(set.read_set_chunk(TARGET, &id, &req).is_err());
        assert!(set.acknowledge_set(TARGET, &id, &expected).is_err());
        for &member in set.members() {
            assert!(set.track(member).is_ok());
        }
        fs::remove_dir(&record)?;
        fs::rename(&prior, &record)?;
        if ack {
            set.acknowledge_set(TARGET, &id, &expected)
                .map_err(failure)?;
        } else {
            assert!(!set.authorizes(TARGET, &id));
            set.authorize_chunk(TARGET, &id, &req).map_err(failure)?;
        }
    }
    assert_eq!(store.set_reviews().map_err(failure)?.len(), 0);
    Ok(())
}

#[test]
fn keep_the_successful_members_if_a_sibling_cannot_be_read() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let store = complete(temp.path())?;
    let first = assign(&store)?;
    let token = first.token;
    let key = store.open_set(token).map_err(failure)?.members()[1].key;
    let path = temp
        .path()
        .join("groups")
        .join(token.primary().text())
        .join(format!("{}.track", key.text()));
    fs::rename(&path, temp.path().join("unavailable"))?;
    let row = review(&store)?;
    store
        .choose_set(&row.id, SetChoice::Withdraw)
        .map_err(failure)?;
    let local = review(&store)?;
    assert!(!local.ready);
    assert!(
        store
            .choose_set(
                &local.id,
                SetChoice::Send {
                    target: TARGET,
                    open_editor: true
                }
            )
            .is_err()
    );
    store
        .choose_set(&local.id, SetChoice::Keep)
        .map_err(failure)?;
    assert!(
        store
            .set_offer(TARGET, true, true)
            .map_err(failure)?
            .is_none()
    );
    Ok(())
}
