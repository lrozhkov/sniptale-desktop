//! Strict HTTP/1.1 framing for the single render block route.

use super::{Error, Grant};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const ROUTE: &str = "/render-jobs-v1/block HTTP/1.1";

fn digest(bytes: &[u8]) -> String {
    format!("sha-256=:{}:", STANDARD.encode(Sha256::digest(bytes)))
}

pub(super) enum Request {
    Preflight,
    Upload(Vec<u8>),
    Download { cors: bool },
}

impl Request {
    pub(super) fn parse(
        grant: &Grant,
        head: &str,
        read: impl FnOnce(usize) -> Result<Vec<u8>, Error>,
    ) -> Result<Self, Error> {
        let mut lines = head.split("\r\n");
        let (method, route) = lines
            .next()
            .and_then(|line| line.split_once(' '))
            .ok_or(Error::Invalid)?;
        let headers = headers(lines)?;
        let value = |name: &str| headers.get(name).copied();
        if route != ROUTE || value("host") != Some(format!("127.0.0.1:{}", grant.port).as_str()) {
            return Err(Error::Denied);
        }
        let origin = value("origin");
        let cors = origin == Some(grant.origin.as_str());
        // Chromium can omit Origin on an extension GET. A site origin never qualifies.
        if !cors && (method != "GET" || origin.is_some()) {
            return Err(Error::Denied);
        }
        let empty = matches!(value("content-length"), None | Some("0"))
            && value("content-type").is_none()
            && value("content-digest").is_none();
        let direction = if grant.download { "GET" } else { "PUT" };
        if method == "OPTIONS" {
            if !empty
                || value("authorization").is_some()
                || value("access-control-request-method") != Some(direction)
                || !matches!(
                    value("access-control-request-private-network"),
                    None | Some("true")
                )
                || !preflight_headers(value("access-control-request-headers"), grant.download)
                || !read(0)?.is_empty()
            {
                return Err(Error::Denied);
            }
            return Ok(Self::Preflight);
        }
        if method != direction
            || value("authorization") != Some(format!("Bearer {}", grant.ticket).as_str())
            || headers.keys().any(|key| key.starts_with("access-control-"))
        {
            return Err(Error::Denied);
        }
        if grant.download {
            if !empty || !read(0)?.is_empty() {
                return Err(Error::Invalid);
            }
            return Ok(Self::Download { cors });
        }
        if value("content-type") != Some("application/octet-stream")
            || value("content-length") != Some(grant.length.to_string().as_str())
        {
            return Err(Error::Invalid);
        }
        let expected = value("content-digest").ok_or(Error::Integrity)?;
        let length = grant.length as usize;
        let block = read(length)?;
        if block.len() != length || digest(&block) != expected {
            return Err(Error::Integrity);
        }
        Ok(Self::Upload(block))
    }
}

fn headers<'a>(lines: impl Iterator<Item = &'a str>) -> Result<BTreeMap<String, &'a str>, Error> {
    let mut headers = BTreeMap::new();
    for line in lines {
        let (name, value) = line.split_once(':').ok_or(Error::Invalid)?;
        let name = name.to_ascii_lowercase();
        let value = value.trim_matches([' ', '\t']);
        if name.is_empty()
            || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
            || !value.bytes().all(|c| c == b'\t' || (32..127).contains(&c))
            || name.starts_with("if-")
            || name.starts_with("proxy-")
            || (name.starts_with("content-")
                && !matches!(
                    name.as_str(),
                    "content-type" | "content-length" | "content-digest"
                ))
            || matches!(
                name.as_str(),
                "transfer-encoding"
                    | "te"
                    | "trailer"
                    | "expect"
                    | "range"
                    | "cookie"
                    | "cookie2"
                    | "upgrade"
            )
            || (name == "connection"
                && !value.eq_ignore_ascii_case("close")
                && !value.eq_ignore_ascii_case("keep-alive"))
            || headers.insert(name, value).is_some()
        {
            return Err(Error::Invalid);
        }
    }
    Ok(headers)
}

fn preflight_headers(requested: Option<&str>, download: bool) -> bool {
    let mut found = 0;
    for header in requested.unwrap_or_default().split(',') {
        let bit = match header.trim().to_ascii_lowercase().as_str() {
            "authorization" => 1,
            "content-type" if !download => 2,
            "content-digest" if !download => 4,
            _ => return false,
        };
        if found & bit != 0 {
            return false;
        }
        found |= bit;
    }
    found == if download { 1 } else { 7 }
}

pub(super) enum Response {
    Preflight(bool),
    Uploaded,
    Download(Vec<u8>),
    Refused,
}

impl Response {
    pub(super) fn head(&self, origin: Option<&str>) -> String {
        let cors = origin.map_or_else(String::new, |origin| {
            format!("Access-Control-Allow-Origin: {origin}\r\nVary: Origin\r\nAccess-Control-Expose-Headers: Content-Digest, Content-Length\r\n")
        });
        let (status, extra) = match self {
            Self::Preflight(download) => {
                let method = if *download { "GET" } else { "PUT" };
                let fields = if *download {
                    "Authorization"
                } else {
                    "Authorization, Content-Type, Content-Digest"
                };
                (
                    "204 No Content",
                    format!(
                        "Access-Control-Allow-Methods: {method}\r\nAccess-Control-Allow-Headers: {fields}\r\nAccess-Control-Allow-Private-Network: true\r\nAccess-Control-Max-Age: 0\r\n"
                    ),
                )
            }
            Self::Uploaded => ("204 No Content", String::new()),
            Self::Download(bytes) => (
                "200 OK",
                format!(
                    "Content-Type: application/octet-stream\r\nContent-Length: {}\r\nContent-Digest: {}\r\n",
                    bytes.len(),
                    digest(bytes),
                ),
            ),
            Self::Refused => ("403 Forbidden", "Content-Length: 0\r\n".to_owned()),
        };
        format!(
            "HTTP/1.1 {status}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n{cors}{extra}\r\n"
        )
    }
}
