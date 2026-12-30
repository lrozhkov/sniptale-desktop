//! Win32 region selection overlay adapter.
#![cfg(windows)]
#![allow(unsafe_code)]

mod creation;
mod lifetime;
mod service;
mod state;
mod values;

use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::Dwm::DwmFlush,
    Graphics::Gdi::{
        BITMAPINFO, BITMAPINFOHEADER, BeginPaint, DIB_RGB_COLORS, EndPaint, HDC, InvalidateRect,
        PAINTSTRUCT, SRCCOPY, StretchDIBits,
    },
    UI::{
        Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture, VK_ESCAPE},
        WindowsAndMessaging::{
            CREATESTRUCTW, DefWindowProcW, DispatchMessageW, GWLP_USERDATA, GetMessageW,
            GetSystemMetrics, GetWindowLongPtrW, MSG, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
            SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_HIDE, SetWindowLongPtrW, ShowWindow,
            TranslateMessage, WM_CANCELMODE, WM_CAPTURECHANGED, WM_CLOSE, WM_DISPLAYCHANGE,
            WM_ERASEBKGND, WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
            WM_NCCREATE, WM_NCDESTROY, WM_PAINT, WM_RBUTTONDOWN,
        },
    },
};

use super::{
    super::{
        ScreenshotCaptureRequest,
        coordinates::PhysicalRect,
        screenshot::{
            ScreenshotCaptureError,
            region::{ScreenshotRegionSelector, SelectedRegion},
        },
    },
    OverlayEvent,
};
use state::OverlayWindowState;
use values::mouse_point;

const OVERLAY_CLASS_NAME: &str = "SniptaleRegionOverlay";

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct WindowsRegionSelector;

pub(crate) fn choose_recording_region()
-> Result<crate::protocol::recording::NativeRecordingRegion, ScreenshotCaptureError> {
    let region = service::select_region(false)?.bounds;
    Ok(crate::protocol::recording::NativeRecordingRegion {
        x: region.x,
        y: region.y,
        width: region.width,
        height: region.height,
    })
}

impl ScreenshotRegionSelector for WindowsRegionSelector {
    fn select_region(
        &mut self,
        request: &ScreenshotCaptureRequest,
    ) -> Result<SelectedRegion, ScreenshotCaptureError> {
        service::select_region(request.include_cursor)
    }
}

pub(super) struct WindowsRegionOverlay {
    window: HWND,
    state: Option<Box<OverlayWindowState>>,
}

impl WindowsRegionOverlay {
    fn run_message_loop(&mut self) -> Result<(), ScreenshotCaptureError> {
        while !self
            .state
            .as_deref()
            .ok_or(ScreenshotCaptureError::CaptureUnavailable)?
            .has_outcome()
        {
            let mut message = MSG::default();
            // SAFETY: this modal loop runs on the current thread and dispatches messages for the
            // overlay window owned by this adapter; MSG storage lives for each call.
            let result = unsafe { GetMessageW(&raw mut message, Some(self.window), 0, 0) };
            if result.0 == -1 {
                return Err(ScreenshotCaptureError::CaptureUnavailable);
            }
            if result.0 == 0 {
                break;
            }
            // SAFETY: message was produced by GetMessageW for this thread and is dispatched
            // synchronously to the overlay window procedure.
            unsafe {
                let _ = TranslateMessage(&raw const message);
                DispatchMessageW(&raw const message);
            }
        }
        Ok(())
    }

    pub(super) fn dismiss_and_flush(&self) -> Result<(), ScreenshotCaptureError> {
        // SAFETY: hiding the adapter-owned HWND is synchronous. DwmFlush then waits until the
        // compositor has observed the dismissal so neither the overlay nor its selection frame can
        // leak into the WGC frame captured immediately after this method returns.
        unsafe {
            let _ = ShowWindow(self.window, SW_HIDE);
            DwmFlush()
        }
        .map_err(|_| ScreenshotCaptureError::CaptureUnavailable)
    }
}

