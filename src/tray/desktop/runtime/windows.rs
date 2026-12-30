//! Window creation admits local packaged documents only.

use super::super::model::{DesktopError, UiPreferences};
use std::sync::{Arc, atomic::Ordering};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

// Only the two enum values already available to every desktop document.
pub(super) fn initial_appearance(preferences: UiPreferences) -> Result<String, DesktopError> {
    let json = serde_json::to_string(&preferences).map_err(|_| DesktopError::InvalidPreferences)?;
    Ok(format!("window.__SNIPTALE_APPEARANCE__ = {json};"))
}

fn settings_loaded(window: &tauri::WebviewWindow) {
    let restore = window.state::<Arc<super::RestoreWindows>>();
    if !restore.settings_loaded.swap(true, Ordering::AcqRel)
        && restore.settings_can_show()
        && window.show().is_err()
    {
        let _ = window.destroy();
    }
}

pub(super) fn trusted_location(url: &tauri::Url) -> bool {
    let local = (url.scheme() == "tauri" && url.host_str() == Some("localhost"))
        || (url.scheme() == "http" && url.host_str() == Some("tauri.localhost"));
    local
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(
            url.path(),
            "/" | "/index.html" | "/settings" | "/dialog" | "/result"
        )
        && url.query().is_none()
        && match url.fragment() {
            None => true,
            Some("capture" | "audio" | "delivery") => url.path() == "/settings",
            Some(_) => false,
        }
}

pub(super) fn show_capture(app: &AppHandle) -> Result<(), DesktopError> {
    show(app, "capture-panel", "/", 760.0, 160.0, false)
}

pub(super) fn show_settings(app: &AppHandle) -> Result<(), DesktopError> {
    open_section(app, None)
}

#[derive(Clone, Copy, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum SettingsSection {
    Capture,
    Audio,
    Delivery,
}

pub(super) fn open_section(
    app: &AppHandle,
    section: Option<SettingsSection>,
) -> Result<(), DesktopError> {
    use tauri::Emitter;
    let path = match section {
        None => "/settings",
        Some(SettingsSection::Capture) => "/settings#capture",
        Some(SettingsSection::Audio) => "/settings#audio",
        Some(SettingsSection::Delivery) => "/settings#delivery",
    };
    let label = "application-settings";
    if let Some(window) = app.get_webview_window(label) {
        if app
            .state::<Arc<super::RestoreWindows>>()
            .settings_can_show()
        {
            window
                .show()
                .and_then(|()| window.set_focus())
                .map_err(|_| DesktopError::Unavailable)?;
        }
        if let Some(section) = section {
            window
                .emit("desktop-settings-section", section)
                .map_err(|_| DesktopError::Unavailable)?;
        }
        return Ok(());
    }
    show(app, label, path, 680.0, 600.0, true)
}

pub(super) fn show(
    app: &AppHandle,
    label: &str,
    path: &str,
    width: f64,
    height: f64,
    decorated: bool,
) -> Result<(), DesktopError> {
    if let Some(window) = app.get_webview_window(label) {
        if decorated
            && !app
                .state::<Arc<super::RestoreWindows>>()
                .settings_can_show()
        {
            return Ok(());
        }
        window
            .show()
            .and_then(|()| window.set_focus())
            .map_err(|_| DesktopError::Unavailable)?;
        return Ok(());
    }
    let preferences = app
        .state::<super::commands::Backend>()
        .0
        .preferences()
        .unwrap_or_default();
    WebviewWindowBuilder::new(app, label, WebviewUrl::App(path.into()))
        .title(window_title(preferences.locale, decorated)?)
        .theme(window_theme(preferences.theme))
        .initialization_script(initial_appearance(preferences)?)
        .visible(!decorated)
        .on_page_load(move |window, load| {
            if decorated
                && matches!(load.event(), tauri::webview::PageLoadEvent::Finished)
                && trusted_location(load.url())
                && load.url().path() == "/settings"
            {
                settings_loaded(&window);
            }
        })
        .inner_size(width, height)
        .transparent(!decorated)
        .shadow(decorated)
        .decorations(decorated)
        .resizable(decorated)
        .always_on_top(!decorated)
        .content_protected(!decorated)
        .skip_taskbar(!decorated)
        .center()
        .on_navigation(trusted_location)
        .build()
        .map(|_| ())
        .map_err(|_| DesktopError::Unavailable)
}

pub(super) fn apply_preferences(
    window: &tauri::WebviewWindow,
    preferences: super::super::model::UiPreferences,
) -> Result<(), DesktopError> {
    window
        .set_title(&window_title(
            preferences.locale,
            window.label() == "application-settings",
        )?)
        .and_then(|()| window.set_theme(window_theme(preferences.theme)))
        .map_err(|_| DesktopError::Unavailable)
}

