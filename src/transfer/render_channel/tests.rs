use super::{Endpoint, Error, Grant, MAX_LENGTH, Request, Response, URL_SAFE_NO_PAD};
use base64::Engine as _;
use std::{
    io::{ErrorKind, Read, Write},
    net::{Ipv4Addr, Shutdown, SocketAddrV4, TcpStream},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const CLIENT: &str = "abcdefghijklmnopabcdefghijklmnop";
const FIRST: &[u8] = &[0, 1, 2, 3, 4, 5, 6];
const SECOND: &[u8] = &[7, 8, 9, 10, 11, 12, 13, 14, 15];
const FIRST_DIGEST: &str = "sha-256=:VzVawzA8FI8RrvfLF5RWuSMs3jOoGN/aLC/LkyV0mms=:";
const SECOND_DIGEST: &str = "sha-256=:/1eObw1H4zmjAqMVxGLKYarYIIBCNHqTz5g3Du7C69c=:";

fn grant(download: bool) -> Grant {
    Grant {
        port: 31234,
        ticket: URL_SAFE_NO_PAD.encode([7; 32]),
        origin: format!("chrome-extension://{CLIENT}"),
        length: if download { 9 } else { 7 },
        download,
    }
}

fn upload(grant: &Grant) -> String {
    format!(
        "PUT /render-jobs-v1/block HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nOrigin: {}\r\nAuthorization: Bearer {}\r\nContent-Length: 7\r\nContent-Type: application/octet-stream\r\nContent-Digest: {FIRST_DIGEST}",
        grant.port, grant.origin, grant.ticket,
    )
}

fn download(grant: &Grant) -> String {
    format!(
        "GET /render-jobs-v1/block HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}",
        grant.port, grant.ticket,
    )
}

fn options(grant: &Grant) -> String {
    format!(
        "OPTIONS /render-jobs-v1/block HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nOrigin: {}\r\nAccess-Control-Request-Method: PUT\r\nAccess-Control-Request-Headers: authorization,content-digest,content-type",
        grant.port, grant.origin,
    )
}

#[test]
fn shared_block_vectors_check_digest_and_length() -> Result<(), Error> {
    let grant = grant(false);
    let head = upload(&grant);
    let accepted = Request::parse(&grant, &head, |length| {
        assert_eq!(length, FIRST.len());
        Ok(FIRST.to_vec())
    })?;
    assert!(matches!(accepted, Request::Upload(bytes) if bytes == FIRST));
    for (header, bytes) in [
        (
            head.replace(
                FIRST_DIGEST,
                "sha-256=:F+iNsYev1iwW5d6/PmUnzQBrwBK8kLUagQzYDC1RH0M=:",
            ),
            FIRST,
        ),
        (head.replace("Length: 7", "Length: 6"), &FIRST[..6]),
        (
            head.replace(&format!("\r\nContent-Digest: {FIRST_DIGEST}"), ""),
            FIRST,
        ),
        (
            head.replace(
                FIRST_DIGEST,
                "sha-256=:vkXLJgW/Nr695oSEGijw/UPGmFCj3OX+26aZKO46iZE=:",
            ),
            FIRST,
        ),
        (head.clone(), &FIRST[..6]),
        (head.clone(), SECOND),
        (head.replace("mms=:", "mms:"), FIRST),
        (
            head.replace(FIRST_DIGEST, &FIRST_DIGEST.replace('/', "_")),
            FIRST,
        ),
        (format!("{head}\r\nCONTENT-DIGEST: {FIRST_DIGEST}"), FIRST),
        (format!("{head}, {FIRST_DIGEST}"), FIRST),
    ] {
        assert!(Request::parse(&grant, &header, |_| Ok(bytes.to_vec())).is_err());
    }
    let reply = Response::Download(SECOND.to_vec()).head(None);
    assert!(reply.contains(&format!("Content-Digest: {SECOND_DIGEST}\r\n")));
    assert_eq!(reply.matches("Content-Digest:").count(), 1);
    assert!(!reply.contains("Access-Control-"));
    Ok(())
}

#[test]
fn untrusted_headers_do_not_trigger_body_reads() {
    let grant = grant(false);
    let head = upload(&grant);
    let mut invalid = vec![
        head.replace("PUT ", "GET "),
        head.replace("block ", "block?extra "),
        head.replace("HTTP/1.1", "HTTP/1.0"),
        head.replace("127.0.0.1", "localhost"),
        head.replace("31234", "31235"),
        head.replace("Host:", "Absent:"),
        head.replace("Origin:", "Absent:"),
        head.replace(&grant.origin, "https://example.invalid"),
        head.replace("Bearer ", "Basic "),
        head.replace(&grant.ticket, "wrong"),
        head.replace(&grant.ticket, &format!("{}=", grant.ticket)),
        head.replace("Authorization:", "Authorization :"),
        head.replace("Authorization:", "Authorization:\n"),
        head.replace("Length: 7", "Length: 07"),
        head.replace("Length: 7", "Length: 99999999999999999999"),
        head.replace("application/octet-stream", "text/plain"),
        format!("{head}\r\nauthorization: Bearer {}", grant.ticket),
        format!("{head}\r\ncontent-length: 7"),
        format!("{head}\r\nORIGIN: {}", grant.origin),
        format!("{head}\r\nHOST: 127.0.0.1:31234"),
    ];
    for field in [
        "Transfer-Encoding: chunked",
        "TE: trailers",
        "Cookie: a=b",
        "Range: bytes=0-6",
        "Content-Encoding: gzip",
        "Content-Range: bytes 0-6/7",
        "Trailer: Content-Digest",
        "Expect: 100-continue",
        "Connection: Upgrade",
        "If-None-Match: *",
        "Proxy-Authorization: X",
        "X: \0",
    ] {
        invalid.push(format!("{head}\r\n{field}"));
    }
    for header in invalid {
        let mut read = false;
        let result = Request::parse(&grant, &header, |_| {
            read = true;
            Ok(FIRST.to_vec())
        });
        assert!(result.is_err());
        assert!(!read);
    }
}

#[test]
fn download_and_preflight_never_allow_site_origins() {
    let get = grant(true);
    let head = download(&get);
    let parse = |head: &str| Request::parse(&get, head, |_| Ok(Vec::new()));
    assert!(matches!(
        parse(&head),
        Ok(Request::Download { cors: false })
    ));
    let origin = format!("{head}\r\nOrigin: {}", get.origin);
    assert!(matches!(
        parse(&origin),
        Ok(Request::Download { cors: true })
    ));
    for extra in [
        "Origin: null",
        "Origin: https://example.invalid",
        "Content-Length: 1",
        "Content-Digest: other",
        "Content-Type: application/octet-stream",
    ] {
        assert!(parse(&format!("{head}\r\n{extra}")).is_err());
    }
    assert!(parse(&upload(&get)).is_err());
    let put = grant(false);
    let preflight = options(&put);
    let parse = |head: &str| Request::parse(&put, head, |_| Ok(Vec::new()));
    assert!(matches!(parse(&preflight), Ok(Request::Preflight)));
    for bad in [
        preflight.replace("PUT", "GET"),
        preflight.replace(&put.origin, "https://example.invalid"),
        preflight.replace("authorization,", ""),
        preflight.replace("content-type", "cookie"),
        format!("{preflight}\r\nAuthorization: Bearer {}", put.ticket),
        format!("{preflight},authorization"),
    ] {
        assert!(parse(&bad).is_err());
    }
}

#[test]
fn invalid_grants_do_not_open_a_listener() {
    for extension in ["", "invalid", "abcdefghijklmnopabcdefghijklmnox"] {
        assert!(matches!(
            Endpoint::bind(extension, 1, false),
            Err(Error::Denied)
        ));
    }
    for size in [0, MAX_LENGTH + 1, u32::MAX] {
        assert!(matches!(
            Endpoint::bind(CLIENT, size, true),
            Err(Error::Invalid)
        ));
    }
}

#[test]
fn cancelling_between_socket_attempts_stops_retries() {
    let cancel = AtomicBool::new(false);
    let deadline = super::Deadline::new(&cancel, Instant::now() + super::LIFETIME);
    let mut calls = 0;
    let result: Result<(), Error> = deadline.retry(|| {
        calls += 1;
        cancel.store(true, Ordering::Release);
        Err(ErrorKind::Interrupted.into())
    });
    assert_eq!(result, Err(Error::Cancelled));
    assert_eq!(calls, 1);
}

fn queue(endpoint: &Endpoint, head: &str, body: &[u8]) -> Result<TcpStream, Error> {
    let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, endpoint.port());
    let timeout = Duration::from_secs(3);
    let mut stream =
        TcpStream::connect_timeout(&address.into(), timeout).map_err(|_| Error::Failed)?;
    stream
        .set_write_timeout(Some(timeout))
        .and_then(|()| stream.set_read_timeout(Some(timeout)))
        .and_then(|()| stream.write_all(head.as_bytes()))
        .and_then(|()| stream.write_all(b"\r\n\r\n"))
        .and_then(|()| stream.write_all(body))
        .and_then(|()| stream.shutdown(Shutdown::Write))
        .map_err(|_| Error::Failed)?;
    Ok(stream)
}

