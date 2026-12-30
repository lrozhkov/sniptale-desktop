//! Resolve choices stored in the Manual session. UI strings cannot open sources.
use super::{ResidentDesktopBackend, session::Frame};
use crate::{
    capture::{WindowBinding, WindowPreset},
    recording::source_set::{CameraInput, CameraMode, ExtraInput},
    tray::desktop::model::{
        AdditionalSource, CameraChoice, CameraFormat, CapturePhase, CaptureTarget, DesktopBackend,
        DesktopError as Error, SessionSources, SessionWindow, VideoSession, WindowMode, WindowSize,
    },
};

use super::super::dispatch::BoundSources;

impl ResidentDesktopBackend {
    pub(super) fn camera_choices(&self, device: Option<[u8; 32]>) -> Result<(), Error> {
        let view = self.snapshot()?;
        if view.setup.is_none() || !super::capabilities::ready(&view.capabilities.video) {
            return Err(Error::Unavailable);
        }
        if !matches!(
            view.phase,
            CapturePhase::Idle | CapturePhase::Complete | CapturePhase::Failed
        ) {
            return Err(Error::RecordingBusy);
        }
        let lock = || self.frame.lock().map_err(|_| Error::Unavailable);
        if let Some(key) = device {
            // The formats command deliberately opens a previously listed camera.
            if lock()?.camera(key).is_none() {
                return Err(Error::CameraUnavailable);
            }
            let modes = formats(key)?;
            let mut frame = lock()?;
            let entry = frame
                .cameras
                .iter_mut()
                .flatten()
                .find(|item| item.key == key)
                .ok_or(Error::CameraUnavailable)?;
            entry.formats = Some(modes);
        } else {
            // Passive enumeration must not activate a device.
            let mut choices = enumerate()?;
            let mut frame = lock()?;
            for entry in &mut choices {
                if let Some(previous) = frame.camera(entry.key) {
                    entry.formats.clone_from(&previous.formats);
                }
            }
            frame.cameras = Some(choices);
        }
        Ok(())
    }
}

#[cfg(windows)]
fn enumerate() -> Result<Vec<CameraChoice>, Error> {
    crate::recording::camera_devices()
        .map(|list| {
            list.into_iter()
                .map(|(key, label)| CameraChoice {
                    key,
                    label,
                    formats: None,
                })
                .collect()
        })
        .map_err(|_| Error::CameraUnavailable)
}

#[cfg(windows)]
fn formats(key: [u8; 32]) -> Result<Vec<CameraFormat>, Error> {
    crate::recording::camera_formats(&key)
        .map(|list| {
            list.into_iter()
                .map(|item| CameraFormat {
                    width: item.width,
                    height: item.height,
                    fps: item.fps,
                })
                .collect()
        })
        .map_err(|_| Error::CameraUnavailable)
}

#[cfg(not(windows))]
fn enumerate() -> Result<Vec<CameraChoice>, Error> {
    Err(Error::CameraUnavailable)
}
#[cfg(not(windows))]
fn formats(_key: [u8; 32]) -> Result<Vec<CameraFormat>, Error> {
    Err(Error::CameraUnavailable)
}

impl Frame {
    fn camera(&self, key: [u8; 32]) -> Option<&CameraChoice> {
        self.cameras.as_ref()?.iter().find(|entry| entry.key == key)
    }

    pub(super) fn pinned(&self) -> impl Iterator<Item = &WindowBinding> {
        self.selected.iter().chain(&self.extra_windows)
    }

    fn bind(&self, selection: SessionWindow) -> Result<WindowBinding, Error> {
        let preset = match selection.size {
            WindowSize::Mode(WindowMode::Current) => WindowPreset::Current,
            WindowSize::Mode(WindowMode::Maximized) => WindowPreset::Maximized,
            WindowSize::Exact { width, height } => WindowPreset::Exact(width, height),
        };
        self.pinned()
            .chain(&self.windows)
            .find(|item| item.key() == selection.key)
            .and_then(|item| item.choose(preset))
            .ok_or(Error::WindowLost)
    }

    pub(super) fn choose(
        &mut self,
        video: &VideoSession,
        prior: &VideoSession,
    ) -> Result<(), Error> {
        if video.window == prior.window && video.additional == prior.additional {
            return Ok(());
        }
        let mut extra = Vec::new();
        // Removing a missing source must also work if another source went away.
        // Recheck every retained binding at start, never select a replacement.
        let kept = |candidate: &AdditionalSource| {
            prior
                .additional
                .iter()
                .flat_map(SessionSources::iter)
                .any(|entry| entry == candidate)
        };
        for entry in video.additional.iter().flat_map(SessionSources::iter) {
            match *entry {
                AdditionalSource::Window { selection } => {
                    if video
                        .window
                        .is_none_or(|primary| primary.key == selection.key)
                    {
                        return Err(Error::Rejected);
                    }
                    if kept(entry) {
                        let pinned = self
                            .extra_windows
                            .iter()
                            .find(|win| win.key() == selection.key)
                            .ok_or(Error::WindowLost)?;
                        extra.push(pinned.clone());
                    } else {
                        extra.push(self.bind(selection)?);
                    }
                }
                AdditionalSource::Camera { key, mode, .. } => {
                    if kept(entry) {
                        continue;
                    }
                    let choice = self.camera(key).ok_or(Error::CameraUnavailable)?;
                    if let Some(mode) = mode
                        && choice
                            .formats
                            .as_ref()
                            .is_none_or(|list| !list.contains(&mode))
                    {
                        return Err(Error::CameraUnavailable);
                    }
                }
            }
        }
        if video.window != prior.window {
            self.selected = video
                .window
                .map(|selection| self.bind(selection))
                .transpose()?;
        }
        self.extra_windows = extra;
        Ok(())
    }

    pub(super) fn resolve(
        &self,
        target: CaptureTarget,
        video: &VideoSession,
    ) -> Result<Option<BoundSources>, Error> {
        if video.window.is_none() && video.additional.is_none() {
            return Ok(None);
        }
        if target != CaptureTarget::Window && video.window.is_some() {
            return Err(Error::Rejected);
        }
        let select = |s: SessionWindow| {
            self.pinned()
                .find(|w| w.key() == s.key)
                .filter(|window| WindowBinding::available(window))
                .cloned()
                .ok_or(Error::WindowLost)
        };
        let primary = video.window.map(select).transpose()?;
        let mut extra = Vec::new();
        for entry in video.additional.iter().flat_map(SessionSources::iter) {
            extra.push(match *entry {
                AdditionalSource::Window { selection } => ExtraInput::Window(select(selection)?),
                AdditionalSource::Camera { key, mode, preview } => {
                    ExtraInput::Camera(CameraInput {
                        key,
                        mode: mode.map(|value| CameraMode {
                            width: value.width,
                            height: value.height,
                            fps: value.fps,
                        }),
                        preview,
                    })
                }
            });
        }
        Ok(Some(BoundSources { primary, extra }))
    }
}
