//! The native host resolves private read permits. Keep the owner lock until the
//! verified block is handed to this browser, so withdrawal fences the next read.
use crate::{
    ipc::BridgeForwardError::{self, AttachmentRead},
    protocol::{
        WireMessage,
        recording_set::{BlockPayload, Envelope, History, ReadGrant},
    },
    recording::{RecordingTransferStore, SetToken},
    settings::BrowserTargetRegistry,
};

pub(super) fn forward(
    store: &RecordingTransferStore,
    grant: &ReadGrant,
    write: &mut dyn FnMut(&WireMessage) -> Result<(), BridgeForwardError>,
) -> Result<(), BridgeForwardError> {
    let path = crate::app::platform::local_profile_path()
        .ok_or(AttachmentRead)?
        .with_file_name("browser-targets.json");
    forward_checked(store, grant, write, || {
        BrowserTargetRegistry::load(path.clone())
            .is_ok_and(|registry| registry.selected_target_id() == Some(grant.target.as_str()))
    })
}

fn forward_checked(
    store: &RecordingTransferStore,
    grant: &ReadGrant,
    write: &mut dyn FnMut(&WireMessage) -> Result<(), BridgeForwardError>,
    selected: impl Fn() -> bool,
) -> Result<(), BridgeForwardError> {
    let token = SetToken::from_parts(&grant.primary, &grant.generation).ok_or(AttachmentRead)?;
    let set = store.read_set(token).map_err(|_| AttachmentRead)?;
    let target = grant.target.as_str();
    if !selected() {
        return Err(AttachmentRead);
    }
    let (id, output) = match &grant.query {
        WireMessage::AppSetOffer(offer) => (offer.identity(), grant.query.clone()),
        WireMessage::ExtensionSetRequest(request) => {
            let id = request.identity();
            let data = set
                .read_set_chunk(target, &id, &request.body)
                .map_err(|_| AttachmentRead)?;
            if !data.matches_content() {
                return Err(AttachmentRead);
            }
            let body = BlockPayload {
                request_id: request.body.request_id.clone(),
                key: request.body.key.clone(),
                chunk_index: data.index,
                chunk_byte_offset: data.byte_offset,
                chunk_raw_bytes: data.raw_bytes,
                chunk_sha256: data.chunk_sha256,
                base64: data.base64,
            };
            let msg = Envelope::new(&request.controller_lease_id, &id, body);
            (id, WireMessage::AppSetChunk(Box::new(msg)))
        }
        WireMessage::ExtensionSetHistory(request) => {
            let id = request.identity();
            let message = read_history(&set, target, &id, &request.body).ok_or(AttachmentRead)?;
            let body = History {
                key: request.body.key.clone(),
                message: Box::new(message),
            };
            let msg = Envelope::new(&request.controller_lease_id, &id, body);
            (id, WireMessage::AppSetHistory(Box::new(msg)))
        }
        _ => return Err(AttachmentRead),
    };
    if !set.authorizes(target, &id) || !grant.matches(&output) || !selected() {
        return Err(AttachmentRead);
    }
    write(&output)
}

#[cfg(test)]
mod tests;

