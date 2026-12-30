//! Win32 desktop source queries for WGC target resolution.
#![allow(unsafe_code)]

use std::ptr;

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT},
        Graphics::{
            Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
            Gdi::{
                EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONULL,
                MONITORINFO, MonitorFromWindow,
            },
        },
        UI::WindowsAndMessaging::{
            GWL_EXSTYLE, GWL_STYLE, GetCursorPos, GetForegroundWindow, GetShellWindow,
            GetWindowDisplayAffinity, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId,
            IsHungAppWindow, IsIconic, IsWindowVisible, IsZoomed, MONITORINFOF_PRIMARY, WS_CHILD,
            WS_EX_TOOLWINDOW, WS_MAXIMIZEBOX, WS_THICKFRAME,
        },
    },
    core::BOOL,
};

use super::super::super::super::{
    coordinates::{PhysicalPoint, PhysicalRect},
    screenshot::ScreenshotCaptureError,
    sources::{MonitorSnapshot, WindowCaptureState, WindowSnapshot},
};
use super::{NativeMonitor, NativeWindow};

pub(super) fn enumerate_monitors() -> Result<Vec<NativeMonitor>, ScreenshotCaptureError> {
    let mut monitors = Vec::new();
    // SAFETY: The callback receives the pointer provided in LPARAM for this synchronous call only.
    // The Vec outlives EnumDisplayMonitors, and the callback only pushes validated snapshots.
    let ok = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(enum_monitor_proc),
            LPARAM(ptr::addr_of_mut!(monitors).cast::<()>() as isize),
        )
    };
    if !ok.as_bool() || monitors.is_empty() {
        return Err(ScreenshotCaptureError::CaptureUnavailable);
    }
    Ok(monitors)
}

unsafe extern "system" fn enum_monitor_proc(
    monitor: HMONITOR,
    _dc: HDC,
    _rect: *mut RECT,
    data: LPARAM,
) -> BOOL {
    // SAFETY: data is the Vec<NativeMonitor> pointer passed by enumerate_monitors for the duration
    // of EnumDisplayMonitors. Returning false stops enumeration on invalid monitor geometry.
    let monitors = unsafe { &mut *(data.0 as *mut Vec<NativeMonitor>) };
    match monitor_snapshot(monitor, monitors.len()) {
        Some(snapshot) => {
            monitors.push(NativeMonitor {
                handle: monitor,
                snapshot,
            });
            BOOL(1)
        }
        None => BOOL(0),
    }
}

fn monitor_snapshot(monitor: HMONITOR, index: usize) -> Option<MonitorSnapshot> {
    let mut info = MONITORINFO {
        cbSize: u32::try_from(std::mem::size_of::<MONITORINFO>()).ok()?,
        ..MONITORINFO::default()
    };
    // SAFETY: info points to a properly initialized MONITORINFO with cbSize set as required by
    // GetMonitorInfoW, and monitor is supplied by EnumDisplayMonitors.
    if !unsafe { GetMonitorInfoW(monitor, ptr::addr_of_mut!(info)) }.as_bool() {
        return None;
    }
    let bounds = rect_to_physical(info.rcMonitor)?;
    Some(MonitorSnapshot {
        id: format!("monitor-{index}"),
        bounds,
        is_primary: info.dwFlags & MONITORINFOF_PRIMARY != 0,
    })
}

pub(super) fn cursor_position() -> Option<PhysicalPoint> {
    let mut point = POINT::default();
    // SAFETY: point is a valid out-parameter for GetCursorPos.
    unsafe { GetCursorPos(ptr::addr_of_mut!(point)) }
        .ok()
        .map(|()| PhysicalPoint {
            x: point.x,
            y: point.y,
        })
}

pub(super) fn active_window() -> Option<NativeWindow> {
    // SAFETY: GetForegroundWindow has no preconditions and returns null when unavailable.
    let handle = unsafe { GetForegroundWindow() };
    if handle.is_invalid() {
        return None;
    }
    let state = window_capture_state(handle);
    let mut rect = RECT::default();
    // SAFETY: rect is a valid out-parameter and handle was returned by user32.
    unsafe { GetWindowRect(handle, ptr::addr_of_mut!(rect)) }.ok()?;
    Some(NativeWindow {
        handle,
        snapshot: WindowSnapshot {
            bounds: rect_to_physical(rect)?,
            capture_state: state,
        },
    })
}

fn window_capture_state(handle: HWND) -> WindowCaptureState {
    // SAFETY: handle was returned by user32; IsIconic is a read-only query.
    if unsafe { IsIconic(handle) }.as_bool() {
        return WindowCaptureState::Minimized;
    }
    let mut cloaked = 0_u32;
    // SAFETY: cloaked points to a u32 buffer of the exact size required by DWMWA_CLOAKED.
    if unsafe {
        DwmGetWindowAttribute(
            handle,
            DWMWA_CLOAKED,
            ptr::addr_of_mut!(cloaked).cast(),
            u32::BITS / 8,
        )
    }
    .is_ok()
        && cloaked != 0
    {
        return WindowCaptureState::Cloaked;
    }
    WindowCaptureState::Capturable
}

