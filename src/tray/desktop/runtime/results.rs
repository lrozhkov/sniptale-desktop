//! Restricted Tauri entrypoints for explicit screenshot review actions.

#![cfg(not(test))]

use super::super::{
    model::DesktopError,
    result::{ResultAction, ResultSnapshot},
};
use super::{
    commands::{Backend, authorize},
    result_window,
};
use tauri::{Emitter, Manager, State, WebviewWindow};

#[derive(Debug, Default)]
pub(super) struct ClipboardAdmission(std::sync::atomic::AtomicBool);

struct ClipboardWrite<'a>(&'a ClipboardAdmission);

impl Drop for ClipboardWrite<'_> {
    fn drop(&mut self) {
        self.0.0.store(false, std::sync::atomic::Ordering::Release);
    }
}

impl ClipboardAdmission {
    fn begin(&self) -> Result<ClipboardWrite<'_>, DesktopError> {
        use std::sync::atomic::Ordering;
        self.0
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .map_err(|_| DesktopError::Busy)?;
        Ok(ClipboardWrite(self))
    }
}

#[tauri::command]
pub(super) async fn desktop_open_results(window: WebviewWindow) -> Result<(), DesktopError> {
    authorize(&window, &["capture-panel"])?;
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || result_window::show_results(&app, true))
        .await
        .map_err(|_| DesktopError::Unavailable)?
}

#[tauri::command]
pub(super) async fn desktop_result_snapshot(
    window: WebviewWindow,
    backend: State<'_, Backend>,
) -> Result<ResultSnapshot, DesktopError> {
    authorize(&window, &["capture-result"])?;
    let backend = backend.0.clone();
    let snapshot = tauri::async_runtime::spawn_blocking(move || backend.result_snapshot())
        .await
        .map_err(|_| DesktopError::Unavailable)??;
    // The panel can keep WebView focus through a save or a browser acknowledgement.
    let _ = window.emit_to(
        "capture-panel",
        "desktop-pending-count",
        snapshot.pending_count,
    );
    Ok(snapshot)
}

#[tauri::command]
pub(super) async fn desktop_result_preview(
    window: WebviewWindow,
    backend: State<'_, Backend>,
    id: String,
) -> Result<tauri::ipc::Response, DesktopError> {
    authorize(&window, &["capture-result"])?;
    let backend = backend.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        backend
            .result_image(&id, true)
            .map(tauri::ipc::Response::new)
    })
    .await
    .map_err(|_| DesktopError::Unavailable)?
}

#[tauri::command]
pub(super) async fn desktop_result_copy(
    window: WebviewWindow,
    backend: State<'_, Backend>,
    id: String,
    admission: State<'_, ClipboardAdmission>,
) -> Result<(), DesktopError> {
    authorize(&window, &["capture-result"])?;
    let _admission = admission.begin()?;
    let backend = backend.0.clone();
    let mut bytes = tauri::async_runtime::spawn_blocking(move || backend.result_image(&id, false))
        .await
        .map_err(|_| DesktopError::Unavailable)??;
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    let owner = window.clone();
    window
        .run_on_main_thread(move || {
            let result = super::clipboard::copy(&owner, &bytes);
            bytes.fill(0);
            let _ = sender.send(result);
        })
        .map_err(|_| DesktopError::Unavailable)?;
    tauri::async_runtime::spawn_blocking(move || {
        receiver.recv().map_err(|_| DesktopError::Unavailable)?
    })
    .await
    .map_err(|_| DesktopError::Unavailable)?
}

#[tauri::command]
pub(super) async fn desktop_result_action(
    window: WebviewWindow,
    backend: State<'_, Backend>,
    id: String,
    action: ResultAction,
) -> Result<(), DesktopError> {
    authorize(&window, &["capture-result"])?;
    let backend = backend.0.clone();
    tauri::async_runtime::spawn_blocking(move || backend.result_action(&id, action))
        .await
        .map_err(|_| DesktopError::Unavailable)?
}

#[tauri::command]
pub(super) async fn desktop_result_close(
    window: WebviewWindow,
    backend: State<'_, Backend>,
    if_empty: bool,
) -> Result<result_window::CloseOutcome, DesktopError> {
    authorize(&window, &["capture-result"])?;
    let backend = backend.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        result_window::close(&window, || {
            if !if_empty {
                return Ok(true);
            }
            // A capture can finish between the last UI refresh and this request.
            let snapshot = backend.result_snapshot()?;
            Ok(snapshot.pending_count == Some(0) && !snapshot.more && !snapshot.unavailable)
        })
    })
    .await
    .map_err(|_| DesktopError::Unavailable)?
}

#[tauri::command]
pub(super) async fn desktop_result_expand(
    window: WebviewWindow,
    expanded: bool,
) -> Result<(), DesktopError> {
    authorize(&window, &["capture-result"])?;
    tauri::async_runtime::spawn_blocking(move || result_window::resize_result(&window, expanded))
        .await
        .map_err(|_| DesktopError::Unavailable)?
}
