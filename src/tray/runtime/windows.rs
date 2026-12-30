//! Win32 tray command source adapter.
#![cfg(windows)]
#![allow(unsafe_code)]

use std::{
    ffi::OsStr,
    io,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
};

use windows::{
    Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, RegisterWindowMessageW, TranslateMessage,
        WM_APP,
    },
    core::PCWSTR,
};

use super::source::{TrayCommandSource, TrayRuntimeError, TrayRuntimeEvent};
use crate::tray::{
    icon::{
        state::{TrayIconVariant, TrayNoticeKind},
        windows::{WindowsTrayIcon, WindowsTrayWindow, load_resource_icon},
    },
    menu::{render::TrayMenuRenderPlan, windows::WindowsTrayMenu},
    settings_window::model::SettingsWindowPresentation,
};

use super::activation::{TrayActivation, tray_activation};

const TRAY_CALLBACK_MESSAGE: u32 = WM_APP + 1;
const TRAY_ICON_ID: u32 = 1;
#[path = "windows/callbacks.rs"]
mod callbacks;
#[path = "windows/message_window.rs"]
mod message_window;
use message_window::WindowsMessageWindow;
#[path = "windows/foreground.rs"]
mod foreground;
mod indicator;
#[path = "windows/open_folder.rs"]
mod open_folder;
#[path = "windows/popup.rs"]
mod popup;
mod preview;

#[derive(Debug)]
enum PendingWindow {
    Capture,
    Settings,
}

#[derive(Debug)]
pub(crate) struct WindowsTrayCommandSource {
    locale: crate::settings::UiLocale,
    desktop: Option<crate::tray::desktop::DesktopHandle>,
    pending_window: Option<PendingWindow>,
    // Drop the shell registration before destroying its callback window.
    icon: Option<WindowsTrayIcon>,
    window: WindowsMessageWindow,
    menu: Option<WindowsTrayMenu>,
    taskbar_created_message: u32,
    indicator: indicator::Indicator,
    preview: Option<preview::Preview>,
    foreground: foreground::ForegroundTarget,
}

impl WindowsTrayCommandSource {
    pub(crate) fn new() -> io::Result<Self> {
        let taskbar_created_message = register_taskbar_created_message()?;
        let window = WindowsMessageWindow::create()?;
        Ok(Self {
            locale: crate::settings::UiLocale::default(),
            desktop: None,
            pending_window: None,
            window,
            foreground: foreground::ForegroundTarget::default(),
            icon: None,
            menu: None,
            taskbar_created_message,
            indicator: indicator::Indicator::new(),
            preview: None,
        })
    }
}

impl TrayCommandSource for WindowsTrayCommandSource {
    fn tray_locale(&self) -> crate::settings::UiLocale {
        self.locale
    }

    fn set_tray_locale(&mut self, locale: crate::settings::UiLocale) {
        self.locale = locale;
    }

    fn attach_desktop(&mut self, desktop: crate::tray::desktop::DesktopHandle) {
        if let Some(pending) = self.pending_window.take() {
            let result = match pending {
                PendingWindow::Capture => desktop.show_capture(),
                PendingWindow::Settings => desktop.show_settings(),
            };
            if result.is_err() {
                let _ = self.show_notice(TrayNoticeKind::ActionRejected);
            }
        }
        self.desktop = Some(desktop);
    }
    fn capture_window_available(&self) -> bool {
        self.foreground.available()
    }

    fn capture_panel_will_show_result(&self) -> bool {
        self.desktop
            .as_ref()
            .is_some_and(crate::tray::desktop::DesktopHandle::capture_panel_will_show_result)
    }

    fn finish_capture_dispatch(&mut self, accepted: bool) {
        if !accepted && let Some(desktop) = &self.desktop {
            let _ = desktop.restore_capture();
        }
    }

    fn prepare_selected_window(&mut self) -> Result<(), TrayRuntimeError> {
        // A pinned window needs no focus change. The previous foreground can be unrelated.
        if let Some(desktop) = &self.desktop {
            desktop
                .hide_for_capture()
                .map_err(|_| TrayRuntimeError::RenderFailed)?;
        }
        foreground::settle().map_err(|_| TrayRuntimeError::RenderFailed)
    }

