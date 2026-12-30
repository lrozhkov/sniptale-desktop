//! Only bytes verified by the build for this exact compositor may enter the surface.

type Asset = (&'static str, &'static [u8]);

#[cfg(not(sniptale_render_engine))]
pub(super) fn asset(_path: &str) -> Option<Asset> {
    None
}

#[cfg(sniptale_render_engine)]
pub(super) fn asset(path: &str) -> Option<Asset> {
    match path {
        "/index.html" => Some((
            "text/html",
            include_bytes!(concat!(env!("OUT_DIR"), "/index.html")),
        )),
        "/engine.js" => Some((
            "text/javascript",
            include_bytes!(concat!(env!("OUT_DIR"), "/engine.js")),
        )),
        _ => None,
    }
}

#[cfg(test)]
#[test]
fn only_admitted_documents_can_be_served() {
    for name in ["/index.html", "/engine.js"] {
        assert_eq!(asset(name).is_some(), cfg!(sniptale_render_engine));
    }
    for name in [
        "/manifest.json",
        "/engine.js?v=1",
        "/../engine.js",
        "/",
        "/job/source",
    ] {
        assert!(asset(name).is_none());
    }
}
