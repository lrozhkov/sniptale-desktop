//! Temporary, user-requested placement of a single identified recording window.
#![allow(unsafe_code)]

use super::{
    PhysicalRect, ScreenshotCaptureError as Error, desktop::WindowFacts, selection::PinnedWindow,
};
use crate::capture::wgc::{WindowPreset, window::placement_for_frame};
use std::sync::Arc;
use windows::Win32::{
    Graphics::Dwm::DwmFlush,
    UI::WindowsAndMessaging::{
        GetWindowPlacement, SW_SHOWMAXIMIZED, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOOWNERZORDER,
        SWP_NOZORDER, SetWindowPlacement, SetWindowPos, WINDOWPLACEMENT,
    },
};

/// Use placement coordinates only with the placement API. WGC uses physical screen coordinates.
pub(super) struct Restore {
    pin: Arc<PinnedWindow>,
    original: WINDOWPLACEMENT,
    applied: Option<(PhysicalRect, bool)>,
}

impl Restore {
    pub(super) fn apply(
        pin: &Arc<PinnedWindow>,
        preset: WindowPreset,
    ) -> Result<Option<Self>, Error> {
        let facts = pin.facts().ok_or(Error::CaptureUnavailable)?;
        if !preset.supported(facts.resizable, facts.maximizable) {
            return Err(Error::UnsupportedMode);
        }
        if preset.matches(facts.visible, facts.maximized) {
            return Ok(None);
        }
        let mut original = WINDOWPLACEMENT {
            length: u32::try_from(size_of::<WINDOWPLACEMENT>()).map_err(|_| Error::InvalidFrame)?,
            ..WINDOWPLACEMENT::default()
        };
        // SAFETY: the pin validated the window and original is a writable, length-tagged buffer.
        unsafe { GetWindowPlacement(pin.target.handle(), &raw mut original) }
            .map_err(|_| Error::CaptureUnavailable)?;
        let mut guard = Self {
            pin: Arc::clone(pin),
            original,
            applied: None,
        };
        match preset {
            WindowPreset::Current => return Ok(None),
            WindowPreset::Maximized => {
                let mut next = original;
                next.showCmd = SW_SHOWMAXIMIZED.0.cast_unsigned();
                guard.set_state(&next)?;
            }
            WindowPreset::Exact(width, height) => {
                if facts.maximized {
                    let mut normal = original;
                    normal.showCmd = SW_SHOWNOACTIVATE.0.cast_unsigned();
                    guard.set_state(&normal)?;
                }
                let current = pin.facts().ok_or(Error::CaptureUnavailable)?;
                let bounds = placement_for_frame(
                    current.bounds,
                    current.visible,
                    facts.desktop,
                    width,
                    height,
                )
                .ok_or(Error::UnsupportedMode)?;
                guard.set_bounds(bounds)?;
            }
        }
        // SAFETY: this parameterless call waits for the compositor to present the new placement.
        unsafe { DwmFlush() }.map_err(|_| Error::CaptureUnavailable)?;
        let after = pin.facts().ok_or(Error::CaptureUnavailable)?;
        if !guard.unchanged(after) || !preset.matches(after.visible, after.maximized) {
            return Err(Error::InvalidFrame);
        }
        Ok(Some(guard))
    }

    fn set_state(&mut self, placement: &WINDOWPLACEMENT) -> Result<(), Error> {
        self.pin.facts().ok_or(Error::CaptureUnavailable)?;
        // SAFETY: the selected window still exists. The placement is a copy from this window.
        unsafe { SetWindowPlacement(self.pin.target.handle(), placement) }
            .map_err(|_| Error::CaptureUnavailable)?;
        self.remember()
    }

    fn set_bounds(&mut self, bounds: PhysicalRect) -> Result<(), Error> {
        self.pin.facts().ok_or(Error::CaptureUnavailable)?;
        let width = i32::try_from(bounds.width).map_err(|_| Error::InvalidFrame)?;
        let height = i32::try_from(bounds.height).map_err(|_| Error::InvalidFrame)?;
        // SAFETY: the live selected window receives bounded physical coordinates and no new owner.
        unsafe {
            SetWindowPos(
                self.pin.target.handle(),
                None,
                bounds.x,
                bounds.y,
                width,
                height,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOZORDER,
            )
        }
        .map_err(|_| Error::CaptureUnavailable)?;
        self.remember()
    }

    fn remember(&mut self) -> Result<(), Error> {
        let after = self.pin.facts().ok_or(Error::CaptureUnavailable)?;
        self.applied = Some((after.bounds, after.maximized));
        Ok(())
    }

    fn unchanged(&self, facts: WindowFacts) -> bool {
        self.applied == Some((facts.bounds, facts.maximized))
    }
}

impl Drop for Restore {
    fn drop(&mut self) {
        if let Some(current) = self.pin.facts()
            && self.unchanged(current)
        {
            // SAFETY: restore only to the same live target if it still has our applied geometry.
            if unsafe { SetWindowPlacement(self.pin.target.handle(), &raw const self.original) }
                .is_err()
            {
                tracing::warn!(target: "sniptale_native_agent::recording", "window placement restore failed");
            }
        }
    }
}
