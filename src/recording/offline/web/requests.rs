#![allow(unsafe_code)]

use super::super::{OfflineError, RenderInput, asset};
use super::policy::{self, Context, Deadline, End, FRAME_BYTES, ORIGIN, Route, Series};
use std::{
    cell::Cell,
    rc::Rc,
    sync::mpsc::{self, Receiver},
    time::Instant,
};
use webview2_com::{
    Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST,
        COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
        COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_DOCUMENT, ICoreWebView2, ICoreWebView2_22,
        ICoreWebView2Deferral, ICoreWebView2Environment, ICoreWebView2HttpRequestHeaders,
        ICoreWebView2WebResourceRequest, ICoreWebView2WebResourceRequestedEventArgs,
        ICoreWebView2WebResourceRequestedEventArgs2, ICoreWebView2WebResourceResponse,
        ICoreWebView2WebResourceResponseReceivedEventArgs,
    },
    WebResourceRequestedEventHandler, WebResourceResponseReceivedEventHandler, take_pwstr,
};
use windows::{
    Win32::{Foundation::E_FAIL, UI::Shell::SHCreateMemStream},
    core::{BOOL, HSTRING, Interface, PWSTR, Result as WinResult, w},
};

const HEADERS: &str = concat!(
    "Cache-Control: no-store\r\n",
    "Referrer-Policy: no-referrer\r\n",
    "X-Content-Type-Options: nosniff\r\n",
    "X-DNS-Prefetch-Control: off\r\n",
    "Cross-Origin-Resource-Policy: same-origin\r\n",
    "Content-Security-Policy: default-src 'none'; script-src 'self'; connect-src 'self'; ",
    "worker-src 'none'; frame-src 'none'; frame-ancestors 'none'; base-uri 'none'; ",
    "form-action 'none'; sandbox allow-scripts allow-same-origin\r\n",
);

pub(super) struct Exchange {
    incoming: Receiver<Pending>,
    environment: ICoreWebView2Environment,
    accepted: ICoreWebView2WebResourceResponse,
    confirmed: Rc<Cell<Option<End>>>,
    stopped: Rc<Cell<bool>>,
}

impl Exchange {
    pub(super) fn install(
        view: &ICoreWebView2_22,
        environment: &ICoreWebView2Environment,
        stopped: &Rc<Cell<bool>>,
    ) -> WinResult<Self> {
        let (send, incoming) = mpsc::sync_channel(16);
        let busy = Rc::new(Cell::new(false));
        let confirmed = Rc::new(Cell::new(None));
        let completion = Rc::clone(&confirmed);
        let aborted = Rc::clone(stopped);
        let bad_response = Rc::clone(stopped);
        let headers = HSTRING::from(HEADERS);
        let mut token = 0;
        // SAFETY: Both immutable replies have no content stream. The environment
        // and the WebView are live on their owner STA. Every callback owns its
        // captures and is released by controller.Close. No callback pumps messages.
        let accepted = unsafe {
            let denied =
                environment.CreateWebResourceResponse(None, 403, w!("Forbidden"), &headers)?;
            let accepted =
                environment.CreateWebResourceResponse(None, 204, w!("No Content"), &headers)?;
            view.AddWebResourceRequestedFilterWithRequestSourceKinds(
                w!("*"),
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
            )?;
            view.add_WebResourceRequested(
                &WebResourceRequestedEventHandler::create(Box::new(move |sender, args| {
                    let Some(args) = args else {
                        aborted.set(true);
                        return Err(E_FAIL.into());
                    };
                    // Claim every request before parsing. Failed, dropped and rejected
                    // requests retain the local denial and cannot fall back to the network.
                    if let Err(error) = args.SetResponse(&denied) {
                        aborted.set(true);
                        if let Some(view) = sender {
                            let _ = view.Stop();
                        }
                        return Err(error);
                    }
                    if aborted.get() {
                        return Ok(());
                    }
                    let pending = Pending::capture(sender.as_ref(), args, &busy);
                    if !pending.is_ok_and(|request| send.try_send(request).is_ok()) {
                        aborted.set(true);
                    }
                    Ok(())
                })),
                &raw mut token,
            )?;
            view.add_WebResourceResponseReceived(
                &WebResourceResponseReceivedEventHandler::create(Box::new(move |_, args| {
                    match args
                        .as_ref()
                        .ok_or_else(|| E_FAIL.into())
                        .and_then(terminal_response)
                    {
                        Ok(Some(end)) => completion.set(Some(end)),
                        Ok(None) => {}
                        Err(_) => bad_response.set(true),
                    }
                    Ok(())
                })),
                &raw mut token,
            )?;
            accepted
        };
        Ok(Self {
            incoming,
            environment: environment.clone(),
            accepted,
            confirmed,
            stopped: Rc::clone(stopped),
        })
    }

