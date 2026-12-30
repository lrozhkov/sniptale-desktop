//! Non-activating corner marks owned by an admitted WGC window session.
#![allow(unsafe_code)]

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use windows::{
    Foundation::TypedEventHandler,
    Graphics::Capture::GraphicsCaptureItem,
    Win32::{
        Foundation::{COLORREF, HWND},
        Graphics::Gdi::{
            BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, GetDC, ReleaseDC, SRCCOPY, StretchDIBits,
            UpdateWindow,
        },
        System::SystemServices::SS_BLACKRECT,
        UI::{
            HiDpi::GetDpiForWindow,
            WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, DispatchMessageW, GetForegroundWindow,
                GetWindowDisplayAffinity, LWA_ALPHA, LWA_COLORKEY, MSG, PM_REMOVE, PeekMessageW,
                SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
                SetLayeredWindowAttributes, SetWindowDisplayAffinity, SetWindowPos, ShowWindow,
                WDA_EXCLUDEFROMCAPTURE, WINDOW_STYLE, WM_PAINT, WM_QUIT, WS_EX_LAYERED,
                WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
            },
        },
    },
    core::w,
};

use super::{CaptureItemSource, CaptureTarget, desktop::Identity};
use crate::capture::wgc::outline::Corner;

#[derive(Debug)]
pub(in crate::capture::wgc::windows) struct Indicator {
    done: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    item: GraphicsCaptureItem,
    closed: i64,
}

impl CaptureTarget {
    pub(in crate::capture::wgc::windows) fn indicator(
        &self,
        item: GraphicsCaptureItem,
    ) -> Option<Indicator> {
        let target = match self.source {
            CaptureItemSource::Window(_, identity) => identity?,
            CaptureItemSource::Selected(_, identity) => identity,
            CaptureItemSource::Monitor(_) => return None,
        };
        let done = Arc::new(AtomicBool::new(false));
        let closed_signal = Arc::clone(&done);
        let closed = item
            .Closed(&TypedEventHandler::new(move |_, _| {
                closed_signal.store(true, Ordering::Release);
                Ok(())
            }))
            .ok()?;
        let mut indicator = Indicator {
            item,
            closed,
            done,
            worker: None,
        };
        let stop = Arc::clone(&indicator.done);
        indicator.worker = Some(
            thread::Builder::new()
                .name("window-outline".into())
                .spawn(move || {
                    run(target, &stop);
                })
                .ok()?,
        );
        Some(indicator)
    }
}

impl Drop for Indicator {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Release);
        let _ = self.item.RemoveClosed(self.closed);
        if let Some(thread) = self.worker.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

fn run(target: Identity, stop: &AtomicBool) {
    let mut visible: Option<Frame> = None;
    while !stop.load(Ordering::Acquire) && pump(visible.as_ref()) {
        if foreground(target) {
            let Some(facts) = target.facts() else { break };
            // SAFETY: this reads the current DPI of a verified top-level window.
            let dpi = unsafe { GetDpiForWindow(target.handle()) };
            let Some(corners) = Corner::around(facts.visible, dpi) else {
                break;
            };
            if visible
                .as_ref()
                .is_none_or(|frame| frame.corners[0].side != corners[0].side)
            {
                let Some(frame) = Frame::prepare(corners) else {
                    break;
                };
                if !stop.load(Ordering::Acquire)
                    && foreground(target)
                    && target
                        .facts()
                        .is_some_and(|current| current.visible == facts.visible)
                {
                    if !frame.show() {
                        break;
                    }
                    visible = Some(frame);
                } else {
                    visible = None;
                }
            } else if visible.as_mut().is_some_and(|frame| !frame.follow(corners)) {
                break;
            }
        } else {
            visible = None;
        }
        // Only sample placement and foreground ownership. Do not block a video
        // frame on UI messages, and do not paint again on a stationary window.
        // Match a 60 Hz desktop while shown. An inactive source only
        // needs to notice focus returning, without touching its geometry.
        let delay = if visible.is_some() { 16 } else { 64 };
        thread::park_timeout(Duration::from_millis(delay));
    }
}

fn foreground(target: Identity) -> bool {
    // SAFETY: the borrowed token is compared without taking ownership.
    unsafe { GetForegroundWindow() == target.handle() }
}

fn pump(frame: Option<&Frame>) -> bool {
    let mut message = MSG::default();
    // SAFETY: this is the dedicated marker thread. Dispatch only its own
    // pending messages and never wait here for input or another window.
    unsafe {
        while PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool() {
            if message.message == WM_QUIT {
                return false;
            }
            DispatchMessageW(&raw const message);
            if message.message == WM_PAINT
                && let Some(mark) = frame
                    .and_then(|shown| shown.marks.iter().find(|mark| mark.handle == message.hwnd))
                && !mark.paint()
            {
                return false;
            }
        }
    }
    true
}

