//! Negotiated delivery of one recording with independently timed MP4 files.
use super::{
    WireMessage,
    errors::{ParseError, ParseErrorKind},
    trajectory::{valid_trajectory_hash as sha, valid_trajectory_id as key},
    versions::{
        CHUNK_RAW_BYTES, MESSAGE_TARGET_MAX_JSON_UTF8_BYTES, PROTOCOL_VERSION,
        RECORDING_MAX_TOTAL_BYTES as MAX_BYTES,
    },
};
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{Error as _, SeqAccess, Visitor},
};
use std::{fmt, marker::PhantomData};

#[cfg(any(windows, test))]
mod grant;
#[cfg(any(windows, test))]
pub(crate) use grant::ReadGrant;
mod manifest;
mod messages;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::recording_set_cases;

pub(crate) use manifest::Manifest;
#[cfg(any(windows, test))]
pub(crate) use manifest::{Audio, Member, Role, Run};
pub(crate) use messages::{
    Ack, BlockPayload, BlockRequest, Envelope, History, Offer, Reject, Withdraw,
};
#[cfg(any(windows, test))]
pub(crate) use messages::{Identity, Receipt};

pub(crate) const CAPABILITY: &str = "recording-set-v1";
const MAX_US: u64 = 43_200_000_000;
const MAX_MEMBERS: usize = 4;
const MAX_RUNS: usize = 256;
// Rounding each member up independently adds at most one block per extra file.
const MAX_CHUNKS: u64 = MAX_BYTES.div_ceil(CHUNK_RAW_BYTES) + 3;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Limits {
    version: u16,
    max_members: usize,
    max_segments_per_stream: usize,
    max_session_us: u64,
    max_total_bytes: u64,
}

impl Limits {
    pub(crate) const V1: Self = Self {
        version: 1,
        max_members: MAX_MEMBERS,
        max_segments_per_stream: MAX_RUNS,
        max_session_us: MAX_US,
        max_total_bytes: MAX_BYTES,
    };
}

struct Bounded<T, const N: usize>(PhantomData<T>);

impl<'de, T: Deserialize<'de>, const N: usize> Visitor<'de> for Bounded<T, N> {
    type Value = Vec<T>;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("bounded recording set list")
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut entries: A) -> Result<Vec<T>, A::Error> {
        let mut result = Vec::with_capacity(entries.size_hint().unwrap_or(0).min(N));
        while result.len() < N {
            let Some(entry) = entries.next_element()? else {
                return Ok(result);
            };
            result.push(entry);
        }
        if entries.next_element::<serde::de::IgnoredAny>()?.is_some() {
            return Err(A::Error::custom("recording set limit"));
        }
        Ok(result)
    }
}

fn members<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Vec<T>, D::Error> {
    d.deserialize_seq(Bounded::<T, MAX_MEMBERS>(PhantomData))
}

fn runs<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<manifest::Run>, D::Error> {
    d.deserialize_seq(Bounded::<manifest::Run, MAX_RUNS>(PhantomData))
}

pub(super) fn check_shape(
    raw: &serde_json::Value,
    kind: &str,
    len: usize,
) -> Result<(), ParseError> {
    if len > MESSAGE_TARGET_MAX_JSON_UTF8_BYTES {
        return Err(ParseError::without_field(
            ParseErrorKind::PayloadTooLarge,
            "recording set message exceeds budget",
        ));
    }
    // The body is flattened onto a common envelope. Reject unconsumed keys here,
    // before serde splits the two objects and ignores leftovers.
    let fields: &[&str] = match kind {
        "app.recording.set.offer" => &["manifestJson"],
        "app.recording.set.withdraw" => &[],
        "extension.recording.set.chunkRequest" => &["requestId", "key", "chunkIndex"],
        "app.recording.set.chunk" => &[
            "requestId",
            "key",
            "chunkIndex",
            "chunkByteOffset",
            "chunkRawBytes",
            "chunkSha256",
            "base64",
        ],
        "extension.recording.set.ack" => &["receipt"],
        "extension.recording.set.reject" => &["reason"],
        "extension.recording.set.history" | "app.recording.set.history" => &["key", "message"],
        _ => return Err(malformed()),
    };
    let object = raw.as_object().ok_or_else(malformed)?;
    let common = [
        "type",
        "protocolVersion",
        "controllerLeaseId",
        "deliveryId",
        "revision",
        "manifestSha256",
        "acceptId",
    ];
    if object.len() != common.len() + fields.len()
        || common
            .iter()
            .chain(fields)
            .any(|field| !object.contains_key(*field))
    {
        return Err(malformed());
    }
    let lease = &raw["controllerLeaseId"];
    super::validation::validate_named_value("controllerLeaseId", lease, "controllerLeaseId")?;
    if kind == "app.recording.set.chunk" {
        super::validation::validate_named_value("base64", &raw["base64"], "base64")?;
    }
    if !raw
        .get("acceptId")
        .is_some_and(|id| id.is_null() || id.as_str().is_some_and(key))
    {
        return Err(malformed());
    }
    if kind.ends_with(".history") {
        let nested = &raw["message"];
        let inner = nested["type"].as_str().ok_or_else(malformed)?;
        let direction = kind.split_once('.').ok_or_else(malformed)?.0;
        if !inner.starts_with(direction)
            || !(inner.starts_with("extension.recording.attachment.")
                || inner.starts_with("extension.recording.events.")
                || inner.starts_with("app.recording.attachment.")
                || inner.starts_with("app.recording.events."))
            || nested["controllerLeaseId"] != *lease
            || (matches!(
                inner,
                "app.recording.attachment.manifest" | "app.recording.events.manifest"
            ) && nested.get("nextSequence").is_none())
        {
            return Err(malformed());
        }
        super::validate::validate_message_value(nested, inner, len)?;
    }
    Ok(())
}

pub(super) fn validate(message: &WireMessage) -> Result<(), ParseError> {
    let valid = match message {
        WireMessage::ExtensionSetRequest(v) => {
            v.valid(true)
                && key(&v.body.key)
                && key(&v.body.request_id)
                && v.body.chunk_index < MAX_CHUNKS - 1
        }
        WireMessage::ExtensionSetAck(v) => v.valid(true) && v.body.receipt.valid(),
        WireMessage::ExtensionSetReject(v) => v.valid(false),
        WireMessage::AppSetOffer(v) => v.valid(false) && v.matches_offer(),
        WireMessage::AppSetWithdraw(v) => v.valid(false),
        WireMessage::AppSetChunk(v) => v.valid(true) && v.body.valid(),
        WireMessage::AppSetHistory(v) | WireMessage::ExtensionSetHistory(v) => {
            v.valid(true) && v.body.valid()
        }
        WireMessage::AppHello(v) => v
            .capabilities
            .recording_sets
            .as_ref()
            .is_none_or(|limits| limits == &Limits::V1),
        _ => true,
    };
    valid.then_some(()).ok_or_else(malformed)
}

fn malformed() -> ParseError {
    ParseError::without_field(ParseErrorKind::MalformedJson, "invalid recording set")
}

pub(super) fn is_set(kind: &str) -> bool {
    kind.starts_with("app.recording.set.") || kind.starts_with("extension.recording.set.")
}
