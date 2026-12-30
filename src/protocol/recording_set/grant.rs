//! Internal permits contain a bounded request, never media. Browser messages cannot mint them.
use super::{WireMessage, key, sha};
use crate::protocol::{HOST_TO_EXTENSION_MAX_MESSAGE_BYTES, parse_wire_message_with_limit};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Deserialize, Serialize)]
#[serde(tag = "type", deny_unknown_fields)]
enum Permit {
    #[serde(rename = "agent.recording.set.read-grant", rename_all = "camelCase")]
    Read {
        target: String,
        primary: String,
        generation: String,
        query: Value,
    },
}

pub(crate) struct ReadGrant {
    pub(crate) target: String,
    pub(crate) primary: String,
    pub(crate) generation: String,
    pub(crate) query: WireMessage,
}

impl ReadGrant {
    pub(crate) fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > HOST_TO_EXTENSION_MAX_MESSAGE_BYTES {
            return None;
        }
        let Permit::Read {
            target,
            primary,
            generation,
            query,
        } = serde_json::from_slice(bytes).ok()?;
        if !key(&primary) || !key(&generation) || !sha(&target) {
            return None;
        }
        let query = parse_wire_message_with_limit(
            &serde_json::to_vec(&query).ok()?,
            HOST_TO_EXTENSION_MAX_MESSAGE_BYTES,
        )
        .ok()?;
        match &query {
            WireMessage::ExtensionSetRequest(_) | WireMessage::AppSetOffer(_) => {}
            WireMessage::ExtensionSetHistory(req)
                if req.body.key == primary
                    && matches!(
                        &*req.body.message,
                        WireMessage::ExtensionRecordingAttachmentManifestRequest(_)
                            | WireMessage::ExtensionRecordingEventsManifestRequest(_)
                            | WireMessage::ExtensionRecordingAttachmentChunkRequest(_)
                            | WireMessage::ExtensionRecordingEventsChunkRequest(_)
                    ) => {}
            _ => return None,
        }
        Some(Self {
            target,
            primary,
            generation,
            query,
        })
    }
    pub(crate) fn value(&self) -> Option<Value> {
        let permit = Permit::Read {
            target: self.target.clone(),
            primary: self.primary.clone(),
            generation: self.generation.clone(),
            query: serde_json::to_value(&self.query).ok()?,
        };
        let value = serde_json::to_value(permit).ok()?;
        Self::parse(&serde_json::to_vec(&value).ok()?)?;
        Some(value)
    }

    pub(crate) fn lease(&self) -> Option<&str> {
        match &self.query {
            WireMessage::AppSetOffer(v) => Some(&v.controller_lease_id),
            WireMessage::ExtensionSetRequest(v) => Some(&v.controller_lease_id),
            WireMessage::ExtensionSetHistory(v) => Some(&v.controller_lease_id),
            _ => None,
        }
    }

    pub(crate) fn matches(&self, message: &WireMessage) -> bool {
        match (&self.query, message) {
            (WireMessage::AppSetOffer(a), WireMessage::AppSetOffer(b)) => a == b,
            (WireMessage::ExtensionSetRequest(a), WireMessage::AppSetChunk(b)) => {
                a.identity() == b.identity()
                    && a.controller_lease_id == b.controller_lease_id
                    && a.body.key == b.body.key
                    && a.body.request_id == b.body.request_id
                    && a.body.chunk_index == b.body.chunk_index
            }
            (WireMessage::ExtensionSetHistory(a), WireMessage::AppSetHistory(b)) => {
                a.identity() == b.identity()
                    && a.controller_lease_id == b.controller_lease_id
                    && a.body.key == b.body.key
                    && history_matches(&a.body.message, &b.body.message)
            }
            _ => false,
        }
    }
}
fn history_matches(request: &WireMessage, reply: &WireMessage) -> bool {
    match (request, reply) {
        (
            WireMessage::ExtensionRecordingAttachmentManifestRequest(a),
            WireMessage::AppRecordingAttachmentManifest(b),
        ) => {
            a.request_id == b.request_id
                && a.recording_id == b.recording_id
                && a.trajectory_id == b.trajectory_id
        }
        (
            WireMessage::ExtensionRecordingEventsManifestRequest(a),
            WireMessage::AppRecordingEventsManifest(b),
        ) => {
            a.request_id == b.request_id
                && a.recording_id == b.recording_id
                && a.event_stream_id == b.event_stream_id
        }
        (
            WireMessage::ExtensionRecordingAttachmentChunkRequest(a),
            WireMessage::AppRecordingAttachmentChunk(b),
        ) => {
            a.request_id == b.request_id
                && a.recording_id == b.recording_id
                && a.trajectory_id == b.trajectory_id
                && a.sequence == b.sequence
                && a.chunk_index == b.chunk_index
        }
        (
            WireMessage::ExtensionRecordingEventsChunkRequest(a),
            WireMessage::AppRecordingEventsChunk(b),
        ) => {
            a.request_id == b.request_id
                && a.recording_id == b.recording_id
                && a.event_stream_id == b.event_stream_id
                && a.sequence == b.sequence
                && a.chunk_index == b.chunk_index
        }
        _ => false,
    }
}
