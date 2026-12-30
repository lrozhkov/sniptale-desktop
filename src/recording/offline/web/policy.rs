use super::super::OfflineError;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub(super) const ORIGIN: &str = "https://sniptale-render.invalid";
pub(super) const DOCUMENT: &str = "https://sniptale-render.invalid/index.html";
pub(super) const FRAME_BYTES: usize = 160 * 90 * 4;
pub(super) const MAX_INPUT: usize = 16 * 1024 * 1024;
const MAX_JOB_JSON: usize = 900 * 1024;
const MAX_DURATION: Duration = Duration::from_secs(120);

pub(super) struct Deadline<'a> {
    cancel: &'a AtomicBool,
    end: Instant,
}

impl<'a> Deadline<'a> {
    pub(super) fn new(cancel: &'a AtomicBool, start: Instant) -> Self {
        Self {
            cancel,
            end: start + MAX_DURATION,
        }
    }

    pub(super) fn check(&self, now: Instant) -> Result<(), OfflineError> {
        if self.cancel.load(Ordering::Acquire) {
            Err(OfflineError::Cancelled)
        } else if now >= self.end {
            Err(OfflineError::Failed)
        } else {
            Ok(())
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Context {
    Document,
    Script,
    Fetch,
    Other,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Route {
    Index,
    Module,
    Prepare,
    Recipe,
    Source,
    Frame,
    Complete,
    Failed,
}

pub(super) fn route(method: &str, uri: &str, context: Context, sender: &str) -> Option<Route> {
    if context == Context::Document {
        return (method == "GET" && uri == DOCUMENT).then_some(Route::Index);
    }
    if sender != DOCUMENT {
        return None;
    }
    let path = uri.strip_prefix(ORIGIN)?;
    if context == Context::Script {
        return (method == "GET" && path == "/engine.js").then_some(Route::Module);
    }
    if context != Context::Fetch {
        return None;
    }
    match (method, path) {
        ("GET", "/job/prepare") => Some(Route::Prepare),
        ("GET", "/job/recipe") => Some(Route::Recipe),
        ("GET", "/job/source") => Some(Route::Source),
        ("POST", "/job/frame") => Some(Route::Frame),
        ("POST", "/job/complete") => Some(Route::Complete),
        ("POST", "/job/failed") => Some(Route::Failed),
        _ => None,
    }
}

pub(super) fn asset_type(index: bool, mime: &str) -> bool {
    let mime = mime.strip_suffix("; charset=utf-8").unwrap_or(mime);
    if index {
        mime == "text/html"
    } else {
        matches!(mime, "text/javascript" | "application/javascript")
    }
}

// Read one extra byte to distinguish an exact body from a valid prefix.
pub(super) fn read_body(
    expected: usize,
    mut read: impl FnMut(&mut [u8]) -> Result<usize, OfflineError>,
) -> Result<Vec<u8>, OfflineError> {
    if expected > FRAME_BYTES {
        return Err(OfflineError::Quota);
    }
    let mut bytes = vec![0_u8; expected + 1];
    let mut offset = 0;
    while offset <= expected {
        let available = &mut bytes[offset..];
        let count = read(available)?;
        if count > available.len() {
            return Err(OfflineError::Integrity);
        }
        if count == 0 {
            break;
        }
        offset += count;
    }
    if offset != expected {
        return Err(OfflineError::Integrity);
    }
    bytes.truncate(expected);
    Ok(bytes)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum End {
    Complete,
    Failed,
}

pub(super) struct Series {
    total: u32,
    next: u32,
    inputs: [bool; 3],
    ending: Option<End>,
}

impl Series {
    pub(super) fn new(
        width: u32,
        height: u32,
        total: u32,
        sizes: [usize; 3],
    ) -> Result<Self, OfflineError> {
        if (width, height) != (160, 90) || !(1..=360).contains(&total) {
            return Err(OfflineError::Unsupported);
        }
        if sizes.contains(&0) {
            return Err(OfflineError::Invalid);
        }
        if sizes[0] > MAX_JOB_JSON || sizes[1].saturating_add(sizes[2]) > MAX_INPUT {
            return Err(OfflineError::Quota);
        }
        Ok(Self {
            total,
            next: 0,
            inputs: [false; 3],
            ending: None,
        })
    }

    pub(super) fn input(&mut self, route: Route) -> Result<(), OfflineError> {
        let slot = match route {
            Route::Prepare => 0,
            Route::Recipe => 1,
            Route::Source => 2,
            _ => return Err(OfflineError::Invalid),
        };
        if self.next != 0 || self.inputs[slot] {
            return Err(OfflineError::Invalid);
        }
        self.inputs[slot] = true;
        Ok(())
    }

    pub(super) fn frame_index(&self, content_type: &str, index: &str) -> Result<u32, OfflineError> {
        if self.inputs != [true; 3]
            || self.next >= self.total
            || content_type != "application/octet-stream"
            || index != self.next.to_string()
        {
            return Err(OfflineError::Invalid);
        }
        Ok(self.next)
    }

    pub(super) fn accept(
        &mut self,
        index: u32,
        rgba: Vec<u8>,
        deliver: &mut impl FnMut(u32, Vec<u8>) -> Result<(), OfflineError>,
        acknowledge: impl FnOnce() -> Result<(), OfflineError>,
    ) -> Result<(), OfflineError> {
        if index != self.next || index >= self.total || self.inputs != [true; 3] {
            return Err(OfflineError::Invalid);
        }
        if rgba.len() != FRAME_BYTES || rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 255)
        {
            return Err(OfflineError::Integrity);
        }
        deliver(index, rgba)?;
        acknowledge()?;
        self.next += 1;
        Ok(())
    }

    pub(super) fn ensure_active(&self) -> Result<(), OfflineError> {
        if self.ending.is_some() {
            return Err(OfflineError::Invalid);
        }
        Ok(())
    }

    pub(super) fn finish(&mut self, end: End) -> Result<(), OfflineError> {
        self.ensure_active()?;
        if end == End::Complete && self.next != self.total {
            return Err(OfflineError::Integrity);
        }
        self.ending = Some(end);
        Ok(())
    }

    pub(super) fn confirmed(&self, response: Option<End>) -> Result<bool, OfflineError> {
        match (self.ending, response) {
            (_, None) => Ok(false),
            (Some(End::Complete), Some(End::Complete)) => Ok(true),
            _ => Err(OfflineError::Failed),
        }
    }
}