    fn prepare_capture(
        &mut self,
        action: crate::tray::ShellActionId,
    ) -> Result<(), TrayRuntimeError> {
        self.foreground.observe();
        if let Some(desktop) = &self.desktop {
            desktop
                .hide_for_capture()
                .map_err(|_| TrayRuntimeError::RenderFailed)?;
        }
        let restored = self.foreground.restore();
        if !restored
            && matches!(
                action,
                crate::tray::ShellActionId::ScreenshotActiveWindow
                    | crate::tray::ShellActionId::RecordingStartActiveWindow
            )
        {
            return Err(TrayRuntimeError::NoCaptureWindow);
        }
        foreground::settle().map_err(|_| TrayRuntimeError::RenderFailed)
    }

    fn choose_delivery_destination(
        &mut self,
        request: &crate::tray::delivery::DeliveryPromptRequest,
    ) -> crate::tray::delivery::DeliveryChoice {
        crate::tray::delivery::choose_delivery_destination(request)
    }
    fn apply_render_plan(
        &mut self,
        plan: &TrayMenuRenderPlan,
        tooltip: &str,
        icon_variant: TrayIconVariant,
    ) -> Result<(), TrayRuntimeError> {
        self.menu =
            Some(WindowsTrayMenu::from_plan(plan).map_err(|_| TrayRuntimeError::RenderFailed)?);
        let tooltip = self.indicator.target(icon_variant, tooltip);
        if let Some(icon) = self.icon.as_ref() {
            icon.update_tooltip(tooltip)
                .map_err(|_| TrayRuntimeError::RenderFailed)?;
        } else {
            let icon =
                load_resource_icon(icon_variant).map_err(|_| TrayRuntimeError::RenderFailed)?;
            let tray_window = WindowsTrayWindow::new(self.window.handle())
                .map_err(|_| TrayRuntimeError::RenderFailed)?;
            let tray_icon = WindowsTrayIcon::add(
                tray_window,
                icon,
                TRAY_ICON_ID,
                TRAY_CALLBACK_MESSAGE,
                tooltip,
            )
            .map_err(|_| TrayRuntimeError::RenderFailed)?;
            self.icon = Some(tray_icon);
        }
        Ok(())
    }

    fn open_camera_preview(
        &mut self,
        rx: super::source::PreviewFrames,
    ) -> Result<(), TrayRuntimeError> {
        self.preview = Some(preview::Preview::open(rx)?);
        Ok(())
    }

    fn refresh_camera_preview(&mut self, active: bool) {
        if let Some(preview) = self.preview.as_mut()
            && !preview.tick(active)
        {
            self.preview = None;
        }
    }

    fn refresh_recording_icon(&mut self, seconds: u64, session: u64) {
        if let Some(icon) = self.icon.as_mut() {
            self.indicator.refresh(icon, seconds, session);
        }
    }