    pub(super) fn advance(
        &self,
        input: &RenderInput,
        series: &mut Series,
        deadline: &Deadline<'_>,
        deliver: &mut impl FnMut(u32, Vec<u8>) -> Result<(), OfflineError>,
    ) -> Result<bool, OfflineError> {
        while let Ok(request) = self.incoming.try_recv() {
            self.check(deadline)?;
            let Some(route) = request.route() else {
                // Implicit browser requests (including the favicon) get 403.
                request.finish(None)?;
                continue;
            };
            series.ensure_active()?;
            request.check_headers(route)?;
            match route {
                Route::Frame => {
                    let content = request.header("Content-Type")?;
                    let raw = request.header("X-Frame-Index")?;
                    let index = series.frame_index(&content, &raw)?;
                    let pixels = request.body(FRAME_BYTES)?;
                    self.check(deadline)?;
                    series.accept(index, pixels, deliver, || {
                        self.check(deadline)?;
                        request.finish(Some(&self.accepted))
                    })?;
                }
                Route::Complete | Route::Failed => {
                    request.body(0)?;
                    let end = if route == Route::Complete {
                        End::Complete
                    } else {
                        End::Failed
                    };
                    self.check(deadline)?;
                    series.finish(end)?;
                    request.finish(Some(&self.accepted))?;
                }
                _ => {
                    request.body(0)?;
                    let response = self.read(route, input, series)?;
                    self.check(deadline)?;
                    request.finish(Some(&response))?;
                }
            }
        }
        self.check(deadline)?;
        series.confirmed(self.confirmed.get())
    }

    fn check(&self, deadline: &Deadline<'_>) -> Result<(), OfflineError> {
        deadline.check(Instant::now())?;
        if self.stopped.get() {
            return Err(OfflineError::Failed);
        }
        Ok(())
    }

    fn read(
        &self,
        route: Route,
        input: &RenderInput,
        series: &mut Series,
    ) -> Result<ICoreWebView2WebResourceResponse, OfflineError> {
        let (mime, bytes) = match route {
            Route::Index => bundled("/index.html", true)?,
            Route::Module => bundled("/engine.js", false)?,
            Route::Prepare | Route::Recipe | Route::Source => {
                series.input(route)?;
                match route {
                    Route::Prepare => ("application/json", input.prepare.as_slice()),
                    Route::Recipe => ("application/json", input.recipe.as_slice()),
                    _ => ("video/mp4", input.source.as_slice()),
                }
            }
            _ => return Err(OfflineError::Invalid),
        };
        let length = u32::try_from(bytes.len()).map_err(|_| OfflineError::Quota)?;
        let headers = HSTRING::from(format!(
            "{HEADERS}Content-Type: {mime}\r\nContent-Length: {length}\r\n"
        ));
        // SAFETY: SHCreateMemStream copies the initialized bytes within its u32
        // length bound. WebView2 takes a reference to the resulting COM stream.
        // No pointer to a job buffer or file path is retained.
        unsafe {
            let stream = SHCreateMemStream(Some(bytes)).ok_or(OfflineError::Failed)?;
            self.environment
                .CreateWebResourceResponse(&stream, 200, w!("OK"), &headers)
        }
        .map_err(|_| OfflineError::Failed)
    }
}

