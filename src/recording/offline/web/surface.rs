#![allow(unsafe_code)]

use super::super::{OfflineError, RenderInput};
use super::{
    isolation,
    policy::{DOCUMENT, Deadline, Series},
    requests::Exchange,
};
use std::{cell::Cell, path::Path, rc::Rc, sync::atomic::AtomicBool, time::Instant};
use webview2_com::{
    CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler,
    Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_RELEASE_CHANNELS_STABLE, CreateCoreWebView2EnvironmentWithOptions,
        ICoreWebView2_22, ICoreWebView2Controller, ICoreWebView2Controller4,
        ICoreWebView2Environment, ICoreWebView2Environment10, ICoreWebView2EnvironmentOptions,
    },
    take_pwstr,
};
use windows::{
    Win32::{
        Foundation::{HWND, RECT, WAIT_FAILED},
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
        UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, DispatchMessageW, MSG, MWMO_INPUTAVAILABLE,
            MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, QS_ALLINPUT, TranslateMessage,
            WM_QUIT, WS_DISABLED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
        },
    },
    core::{HSTRING, Interface, PCWSTR, PWSTR, w},
};

/// The recording worker dedicates this thread to one composition. Only owned
/// RGBA bytes cross to the encoder. Its handoff must be bounded and cancellable.
pub(in super::super) fn compose(
    input: &RenderInput,
    cancel: &AtomicBool,
    mut deliver: impl FnMut(u32, Vec<u8>) -> Result<(), OfflineError> + 'static,
) -> Result<(), OfflineError> {
    let deadline = Deadline::new(cancel, Instant::now());
    deadline.check(Instant::now())?;
    let mut series = Series::new(
        input.width,
        input.height,
        input.frames,
        [input.prepare.len(), input.recipe.len(), input.source.len()],
    )?;
    let _apartment = Apartment::enter()?;
    let window = Window::hidden()?;
    let environment = environment(&input.runtime, &deadline)?;
    let controller = controller(&window, &environment, &deadline)?;
    let view = controller
        .hidden_view()
        .map_err(|_| OfflineError::Unsupported)?;
    let stopped = Rc::new(Cell::new(false));
    isolation::restrict(&view, &stopped).map_err(|_| OfflineError::Unsupported)?;
    let exchange =
        Exchange::install(&view, &environment, &stopped).map_err(|_| OfflineError::Unsupported)?;
    deadline.check(Instant::now())?;
    // SAFETY: All handlers are installed on this STA before the single navigation.
    // The string is constant and the controller outlives the navigation.
    unsafe { view.Navigate(&HSTRING::from(DOCUMENT)) }.map_err(|_| OfflineError::Failed)?;
    loop {
        deadline.check(Instant::now())?;
        if stopped.get() {
            return Err(OfflineError::Failed);
        }
        if exchange.advance(input, &mut series, &deadline, &mut deliver)? {
            break;
        }
        pump_once()?;
    }
    drop(exchange);
    drop(view);
    controller.close()?;
    deadline.check(Instant::now())
}

struct Apartment;

impl Apartment {
    fn enter() -> Result<Self, OfflineError> {
        // SAFETY: This worker owns its thread. Both successful HRESULTs require
        // one matching CoUninitialize. A conflicting apartment fails startup.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok() }
            .map_err(|_| OfflineError::Failed)?;
        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: Last local on the same thread, after all WebView interfaces.
        unsafe { CoUninitialize() };
    }
}

struct Window(HWND);

impl Window {
    fn hidden() -> Result<Self, OfflineError> {
        // SAFETY: STATIC is a system class. The title is constant, no application
        // pointer is stored and the creating STA owns the returned HWND.
        unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!(""),
                WS_POPUP | WS_DISABLED,
                0,
                0,
                160,
                90,
                None,
                None,
                None,
                None,
            )
        }
        .map(Self)
        .map_err(|_| OfflineError::Failed)
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: This STA destroys its hidden parent once, after controller teardown.
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

struct Controller(Option<ICoreWebView2Controller>);

impl Controller {
    fn hidden_view(&self) -> windows::core::Result<ICoreWebView2_22> {
        let controller = self.0.as_ref().ok_or_else(windows::core::Error::empty)?;
        // SAFETY: The live controller belongs to this STA. The parent stays
        // hidden and both interface queries retain their COM references.
        unsafe {
            controller.SetIsVisible(false)?;
            controller.SetBounds(RECT {
                left: 0,
                top: 0,
                right: 160,
                bottom: 90,
            })?;
            controller
                .cast::<ICoreWebView2Controller4>()?
                .SetAllowExternalDrop(false)?;
            controller.CoreWebView2()?.cast()
        }
    }

    fn close(mut self) -> Result<(), OfflineError> {
        let controller = self.0.take().ok_or(OfflineError::Failed)?;
        // SAFETY: No callbacks are running and the STA still owns the parent.
        // Close detaches all handlers before we release the last controller reference.
        unsafe { controller.Close() }.map_err(|_| OfflineError::Failed)
    }
}

