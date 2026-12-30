//! Control messages for render-jobs-v1.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use super::{
    WireMessage,
    errors::{ParseError, ParseErrorKind},
    versions::PROTOCOL_VERSION,
};

mod command;
mod offer;
#[cfg(any(windows, test))]
mod recipe;
#[cfg(any(windows, test))]
pub(crate) use command::{Command, Resource};
#[cfg(any(windows, test))]
pub(crate) use recipe::{BLOCK_LIMIT, JOB_LIMIT};
pub(crate) use reply::Reply;
#[cfg(any(windows, test))]
pub(crate) use reply::{JobState, Missing, Phase, Receipt};
mod reply;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::{examples, native_examples, sample_job};

pub(crate) use offer::RenderOffer;

pub(crate) const RENDER_JOBS_CAPABILITY: &str = "render-jobs-v1";

const MAX_SAFE_INTEGER: u64 = (1_u64 << 53) - 1;
const MAX_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const MAX_CHUNK_BYTES: u64 = 8 * 1024 * 1024;
const MAX_RESOURCES: usize = 1024;
const MAX_FPS: u64 = 120;

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ExtensionRenderRequestMessage {
    protocol_version: u16,
    protocol: String,
    pub(crate) request_id: String,
    pub(crate) connection_id: String,
    pub(crate) request: command::Command,
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct AppRenderReplyMessage {
    protocol_version: u16,
    protocol: String,
    pub(crate) request_id: String,
    pub(crate) connection_id: String,
    reply: reply::Reply,
}

impl fmt::Debug for ExtensionRenderRequestMessage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExtensionRenderRequestMessage")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for AppRenderReplyMessage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppRenderReplyMessage")
            .finish_non_exhaustive()
    }
}

impl ExtensionRenderRequestMessage {
    #[must_use]
    pub(crate) fn error_reply(&self, code: RenderErrorCode) -> WireMessage {
        self.respond(reply::Reply::Error {
            code,
            retryable: matches!(code, RenderErrorCode::Busy | RenderErrorCode::Quota),
        })
    }

    pub(crate) fn respond(&self, reply: reply::Reply) -> WireMessage {
        WireMessage::AppRenderReply(Box::new(AppRenderReplyMessage {
            protocol_version: PROTOCOL_VERSION,
            protocol: RENDER_JOBS_CAPABILITY.to_owned(),
            request_id: self.request_id.clone(),
            connection_id: self.connection_id.clone(),
            reply,
        }))
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum RenderErrorCode {
    Denied,
    Unsupported,
    Incompatible,
    Invalid,
    Stale,
    Conflict,
    Busy,
    Missing,
    Integrity,
    Quota,
    Expired,
    Cancelled,
    Failed,
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Direction {
    Upload,
    Download,
}

pub(super) fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

pub(super) fn validate_render_message(
    raw: &Value,
    message: &WireMessage,
) -> Result<(), ParseError> {
    let valid = match message {
        WireMessage::ExtensionRenderRequest(value) => {
            value.protocol_version == PROTOCOL_VERSION
                && value.protocol == RENDER_JOBS_CAPABILITY
                && valid_uuid(&value.request_id)
                && valid_id(&value.connection_id)
                && value.request.valid(&raw["request"])
        }
        WireMessage::AppRenderReply(value) => {
            value.protocol_version == PROTOCOL_VERSION
                && value.protocol == RENDER_JOBS_CAPABILITY
                && valid_uuid(&value.request_id)
                && valid_id(&value.connection_id)
                && value.reply.valid(&raw["reply"])
        }
        WireMessage::AppHello(value) => {
            value.capabilities.render_jobs.as_ref().is_none_or(|offer| {
                offer.valid() && matches_shape(&raw["capabilities"]["renderJobs"], offer)
            })
        }
        _ => true,
    };
    if valid {
        Ok(())
    } else {
        Err(ParseError::without_field(
            ParseErrorKind::MalformedJson,
            "invalid render-jobs-v1 contract",
        ))
    }
}

// Serde can also read a struct from an array and a unit variant from an object.
fn matches_shape(raw: &Value, typed: &impl Serialize) -> bool {
    serde_json::to_value(typed).is_ok_and(|value| &value == raw)
}

fn valid_id(value: &str) -> bool {
    (1..=96).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

pub(crate) fn valid_uuid(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(index, byte)| match index {
            8 | 13 | 18 | 23 => byte == b'-',
            14 => byte == b'4',
            19 => matches!(byte, b'8' | b'9' | b'a' | b'b'),
            _ => lower_hex(byte),
        })
}

fn lower_hex(byte: u8) -> bool {
    byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)
}

pub(crate) fn valid_digest(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(lower_hex)
}

fn valid_features(features: &[String]) -> bool {
    let mut names = std::collections::BTreeSet::new();
    features.len() <= 64
        && features
            .iter()
            .all(|name| valid_id(name) && names.insert(name))
}

fn valid_geometry(width: u16, height: u16) -> bool {
    (1..=16_384).contains(&width) && (1..=16_384).contains(&height)
}

fn valid_block(offset: u64, length: u64) -> bool {
    (1..=MAX_CHUNK_BYTES).contains(&length)
        && offset
            .checked_add(length)
            .is_some_and(|end| end <= MAX_BYTES)
}
