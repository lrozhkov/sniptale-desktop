//! Publish local files with the identity fixed before recording. A single
//! asset job cannot authorize reading any other participant in the set.
use crate::{
    assets::{AssetJobId, AssetPublishService},
    recording::{LocalSet, RecordingTransferStore, SetToken, source_set::Member},
    tray::desktop::model::PublishedFiles,
};

pub(super) fn recover(service: &AssetPublishService) {
    if let Ok(store) = RecordingTransferStore::open_default()
        && let Ok(tokens) = store.pending_sets()
    {
        for token in tokens.into_iter().take(16) {
            let _ = publish(service, &store, token);
        }
    }
}

pub(super) fn publish(
    service: &AssetPublishService,
    store: &RecordingTransferStore,
    token: SetToken,
) -> Result<PublishedFiles, ()> {
    let set = store.open_set(token).map_err(|_| ())?;
    let mut result = PublishedFiles {
        saved: 0,
        total: u8::try_from(set.members().len()).map_err(|_| ())?,
        interrupted: 0,
    };
    for (index, member) in set.members().iter().copied().enumerate() {
        if let Ok(interrupted) = publish_one(service, &set, index, member) {
            result.saved += 1;
            result.interrupted += u8::from(interrupted);
        }
    }
    Ok(result)
}

fn publish_one(
    service: &AssetPublishService,
    set: &LocalSet,
    index: usize,
    member: Member,
) -> Result<bool, ()> {
    let track = set.track(member).map_err(|_| ())?;
    if set.published(&track).map_err(|_| ())? {
        return Ok(track.interrupted());
    }
    let mut reader = set.reader(&track).map_err(|_| ())?;
    let leaf = member.filename(set.token().primary(), index);
    let id = AssetJobId::parse(member.key.job()).map_err(|_| ())?;
    let receipt = service
        .publish_recording_member(&id, &leaf, set.destination(), &mut reader)
        .map_err(|_| ())?;
    set.release(&track, id.as_str(), receipt.bytes, &receipt.sha256)
        .map_err(|_| ())?;
    Ok(track.interrupted())
}

#[cfg(windows)]
pub(super) fn show_choice(hub: &super::super::AgentEventHub, token: SetToken) {
    let ready = RecordingTransferStore::open_default()
        .and_then(|store| store.open_set(token))
        .and_then(|set| set.review())
        .is_ok_and(|item| item.is_some());
    if ready && let Some(session) = hub.desktop_session.lock().ok().and_then(|s| s.clone()) {
        session.show_result(false);
    }
}
