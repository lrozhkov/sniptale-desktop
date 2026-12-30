use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    Direction, MAX_BYTES, MAX_FPS, MAX_RESOURCES, MAX_SAFE_INTEGER, matches_shape, present,
    valid_block, valid_digest, valid_features, valid_geometry, valid_id, valid_uuid,
};
use crate::protocol::recording::NativeVideoQuality;

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(
    tag = "op",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(crate) enum Command {
    Capabilities {},
    Prepare {
        key: String,
        snapshot: Box<Snapshot>,
        plan: Plan,
    },
    Grant {
        job_id: String,
        direction: Direction,
        sha256: String,
        offset: u64,
        length: u64,
    },
    Start {
        job_id: String,
    },
    Status {
        job_id: String,
    },
    Cancel {
        job_id: String,
    },
    Release {
        job_id: String,
    },
    Ack {
        job_id: String,
        sha256: String,
        bytes: u64,
        durable: bool,
    },
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Snapshot {
    pub(super) revision: u64,
    pub(super) generation: String,
    pub(crate) recipe: Resource,
    pub(crate) resources: Vec<Resource>,
    pub(super) features: Vec<String>,
    pub(super) engine: String,
    pub(super) recipe_version: u8,
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Resource {
    pub(crate) sha256: String,
    pub(crate) bytes: u64,
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Plan {
    pub(super) profile_id: String,
    pub(super) width: u16,
    pub(super) height: u16,
    pub(super) fps: FrameRate,
    pub(super) video_mode: VideoMode,
    pub(super) audio_mode: AudioMode,
    pub(super) duration_us: u64,
    pub(super) preset: Preset,
    pub(super) preset_version: u8,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) quality: Option<NativeVideoQuality>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) target_bytes: Option<u64>,
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FrameRate {
    pub(super) numerator: u64,
    pub(super) denominator: u64,
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum VideoMode {
    Copy,
    Render,
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum AudioMode {
    Copy,
    Process,
    None,
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Preset {
    Balanced,
    Fast,
    Compact,
    Quality,
    Compatible,
    Size,
}

impl Command {
    pub(super) fn valid(&self, raw: &Value) -> bool {
        if !raw["op"].is_string() {
            return false;
        }
        match self {
            Self::Capabilities {} => true,
            Self::Prepare {
                key,
                snapshot,
                plan,
            } => valid_uuid(key) && snapshot.valid() && plan.valid() && matches_shape(raw, self),
            Self::Grant {
                job_id,
                sha256,
                offset,
                length,
                ..
            } => {
                valid_uuid(job_id)
                    && raw["direction"].is_string()
                    && valid_digest(sha256)
                    && valid_block(*offset, *length)
            }
            Self::Ack {
                job_id,
                sha256,
                bytes,
                durable,
            } => {
                *durable
                    && valid_uuid(job_id)
                    && valid_digest(sha256)
                    && (1..=MAX_BYTES).contains(bytes)
            }
            Self::Start { job_id }
            | Self::Status { job_id }
            | Self::Cancel { job_id }
            | Self::Release { job_id } => valid_uuid(job_id),
        }
    }
}

impl Snapshot {
    pub(super) fn valid(&self) -> bool {
        if self.revision > MAX_SAFE_INTEGER
            || self.recipe_version != 1
            || !valid_uuid(&self.generation)
            || !valid_id(&self.engine)
            || !valid_features(&self.features)
            || self.resources.len() > MAX_RESOURCES
        {
            return false;
        }
        let mut digests = BTreeSet::new();
        let mut total = 0;
        for resource in std::iter::once(&self.recipe).chain(&self.resources) {
            if !valid_digest(&resource.sha256)
                || !digests.insert(&resource.sha256)
                || !(1..=MAX_BYTES - total).contains(&resource.bytes)
            {
                return false;
            }
            total += resource.bytes;
        }
        true
    }
}

impl Plan {
    pub(super) fn valid(&self) -> bool {
        valid_id(&self.profile_id)
            && valid_geometry(self.width, self.height)
            && (1..=MAX_SAFE_INTEGER).contains(&self.fps.numerator)
            && (1..=MAX_SAFE_INTEGER).contains(&self.fps.denominator)
            && self.fps.numerator <= MAX_FPS * self.fps.denominator
            && (1..=MAX_SAFE_INTEGER).contains(&self.duration_us)
            && self.preset_version == 1
            && (self.preset == Preset::Size) == self.target_bytes.is_some()
            && self
                .target_bytes
                .is_none_or(|bytes| (1..=MAX_BYTES).contains(&bytes))
    }
}
