//! This window must stay hidden until Windows confirms capture exclusion.
#![allow(unsafe_code)]
use super::{super::source::PreviewFrames, TrayRuntimeError};
use std::{
    sync::mpsc::TryRecvError,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, RECT},
        Graphics::Gdi::{
            BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, GetDC, ReleaseDC, SRCCOPY, StretchDIBits,
        },
        UI::{
            HiDpi::GetDpiForSystem,
            WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, GetWindowDisplayAffinity, HWND_TOPMOST, LWA_ALPHA,
                SPI_GETWORKAREA, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetLayeredWindowAttributes,
                SetWindowDisplayAffinity, SetWindowPos, ShowWindow, SystemParametersInfoW,
                WDA_EXCLUDEFROMCAPTURE, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
                WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
            },
        },
    },
    core::w,
};

/// Stale frames are less useful than hiding the preview during a driver stall.
const STALE: Duration = Duration::from_millis(500);

#[derive(Debug)]
pub(super) struct Preview {
    handle: HWND,
    rx: PreviewFrames,
    shown: Option<Instant>,
    size: Option<(i32, i32)>,
}

impl Drop for Preview {
    fn drop(&mut self) {
        // SAFETY: this tray thread owns the unshared top-level window.
        unsafe {
            let _ = DestroyWindow(self.handle);
        }
    }
}

impl Preview {
    pub(super) fn open(rx: PreviewFrames) -> Result<Self, TrayRuntimeError> {
        let failure = TrayRuntimeError::RenderFailed;
        // SAFETY: standard class with no user data. No activation or input and no
        // WS_VISIBLE flag. Do not present even an empty window before exclusion.
        let handle = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TOPMOST
                    | WS_EX_NOACTIVATE
                    | WS_EX_TOOLWINDOW
                    | WS_EX_TRANSPARENT,
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )
        }
        .map_err(|_| failure)?;
        let view = Self {
            handle,
            rx,
            shown: None,
            size: None,
        };
        // SAFETY: the owner above keeps this hidden HWND alive through both calls.
        unsafe {
            SetLayeredWindowAttributes(handle, COLORREF(0), 255, LWA_ALPHA).map_err(|_| failure)?;
            SetWindowDisplayAffinity(handle, WDA_EXCLUDEFROMCAPTURE).map_err(|_| failure)?;
        }
        if !view.excluded() {
            return Err(failure);
        }
        Ok(view)
    }

    fn excluded(&self) -> bool {
        let mut flags = 0;
        // SAFETY: flags is valid writable memory. Only the exact exclusion is usable.
        unsafe { GetWindowDisplayAffinity(self.handle, &raw mut flags) }.is_ok()
            && flags == WDA_EXCLUDEFROMCAPTURE.0
    }

    fn hide(&mut self) {
        if self.shown.take().is_some() {
            // SAFETY: this is the same owner-thread window as in open.
            unsafe {
                let _ = ShowWindow(self.handle, SW_HIDE);
            }
        }
    }

    pub(super) fn tick(&mut self, active: bool) -> bool {
        let item = self.rx.try_recv();
        if !active || self.shown.is_some_and(|at| at.elapsed() > STALE) {
            self.hide();
        }
        if self.shown.is_some() && !self.excluded() {
            self.hide();
            return false;
        }
        match item {
            Err(TryRecvError::Disconnected) => false,
            Ok((sent, width, height, pixels)) if active && sent.elapsed() <= STALE => {
                if !self.draw(width, height, &pixels) {
                    self.hide();
                    return false;
                }
                self.shown = Some(sent);
                true
            }
            _ => true,
        }
    }

    fn place(&mut self, width: i32, height: i32) -> Option<(i32, i32)> {
        if let Some(size) = self.size {
            return Some(size);
        }
        let mut area = RECT::default();
        // SAFETY: the buffer is the system-defined work-area RECT for this query.
        let dpi = unsafe {
            SystemParametersInfoW(
                SPI_GETWORKAREA,
                0,
                Some((&raw mut area).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
            .ok()?;
            i32::try_from(GetDpiForSystem()).ok()?
        }
        .clamp(96, 384);
        let edge = 16 * dpi / 96;
        let space_x = area.right.checked_sub(area.left)?.checked_sub(2 * edge)?;
        let space_y = area.bottom.checked_sub(area.top)?.checked_sub(2 * edge)?;
        let max_width = (212 * dpi / 96).min(space_x);
        let max_height = (156 * dpi / 96).min(space_y);
        if max_width < 1 || max_height < 1 {
            return None;
        }
        let w = max_width.min(max_height * width / height).max(1);
        let h = (w * height / width).max(1);
        // SAFETY: the tray still owns this hidden, click-through HWND.
        unsafe {
            SetWindowPos(
                self.handle,
                Some(HWND_TOPMOST),
                area.right - edge - w,
                area.bottom - edge - h,
                w,
                h,
                SWP_NOACTIVATE,
            )
        }
        .ok()?;
        self.size = Some((w, h));
        self.size
    }

    fn draw(&mut self, width: u32, height: u32, bytes: &[u8]) -> bool {
        if !(2..=1920).contains(&width)
            || !(2..=1080).contains(&height)
            || bytes.len() != (width * height * 4) as usize
        {
            return false;
        }
        let (Ok(width), Ok(height)) = (i32::try_from(width), i32::try_from(height)) else {
            return false;
        };
        let Some((w, h)) = self.place(width, height) else {
            return false;
        };
        if !self.excluded() {
            return false;
        }
        let Ok(header_size) = u32::try_from(std::mem::size_of::<BITMAPINFOHEADER>()) else {
            return false;
        };
        let bitmap = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: header_size,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: a 32-bit top-down image has exactly width*height*4 initialized
        // bytes. GDI copies the slice synchronously. Release the DC on this thread.
        unsafe {
            if self.shown.is_none() {
                let _ = ShowWindow(self.handle, SW_SHOWNOACTIVATE);
            }
            let dc = GetDC(Some(self.handle));
            if dc.is_invalid() {
                return false;
            }
            let lines = StretchDIBits(
                dc,
                0,
                0,
                w,
                h,
                0,
                0,
                width,
                height,
                Some(bytes.as_ptr().cast()),
                &raw const bitmap,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
            let _ = ReleaseDC(Some(self.handle), dc);
            lines > 0
        }
    }
}
