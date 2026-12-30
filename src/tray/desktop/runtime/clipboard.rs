//! Clipboard adapter for explicitly authorized screenshot bitmap writes.

#![allow(unsafe_code)]

use super::super::model::DesktopError;
use windows::Win32::{
    Foundation::{GlobalFree, HANDLE, HGLOBAL},
    System::{
        DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
        Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
    },
};

const CF_DIB: u32 = 8;

struct Clipboard;

impl Drop for Clipboard {
    fn drop(&mut self) {
        // SAFETY: this guard exists only after OpenClipboard succeeds on this thread.
        let _ = unsafe { CloseClipboard() };
    }
}

struct GlobalBitmap(Option<HGLOBAL>);

impl Drop for GlobalBitmap {
    fn drop(&mut self) {
        if let Some(memory) = self.0 {
            // SAFETY: a present handle is unlocked and still owned by this guard.
            let _ = unsafe { GlobalFree(Some(memory)) };
        }
    }
}

pub(super) fn copy(window: &tauri::WebviewWindow, bytes: &[u8]) -> Result<(), DesktopError> {
    let owner = window.hwnd().map_err(|_| DesktopError::Unavailable)?;
    // SAFETY: the movable allocation has exactly the size copied below.
    let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len()) }
        .map_err(|_| DesktopError::Unavailable)?;
    let mut memory = GlobalBitmap(Some(handle));
    // SAFETY: the allocation belongs to the guard and remains owned until transfer.
    let target = unsafe { GlobalLock(handle) }.cast::<u8>();
    if target.is_null() {
        return Err(DesktopError::Unavailable);
    }
    // SAFETY: the locked allocation has bytes.len() writable bytes and does not overlap bytes.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), target, bytes.len()) };
    // SAFETY: exactly one lock succeeded above. The pointer is unused after unlocking.
    let _ = unsafe { GlobalUnlock(handle) };
    // SAFETY: the HWND belongs to the authorized local result window on this UI thread.
    unsafe { OpenClipboard(Some(owner)) }.map_err(|_| DesktopError::Busy)?;
    let _clipboard = Clipboard;
    // SAFETY: the clipboard guard owns the open clipboard on this thread.
    unsafe { EmptyClipboard() }.map_err(|_| DesktopError::Unavailable)?;
    // SAFETY: the handle is a movable unlocked DIB allocation. Windows owns it only on success.
    unsafe { SetClipboardData(CF_DIB, Some(HANDLE(handle.0))) }
        .map_err(|_| DesktopError::Unavailable)?;
    memory.0 = None;
    Ok(())
}