fn response(mut stream: TcpStream) -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).map_err(|_| Error::Failed)?;
    Ok(bytes)
}

#[test]
fn rejects_corruption_and_replay() -> Result<(), Error> {
    let endpoint = Endpoint::bind(CLIENT, 7, false)?;
    let head = upload(&endpoint.grant);
    let corrupt = queue(&endpoint, &head, &[5; 7])?;
    let mut replay = queue(&endpoint, &head, FIRST)?;
    let mut committed = false;
    let result = endpoint.serve(&AtomicBool::new(false), |_| {
        committed = true;
        Ok(Vec::new())
    });
    assert_eq!(result, Err(Error::Integrity));
    assert!(!committed);
    assert!(response(corrupt)?.starts_with(b"HTTP/1.1 403 "));
    match replay.read(&mut [0]) {
        Ok(0) => Ok(()),
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted
            ) =>
        {
            Ok(())
        }
        _ => Err(Error::Failed),
    }
}

#[test]
fn one_preflight_allows_one_authenticated_upload() -> Result<(), Error> {
    let endpoint = Endpoint::bind(CLIENT, 7, false)?;
    let expected = format!("Access-Control-Allow-Origin: {}\r\n", endpoint.grant.origin);
    let preflight = queue(&endpoint, &options(&endpoint.grant), &[])?;
    let actual = queue(&endpoint, &upload(&endpoint.grant), FIRST)?;
    endpoint.serve(&AtomicBool::new(false), |body| {
        assert_eq!(body.as_deref(), Some(FIRST));
        Ok(Vec::new())
    })?;
    let headers = String::from_utf8(response(preflight)?).map_err(|_| Error::Invalid)?;
    assert!(headers.starts_with("HTTP/1.1 204 "));
    assert!(headers.contains(&expected));
    assert!(headers.contains("Access-Control-Allow-Methods: PUT\r\n"));
    assert!(response(actual)?.starts_with(b"HTTP/1.1 204 "));
    Ok(())
}