impl Drop for Controller {
    fn drop(&mut self) {
        if let Some(controller) = self.0.take() {
            // SAFETY: Failure or cancellation before explicit close. COM and
            // the parent are still owned by this STA. No callback captures self.
            unsafe {
                let _ = controller.Close();
            }
        }
    }
}

fn environment(
    directory: &Path,
    deadline: &Deadline<'_>,
) -> Result<ICoreWebView2Environment10, OfflineError> {
    if !directory.is_absolute() || isolation::has_override() {
        return Err(OfflineError::Unsupported);
    }
    let pending = Rc::new(Cell::new(None));
    let callback = Rc::clone(&pending);
    let handler =
        CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |hr, env| {
            callback.set(Some(hr.ok().and(env).ok_or(OfflineError::Unsupported)));
            Ok(())
        }));
    let options = CoreWebView2EnvironmentOptions::default();
    let folder = HSTRING::from(directory.as_os_str());
    if folder.contains(&0) {
        return Err(OfflineError::Invalid);
    }
    // SAFETY: Options have no other references while we set them. WebView2
    // retains the owned callback and copies both string parameters during creation.
    unsafe {
        options.set_exclusive_user_data_folder_access(true);
        options.set_is_custom_crash_reporting_enabled(true);
        options.set_release_channels(COREWEBVIEW2_RELEASE_CHANNELS_STABLE);
        let options: ICoreWebView2EnvironmentOptions = options.into();
        CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &folder, &options, &handler)
    }
    .map_err(|_| OfflineError::Unsupported)?;
    let env: ICoreWebView2Environment = wait_for(&pending, deadline)?;
    let env = env
        .cast::<ICoreWebView2Environment10>()
        .map_err(|_| OfflineError::Unsupported)?;
    let mut actual = PWSTR::null();
    // SAFETY: UserDataFolder writes a caller-owned CoTaskMem string. Transfer it
    // immediately to take_pwstr, including on an unsuccessful return.
    let result = unsafe { env.UserDataFolder(&raw mut actual) };
    let actual = take_pwstr(actual);
    if result.is_err() || Path::new(&actual) != directory {
        return Err(OfflineError::Unsupported);
    }
    Ok(env)
}

fn controller(
    window: &Window,
    env: &ICoreWebView2Environment10,
    deadline: &Deadline<'_>,
) -> Result<Controller, OfflineError> {
    let pending = Rc::new(Cell::new(None));
    let callback = Rc::clone(&pending);
    let handler =
        CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |hr, ctrl| {
            let owned = ctrl.map(|controller| Controller(Some(controller)));
            callback.set(Some(hr.ok().and(owned).ok_or(OfflineError::Unsupported)));
            Ok(())
        }));
    // SAFETY: The STA owns the hidden window, environment and options. The
    // completion closure owns only a result slot and never borrows the caller.
    let options = unsafe { env.CreateCoreWebView2ControllerOptions() }
        .map_err(|_| OfflineError::Unsupported)?;
    // SAFETY: These options and the parent are live for the creation call.
    // Late completion after an aborted wait releases its own controller.
    unsafe {
        options
            .SetIsInPrivateModeEnabled(true)
            .and_then(|()| options.SetProfileName(w!("SniptaleRender")))
            .and_then(|()| {
                env.CreateCoreWebView2ControllerWithOptions(window.0, &options, &handler)
            })
    }
    .map_err(|_| OfflineError::Unsupported)?;
    wait_for(&pending, deadline)
}

fn wait_for<T>(
    pending: &Cell<Option<Result<T, OfflineError>>>,
    deadline: &Deadline<'_>,
) -> Result<T, OfflineError> {
    loop {
        deadline.check(Instant::now())?;
        if let Some(outcome) = pending.take() {
            return outcome;
        }
        pump_once()?;
    }
}

fn pump_once() -> Result<(), OfflineError> {
    let mut msg = MSG::default();
    // SAFETY: Only this dedicated STA drains its queue. Each MSG remains
    // initialized through dispatch. Never nest a pump in a WebView callback.
    unsafe {
        if PeekMessageW(&raw mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            if msg.message == WM_QUIT {
                return Err(OfflineError::Failed);
            }
            let _ = TranslateMessage(&raw const msg);
            DispatchMessageW(&raw const msg);
        } else if MsgWaitForMultipleObjectsEx(None, 25, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
            == WAIT_FAILED
        {
            return Err(OfflineError::Failed);
        }
    }
    Ok(())
}

#[cfg(all(windows, not(test)))]
pub(in super::super) fn available() -> bool {
    use webview2_com::Microsoft::Web::WebView2::Win32::GetAvailableCoreWebView2BrowserVersionString;
    if isolation::has_override() {
        return false;
    }
    let mut version = PWSTR::null();
    // SAFETY: the loader fills one caller-owned string. take_pwstr frees it on every path.
    let result =
        unsafe { GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), &raw mut version) };
    let version = take_pwstr(version);
    result.is_ok()
        && version
            .split('.')
            .next()
            .and_then(|part| part.parse::<u32>().ok())
            .is_some_and(|major| major >= 159)
}