fn bundled(path: &str, index: bool) -> Result<(&'static str, &'static [u8]), OfflineError> {
    let (mime, bytes) = asset(path).ok_or(OfflineError::Unsupported)?;
    if bytes.is_empty() || !policy::asset_type(index, mime) {
        return Err(OfflineError::Unsupported);
    }
    Ok((mime, bytes))
}

fn terminal_response(
    args: &ICoreWebView2WebResourceResponseReceivedEventArgs,
) -> WinResult<Option<End>> {
    // SAFETY: The event supplies live request/response interfaces on this STA.
    // The status output and the returned task-memory strings are owned locally.
    unsafe {
        let request = args.Request()?;
        let uri = string(|value| request.Uri(value))?;
        let end = match uri.strip_prefix(ORIGIN) {
            Some("/job/complete") => End::Complete,
            Some("/job/failed") => End::Failed,
            _ => return Ok(None),
        };
        let mut status = 0;
        args.Response()?.StatusCode(&raw mut status)?;
        if status != 204 || string(|value| request.Method(value))? != "POST" {
            return Err(E_FAIL.into());
        }
        Ok(Some(end))
    }
}

struct Pending {
    args: ICoreWebView2WebResourceRequestedEventArgs,
    request: ICoreWebView2WebResourceRequest,
    deferral: Option<ICoreWebView2Deferral>,
    post: Option<Rc<Cell<bool>>>,
    method: String,
    uri: String,
    sender: String,
    context: Context,
}

impl Pending {
    fn capture(
        sender: Option<&ICoreWebView2>,
        args: ICoreWebView2WebResourceRequestedEventArgs,
        busy: &Rc<Cell<bool>>,
    ) -> WinResult<Self> {
        let mut kind = COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL;
        let mut context = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
        // SAFETY: Event arguments and the sender are valid on this STA. The
        // deferral keeps them usable until finish or drop. No interface crosses
        // threads. All outputs have their required storage.
        unsafe {
            args.cast::<ICoreWebView2WebResourceRequestedEventArgs2>()?
                .RequestedSourceKind(&raw mut kind)?;
            args.ResourceContext(&raw mut context)?;
            let context = match context {
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT => Context::Document,
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT => Context::Script,
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH
                | COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST => Context::Fetch,
                _ => Context::Other,
            };
            let request = args.Request()?;
            let method = string(|value| request.Method(value))?;
            let uri = string(|value| request.Uri(value))?;
            let sender = sender.ok_or(E_FAIL)?;
            let sender = string(|value| sender.Source(value))?;
            if kind != COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_DOCUMENT
                || (method == "POST" && busy.get())
            {
                return Err(E_FAIL.into());
            }
            let deferral = Some(args.GetDeferral()?);
            let post = (method == "POST").then(|| {
                busy.set(true);
                Rc::clone(busy)
            });
            Ok(Self {
                args,
                request,
                deferral,
                post,
                method,
                uri,
                sender,
                context,
            })
        }
    }

    fn route(&self) -> Option<Route> {
        policy::route(&self.method, &self.uri, self.context, &self.sender)
    }

    fn check_headers(&self, route: Route) -> Result<(), OfflineError> {
        // SAFETY: The live deferral holds the request and its headers on the STA.
        // Each Contains call writes into a separate initialized BOOL.
        unsafe {
            let headers = self.request.Headers().map_err(|_| OfflineError::Failed)?;
            for name in [
                w!("Range"),
                w!("Cookie"),
                w!("Authorization"),
                w!("Transfer-Encoding"),
            ] {
                let mut present = BOOL::default();
                headers
                    .Contains(name, &raw mut present)
                    .map_err(|_| OfflineError::Failed)?;
                if present.as_bool() {
                    return Err(OfflineError::Invalid);
                }
            }
            let mut present = BOOL::default();
            headers
                .Contains(w!("Origin"), &raw mut present)
                .map_err(|_| OfflineError::Failed)?;
            if present.as_bool() && single_header(&headers, "Origin")? != ORIGIN {
                return Err(OfflineError::Invalid);
            }
            headers
                .Contains(w!("Content-Length"), &raw mut present)
                .map_err(|_| OfflineError::Failed)?;
            let length = if route == Route::Frame {
                FRAME_BYTES
            } else {
                0
            };
            if present.as_bool() && single_header(&headers, "Content-Length")? != length.to_string()
            {
                return Err(OfflineError::Invalid);
            }
        }
        Ok(())
    }

