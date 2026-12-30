//! Canonical v1 byte order. The receiver hashes the exact UTF-8 bytes.
use super::{MAX_BYTES, MAX_CHUNKS, MAX_MEMBERS, MAX_RUNS, MAX_US, key, sha};
use crate::protocol::{
    CHUNK_RAW_BYTES,
    recording_events::EventDescriptor,
    trajectory::{self, CursorTrajectoryDescriptor},
    versions::MESSAGE_TARGET_MAX_JSON_UTF8_BYTES,
};
use serde::{Deserialize, Serialize};

pub(crate) type Run = [u64; 4];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Audio {
    None,
    Aac,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Role {
    Screen,
    Region,
    Window,
    Camera,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Member {
    pub(crate) key: String,
    pub(crate) role: Role,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) fps_num: u32,
    pub(crate) fps_den: u32,
    pub(crate) file_duration_us: u64,
    pub(crate) audio: Audio,
    pub(crate) total_bytes: u64,
    pub(crate) chunk_count: u64,
    pub(crate) sha256: String,
    #[serde(deserialize_with = "super::runs")]
    pub(crate) runs: Vec<Run>,
    #[serde(deserialize_with = "super::runs")]
    pub(crate) audio_runs: Vec<Run>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Manifest {
    pub(crate) version: u8,
    pub(crate) delivery_id: String,
    pub(crate) revision: u8,
    pub(crate) primary_key: String,
    pub(crate) duration_us: u64,
    pub(crate) chunk_bytes: u64,
    pub(crate) open_editor: bool,
    #[serde(deserialize_with = "super::members")]
    pub(crate) members: Vec<Member>,
    pub(crate) cursor: Option<CursorTrajectoryDescriptor>,
    pub(crate) events: Option<EventDescriptor>,
}

fn valid_spans(runs: &[Run], session: u64, file: u64) -> bool {
    !runs.is_empty()
        && runs.len() <= MAX_RUNS
        && runs
            .iter()
            .all(|&[s, e, f, g]| s < e && e <= session && f < g && g <= file && e - s == g - f)
        && runs
            .windows(2)
            .all(|pair| pair[0][1] <= pair[1][0] && pair[0][3] <= pair[1][2])
}

impl Member {
    fn valid(&self, manifest: &Manifest, index: usize) -> bool {
        let previous = &manifest.members[..index];
        let role_ok = if index == 0 {
            self.key == manifest.primary_key && self.role != Role::Camera
        } else {
            self.role == Role::Camera
                || self.role == Role::Window
                    && !previous.iter().any(|other| other.role == Role::Camera)
        };
        role_ok
            && key(&self.key)
            && !previous.iter().any(|other| other.key == self.key)
            && (1..=7680).contains(&self.width)
            && (1..=4320).contains(&self.height)
            && self.fps_num > 0
            && u64::from(self.fps_num) <= 60 * u64::from(self.fps_den)
            && (1..=MAX_US).contains(&self.file_duration_us)
            && (1..=MAX_BYTES).contains(&self.total_bytes)
            && self.chunk_count == self.total_bytes.div_ceil(manifest.chunk_bytes)
            && sha(&self.sha256)
            && valid_spans(&self.runs, manifest.duration_us, self.file_duration_us)
            && match self.audio {
                Audio::None => self.audio_runs.is_empty(),
                Audio::Aac => {
                    index == 0
                        && valid_spans(
                            &self.audio_runs,
                            manifest.duration_us,
                            self.file_duration_us,
                        )
                }
            }
    }
}

impl Manifest {
    pub(crate) fn encode(&self) -> Option<String> {
        if self.version != 1
            || self.revision != 1
            || !key(&self.delivery_id)
            || !(2..=MAX_MEMBERS).contains(&self.members.len())
            || !(1..=MAX_US).contains(&self.duration_us)
            || !(1..=CHUNK_RAW_BYTES).contains(&self.chunk_bytes)
            || self.cursor.as_ref().is_some_and(|c| {
                !c.finalized || trajectory::validate_trajectory_descriptor(c).is_err()
            })
            || self
                .events
                .as_ref()
                .is_some_and(|e| !e.finalized || e.validate().is_err())
        {
            return None;
        }
        let mut size = 0u64;
        let mut blocks = 0u64;
        for (i, m) in self.members.iter().enumerate() {
            if !m.valid(self, i) {
                return None;
            }
            size = size.checked_add(m.total_bytes)?;
            blocks = blocks.checked_add(m.chunk_count)?;
            if size > MAX_BYTES || blocks > MAX_CHUNKS {
                return None;
            }
        }
        let text = serde_json::to_string(self).ok()?;
        (text.is_ascii() && text.len() <= MESSAGE_TARGET_MAX_JSON_UTF8_BYTES).then_some(text)
    }

    pub(crate) fn parse(text: &str) -> Option<Self> {
        if text.len() > MESSAGE_TARGET_MAX_JSON_UTF8_BYTES {
            return None;
        }
        let value: Self = serde_json::from_str(text).ok()?;
        (value.encode()? == text).then_some(value)
    }
}