fn rect_to_physical(rect: RECT) -> Option<PhysicalRect> {
    let width = u32::try_from(rect.right.checked_sub(rect.left)?).ok()?;
    let height = u32::try_from(rect.bottom.checked_sub(rect.top)?).ok()?;
    PhysicalRect::new(rect.left, rect.top, width, height).ok()
}

/// A window is a borrowed User32 token, never a pointer to application memory.
/// Only the selection adapter can use this token together with a live WGC item.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Identity {
    value: usize,
    process: u32,
    thread: u32,
}

impl Identity {
    pub(super) fn handle(self) -> HWND {
        HWND(ptr::with_exposed_provenance_mut(self.value))
    }

    pub(super) fn from_window(handle: HWND) -> Option<Self> {
        let mut process = 0;
        // SAFETY: user32 validates the borrowed handle. The process output is live for this call.
        let thread = unsafe { GetWindowThreadProcessId(handle, Some(&raw mut process)) };
        (process != 0 && process != std::process::id() && thread != 0).then_some(Self {
            value: handle.0.expose_provenance(),
            process,
            thread,
        })
    }

    pub(super) fn facts(self) -> Option<WindowFacts> {
        self.inspect(false)
    }

    pub(super) fn inspect(self, foreground: bool) -> Option<WindowFacts> {
        let handle = self.handle();
        if Self::from_window(handle)? != self {
            return None;
        }
        let mut affinity = 0_u32;
        let mut cloaked = 0_u32;
        let mut rect = RECT::default();
        let mut frame = RECT::default();
        // SAFETY: synchronous, read-only queries for the same top-level window. All output buffers
        // have the documented sizes. A disappearing window cannot supply a valid selection.
        unsafe {
            if handle == GetShellWindow()
                || !IsWindowVisible(handle).as_bool()
                || IsIconic(handle).as_bool()
                || IsHungAppWindow(handle).as_bool()
            {
                return None;
            }
            DwmGetWindowAttribute(handle, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4).ok()?;
            GetWindowDisplayAffinity(handle, &raw mut affinity).ok()?;
            let style = GetWindowLongW(handle, GWL_STYLE).cast_unsigned();
            let extended = GetWindowLongW(handle, GWL_EXSTYLE).cast_unsigned();
            if style == 0
                || style & WS_CHILD.0 != 0
                // A foreground screenshot can include a tool window. Keep it
                // out of the list of persistent recording targets.
                || (!foreground && extended & WS_EX_TOOLWINDOW.0 != 0)
                || affinity != 0
                || cloaked != 0
            {
                return None;
            }
            GetWindowRect(handle, &raw mut rect).ok()?;
            DwmGetWindowAttribute(
                handle,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&raw mut frame).cast(),
                u32::try_from(size_of::<RECT>()).ok()?,
            )
            .ok()?;
            let monitor = MonitorFromWindow(handle, MONITOR_DEFAULTTONULL);
            let bounds = rect_to_physical(rect)?;
            let visible = rect_to_physical(frame)?;
            if !bounds.contains_rect(visible) || Self::from_window(handle)? != self {
                return None;
            }
            let desktop = monitor_snapshot(monitor, 0)?.bounds;
            Some(WindowFacts {
                bounds,
                visible,
                desktop,
                resizable: style & WS_THICKFRAME.0 != 0,
                maximizable: style & WS_MAXIMIZEBOX.0 != 0,
                maximized: IsZoomed(handle).as_bool(),
            })
        }
    }

    #[cfg(not(test))]
    pub(super) fn label(self) -> Option<String> {
        let handle = self.handle();
        if Self::from_window(handle)? != self {
            return None;
        }
        let mut title = [0; 257];
        // SAFETY: the target is external to this process and user32 receives a bounded UTF-16 slice.
        let len =
            unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowTextW(handle, &mut title) };
        let label = String::from_utf16_lossy(title.get(..usize::try_from(len).ok()?)?);
        super::super::super::window::display_label(&label)
    }
}

#[derive(Clone, Copy)]
pub(super) struct WindowFacts {
    pub(super) bounds: PhysicalRect,
    pub(super) visible: PhysicalRect,
    pub(super) desktop: PhysicalRect,
    pub(super) resizable: bool,
    pub(super) maximizable: bool,
    pub(super) maximized: bool,
}

#[cfg(not(test))]
pub(super) fn top_level_windows() -> Result<Vec<Identity>, ScreenshotCaptureError> {
    use windows::Win32::UI::WindowsAndMessaging::EnumWindows;
    unsafe extern "system" fn collect(handle: HWND, data: LPARAM) -> BOOL {
        // SAFETY: enumeration calls this callback synchronously and never retains the Vec pointer.
        let entries = unsafe { &mut *(data.0 as *mut Vec<Identity>) };
        if let Some(identity) = Identity::from_window(handle) {
            entries.push(identity);
        }
        BOOL(1)
    }
    let mut entries = Vec::new();
    // SAFETY: entries lives through all callbacks. Only windows on the current desktop are listed.
    unsafe {
        EnumWindows(
            Some(collect),
            LPARAM((&raw mut entries).cast::<()>() as isize),
        )
    }
    .map_err(|_| ScreenshotCaptureError::CaptureUnavailable)?;
    Ok(entries)
}
