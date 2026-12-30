use super::super::OfflineError;
use super::policy::{
    Context, DOCUMENT, Deadline, End, FRAME_BYTES, MAX_INPUT, ORIGIN, Route, Series, asset_type,
    read_body, route,
};
use std::{
    cell::Cell,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

#[test]
fn admits_only_the_pinned_document_and_module() {
    assert_eq!(
        route("GET", DOCUMENT, Context::Document, ""),
        Some(Route::Index)
    );
    let script = format!("{ORIGIN}/engine.js");
    assert_eq!(route("GET", &script, Context::Script, "about:blank"), None);
    assert_eq!(
        route("GET", &script, Context::Script, DOCUMENT),
        Some(Route::Module)
    );
    for url in [
        "file:///index.html",
        "data:text/html,test",
        "https://sniptale-render.invalid./index.html",
        "https://sniptale-render.invalid@other.invalid/index.html",
        "https://sniptale-render.invalid.evil.invalid/index.html",
        "https://sniptale-render.invalid/index.html?redirect=1",
        "https://sniptale-render.invalid/index.html#other",
        "http://sniptale-render.invalid/index.html",
        "about:blank",
    ] {
        assert_eq!(route("GET", url, Context::Document, DOCUMENT), None);
    }
    for path in [
        "/index.html",
        "/other.js",
        "/engine.js?job",
        "/engine.js#1",
        "/job/recipe",
        "/job/source",
        "/../engine.js",
    ] {
        assert_eq!(
            route("GET", &format!("{ORIGIN}{path}"), Context::Script, DOCUMENT),
            None
        );
    }
    assert!(asset_type(true, "text/html; charset=utf-8"));
    assert!(asset_type(false, "text/javascript"));
    assert!(asset_type(false, "application/javascript; charset=utf-8"));
    assert!(!asset_type(false, "text/html"));
    assert!(!asset_type(false, "text/javascript\r\nSet-Cookie: x=1"));
    assert!(!asset_type(true, "application/javascript"));
}

#[test]
fn job_requests_require_the_document_context_and_exact_route() {
    for (name, method, expected) in [
        ("prepare", "GET", Route::Prepare),
        ("recipe", "GET", Route::Recipe),
        ("source", "GET", Route::Source),
        ("frame", "POST", Route::Frame),
        ("complete", "POST", Route::Complete),
        ("failed", "POST", Route::Failed),
    ] {
        let uri = format!("{ORIGIN}/job/{name}");
        let wrong = if method == "POST" { "GET" } else { "POST" };
        assert_eq!(
            route(method, &uri, Context::Fetch, DOCUMENT),
            Some(expected)
        );
        assert_eq!(route(wrong, &uri, Context::Fetch, DOCUMENT), None);
        assert_eq!(route(method, &uri, Context::Fetch, "about:blank"), None);
        assert_eq!(route(method, &uri, Context::Fetch, ORIGIN), None);
        for context in [Context::Document, Context::Other, Context::Script] {
            assert_eq!(route(method, &uri, context, DOCUMENT), None);
        }
        for suffix in ["/", "#", "?raw", ".js", "%00"] {
            assert_eq!(
                route(method, &format!("{uri}{suffix}"), Context::Fetch, DOCUMENT),
                None
            );
        }
    }
}

#[test]
fn rejects_empty_or_oversize_inputs_before_initialization() {
    for (width, height, count) in [(0, 90, 1), (160, 91, 1), (160, 90, 0), (160, 90, 361)] {
        assert!(matches!(
            Series::new(width, height, count, [1; 3]),
            Err(OfflineError::Unsupported)
        ));
    }
    for sizes in [[0, 1, 1], [1, 0, 1], [1, 1, 0]] {
        assert!(matches!(
            Series::new(160, 90, 1, sizes),
            Err(OfflineError::Invalid)
        ));
    }
    for sizes in [
        [900 * 1024 + 1, 1, 1],
        [1, MAX_INPUT, 1],
        [1, 1, MAX_INPUT],
        [1, usize::MAX, usize::MAX],
    ] {
        assert!(matches!(
            Series::new(160, 90, 1, sizes),
            Err(OfflineError::Quota)
        ));
    }
    assert!(Series::new(160, 90, 360, [1, 1, MAX_INPUT - 1]).is_ok());
}

#[test]
fn reads_only_the_exact_body_and_one_overflow_byte() -> Result<(), OfflineError> {
    let mut source = [1, 2, 3].into_iter();
    let bytes = read_body(3, |buffer| match source.next() {
        Some(byte) => {
            buffer[0] = byte;
            Ok(1)
        }
        None => Ok(0),
    })?;
    assert_eq!(bytes, [1, 2, 3]);
    assert_eq!(read_body(0, |_| Ok(0))?, [0_u8; 0]);
    assert!(read_body(0, |_| Ok(1)).is_err());
    assert!(read_body(1, |_| Ok(0)).is_err());
    assert!(read_body(1, |_| Ok(usize::MAX)).is_err());
    let mut maximum = 0;
    let overflow = read_body(FRAME_BYTES, |buffer| {
        maximum += buffer.len();
        Ok(buffer.len())
    });
    assert!(matches!(overflow, Err(OfflineError::Integrity)));
    assert_eq!(maximum, FRAME_BYTES + 1);
    assert!(matches!(
        read_body(usize::MAX, |_| Ok(0)),
        Err(OfflineError::Quota)
    ));
    assert!(matches!(
        read_body(1, |_| Err(OfflineError::Failed)),
        Err(OfflineError::Failed)
    ));
    Ok(())
}

fn loaded(total: u32) -> Result<Series, OfflineError> {
    let mut series = Series::new(160, 90, total, [1; 3])?;
    for route in [Route::Recipe, Route::Prepare, Route::Source] {
        assert!(series.frame_index("application/octet-stream", "0").is_err());
        series.input(route)?;
        assert!(series.input(route).is_err());
    }
    Ok(series)
}

#[test]
fn requires_ordered_opaque_frames_and_the_last_ack() -> Result<(), OfflineError> {
    let mut series = loaded(360)?;
    let mime = "application/octet-stream";
    for index in ["", "-1", "00", "+0", "0 ", "0, 0", "1", "360", "4294967296"] {
        assert!(series.frame_index(mime, index).is_err());
    }
    assert!(series.frame_index("video/mp4", "0").is_err());
    assert!(
        series
            .frame_index("application/octet-stream; x=1", "0")
            .is_err()
    );
    for index in 0..360 {
        assert!(series.finish(End::Complete).is_err());
        assert_eq!(series.frame_index(mime, &index.to_string())?, index);
        let mut pixels = vec![255; FRAME_BYTES];
        pixels[0..4].copy_from_slice(&[1, 2, 3, 255]);
        pixels[FRAME_BYTES - 4..].copy_from_slice(&[4, 5, 6, 255]);
        let stage = Cell::new(0);
        series.accept(
            index,
            pixels,
            &mut |received, rgba| {
                assert_eq!(received, index);
                assert_eq!(rgba.len(), FRAME_BYTES);
                assert_eq!(&rgba[0..4], &[1, 2, 3, 255]);
                assert_eq!(&rgba[FRAME_BYTES - 4..], &[4, 5, 6, 255]);
                assert_eq!(stage.replace(1), 0);
                Ok(())
            },
            || {
                assert_eq!(stage.replace(2), 1);
                Ok(())
            },
        )?;
        assert_eq!(stage.get(), 2);
        assert!(series.frame_index(mime, &index.to_string()).is_err());
    }
    assert!(series.frame_index(mime, "360").is_err());
    assert!(series.confirmed(Some(End::Complete)).is_err());
    series.finish(End::Complete)?;
    assert!(!series.confirmed(None)?);
    assert!(series.confirmed(Some(End::Failed)).is_err());
    assert!(series.confirmed(Some(End::Complete))?);
    assert!(series.finish(End::Complete).is_err());
    Ok(())
}

#[test]
fn explicit_failure_cannot_become_success() -> Result<(), OfflineError> {
    let mut series = loaded(1)?;
    series.finish(End::Failed)?;
    assert!(series.ensure_active().is_err());
    assert!(!series.confirmed(None)?);
    assert!(series.confirmed(Some(End::Failed)).is_err());
    assert!(series.confirmed(Some(End::Complete)).is_err());
    assert!(series.finish(End::Complete).is_err());
    Ok(())
}

#[test]
fn malformed_pixels_never_reach_the_encoder() -> Result<(), OfflineError> {
    let mut series = loaded(1)?;
    let mut transparent = vec![255; FRAME_BYTES];
    transparent[FRAME_BYTES - 1] = 254;
    let attempts = Cell::new(0);
    for pixels in [
        vec![255; FRAME_BYTES - 1],
        vec![255; FRAME_BYTES + 1],
        transparent,
    ] {
        let result = series.accept(
            0,
            pixels,
            &mut |_, _| {
                attempts.set(attempts.get() + 1);
                Ok(())
            },
            || {
                attempts.set(attempts.get() + 1);
                Ok(())
            },
        );
        assert!(matches!(result, Err(OfflineError::Integrity)));
    }
    assert_eq!(attempts.get(), 0);
    assert!(series.finish(End::Complete).is_err());
    Ok(())
}

#[test]
fn refusal_or_cancellation_prevents_completion() -> Result<(), OfflineError> {
    let mut series = loaded(1)?;
    let acknowledged = Cell::new(false);
    let refused = series.accept(
        0,
        vec![255; FRAME_BYTES],
        &mut |_, _| Err(OfflineError::Failed),
        || {
            acknowledged.set(true);
            Ok(())
        },
    );
    assert!(matches!(refused, Err(OfflineError::Failed)));
    assert!(!acknowledged.get());
    assert!(series.finish(End::Complete).is_err());

    let cancel = AtomicBool::new(false);
    let start = Instant::now();
    let deadline = Deadline::new(&cancel, start);
    deadline.check(start)?;
    assert!(matches!(
        deadline.check(start + Duration::from_secs(120)),
        Err(OfflineError::Failed)
    ));
    let cancelled = series.accept(
        0,
        vec![255; FRAME_BYTES],
        &mut |_, _| {
            cancel.store(true, Ordering::Release);
            Ok(())
        },
        || deadline.check(start),
    );
    assert!(matches!(cancelled, Err(OfflineError::Cancelled)));
    assert!(series.finish(End::Complete).is_err());
    Ok(())
}