#[test]
fn truncated_upload_preserves_the_previous_offset() -> Result<(), Error> {
    let endpoint = Endpoint::bind(CLIENT, 7, false)?;
    let client = queue(&endpoint, &upload(&endpoint.grant), &FIRST[..6])?;
    let result = endpoint.serve(&AtomicBool::new(false), |_| Err(Error::Conflict));
    assert_eq!(result, Err(Error::Integrity));
    assert!(response(client)?.starts_with(b"HTTP/1.1 403 "));
    Ok(())
}

#[test]
fn only_a_committed_upload_returns_204() -> Result<(), Error> {
    let cancel = AtomicBool::new(false);
    for outcome in [Ok(Vec::new()), Ok(vec![0]), Err(Error::Quota)] {
        let endpoint = Endpoint::bind(CLIENT, 7, false)?;
        assert_eq!(endpoint.ticket().len(), 43);
        let decoded = URL_SAFE_NO_PAD
            .decode(endpoint.ticket())
            .map_err(|_| Error::Invalid)?;
        assert_eq!(decoded.len(), 32);
        assert_eq!(URL_SAFE_NO_PAD.encode(decoded), endpoint.ticket());
        let client = queue(&endpoint, &upload(&endpoint.grant), FIRST)?;
        let success = matches!(&outcome, Ok(bytes) if bytes.is_empty());
        let result = endpoint.serve(&cancel, |body| {
            assert_eq!(body.as_deref(), Some(FIRST));
            outcome
        });
        let reply = response(client)?;
        assert_eq!(result.is_ok(), success);
        assert_eq!(reply.starts_with(b"HTTP/1.1 204 "), success);
        assert!(reply.ends_with(b"\r\n\r\n"));
    }
    Ok(())
}