fn window_title(locale: crate::settings::UiLocale, settings: bool) -> Result<String, DesktopError> {
    let tag = match locale {
        crate::settings::UiLocale::English => "en-US",
        crate::settings::UiLocale::Russian => "ru",
    };
    crate::tray::localization::Localizer::new(&[tag])
        .map(|copy| copy.window_title(settings))
        .map_err(|_| DesktopError::Unavailable)
}

pub(super) fn window_theme(
    theme: crate::settings::AppearanceThemePreference,
) -> Option<tauri::Theme> {
    match theme {
        crate::settings::AppearanceThemePreference::System => None,
        crate::settings::AppearanceThemePreference::Light => Some(tauri::Theme::Light),
        crate::settings::AppearanceThemePreference::Dark => Some(tauri::Theme::Dark),
    }
}

#[cfg(test)]
mod tests {
    use super::trusted_location;
    #[test]
    fn reject_remote_documents_and_unrecognized_local_routes()
    -> Result<(), Box<dyn std::error::Error>> {
        for url in [
            "https://tauri.localhost/",
            "http://localhost/",
            "https://example.com/",
            "http://tauri.localhost:5173/",
            "tauri://localhost/sandbox",
            "tauri://localhost/settings?preview=1",
            "tauri://localhost/settings#other",
            "tauri://localhost/result#capture",
            "tauri://localhost/result#delivery",
            "tauri://user@localhost/",
        ] {
            assert!(!trusted_location(&url.parse()?), "{url}");
        }
        for url in [
            "tauri://localhost/",
            "http://tauri.localhost/index.html",
            "http://tauri.localhost/settings",
            "http://tauri.localhost/settings#capture",
            "http://tauri.localhost/settings#audio",
            "http://tauri.localhost/settings#delivery",
        ] {
            assert!(trusted_location(&url.parse()?), "{url}");
        }
        Ok(())
    }
}

#[cfg(not(test))]
pub(super) fn apply_panel_frame(
    window: &tauri::WebviewWindow,
    request: super::super::panel_frame::PanelFrameRequest,
    grip: Option<super::super::panel_frame::PanelGrip>,
) -> Result<super::super::panel_frame::PanelInsets, DesktopError> {
    use super::super::panel_frame::FrameBounds;
    request.validate()?;
    let scale = request.pixel_ratio;
    let origin = window
        .outer_position()
        .map_err(|_| DesktopError::Unavailable)?;
    let size = window.inner_size().map_err(|_| DesktopError::Unavailable)?;
    let (initial_origin, point) = if let Some(grip) = grip {
        let cursor = window
            .cursor_position()
            .map_err(|_| DesktopError::Unavailable)?;
        let point = (cursor.x, cursor.y);
        (request.drag_origin(grip, point)?, point)
    } else {
        let initial = request.initial_origin(
            (f64::from(origin.x), f64::from(origin.y)),
            (f64::from(size.width), f64::from(size.height)),
        );
        let center = (
            initial.0 + (request.left + request.width / 2.0) * scale,
            initial.1 + (request.top + request.height / 2.0) * scale,
        );
        (initial, center)
    };
    let monitors = window
        .available_monitors()
        .map_err(|_| DesktopError::Unavailable)?;
    let monitor = monitors
        .iter()
        .find(|monitor| {
            // The pointer may be over the taskbar. Select the full display, then
            // constrain both the toolbar and its notice to the smaller work area.
            let position = monitor.position();
            let extent = monitor.size();
            point.0 >= f64::from(position.x)
                && point.0 < f64::from(position.x) + f64::from(extent.width)
                && point.1 >= f64::from(position.y)
                && point.1 < f64::from(position.y) + f64::from(extent.height)
        })
        .cloned()
        .or_else(|| window.current_monitor().ok().flatten())
        .ok_or(DesktopError::Unavailable)?;
    let area = monitor.work_area();
    let plan = request.place(
        initial_origin,
        FrameBounds {
            x: f64::from(area.position.x),
            y: f64::from(area.position.y),
            width: f64::from(area.size.width),
            height: f64::from(area.size.height),
        },
    )?;
    let desired_size = tauri::PhysicalSize::new(plan.width, plan.height).cast::<u32>();
    let desired_position = tauri::PhysicalPosition::new(plan.x, plan.y).cast::<i32>();
    // Do not enlarge an unclipped transparent window if region creation fails.
    super::panel_region::apply(window, plan)?;
    if size != desired_size {
        window
            .set_size(desired_size)
            .map_err(|_| DesktopError::Unavailable)?;
    }
    if origin != desired_position {
        window
            .set_position(desired_position)
            .map_err(|_| DesktopError::Unavailable)?;
    }
    // Layout never shows a window: capture preparation owns temporary hiding and restoration.
    Ok(plan.insets)
}
