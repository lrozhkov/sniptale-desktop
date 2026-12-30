#![allow(unsafe_code)]

use super::policy::DOCUMENT;
use std::{cell::Cell, rc::Rc};
use webview2_com::{
    DownloadStartingEventHandler, FrameCreatedEventHandler, LaunchingExternalUriSchemeEventHandler,
    Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_PERMISSION_STATE_DENY, ICoreWebView2_22, ICoreWebView2Settings4,
    },
    NavigationCompletedEventHandler, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler, PermissionRequestedEventHandler, ProcessFailedEventHandler,
    WindowCloseRequestedEventHandler, take_pwstr,
};
use windows::{
    Win32::Foundation::E_FAIL,
    core::{BOOL, Interface, PWSTR, Result},
};

pub(super) fn has_override() -> bool {
    [
        "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
        "WEBVIEW2_BROWSER_EXECUTABLE_FOLDER",
        "WEBVIEW2_USER_DATA_FOLDER",
        "WEBVIEW2_PIPE_FOR_SCRIPT_DEBUGGER",
        "WEBVIEW2_WAIT_FOR_SCRIPT_DEBUGGER",
        "WEBVIEW2_CHANNEL_SEARCH_KIND",
        "WEBVIEW2_RELEASE_CHANNELS",
        "WEBVIEW2_RELEASE_CHANNEL_PREFERENCE",
    ]
    .iter()
    .any(|name| std::env::var_os(name).is_some())
}

pub(super) fn restrict(view: &ICoreWebView2_22, stopped: &Rc<Cell<bool>>) -> Result<()> {
    let mut private = BOOL::default();
    // SAFETY: The new controller, profile and settings are all live on their
    // creating STA. No page has been requested yet. The BOOL is an owned output.
    unsafe {
        view.Profile()?.IsInPrivateModeEnabled(&raw mut private)?;
        if !private.as_bool() {
            return Err(E_FAIL.into());
        }
        let settings = view.Settings()?.cast::<ICoreWebView2Settings4>()?;
        settings.SetAreDevToolsEnabled(false)?;
        settings.SetAreHostObjectsAllowed(false)?;
        settings.SetIsWebMessageEnabled(false)?;
        settings.SetAreDefaultScriptDialogsEnabled(false)?;
        settings.SetAreDefaultContextMenusEnabled(false)?;
        settings.SetIsBuiltInErrorPageEnabled(false)?;
        settings.SetAreBrowserAcceleratorKeysEnabled(false)?;
        settings.SetIsPasswordAutosaveEnabled(false)?;
        settings.SetIsGeneralAutofillEnabled(false)?;
        view.SetIsMuted(true)?;
    }
    navigation(view, stopped)?;
    deny_interaction(view, stopped)
}

fn navigation(view: &ICoreWebView2_22, stopped: &Rc<Cell<bool>>) -> Result<()> {
    let mut token = 0;
    let mut initial = true;
    let blocked = Rc::clone(stopped);
    let framed = Rc::clone(stopped);
    let child = Rc::clone(stopped);
    let failed = Rc::clone(stopped);
    // SAFETY: WebView2 serializes these callbacks on the owner STA. They own
    // only their flags, never retain a sender, and use event arguments solely
    // during the call. Controller.Close releases even partially installed handlers.
    unsafe {
        view.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else {
                    blocked.set(true);
                    return Err(E_FAIL.into());
                };
                let mut redirected = BOOL::default();
                let mut uri = PWSTR::null();
                let result = args.Uri(&raw mut uri);
                let uri = take_pwstr(uri);
                if !initial
                    || result.is_err()
                    || uri != DOCUMENT
                    || args.IsRedirected(&raw mut redirected).is_err()
                    || redirected.as_bool()
                {
                    blocked.set(true);
                    return args.SetCancel(true);
                }
                initial = false;
                Ok(())
            })),
            &raw mut token,
        )?;
        view.add_FrameNavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                framed.set(true);
                args.ok_or(E_FAIL)?.SetCancel(true)
            })),
            &raw mut token,
        )?;
        view.add_FrameCreated(
            &FrameCreatedEventHandler::create(Box::new(move |_, _| {
                child.set(true);
                Ok(())
            })),
            &raw mut token,
        )?;
        view.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                let mut success = BOOL::default();
                if !args.is_some_and(|event| {
                    event.IsSuccess(&raw mut success).is_ok() && success.as_bool()
                }) {
                    failed.set(true);
                }
                Ok(())
            })),
            &raw mut token,
        )?;
    }
    Ok(())
}

fn deny_interaction(view: &ICoreWebView2_22, stopped: &Rc<Cell<bool>>) -> Result<()> {
    let mut token = 0;
    let popup = Rc::clone(stopped);
    let external = Rc::clone(stopped);
    let download = Rc::clone(stopped);
    let permission = Rc::clone(stopped);
    let crashed = Rc::clone(stopped);
    let closed = Rc::clone(stopped);
    // SAFETY: Same-STA callbacks use only live event arguments and their own
    // failure flags. No host state or view survives through a captured reference.
    // Close releases all registrations as a unit, including on setup failure.
    unsafe {
        view.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
                popup.set(true);
                args.ok_or(E_FAIL)?.SetHandled(true)
            })),
            &raw mut token,
        )?;
        view.add_LaunchingExternalUriScheme(
            &LaunchingExternalUriSchemeEventHandler::create(Box::new(move |_, args| {
                external.set(true);
                args.ok_or(E_FAIL)?.SetCancel(true)
            })),
            &raw mut token,
        )?;
        view.add_DownloadStarting(
            &DownloadStartingEventHandler::create(Box::new(move |_, args| {
                download.set(true);
                let args = args.ok_or(E_FAIL)?;
                args.SetCancel(true)?;
                args.SetHandled(true)
            })),
            &raw mut token,
        )?;
        view.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(move |_, args| {
                permission.set(true);
                args.ok_or(E_FAIL)?
                    .SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)
            })),
            &raw mut token,
        )?;
        view.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(move |_, _| {
                crashed.set(true);
                Ok(())
            })),
            &raw mut token,
        )?;
        view.add_WindowCloseRequested(
            &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
                closed.set(true);
                Ok(())
            })),
            &raw mut token,
        )?;
    }
    Ok(())
}
