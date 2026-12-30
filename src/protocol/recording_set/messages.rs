//! Set envelopes share one binding. The flattened body rejects every remaining unknown field.
use super::{
    CHUNK_RAW_BYTES, MAX_BYTES, MAX_CHUNKS, MAX_MEMBERS, Manifest, PROTOCOL_VERSION, WireMessage,
    key, sha,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;

#[derive(Clone, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Identity {
    pub(crate) delivery_id: String,
    pub(crate) revision: u8,
    pub(crate) manifest_sha256: String,
    pub(crate) accept_id: Option<String>,
}

impl Identity {
    pub(crate) fn valid(&self, accepted: bool) -> bool {
        key(&self.delivery_id)
            && self.revision == 1
            && sha(&self.manifest_sha256)
            && self.accept_id.as_deref().map_or(!accepted, key)
    }
}

#[derive(Clone, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Envelope<T> {
    pub(crate) protocol_version: u16,
    pub(crate) controller_lease_id: String,
    pub(crate) delivery_id: String,
    pub(crate) revision: u8,
    pub(crate) manifest_sha256: String,
    pub(crate) accept_id: Option<String>,
    #[serde(flatten)]
    pub(crate) body: T,
}

impl<T> fmt::Debug for Envelope<T> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("RecordingSet(..)")
    }
}
impl fmt::Debug for Identity {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("SetIdentity(..)")
    }
}

impl<T> Envelope<T> {
    #[cfg(any(windows, test))]
    pub(crate) fn new(lease: &str, id: &Identity, body: T) -> Self {
        Self {
            protocol_version: PROTOCOL_VERSION,
            controller_lease_id: lease.to_owned(),
            delivery_id: id.delivery_id.clone(),
            revision: id.revision,
            manifest_sha256: id.manifest_sha256.clone(),
            accept_id: id.accept_id.clone(),
            body,
        }
    }

    pub(crate) fn identity(&self) -> Identity {
        Identity {
            delivery_id: self.delivery_id.clone(),
            revision: self.revision,
            manifest_sha256: self.manifest_sha256.clone(),
            accept_id: self.accept_id.clone(),
        }
    }

    pub(super) fn valid(&self, accepted: bool) -> bool {
        self.protocol_version == PROTOCOL_VERSION && self.identity().valid(accepted)
    }
}

#[derive(Clone, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Offer {
    pub(crate) manifest_json: String,
}

impl Envelope<Offer> {
    pub(super) fn matches_offer(&self) -> bool {
        let text = &self.body.manifest_json;
        Manifest::parse(text).is_some_and(|m| m.delivery_id == self.delivery_id)
            && format!("{:x}", Sha256::digest(text.as_bytes())) == self.manifest_sha256
    }
}

#[derive(Clone, Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Withdraw {}

#[derive(Clone, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct BlockRequest {
    pub(crate) request_id: String,
    pub(crate) key: String,
    pub(crate) chunk_index: u64,
}

#[derive(Clone, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct BlockPayload {
    pub(crate) request_id: String,
    pub(crate) key: String,
    pub(crate) chunk_index: u64,
    pub(crate) chunk_byte_offset: u64,
    pub(crate) chunk_raw_bytes: u64,
    pub(crate) chunk_sha256: String,
    pub(crate) base64: String,
}

impl BlockPayload {
    pub(super) fn valid(&self) -> bool {
        if !key(&self.request_id)
            || !key(&self.key)
            || self.chunk_index >= MAX_CHUNKS - 1
            || !(1..=CHUNK_RAW_BYTES).contains(&self.chunk_raw_bytes)
            || self.chunk_byte_offset >= MAX_BYTES - self.chunk_raw_bytes
            || self.base64.len() as u64 != self.chunk_raw_bytes.div_ceil(3) * 4
        {
            return false;
        }
        if self.chunk_index == 0 {
            if self.chunk_byte_offset != 0 {
                return false;
            }
        } else if !self.chunk_byte_offset.is_multiple_of(self.chunk_index)
            || !(self.chunk_raw_bytes..=CHUNK_RAW_BYTES)
                .contains(&(self.chunk_byte_offset / self.chunk_index))
        {
            return false;
        }
        // The common validator checks the alphabet. Require canonical padding and
        // zero unused bits here. The transfer owner verifies the decoded bytes.
        let text = self.base64.trim_end_matches('=');
        let padding = self.base64.len() - text.len();
        let last = text.as_bytes().last();
        sha(&self.chunk_sha256)
            && match self.chunk_raw_bytes % 3 {
                1 => padding == 2 && last.is_some_and(|c| b"AQgw".contains(c)),
                2 => padding == 1 && last.is_some_and(|c| b"AEIMQUYcgkosw048".contains(c)),
                _ => padding == 0,
            }
    }
}

#[derive(Clone, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Reject {
    reason: Reason,
}

#[derive(Clone, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "kebab-case")]
enum Reason {
    UnsupportedCapability,
    MalformedMessage,
    OversizedPayload,
    DuplicateOrReplay,
    HashMismatch,
    QuotaExceeded,
    StorageFailed,
    UserCancelled,
}

#[derive(Clone, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Ack {
    pub(crate) receipt: Receipt,
}

#[derive(Clone, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Receipt {
    version: u8,
    durable: bool,
    total_bytes: u64,
    #[serde(deserialize_with = "super::members")]
    members: Vec<ReceiptItem>,
}

#[derive(Clone, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReceiptItem {
    key: String,
    total_bytes: u64,
    sha256: String,
}

impl Receipt {
    pub(super) fn valid(&self) -> bool {
        self.version == 1
            && self.durable
            && (1..=MAX_BYTES).contains(&self.total_bytes)
            && (2..=MAX_MEMBERS).contains(&self.members.len())
            && self.members.iter().enumerate().all(|(i, m)| {
                key(&m.key)
                    && sha(&m.sha256)
                    && (1..=MAX_BYTES).contains(&m.total_bytes)
                    && self.members[..i].iter().all(|other| m.key != other.key)
            })
            && self.members.iter().map(|m| m.total_bytes).sum::<u64>() == self.total_bytes
    }
    #[cfg(any(windows, test))]
    pub(crate) fn matches(&self, manifest: &Manifest) -> bool {
        self.valid()
            && self.members.len() == manifest.members.len()
            && self.members.iter().zip(&manifest.members).all(|(item, m)| {
                item.key == m.key && item.total_bytes == m.total_bytes && item.sha256 == m.sha256
            })
    }
}

#[derive(Clone, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct History {
    pub(crate) key: String,
    pub(crate) message: Box<WireMessage>,
}

impl History {
    pub(super) fn valid(&self) -> bool {
        key(&self.key)
            && crate::protocol::trajectory::validate_attachment_message(&self.message).is_ok()
            && crate::protocol::recording_events::validate_event_attachment_message(&self.message)
                .is_ok()
    }
}