    fn header(&self, name: &str) -> Result<String, OfflineError> {
        // SAFETY: The interface is owned for the duration of this pending request.
        let headers = unsafe { self.request.Headers() }.map_err(|_| OfflineError::Failed)?;
        single_header(&headers, name)
    }

    fn body(&self, expected: usize) -> Result<Vec<u8>, OfflineError> {
        // SAFETY: A successful COM null body projects to Error::empty in
        // windows-core. Only that case permits a missing stream for an empty body.
        let stream = match unsafe { self.request.Content() } {
            Ok(stream) => stream,
            Err(error) if expected == 0 && error.code().is_ok() => return Ok(Vec::new()),
            Err(_) => return Err(OfflineError::Invalid),
        };
        policy::read_body(expected, |available| {
            let length = u32::try_from(available.len()).map_err(|_| OfflineError::Quota)?;
            let mut count = 0;
            // SAFETY: The writable slice is exactly length bytes. The stream
            // and count output stay alive through the synchronous Read.
            unsafe {
                stream
                    .Read(available.as_mut_ptr().cast(), length, Some(&raw mut count))
                    .ok()
            }
            .map_err(|_| OfflineError::Failed)?;
            Ok(count as usize)
        })
    }

    fn finish(
        mut self,
        response: Option<&ICoreWebView2WebResourceResponse>,
    ) -> Result<(), OfflineError> {
        if let Some(response) = response {
            // SAFETY: The live deferral is still owned and the reply belongs to
            // this environment. Failure retains the preinstalled denial.
            unsafe { self.args.SetResponse(response) }.map_err(|_| OfflineError::Failed)?;
        }
        let deferral = self.deferral.take().ok_or(OfflineError::Failed)?;
        // SAFETY: This transfer consumes the unique completion right exactly once.
        unsafe { deferral.Complete() }.map_err(|_| OfflineError::Failed)
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        if let Some(deferral) = self.deferral.take() {
            // SAFETY: Unaccepted requests keep the original 403 response. This
            // fallback completes them on the owner STA before controller teardown.
            unsafe {
                let _ = deferral.Complete();
            }
        }
        if let Some(busy) = &self.post {
            busy.set(false);
        }
    }
}

fn single_header(
    headers: &ICoreWebView2HttpRequestHeaders,
    name: &str,
) -> Result<String, OfflineError> {
    let mut key = PWSTR::null();
    let mut value = PWSTR::null();
    let mut more = BOOL::default();
    // SAFETY: Only static header names are supplied. The iterator is local and
    // both returned CoTaskMem strings are released on every path.
    unsafe {
        let iterator = headers
            .GetHeaders(&HSTRING::from(name))
            .map_err(|_| OfflineError::Invalid)?;
        let result = iterator.GetCurrentHeader(&raw mut key, &raw mut value);
        let _key = webview2_com::CoTaskMemPWSTR::from(key);
        let value = take_pwstr(value);
        result.map_err(|_| OfflineError::Invalid)?;
        iterator
            .MoveNext(&raw mut more)
            .map_err(|_| OfflineError::Failed)?;
        if more.as_bool() || value.is_empty() {
            return Err(OfflineError::Invalid);
        }
        Ok(value)
    }
}

fn string(read: impl FnOnce(*mut PWSTR) -> WinResult<()>) -> WinResult<String> {
    let mut value = PWSTR::null();
    let result = read(&raw mut value);
    let value = take_pwstr(value);
    result.map(|()| value)
}
