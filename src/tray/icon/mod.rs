//! Tray icon state planning and native `Shell_NotifyIcon` adapter roles.

#[cfg(any(windows, test))]
pub(crate) mod motion;
#[cfg(any(windows, test))]
pub(crate) mod pixels;
pub(crate) mod state;
#[cfg(windows)]
pub(crate) mod windows;