struct Frame {
    corners: [Corner; 4],
    marks: Vec<Mark>,
}

impl Frame {
    fn prepare(corners: [Corner; 4]) -> Option<Self> {
        let marks = corners
            .iter()
            .copied()
            .map(Mark::new)
            .collect::<Option<Vec<_>>>()?;
        let frame = Self { corners, marks };
        frame.excluded().then_some(frame)
    }

    fn excluded(&self) -> bool {
        self.marks.iter().all(Mark::excluded)
    }

    fn follow(&mut self, corners: [Corner; 4]) -> bool {
        if !self.excluded() {
            return false;
        }
        if self.corners != corners {
            for (mark, corner) in self.marks.iter().zip(corners) {
                // SAFETY: only translate the owned layer. Do not copy pixels
                // from the recorded window, resize, activate or change Z order.
                if unsafe {
                    SetWindowPos(
                        mark.handle,
                        None,
                        corner.x,
                        corner.y,
                        0,
                        0,
                        SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSIZE,
                    )
                }
                .is_err()
                {
                    return false;
                }
            }
            self.corners = corners;
        }
        true
    }

    fn show(&self) -> bool {
        self.marks.iter().all(Mark::show)
    }
}

struct Mark {
    handle: HWND,
    side: i32,
    pixels: Vec<[u8; 4]>,
}

impl Mark {
    fn new(corner: Corner) -> Option<Self> {
        let pixels = corner.pixels();
        // SAFETY: this is a hidden system class with no user callback or
        // parent. Its black background is the transparent key on repaints.
        let handle = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_NOACTIVATE
                    | WS_EX_TOOLWINDOW
                    | WS_EX_TOPMOST,
                w!("STATIC"),
                w!(""),
                WS_POPUP | WINDOW_STYLE(SS_BLACKRECT.0),
                corner.x,
                corner.y,
                corner.side,
                corner.side,
                None,
                None,
                None,
                None,
            )
        }
        .ok()?;
        let mark = Self {
            handle,
            side: corner.side,
            pixels,
        };
        // SAFETY: only our thread's window is changed. Per-pixel layered
        // windows can reject exclusion. Keep this keyed window invisible
        // until exclusion and all four surfaces are ready.
        unsafe {
            SetLayeredWindowAttributes(handle, COLORREF(0), 0, LWA_COLORKEY | LWA_ALPHA).ok()?;
            SetWindowDisplayAffinity(handle, WDA_EXCLUDEFROMCAPTURE).ok()?;
        }
        Some(mark)
    }

    fn excluded(&self) -> bool {
        let mut value = 0;
        // SAFETY: the output is valid for this query of an owned HWND.
        unsafe {
            GetWindowDisplayAffinity(self.handle, &raw mut value).is_ok()
                && value == WDA_EXCLUDEFROMCAPTURE.0
        }
    }

    fn show(&self) -> bool {
        // SAFETY: activate no window, keep zero opacity through initial paint.
        unsafe {
            let _ = ShowWindow(self.handle, SW_SHOWNOACTIVATE);
            if !UpdateWindow(self.handle).as_bool() || !self.paint() {
                return false;
            }
            SetLayeredWindowAttributes(self.handle, COLORREF(0), 255, LWA_COLORKEY | LWA_ALPHA)
                .is_ok()
        }
    }

    fn paint(&self) -> bool {
        let Ok(side) = usize::try_from(self.side) else {
            return false;
        };
        let Ok(header_size) = u32::try_from(size_of::<BITMAPINFOHEADER>()) else {
            return false;
        };
        if !self.excluded() || side.checked_mul(side) != Some(self.pixels.len()) {
            return false;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: header_size,
                biWidth: self.side,
                biHeight: -self.side,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: the owned top-down buffer contains one initialized BGRA
        // pixel per destination pixel. The DC borrow spans one synchronous
        // copy on this thread, including the failed copy path.
        unsafe {
            let dc = GetDC(Some(self.handle));
            if dc.is_invalid() {
                return false;
            }
            let lines = StretchDIBits(
                dc,
                0,
                0,
                self.side,
                self.side,
                0,
                0,
                self.side,
                self.side,
                Some(self.pixels.as_ptr().cast()),
                &raw const info,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
            let _ = ReleaseDC(Some(self.handle), dc);
            lines == self.side
        }
    }
}

impl Drop for Mark {
    fn drop(&mut self) {
        // SAFETY: this HWND was created on the same thread, without a parent.
        unsafe {
            let _ = DestroyWindow(self.handle);
        }
    }
}
