#![cfg(windows)]

use super::super::{
    super::{
        coordinates::PhysicalRect,
        screenshot::{ScreenshotCaptureError, region::SelectedRegion},
    },
    OverlayCancelReason, OverlayEvent, OverlayOutcome, RegionOverlayState,
    preview::Preview,
};

const MIN_SELECTION_SIZE_PX: u32 = 4;

pub(super) struct OverlayWindowState {
    preview: Preview,
    state: RegionOverlayState,
    outcome: Option<OverlayOutcome>,
}

impl OverlayWindowState {
    pub(super) const fn new(preview: Preview) -> Self {
        Self {
            preview,
            state: RegionOverlayState::new(MIN_SELECTION_SIZE_PX),
            outcome: None,
        }
    }

    pub(super) const fn bounds(&self) -> PhysicalRect {
        self.preview.bounds()
    }

    pub(super) const fn has_outcome(&self) -> bool {
        self.outcome.is_some()
    }

    pub(super) fn into_result(self) -> Result<SelectedRegion, ScreenshotCaptureError> {
        match self.outcome {
            Some(OverlayOutcome::Confirmed(bounds)) if self.bounds().contains_rect(bounds) => {
                Ok(SelectedRegion {
                    frozen: self.preview.into_frame(),
                    bounds,
                })
            }
            Some(OverlayOutcome::Cancelled(OverlayCancelReason::UserCancelled)) | None => {
                Err(ScreenshotCaptureError::RegionSelectionCancelled)
            }
            Some(OverlayOutcome::Cancelled(_)) => Err(ScreenshotCaptureError::CaptureUnavailable),
            Some(
                OverlayOutcome::InvalidSelection
                | OverlayOutcome::Pending
                | OverlayOutcome::Confirmed(_),
            ) => Err(ScreenshotCaptureError::InvalidSelection),
        }
    }

    pub(super) fn apply(&mut self, event: OverlayEvent) {
        if self.has_outcome() {
            return;
        }
        let outcome = self.state.apply(event);
        if !matches!(outcome, OverlayOutcome::Pending) {
            self.outcome = Some(outcome);
        }
    }

    pub(super) fn drag(&mut self, event: OverlayEvent) -> Option<PhysicalRect> {
        let before = self.state.preview_rect();
        self.apply(event);
        let after = self.state.preview_rect();
        if before == after {
            return None;
        }
        match (before, after) {
            (Some(old), Some(new)) => old.union(new).ok(),
            (old, new) => old.or(new),
        }
    }

    pub(super) fn pixels(&mut self) -> Result<&[u8], ScreenshotCaptureError> {
        self.preview.render(self.state.preview_rect())
    }
}
