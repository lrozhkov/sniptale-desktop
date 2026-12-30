//! Manual sets have an ordered membership. Device and window identities are session only.
use serde::{Deserialize, Serialize};

use crate::{
    capture::WindowBinding,
    protocol::{DeliveryRoute, OperationAuthority, VideoMode},
    transfer::identity::derived_media_id,
};

use super::RecordingStartRequest;

pub(crate) const MAX_SOURCES: usize = 4;
use std::sync::{Arc, mpsc::SyncSender};
type PreviewImage = (std::time::Instant, u32, u32, Arc<[u8]>);

/// One recording can supply one local preview. The encoder never waits for the UI.
#[derive(Clone, Debug)]
pub(crate) struct PreviewSender(Arc<SyncSender<PreviewImage>>);
impl PartialEq for PreviewSender {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for PreviewSender {}
impl PreviewSender {
    pub(crate) fn new(tx: SyncSender<PreviewImage>) -> Self {
        Self(Arc::new(tx))
    }
    #[cfg(windows)]
    pub(crate) fn offer(&self, mode: CameraMode, bytes: &Arc<[u8]>) {
        let _ = self.0.try_send((
            std::time::Instant::now(),
            mode.width,
            mode.height,
            Arc::clone(bytes),
        ));
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(transparent)]
pub(crate) struct SourceKey([u8; 16]);

impl std::fmt::Debug for SourceKey {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("SourceKey(..)")
    }
}

impl SourceKey {
    pub(crate) fn fresh() -> Option<Self> {
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes).ok()?;
        Some(Self(bytes))
    }

    pub(crate) fn text(self) -> String {
        format!("{:032x}", u128::from_be_bytes(self.0))
    }

    pub(crate) fn parse(text: &str) -> Option<Self> {
        if text.len() != 32
            || !text
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
        {
            return None;
        }
        Some(Self(u128::from_str_radix(text, 16).ok()?.to_be_bytes()))
    }

    pub(crate) fn operation(self) -> String {
        format!("ds1.{}", self.text())
    }

    pub(crate) fn recording(self) -> String {
        derived_media_id("recording", &self.operation())
    }

    pub(crate) fn job(self) -> String {
        derived_media_id("asset", &self.operation())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum SourceRole {
    Screen,
    Region,
    Window,
    Camera,
}

impl SourceRole {
    const fn primary(mode: &VideoMode) -> Self {
        match mode {
            VideoMode::Screen => Self::Screen,
            VideoMode::Region => Self::Region,
            VideoMode::ActiveWindow => Self::Window,
        }
    }

    pub(crate) const fn suffix(self) -> &'static str {
        match self {
            Self::Window => "window",
            Self::Camera => "camera",
            Self::Region => "region",
            Self::Screen => "screen",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Member {
    pub(crate) key: SourceKey,
    pub(crate) role: SourceRole,
}

impl Member {
    fn new(role: SourceRole) -> Option<Self> {
        Some(Self {
            key: SourceKey::fresh()?,
            role,
        })
    }

    pub(crate) fn filename(self, primary: SourceKey, index: usize) -> String {
        format!(
            "sniptale-{}-{}-{}.mp4",
            primary.text(),
            index + 1,
            self.role.suffix()
        )
    }

    pub(crate) fn local_route(self) -> DeliveryRoute {
        DeliveryRoute::DesktopDelivery {
            asset_job_id: self.key.job(),
            target_id: None,
            ask_after_capture: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct CameraMode {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) fps: u16,
}

impl CameraMode {
    /// Prefer a 720p30 webcam. Keep geometry and rate from one reported native type.
    pub(crate) fn preferred(modes: impl Iterator<Item = Self>) -> Option<Self> {
        modes.filter(|m| m.valid()).min_by_key(|m| {
            let pixels = m.width * m.height;
            (
                m.fps.abs_diff(30),
                pixels.abs_diff(1280 * 720),
                m.width,
                m.height,
            )
        })
    }

    pub(crate) const fn valid(self) -> bool {
        self.width >= 2
            && self.width <= 1920
            && self.width.is_multiple_of(2)
            && self.height >= 2
            && self.height <= 1080
            && self.height.is_multiple_of(2)
            && matches!(self.fps, 24 | 30 | 60)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct CameraInput {
    pub(crate) key: [u8; 32],
    pub(crate) mode: Option<CameraMode>,
    pub(crate) preview: bool,
}

impl std::fmt::Debug for CameraInput {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("CameraInput")
            .field("mode", &self.mode)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ExtraInput {
    Window(WindowBinding),
    Camera(CameraInput),
}

impl ExtraInput {
    const fn role(&self) -> SourceRole {
        match self {
            Self::Window(_) => SourceRole::Window,
            Self::Camera(_) => SourceRole::Camera,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SourceSet {
    primary: Member,
    destination: Option<[u8; 32]>,
    pub(crate) ask: bool,
    pub(crate) preview: Option<PreviewSender>,
    additional: Vec<(Member, ExtraInput)>,
}

impl SourceSet {
    pub(crate) fn new(mode: &VideoMode, additional: Vec<ExtraInput>) -> Option<Self> {
        if !(1..MAX_SOURCES).contains(&additional.len()) {
            return None;
        }
        Some(Self {
            destination: None,
            ask: false,
            preview: None,
            primary: Member::new(SourceRole::primary(mode))?,
            additional: additional
                .into_iter()
                .map(|input| Some((Member::new(input.role())?, input)))
                .collect::<Option<_>>()?,
        })
    }

    pub(crate) fn bind_destination(&mut self, expected: [u8; 32]) -> bool {
        if self.destination.is_some() {
            return false;
        }
        self.destination = Some(expected);
        true
    }

    pub(crate) const fn destination(&self) -> Option<[u8; 32]> {
        self.destination
    }

    pub(crate) const fn primary(&self) -> Member {
        self.primary
    }

    pub(crate) fn members(&self) -> impl Iterator<Item = Member> + '_ {
        std::iter::once(self.primary).chain(self.additional.iter().map(|(item, _)| *item))
    }

    pub(crate) fn additional(&self) -> &[(Member, ExtraInput)] {
        &self.additional
    }

    pub(crate) fn valid_for(&self, request: &RecordingStartRequest) -> bool {
        if self.destination.is_none()
            || !matches!(request.authority, OperationAuthority::Manual { .. })
            || request.delivery_session.controller_lease_id.is_some()
            || request.operation_id != self.primary.key.operation()
            || self.primary.role != SourceRole::primary(&request.source.mode)
            || request.delivery_route != self.primary.local_route()
            || !(1..MAX_SOURCES).contains(&self.additional.len())
        {
            return false;
        }
        let mut seen = vec![self.primary.key];
        let mut windows = request
            .window
            .iter()
            .map(WindowBinding::key)
            .collect::<Vec<_>>();
        let mut cameras = Vec::new();
        let mut count = 0;
        for (member, input) in &self.additional {
            if member.role != input.role() || seen.contains(&member.key) {
                return false;
            }
            seen.push(member.key);
            match input {
                ExtraInput::Window(window) => {
                    if request.window.is_none()
                        || self.primary.role != SourceRole::Window
                        || !cameras.is_empty()
                        || windows.contains(&window.key())
                    {
                        return false;
                    }
                    windows.push(window.key());
                }
                ExtraInput::Camera(camera) => {
                    if cameras.contains(&camera.key)
                        || camera.mode.is_some_and(|mode| !mode.valid())
                    {
                        return false;
                    }
                    count += usize::from(camera.preview);
                    cameras.push(camera.key);
                }
            }
        }
        count == usize::from(self.preview.is_some())
    }
}
