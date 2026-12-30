//! Apply native bounds for the capture panel and screenshot result.

#![allow(unsafe_code)]

use super::super::{model::DesktopError, panel_frame::PanelPlacement};
use windows::Win32::{
    Foundation::RECT,
    Graphics::Gdi::{
        CreateRectRgn, DeleteObject, GetWindowRgnBox, HRGN, SIMPLEREGION, SetWindowRgn,
    },
    UI::WindowsAndMessaging::{SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos},
};

struct Region(Option<HRGN>);

impl Drop for Region {
    fn drop(&mut self) {
        if let Some(region) = self.0 {
            // SAFETY: this region is valid and Windows did not take ownership.
            let _ = unsafe { DeleteObject(region.into()) };
        }
    }
}

pub(super) fn apply(
    window: &tauri::WebviewWindow,
    frame: PanelPlacement,
) -> Result<(), DesktopError> {
    on_ui_thread(window, move |panel| set_visible_area(panel, frame))
}

pub(super) fn place_result(
    window: &tauri::WebviewWindow,
    origin: tauri::PhysicalPosition<i32>,
    size: tauri::PhysicalSize<i32>,
) -> Result<(), DesktopError> {
    if window.label() != "capture-result" || size.width <= 0 || size.height <= 0 {
        return Err(DesktopError::InvalidLayout);
    }
    on_ui_thread(window, move |result| {
        let owner = result.hwnd().map_err(|_| DesktopError::Unavailable)?;
        // SAFETY: the authorized result owns the HWND on this thread. Apply
        // both dimensions and the origin in one call, without activation or
        // a stacking change. No lock or handle survives the synchronous call.
        unsafe {
            SetWindowPos(
                owner,
                None,
                origin.x,
                origin.y,
                size.width,
                size.height,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )
        }
        .map_err(|_| DesktopError::Unavailable)
    })
}

fn on_ui_thread(
    window: &tauri::WebviewWindow,
    update: impl FnOnce(&tauri::WebviewWindow) -> Result<(), DesktopError> + Send + 'static,
) -> Result<(), DesktopError> {
    let owner = window.clone();
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    window
        .run_on_main_thread(move || {
            let _ = sender.send(update(&owner));
        })
        .map_err(|_| DesktopError::Unavailable)?;
    // Callers run in blocking workers. No window handle leaves the UI thread.
    receiver.recv().map_err(|_| DesktopError::Unavailable)?
}

fn set_visible_area(
    window: &tauri::WebviewWindow,
    frame: PanelPlacement,
) -> Result<(), DesktopError> {
    let owner = window.hwnd().map_err(|_| DesktopError::Unavailable)?;
    let top = tauri::PhysicalPosition::new(0.0, frame.clip_top).cast::<i32>();
    let end = tauri::PhysicalPosition::new(frame.width, frame.clip_bottom).cast::<i32>();
    let mut current = RECT::default();
    // SAFETY: the panel owns this HWND on the UI thread. The writable RECT
    // lives through the call. Only a single matching rectangle can be reused.
    if unsafe { GetWindowRgnBox(owner, &raw mut current) } == SIMPLEREGION
        && (current.left, current.top, current.right, current.bottom) == (0, top.y, end.x, end.y)
    {
        return Ok(());
    }
    // SAFETY: the placement bounds the integer rectangle to the local work area.
    let handle = unsafe { CreateRectRgn(0, top.y, end.x, end.y) };
    if handle.is_invalid() {
        return Err(DesktopError::Unavailable);
    }
    let mut region = Region(Some(handle));
    // SAFETY: the authorized panel owns this HWND on the current thread. The region
    // remains live through synchronous window messages. No lock is held here.
    if unsafe { SetWindowRgn(owner, Some(handle), true) } == 0 {
        return Err(DesktopError::Unavailable);
    }
    // Windows releases the region on replacement or window destruction.
    region.0 = None;
    Ok(())
}
