//! All sockets are nonblocking. A slow peer cannot extend a grant or prevent shutdown.

use super::{Error, Grant, Request, Response};
use std::{
    io::{self, ErrorKind, Read, Write},
    net::TcpStream,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

const HEADER_LIMIT: usize = 16 * 1024;
const CONNECTION_LIMIT: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(5);

pub(super) struct Deadline<'a> {
    cancel: &'a AtomicBool,
    expires: Instant,
}

impl<'a> Deadline<'a> {
    pub(super) fn new(cancel: &'a AtomicBool, expires: Instant) -> Self {
        Self { cancel, expires }
    }

    pub(super) fn for_connection(&self) -> Self {
        Self::new(
            self.cancel,
            self.expires.min(Instant::now() + CONNECTION_LIMIT),
        )
    }

    pub(super) fn check(&self) -> Result<(), Error> {
        if self.cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        if Instant::now() >= self.expires {
            return Err(Error::Expired);
        }
        Ok(())
    }

    pub(super) fn retry<T>(
        &self,
        mut operation: impl FnMut() -> io::Result<T>,
    ) -> Result<T, Error> {
        loop {
            self.check()?;
            match operation() {
                Ok(value) => return Ok(value),
                Err(error) if error.kind() == ErrorKind::WouldBlock => thread::park_timeout(POLL),
                Err(error) if error.kind() == ErrorKind::Interrupted => (),
                Err(_) => return Err(Error::Failed),
            }
        }
    }

    pub(super) fn receive(&self, stream: &mut TcpStream, grant: &Grant) -> Result<Request, Error> {
        let mut buffer = vec![0; HEADER_LIMIT];
        let mut used = 0;
        while used < HEADER_LIMIT {
            let start = used.saturating_sub(3);
            let read = self.retry(|| stream.read(&mut buffer[used..]))?;
            if read == 0 {
                return Err(Error::Invalid);
            }
            used += read;
            if let Some(position) = buffer[start..used]
                .windows(4)
                .position(|v| v == b"\r\n\r\n")
            {
                let end = start + position;
                let head = str::from_utf8(&buffer[..end]).map_err(|_| Error::Invalid)?;
                let initial = &buffer[end + 4..used];
                return Request::parse(grant, head, |length| self.body(stream, initial, length));
            }
        }
        Err(Error::Invalid)
    }

    fn body(
        &self,
        stream: &mut TcpStream,
        initial: &[u8],
        length: usize,
    ) -> Result<Vec<u8>, Error> {
        if initial.len() > length {
            return Err(Error::Integrity);
        }
        let mut body = vec![0; length];
        let mut used = initial.len();
        body[..used].copy_from_slice(initial);
        while used < length {
            let read = self.retry(|| stream.read(&mut body[used..]))?;
            if read == 0 {
                return Err(Error::Integrity);
            }
            used += read;
        }
        // HTTP length defines the body boundary. Refuse any queued pipelined bytes.
        match stream.peek(&mut [0]) {
            Ok(0) => Ok(body),
            Err(error) if error.kind() == ErrorKind::WouldBlock => Ok(body),
            _ => Err(Error::Integrity),
        }
    }

    fn send(&self, stream: &mut TcpStream, mut bytes: &[u8]) -> Result<(), Error> {
        while !bytes.is_empty() {
            let written = self.retry(|| stream.write(bytes))?;
            if written == 0 {
                return Err(Error::Failed);
            }
            bytes = &bytes[written..];
        }
        Ok(())
    }

    pub(super) fn respond(
        &self,
        stream: &mut TcpStream,
        response: &Response,
        origin: Option<&str>,
    ) -> Result<(), Error> {
        self.send(stream, response.head(origin).as_bytes())?;
        if let Response::Download(bytes) = response {
            self.send(stream, bytes)?;
        }
        Ok(())
    }

    pub(super) fn refuse<T>(&self, stream: &mut TcpStream, error: Error) -> Result<T, Error> {
        self.respond(stream, &Response::Refused, None)?;
        Err(error)
    }
}
