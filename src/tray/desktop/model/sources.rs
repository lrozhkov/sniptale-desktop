//! Bounded device choices. The resident resolves every key again before recording.
use super::SessionWindow;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CameraFormat {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) fps: u16,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct CameraChoice {
    pub(crate) key: [u8; 32],
    pub(crate) label: String,
    pub(crate) formats: Option<Vec<CameraFormat>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub(crate) enum AdditionalSource {
    Window {
        selection: SessionWindow,
    },
    Camera {
        key: [u8; 32],
        #[serde(
            default,
            deserialize_with = "super::present",
            skip_serializing_if = "Option::is_none"
        )]
        mode: Option<CameraFormat>,
        preview: bool,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SessionSources(std::sync::Arc<[AdditionalSource]>);

impl SessionSources {
    #[cfg(test)]
    pub(crate) fn test_cameras(keys: &[u8]) -> Self {
        Self(
            keys.iter()
                .map(|key| AdditionalSource::Camera {
                    key: [*key; 32],
                    mode: None,
                    preview: false,
                })
                .collect(),
        )
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &AdditionalSource> {
        self.0.iter()
    }
}

impl Serialize for SessionSources {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.iter())
    }
}

struct SourceList;

impl<'de> serde::de::Visitor<'de> for SourceList {
    type Value = SessionSources;
    fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("one to three different sources")
    }
    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let mut sources = Vec::with_capacity(3);
        let mut camera = false;
        let mut showing = false;
        while let Some(entry) = seq.next_element::<AdditionalSource>()? {
            let duplicate = sources.iter().any(|other| match (other, entry) {
                (
                    AdditionalSource::Window { selection: a },
                    AdditionalSource::Window { selection: b },
                ) => a.key == b.key,
                (
                    AdditionalSource::Camera { key: a, .. },
                    AdditionalSource::Camera { key: b, .. },
                ) => *a == b,
                _ => false,
            });
            if duplicate || sources.len() >= 3 {
                return Err(serde::de::Error::custom("invalid source identity or count"));
            }
            match entry {
                AdditionalSource::Window { .. } if camera => {
                    return Err(serde::de::Error::custom("windows must precede cameras"));
                }
                AdditionalSource::Window { .. } => {}
                AdditionalSource::Camera { mode, preview, .. } => {
                    if (showing && preview) || mode.is_some_and(|format| !format.valid()) {
                        return Err(serde::de::Error::custom("invalid camera settings"));
                    }
                    showing |= preview;
                    camera = true;
                }
            }
            sources.push(entry);
        }
        if sources.is_empty() {
            return Err(serde::de::Error::custom("empty source list"));
        }
        Ok(SessionSources(sources.into()))
    }
}

impl CameraFormat {
    const fn valid(self) -> bool {
        self.width >= 2
            && self.width <= 1920
            && self.width.is_multiple_of(2)
            && self.height >= 2
            && self.height <= 1080
            && self.height.is_multiple_of(2)
            && matches!(self.fps, 24 | 30 | 60)
    }
}

impl<'de> Deserialize<'de> for SessionSources {
    fn deserialize<D: serde::Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        input.deserialize_seq(SourceList)
    }
}
