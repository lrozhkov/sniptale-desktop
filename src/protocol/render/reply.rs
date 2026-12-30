use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    Direction, MAX_BYTES, MAX_RESOURCES, MAX_SAFE_INTEGER, RenderErrorCode, RenderOffer,
    matches_shape,
    offer::{Audio, Container, Video},
    present, valid_block, valid_digest, valid_geometry, valid_id, valid_uuid,
};

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(
    tag = "op",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(crate) enum Reply {
    Capabilities {
        offer: RenderOffer,
    },
    Prepared {
        key: String,
        job_id: String,
        missing: Vec<Missing>,
    },
    Granted {
        job_id: String,
        direction: Direction,
        sha256: String,
        offset: u64,
        length: u64,
        port: u16,
        ticket: String,
        expires_at_epoch_ms: u64,
    },
    State {
        state: JobState,
    },
    Acknowledged {
        job_id: String,
    },
    Released {
        job_id: String,
    },
    Error {
        code: RenderErrorCode,
        retryable: bool,
    },
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Missing {
    pub(crate) sha256: String,
    pub(crate) offset: u64,
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct JobState {
    pub(crate) job_id: String,
    pub(crate) sequence: u64,
    pub(crate) progress_permille: u16,
    pub(crate) phase: Phase,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) result: Option<Receipt>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) expires_at_epoch_ms: Option<u64>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) code: Option<RenderErrorCode>,
}

#[derive(Clone, Copy, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Phase {
    Preparing,
    Queued,
    Running,
    Verifying,
    Cancelled,
    Ready,
    Failed,
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Receipt {
    pub(crate) sha256: String,
    pub(crate) bytes: u64,
    container: Container,
    video: Video,
    audio: Audio,
    width: u16,
    height: u16,
    duration_us: u64,
    video_reencoded: bool,
    audio_reencoded: bool,
}

impl Reply {
    pub(super) fn valid(&self, raw: &Value) -> bool {
        if !raw["op"].is_string() {
            return false;
        }
        match self {
            Self::Capabilities { offer } => offer.valid() && matches_shape(&raw["offer"], offer),
            Self::Prepared {
                key,
                job_id,
                missing,
            } => {
                let mut digests = BTreeSet::new();
                valid_uuid(key)
                    && valid_uuid(job_id)
                    && missing.len() <= MAX_RESOURCES + 1
                    && missing.iter().all(|item| {
                        valid_digest(&item.sha256)
                            && digests.insert(&item.sha256)
                            && item.offset < MAX_BYTES
                    })
                    && matches_shape(&raw["missing"], missing)
            }
            Self::Granted {
                job_id,
                sha256,
                offset,
                length,
                port,
                ticket,
                expires_at_epoch_ms,
                ..
            } => {
                valid_uuid(job_id)
                    && raw["direction"].is_string()
                    && valid_digest(sha256)
                    && valid_block(*offset, *length)
                    && *port >= 1024
                    && ticket.len() == 43
                    && valid_id(ticket)
                    && ticket.ends_with(|ch| "AEIMQUYcgkosw048".contains(ch))
                    && (1..=MAX_SAFE_INTEGER).contains(expires_at_epoch_ms)
            }
            Self::State { state } => state.valid() && matches_shape(&raw["state"], state),
            Self::Acknowledged { job_id } | Self::Released { job_id } => valid_uuid(job_id),
            Self::Error { .. } => raw["code"].is_string(),
        }
    }
}

impl JobState {
    fn valid(&self) -> bool {
        if !valid_uuid(&self.job_id)
            || self.sequence > MAX_SAFE_INTEGER
            || self.progress_permille > 1000
        {
            return false;
        }
        match self.phase {
            Phase::Ready => {
                self.progress_permille == 1000
                    && self.result.as_ref().is_some_and(Receipt::valid)
                    && self
                        .expires_at_epoch_ms
                        .is_some_and(|time| (1..=MAX_SAFE_INTEGER).contains(&time))
                    && self.code.is_none()
            }
            _ => {
                self.result.is_none()
                    && self.expires_at_epoch_ms.is_none()
                    && (self.phase == Phase::Failed) == self.code.is_some()
            }
        }
    }
}

impl Receipt {
    fn valid(&self) -> bool {
        valid_digest(&self.sha256)
            && (1..=MAX_BYTES).contains(&self.bytes)
            && valid_geometry(self.width, self.height)
            && (1..=MAX_SAFE_INTEGER).contains(&self.duration_us)
            && (self.audio != Audio::None || !self.audio_reencoded)
    }
}

#[cfg(any(windows, test))]
impl Receipt {
    pub(crate) fn verified_mp4(sha256: String, bytes: u64) -> Self {
        use super::recipe::{DURATION_US, HEIGHT, WIDTH};
        Self {
            sha256,
            bytes,
            container: Container::Mp4,
            video: Video::Avc,
            audio: Audio::Aac,
            width: WIDTH,
            height: HEIGHT,
            duration_us: DURATION_US,
            video_reencoded: true,
            audio_reencoded: true,
        }
    }
}