fn read_history(
    set: &crate::recording::SetReader,
    target: &str,
    id: &crate::protocol::recording_set::Identity,
    body: &History,
) -> Option<WireMessage> {
    use crate::protocol::trajectory::{
        AppRecordingAttachmentChunkMessage, AppRecordingAttachmentManifestMessage,
    };
    match &*body.message {
        WireMessage::ExtensionRecordingAttachmentManifestRequest(r) => {
            let mut store = set
                .set_cursor(target, id, body, &r.recording_id, &r.trajectory_id, false)
                .ok()?;
            let entries = store.manifest(r.next_sequence, &r.prefix_sha256).ok()?;
            let end = r
                .next_sequence
                .checked_add(u64::try_from(entries.len()).ok()?)?;
            let descriptor = store.descriptor().clone();
            Some(WireMessage::AppRecordingAttachmentManifest(Box::new(
                AppRecordingAttachmentManifestMessage {
                    protocol_version: r.protocol_version,
                    controller_lease_id: r.controller_lease_id.clone(),
                    recording_id: r.recording_id.clone(),
                    trajectory_id: r.trajectory_id.clone(),
                    request_id: r.request_id.clone(),
                    from_sequence: r.next_sequence,
                    next_sequence: (end < descriptor.total_blocks).then_some(end),
                    descriptor,
                    entries,
                },
            )))
        }
        WireMessage::ExtensionRecordingAttachmentChunkRequest(r) => {
            let mut store = set
                .set_cursor(target, id, body, &r.recording_id, &r.trajectory_id, false)
                .ok()?;
            let chunk = store.chunk(r.sequence, r.chunk_index).ok()?;
            Some(WireMessage::AppRecordingAttachmentChunk(Box::new(
                AppRecordingAttachmentChunkMessage {
                    protocol_version: r.protocol_version,
                    controller_lease_id: r.controller_lease_id.clone(),
                    recording_id: r.recording_id.clone(),
                    trajectory_id: r.trajectory_id.clone(),
                    request_id: r.request_id.clone(),
                    sequence: chunk.sequence,
                    block_bytes: chunk.block_bytes,
                    block_sha256: chunk.block_sha256,
                    chunk_index: chunk.chunk_index,
                    chunk_count: chunk.chunk_count,
                    chunk_byte_offset: chunk.chunk_byte_offset,
                    chunk_raw_bytes: chunk.chunk_raw_bytes,
                    chunk_sha256: chunk.chunk_sha256,
                    base64: chunk.base64,
                },
            )))
        }

        _ => read_events(set, target, id, body),
    }
}

fn read_events(
    set: &crate::recording::SetReader,
    target: &str,
    id: &crate::protocol::recording_set::Identity,
    body: &History,
) -> Option<WireMessage> {
    use crate::protocol::recording_events::{
        AppRecordingEventsChunkMessage, AppRecordingEventsManifestMessage,
    };
    match &*body.message {
        WireMessage::ExtensionRecordingEventsManifestRequest(r) => {
            let mut store = set
                .set_events(target, id, body, &r.recording_id, &r.event_stream_id, false)
                .ok()?;
            let entries = store.manifest(r.next_sequence, &r.prefix_sha256).ok()?;
            let end = r
                .next_sequence
                .checked_add(u64::try_from(entries.len()).ok()?)?;
            let descriptor = store.descriptor().clone();
            Some(WireMessage::AppRecordingEventsManifest(Box::new(
                AppRecordingEventsManifestMessage {
                    protocol_version: r.protocol_version,
                    controller_lease_id: r.controller_lease_id.clone(),
                    recording_id: r.recording_id.clone(),
                    event_stream_id: r.event_stream_id.clone(),
                    request_id: r.request_id.clone(),
                    from_sequence: r.next_sequence,
                    next_sequence: (end < descriptor.total_blocks).then_some(end),
                    descriptor,
                    entries,
                },
            )))
        }
        WireMessage::ExtensionRecordingEventsChunkRequest(r) => {
            let mut store = set
                .set_events(target, id, body, &r.recording_id, &r.event_stream_id, false)
                .ok()?;
            let chunk = store.chunk(r.sequence, r.chunk_index).ok()?;
            Some(WireMessage::AppRecordingEventsChunk(Box::new(
                AppRecordingEventsChunkMessage {
                    protocol_version: r.protocol_version,
                    controller_lease_id: r.controller_lease_id.clone(),
                    recording_id: r.recording_id.clone(),
                    event_stream_id: r.event_stream_id.clone(),
                    request_id: r.request_id.clone(),
                    sequence: chunk.sequence,
                    block_bytes: chunk.block_bytes,
                    block_sha256: chunk.block_sha256,
                    chunk_index: chunk.chunk_index,
                    chunk_count: chunk.chunk_count,
                    chunk_byte_offset: chunk.chunk_byte_offset,
                    chunk_raw_bytes: chunk.chunk_raw_bytes,
                    chunk_sha256: chunk.chunk_sha256,
                    base64: chunk.base64,
                },
            )))
        }
        _ => None,
    }
}