pub(super) fn virtual_desktop_bounds() -> Result<PhysicalRect, ScreenshotCaptureError> {
    // SAFETY: GetSystemMetrics reads process-independent desktop metrics and does not retain state.
    let x = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
    let y = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
    let width = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
    let height = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
    let width = u32::try_from(width).map_err(|_| ScreenshotCaptureError::CaptureUnavailable)?;
    let height = u32::try_from(height).map_err(|_| ScreenshotCaptureError::CaptureUnavailable)?;
    PhysicalRect::new(x, y, width, height).map_err(|_| ScreenshotCaptureError::CaptureUnavailable)
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NCCREATE {
        // SAFETY: lparam for WM_NCCREATE points to CREATESTRUCTW supplied by CreateWindowExW; the
        // lpCreateParams value is the OverlayWindowState pointer passed by this adapter.
        let create = unsafe { &*(lparam.0 as *const CREATESTRUCTW) };
        let state = create.lpCreateParams;
        // SAFETY: stores the non-owning state pointer in the HWND for later messages. The owner is
        // the adapter-owned box, which remains stable until after this HWND is destroyed.
        unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, state as isize) };
        return LRESULT(1);
    }

    if message == WM_NCDESTROY {
        // SAFETY: WM_NCDESTROY is the terminal HWND lifetime message. Clear the non-owning pointer
        // before delegating so no later/default-procedure work can observe borrowed state.
        unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, 0) };
        return unsafe { DefWindowProcW(window, message, wparam, lparam) };
    }

    // SAFETY: reads the non-owning state pointer previously installed during WM_NCCREATE.
    let state = unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) };
    if state != 0 {
        let state = state as *mut OverlayWindowState;
        // SAFETY: this thread owns the box until after callback detachment. Keep
        // all state borrows separate from calls that dispatch nested messages.
        unsafe {
            match message {
                WM_LBUTTONDOWN | WM_MOUSEMOVE => {
                    let bounds = (*state).bounds();
                    let point = mouse_point(bounds, lparam);
                    let event = if message == WM_LBUTTONDOWN {
                        SetCapture(window);
                        if GetCapture() != window {
                            (*state).apply(OverlayEvent::Shutdown);
                            return LRESULT(0);
                        }
                        OverlayEvent::DragStart(point)
                    } else {
                        OverlayEvent::DragMove(point)
                    };
                    if let Some(area) = (*state).drag(event)
                        && !invalidate_overlay(window, bounds, area)
                    {
                        (*state).apply(OverlayEvent::Shutdown);
                    }
                    return LRESULT(0);
                }
                WM_LBUTTONUP => {
                    let point = mouse_point((*state).bounds(), lparam);
                    (*state).apply(OverlayEvent::DragMove(point));
                    (*state).apply(OverlayEvent::Confirm);
                    if GetCapture() == window {
                        let _ = ReleaseCapture();
                    }
                    return LRESULT(0);
                }
                WM_KEYDOWN if wparam.0 == usize::from(VK_ESCAPE.0) => {
                    (*state).apply(OverlayEvent::Cancel);
                    return LRESULT(0);
                }
                WM_KILLFOCUS | WM_CAPTURECHANGED | WM_CANCELMODE | WM_CLOSE | WM_RBUTTONDOWN => {
                    (*state).apply(OverlayEvent::Cancel);
                    return LRESULT(0);
                }
                WM_DISPLAYCHANGE => {
                    (*state).apply(OverlayEvent::DisplayChanged);
                    return LRESULT(0);
                }
                WM_ERASEBKGND => return LRESULT(1),
                WM_PAINT => {
                    let mut paint = PAINTSTRUCT::default();
                    let dc = BeginPaint(window, &raw mut paint);
                    let painted = !dc.is_invalid() && paint_overlay(dc, &mut *state);
                    let completed = EndPaint(window, &raw const paint).as_bool();
                    if !painted || !completed {
                        (*state).apply(OverlayEvent::Shutdown);
                    }
                    return LRESULT(0);
                }
                _ => {}
            }
        }
    }

    // SAFETY: unhandled messages retain standard Win32 behavior.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

fn invalidate_overlay(window: HWND, bounds: PhysicalRect, area: PhysicalRect) -> bool {
    if !bounds.contains_rect(area) {
        return false;
    }
    let left = area.x - bounds.x;
    let top = area.y - bounds.y;
    let dirty = RECT {
        left,
        top,
        right: left + area.width.cast_signed(),
        bottom: top + area.height.cast_signed(),
    };
    // SAFETY: the owner HWND is live. Win32 copies the rectangle; no erase
    // occurs between presenting the previous and the next complete surface.
    unsafe { InvalidateRect(Some(window), Some(&raw const dirty), false).as_bool() }
}

fn paint_overlay(dc: HDC, state: &mut OverlayWindowState) -> bool {
    let bounds = state.bounds();
    let (width, height) = (bounds.width.cast_signed(), bounds.height.cast_signed());
    let Ok(pixels) = state.pixels() else {
        return false;
    };
    let Ok(size) = u32::try_from(std::mem::size_of::<BITMAPINFOHEADER>()) else {
        return false;
    };
    let bitmap = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: the paint DC clips to the accumulated invalid region. Preview
    // owns width * height * 4 initialized bytes for this synchronous GDI copy.
    unsafe {
        StretchDIBits(
            dc,
            0,
            0,
            width,
            height,
            0,
            0,
            width,
            height,
            Some(pixels.as_ptr().cast()),
            &raw const bitmap,
            DIB_RGB_COLORS,
            SRCCOPY,
        ) > 0
    }
}
