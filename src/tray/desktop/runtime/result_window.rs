//! Presentation geometry and focus for the capture result window.

use super::super::{model::DesktopError, panel_frame::FrameBounds};
use super::{
    commands,
    windows::{initial_appearance, trusted_location, window_theme},
};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

use super::super::result::ResultPresentation;
use std::sync::{LazyLock, Mutex};

const COMPACT_SIZE: (f64, f64) = (420.0, 248.0);

static PRESENTATION: LazyLock<Mutex<ResultPresentation>> = LazyLock::new(Mutex::default);

#[cfg(not(test))]
#[derive(serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum CloseOutcome {
    Closed,
    Busy,
    Refresh,
}

#[cfg(not(test))]
pub(super) fn close(
    window: &tauri::WebviewWindow,
    should_close: impl FnOnce() -> Result<bool, DesktopError>,
) -> Result<CloseOutcome, DesktopError> {
    let generation = PRESENTATION
        .lock()
        .map_err(|_| DesktopError::Unavailable)?
        .generation();
    // Read the durable queue off the UI loop without holding the presentation lock.
    match should_close() {
        Ok(false) => return Ok(CloseOutcome::Refresh),
        Err(DesktopError::Busy) => return Ok(CloseOutcome::Busy),
        Err(error) => return Err(error),
        Ok(true) => {}
    }
    let mut state = PRESENTATION.lock().map_err(|_| DesktopError::Unavailable)?;
    if state.generation() != generation || state.closing() {
        return Ok(CloseOutcome::Refresh);
    }
    if window
        .app_handle()
        .get_webview_window("capture-result")
        .is_none()
    {
        return Ok(CloseOutcome::Closed);
    }
    window.destroy().map_err(|_| DesktopError::Unavailable)?;
    state.begin_close();
    Ok(CloseOutcome::Closed)
}

pub(super) fn hide_for_capture(app: &AppHandle) -> Result<(), DesktopError> {
    let mut state = PRESENTATION.lock().map_err(|_| DesktopError::Unavailable)?;
    if state.closing() {
        // A new capture also hides a presentation queued by the previous one.
        state.begin_close();
    } else if let Some(window) = app.get_webview_window("capture-result") {
        window.destroy().map_err(|_| DesktopError::Unavailable)?;
        state.begin_close();
    }
    Ok(())
}

#[cfg(not(test))]
pub(super) fn destroyed(app: &AppHandle) {
    // The main loop must not wait on a worker that is calling a window API.
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Ok(mut state) = PRESENTATION.lock()
            && let Some(focus) = state.destroyed(app.get_webview_window("capture-result").is_some())
        {
            let _ = present(&app, focus);
        }
    });
}

pub(super) fn show_results(app: &AppHandle, focus: bool) -> Result<(), DesktopError> {
    let mut state = PRESENTATION.lock().map_err(|_| DesktopError::Unavailable)?;
    if !state.request(focus) {
        return Ok(());
    }
    present(app, focus)
}

fn present(app: &AppHandle, focus: bool) -> Result<(), DesktopError> {
    use tauri::Emitter;

    if let Some(window) = app.get_webview_window("capture-result") {
        if focus {
            window.show().map_err(|_| DesktopError::Unavailable)?;
            window.set_focus().map_err(|_| DesktopError::Unavailable)?;
        }
        let _ = window.emit("desktop-result-ready", ());
        return Ok(());
    }
    let preferences = app
        .state::<commands::Backend>()
        .0
        .preferences()
        .unwrap_or_default();
    let monitor = pointer_monitor(app)
        .or_else(|| app.primary_monitor().ok().flatten())
        .ok_or(DesktopError::Unavailable)?;
    let rect = placement(&monitor, false);
    // A later show() can activate an automatic result. Create at the final
    // location and let the document paint the first opaque surface.
    WebviewWindowBuilder::new(app, "capture-result", WebviewUrl::App("/result".into()))
        .title("Sniptale")
        .theme(window_theme(preferences.theme))
        .initialization_script(initial_appearance(preferences)?)
        .position(rect.x, rect.y)
        .inner_size(rect.width, rect.height)
        .decorations(false)
        .shadow(false)
        .transparent(true)
        .always_on_top(true)
        .resizable(false)
        .focused(focus)
        .content_protected(true)
        .on_navigation(trusted_location)
        .build()
        .map(|_| ())
        .map_err(|_| DesktopError::Unavailable)
}

fn pointer_monitor(app: &AppHandle) -> Option<tauri::Monitor> {
    let cursor = app.cursor_position().ok()?;
    app.monitor_from_point(cursor.x, cursor.y).ok().flatten()
}

#[cfg(not(test))]
pub(super) fn resize_result(
    window: &tauri::WebviewWindow,
    expanded: bool,
) -> Result<(), DesktopError> {
    let monitor = pointer_monitor(window.app_handle())
        .or_else(|| window.current_monitor().ok().flatten())
        .ok_or(DesktopError::Unavailable)?;
    let rect = placement(&monitor, expanded);
    let scale = monitor.scale_factor();
    super::panel_region::place_result(
        window,
        tauri::PhysicalPosition::new(rect.x * scale, rect.y * scale).cast(),
        tauri::PhysicalSize::new(rect.width * scale, rect.height * scale).cast(),
    )
}

fn placement(monitor: &tauri::Monitor, expanded: bool) -> FrameBounds {
    let work = monitor.work_area();
    let scale = monitor.scale_factor();
    let area = FrameBounds {
        x: f64::from(work.position.x) / scale,
        y: f64::from(work.position.y) / scale,
        width: f64::from(work.size.width) / scale,
        height: f64::from(work.size.height) / scale,
    };
    bottom_right(area, expanded)
}

fn bottom_right(area: FrameBounds, expanded: bool) -> FrameBounds {
    let size = if expanded {
        (680.0, 610.0)
    } else {
        COMPACT_SIZE
    };
    let width = size.0.min(area.width);
    let height = size.1.min(area.height);
    FrameBounds {
        x: area.x + (area.width - width - 16.0).max(0.0),
        y: area.y + (area.height - height - 16.0).max(0.0),
        width,
        height,
    }
}

#[test]
fn result_stays_on_the_work_area_at_both_sizes() {
    let desktop = FrameBounds {
        x: 0.0,
        y: 0.0,
        width: 1920.0,
        height: 1040.0,
    };
    let compact = bottom_right(desktop, false);
    assert_eq!((compact.x, compact.y), (1484.0, 776.0));
    let large = bottom_right(desktop, true);
    assert_eq!((large.x, large.y), (1224.0, 414.0));
    assert_eq!(
        (compact.x + compact.width, compact.y + compact.height),
        (large.x + large.width, large.y + large.height)
    );
    let left = FrameBounds {
        x: -640.0,
        y: -320.0,
        width: 640.0,
        height: 480.0,
    };
    let expanded = bottom_right(left, true);
    assert_eq!((expanded.x, expanded.y), (-640.0, -320.0));
    assert_eq!((expanded.width, expanded.height), (640.0, 480.0));
}
