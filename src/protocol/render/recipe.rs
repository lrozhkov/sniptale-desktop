//! Narrow admission for the first packaged Sniptale compositor.

use super::{
    RenderErrorCode as Error, Resource,
    command::{AudioMode, Command, Preset, VideoMode},
    lower_hex, matches_shape, valid_uuid,
};
use serde::{Deserialize, Serialize};

pub(crate) const JOB_LIMIT: u64 = 16 * 1024 * 1024;
pub(crate) const BLOCK_LIMIT: u64 = 1024 * 1024;
pub(super) const ENGINE: &str = "sniptale-1";
pub(super) const PROFILE: &str = "avc-mf";
pub(super) const WIDTH: u16 = 160;
pub(super) const HEIGHT: u16 = 90;
pub(super) const RATE: u64 = 30;
pub(super) const DURATION_US: u64 = 12_000_000;
pub(super) const FEATURE: &str = "background";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Composition {
    recipe_version: u8,
    engine: String,
    generation: String,
    revision: u64,
    source: Source,
    range: Span,
    review: Review,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Source {
    sha256: String,
    container: String,
    video: String,
    audio: String,
    width: u16,
    height: u16,
    duration_us: u64,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Span {
    start_us: u64,
    end_us: u64,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Review {
    background: Background,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Background {
    enabled: bool,
    r#type: String,
    color: String,
    layout: Layout,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Layout {
    padding: u16,
    corner_radius: u16,
}

impl Command {
    pub(crate) fn inputs(&self) -> Result<[&Resource; 2], Error> {
        let Self::Prepare {
            key,
            snapshot,
            plan,
        } = self
        else {
            return Err(Error::Invalid);
        };
        if !valid_uuid(key) || !snapshot.valid() || !plan.valid() {
            return Err(Error::Invalid);
        }
        let [source] = snapshot.resources.as_slice() else {
            return Err(Error::Unsupported);
        };
        if snapshot.engine != ENGINE
            || snapshot.features != [FEATURE]
            || plan.profile_id != PROFILE
            || plan.width != WIDTH
            || plan.height != HEIGHT
            || plan.fps.numerator != RATE
            || plan.fps.denominator != 1
            || plan.duration_us != DURATION_US
            || plan.preset != Preset::Balanced
            || plan.video_mode != VideoMode::Render
            || plan.audio_mode != AudioMode::Process
            || plan.quality.is_some()
            || plan.target_bytes.is_some()
        {
            return Err(Error::Unsupported);
        }
        if snapshot.recipe.bytes > 64 * 1024 || snapshot.recipe.bytes + source.bytes > JOB_LIMIT {
            return Err(Error::Quota);
        }
        Ok([&snapshot.recipe, source])
    }

    pub(crate) fn check_recipe(&self, bytes: &[u8]) -> Result<(), Error> {
        let [resource, source] = self.inputs()?;
        let Self::Prepare { snapshot, .. } = self else {
            return Err(Error::Invalid);
        };
        if bytes.len() as u64 != resource.bytes {
            return Err(Error::Integrity);
        }
        let recipe: Composition = serde_json::from_slice(bytes).map_err(|_| Error::Invalid)?;
        let raw = serde_json::from_slice(bytes).map_err(|_| Error::Invalid)?;
        if !matches_shape(&raw, &recipe) {
            return Err(Error::Invalid);
        }
        if recipe.generation != snapshot.generation
            || recipe.revision != snapshot.revision
            || recipe.engine != snapshot.engine
            || recipe.recipe_version != snapshot.recipe_version
            || recipe.source.sha256 != source.sha256
        {
            return Err(Error::Incompatible);
        }
        let media = recipe.source;
        let background = recipe.review.background;
        if media.container != "mp4"
            || media.video != "avc"
            || media.audio != "aac"
            || media.width != WIDTH
            || media.height != HEIGHT
            || media.duration_us != DURATION_US
            || recipe.range.start_us != 0
            || recipe.range.end_us != DURATION_US
            || !background.enabled
            || background.r#type != "solid"
            || background.color.len() != 7
            || !background.color.starts_with('#')
            || !background.color.bytes().skip(1).all(lower_hex)
            || background.layout.padding > 4096
            || background.layout.corner_radius > 4096
        {
            return Err(Error::Unsupported);
        }
        Ok(())
    }
}