    fn drain_events(&mut self) -> Result<Vec<TrayRuntimeEvent>, TrayRuntimeError> {
        self.foreground.observe();
        let mut events = Vec::new();
        self.drain_tray_callbacks(&mut events)?;
        loop {
            let mut message = MSG::default();
            // SAFETY: this drains messages for the hidden tray window owned by this adapter; MSG
            // storage lives for the duration of the call.
            let has_message =
                unsafe { PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE) }.as_bool();
            if !has_message {
                break;
            }
            if message.message == self.taskbar_created_message {
                if let Some(icon) = self.icon.as_mut() {
                    icon.restore_after_taskbar_restart(&self.indicator.tooltip)
                        .map_err(|_| TrayRuntimeError::PollFailed)?;
                }
            } else {
                // SAFETY: the message came from this adapter's thread queue. Translation and
                // dispatch are synchronous. Tauri owns its separate main-thread window loop.
                unsafe {
                    let _ = TranslateMessage(&raw const message);
                    DispatchMessageW(&raw const message);
                };
            }
            self.drain_tray_callbacks(&mut events)?;
        }
        Ok(events)
    }

    fn show_notice(&mut self, kind: TrayNoticeKind) -> Result<(), TrayRuntimeError> {
        let Some(icon) = self.icon.as_ref() else {
            return Err(TrayRuntimeError::RenderFailed);
        };
        let copy = crate::tray::localization::Localizer::for_locale(self.locale)
            .map_err(|_| TrayRuntimeError::RenderFailed)?;
        icon.show_notice(kind, &copy, &self.indicator.tooltip)
            .map_err(|_| TrayRuntimeError::RenderFailed)
    }

    fn confirm_stop_recording_and_exit(&mut self) -> Result<bool, TrayRuntimeError> {
        Ok(crate::tray::desktop::show_prompt(
            crate::tray::desktop::prompts::PromptContent::QuitRecording,
            std::time::Duration::from_secs(30),
        ) == Some(1))
    }

    fn open_capture_panel(&mut self) -> Result<(), TrayRuntimeError> {
        if let Some(desktop) = &self.desktop {
            desktop
                .show_capture()
                .map_err(|_| TrayRuntimeError::RenderFailed)
        } else {
            self.pending_window = Some(PendingWindow::Capture);
            Ok(())
        }
    }

    fn open_results(&mut self) -> Result<(), TrayRuntimeError> {
        self.desktop
            .as_ref()
            .ok_or(TrayRuntimeError::RenderFailed)?
            .show_result(true)
            .map_err(|_| TrayRuntimeError::RenderFailed)
    }

    fn request_recording_discard(
        &mut self,
    ) -> Result<std::sync::mpsc::Receiver<Option<u8>>, TrayRuntimeError> {
        let desktop = self.desktop.clone().ok_or(TrayRuntimeError::RenderFailed)?;
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        // The tray must keep admitting Stop while the user decides. The worker
        // reserves one request until this bounded prompt returns.
        std::thread::Builder::new()
            .name("tray-discard".to_owned())
            .spawn(move || {
                let answer = desktop.prompt(
                    crate::tray::desktop::prompts::PromptContent::DiscardRecording,
                    std::time::Duration::from_secs(30),
                );
                let _ = sender.try_send(answer);
            })
            .map_err(|_| TrayRuntimeError::RenderFailed)?;
        Ok(receiver)
    }

    fn show_settings_window(
        &mut self,
        _presentation: SettingsWindowPresentation,
    ) -> Result<(), TrayRuntimeError> {
        if let Some(desktop) = &self.desktop {
            return desktop
                .show_settings()
                .map_err(|_| TrayRuntimeError::RenderFailed);
        }
        self.pending_window = Some(PendingWindow::Settings);
        Ok(())
    }

    fn hide_settings_window(&mut self) -> Result<(), TrayRuntimeError> {
        if let Some(desktop) = &self.desktop {
            desktop
                .request_settings_close()
                .map_err(|_| TrayRuntimeError::RenderFailed)?;
        }
        if matches!(self.pending_window, Some(PendingWindow::Settings)) {
            self.pending_window = None;
        }
        Ok(())
    }

    fn open_save_folder(&mut self, destination: &Path) -> Result<(), TrayRuntimeError> {
        open_folder::open(destination)
    }

    fn pick_settings_destination(&mut self) -> Result<Option<PathBuf>, TrayRuntimeError> {
        crate::tray::settings_window::windows::folder_picker::pick_folder(None)
            .map_err(|_| TrayRuntimeError::RenderFailed)
    }
}

impl WindowsTrayCommandSource {
    fn drain_tray_callbacks(
        &mut self,
        events: &mut Vec<TrayRuntimeEvent>,
    ) -> Result<(), TrayRuntimeError> {
        if let Some(activation) = callbacks::take().and_then(tray_activation) {
            match activation {
                TrayActivation::CapturePanel => self.open_capture_panel()?,
                TrayActivation::ContextMenu => {
                    let command = popup::track_command(self.menu.as_ref(), self.window.handle());
                    callbacks::discard();
                    if let Some(command_id) = command? {
                        events.push(TrayRuntimeEvent::MenuCommand { command_id });
                    }
                }
            }
        }
        Ok(())
    }
}

fn register_taskbar_created_message() -> io::Result<u32> {
    let message = wide_null("TaskbarCreated");
    // SAFETY: the NUL-terminated message name remains valid for this synchronous registration.
    let registered = unsafe { RegisterWindowMessageW(PCWSTR(message.as_ptr())) };
    if registered == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(registered)
    }
}

fn wide_null(value: &str) -> Vec<u16> {
    OsStr::new(value).encode_wide().chain([0]).collect()
}
