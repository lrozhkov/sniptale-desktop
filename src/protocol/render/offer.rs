use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::{
    MAX_BYTES, MAX_CHUNK_BYTES, MAX_FPS, RENDER_JOBS_CAPABILITY, valid_features, valid_geometry,
    valid_id,
};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct RenderOffer {
    protocol: String,
    recipe_version: u8,
    engine: String,
    profiles: Vec<RenderProfile>,
    features: Vec<String>,
    max_bytes: u64,
    max_chunk_bytes: u64,
    resume: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RenderProfile {
    profile_id: String,
    container: Container,
    video: Video,
    audio: Audio,
    encoder: String,
    max_width: u16,
    max_height: u16,
    max_fps: u64,
    control: Control,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Container {
    Mp4,
    Webm,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Video {
    Avc,
    Hevc,
    Vp9,
    Vp8,
    Av1,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Audio {
    Aac,
    Opus,
    None,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Control {
    Quantizer,
    Vbr,
    Crf,
    Cq,
    Copy,
    Lossless,
}

impl RenderOffer {
    pub(super) fn valid(&self) -> bool {
        let mut ids = BTreeSet::new();
        self.protocol == RENDER_JOBS_CAPABILITY
            && self.recipe_version == 1
            && valid_id(&self.engine)
            && (1..=MAX_BYTES).contains(&self.max_bytes)
            && (1..=MAX_CHUNK_BYTES).contains(&self.max_chunk_bytes)
            && valid_features(&self.features)
            && (1..=32).contains(&self.profiles.len())
            && self.profiles.iter().all(|profile| {
                valid_id(&profile.profile_id)
                    && ids.insert(&profile.profile_id)
                    && valid_id(&profile.encoder)
                    && valid_geometry(profile.max_width, profile.max_height)
                    && (1..=MAX_FPS).contains(&profile.max_fps)
            })
    }
}

#[cfg(any(windows, test))]
impl RenderOffer {
    pub(crate) fn background() -> Self {
        use super::recipe::{
            BLOCK_LIMIT, ENGINE, FEATURE, HEIGHT, JOB_LIMIT, PROFILE, RATE, WIDTH,
        };
        Self {
            protocol: RENDER_JOBS_CAPABILITY.to_owned(),
            recipe_version: 1,
            engine: ENGINE.to_owned(),
            profiles: vec![RenderProfile {
                profile_id: PROFILE.to_owned(),
                container: Container::Mp4,
                video: Video::Avc,
                audio: Audio::Aac,
                encoder: "media-foundation".to_owned(),
                max_width: WIDTH,
                max_height: HEIGHT,
                max_fps: RATE,
                control: Control::Vbr,
            }],
            features: vec![FEATURE.to_owned()],
            max_bytes: JOB_LIMIT,
            max_chunk_bytes: BLOCK_LIMIT,
            resume: true,
        }
    }
}
