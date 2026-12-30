//! Region selection request seam.

use super::super::coordinates::PhysicalRect;
use super::{CapturedScreenshotFrame, ScreenshotCaptureError, ScreenshotCaptureRequest};

pub(crate) struct SelectedRegion {
    pub(crate) frozen: CapturedScreenshotFrame,
    pub(crate) bounds: PhysicalRect,
}

pub(crate) trait ScreenshotRegionSelector {
    fn select_region(
        &mut self,
        request: &ScreenshotCaptureRequest,
    ) -> Result<SelectedRegion, ScreenshotCaptureError>;
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct UnsupportedRegionSelector;

impl ScreenshotRegionSelector for UnsupportedRegionSelector {
    fn select_region(
        &mut self,
        _request: &ScreenshotCaptureRequest,
    ) -> Result<SelectedRegion, ScreenshotCaptureError> {
        Err(ScreenshotCaptureError::UnsupportedMode)
    }
}