#[test]
fn get_returns_only_the_authorized_block() -> Result<(), Error> {
    for block in [SECOND, FIRST] {
        let endpoint = Endpoint::bind(CLIENT, 9, true)?;
        let client = queue(&endpoint, &download(&endpoint.grant), &[])?;
        let result = endpoint.serve(&AtomicBool::new(false), |body| {
            assert!(body.is_none());
            Ok(block.to_vec())
        });
        let reply = response(client)?;
        if block == SECOND {
            result?;
            let end = reply
                .windows(4)
                .position(|part| part == b"\r\n\r\n")
                .ok_or(Error::Invalid)?;
            let head = str::from_utf8(&reply[..end]).map_err(|_| Error::Invalid)?;
            assert!(head.starts_with("HTTP/1.1 200 "));
            assert!(head.contains("Content-Length: 9\r\n"));
            assert!(head.contains(&format!("Content-Digest: {SECOND_DIGEST}")));
            assert!(!head.contains("Access-Control-"));
            assert_eq!(&reply[end + 4..], SECOND);
        } else {
            assert_eq!(result, Err(Error::Integrity));
            assert!(reply.starts_with(b"HTTP/1.1 403 "));
            assert!(reply.ends_with(b"\r\n\r\n"));
        }
    }
    Ok(())
}

#[test]
fn cancelled_or_expired_grants_never_enter_exchange() -> Result<(), Error> {
    let cancel = AtomicBool::new(true);
    let endpoint = Endpoint::bind(CLIENT, MAX_LENGTH, false)?;
    assert_eq!(
        endpoint.serve(&cancel, |_| Err(Error::Conflict)),
        Err(Error::Cancelled)
    );
    cancel.store(false, Ordering::Release);
    let mut endpoint = Endpoint::bind(CLIENT, MAX_LENGTH, true)?;
    endpoint.expires = Instant::now();
    assert_eq!(
        endpoint.serve(&cancel, |_| Err(Error::Conflict)),
        Err(Error::Expired)
    );
    Ok(())
}

#[test]
fn interrupted_or_repeated_requests_never_commit() -> Result<(), Error> {
    let cancel = AtomicBool::new(false);
    let fail = |_| Err(Error::Conflict);
    let endpoint = Endpoint::bind(CLIENT, 7, false)?;
    let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, endpoint.port());
    let mut client = TcpStream::connect_timeout(&address.into(), Duration::from_secs(3))
        .map_err(|_| Error::Failed)?;
    client
        .write_all(b"PUT /render-jobs-v1/")
        .and_then(|()| client.shutdown(Shutdown::Write))
        .map_err(|_| Error::Failed)?;
    assert_eq!(endpoint.serve(&cancel, fail), Err(Error::Invalid));
    assert!(response(client)?.starts_with(b"HTTP/1.1 403 "));

    let endpoint = Endpoint::bind(CLIENT, 7, false)?;
    let first = queue(&endpoint, &options(&endpoint.grant), &[])?;
    let duplicate = queue(&endpoint, &options(&endpoint.grant), &[])?;
    assert_eq!(endpoint.serve(&cancel, fail), Err(Error::Denied));
    assert!(response(first)?.starts_with(b"HTTP/1.1 204 "));
    assert!(response(duplicate)?.starts_with(b"HTTP/1.1 403 "));

    let endpoint = Endpoint::bind(CLIENT, 7, false)?;
    let client = queue(&endpoint, &upload(&endpoint.grant), FIRST)?;
    assert_eq!(
        endpoint.serve(&cancel, |_| Err(Error::Quota)),
        Err(Error::Quota)
    );
    assert!(response(client)?.starts_with(b"HTTP/1.1 403 "));
    Ok(())
}
