#![cfg(windows)]

use super::{WindowsRegionOverlay, virtual_desktop_bounds};
use crate::capture::{
    screenshot::{ScreenshotCaptureError, region::SelectedRegion},
    wgc::WindowsWgcFrameProvider,
};

pub(super) fn select_region(
    include_cursor: bool,
) -> Result<SelectedRegion, ScreenshotCaptureError> {
    let bounds = virtual_desktop_bounds()?;
    // Mouse messages use signed 16-bit client coordinates.
    if bounds.width > 32768 || bounds.height > 32768 {
        return Err(ScreenshotCaptureError::CaptureUnavailable);
    }
    let frozen = WindowsWgcFrameProvider::freeze_desktop(include_cursor)?;
    if frozen.bounds != bounds || virtual_desktop_bounds()? != bounds {
        return Err(ScreenshotCaptureError::CaptureUnavailable);
    }
    let mut overlay = WindowsRegionOverlay::create(frozen)?;
    overlay.run_message_loop()?;
    overlay.dismiss_and_flush()?;
    let state = overlay.close()?;
    (*state).into_result()
}
