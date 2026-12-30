//! A single short-lived loopback endpoint for one authorized render block.

use crate::protocol::render::RenderErrorCode as Error;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use std::{
    net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream},
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

mod http;
mod io;
#[cfg(test)]
mod tests;

use http::{Request, Response};
use io::Deadline;

const LIFETIME: Duration = Duration::from_secs(30);
const MAX_LENGTH: u32 = 1024 * 1024;

pub(crate) struct Endpoint {
    listener: TcpListener,
    grant: Grant,
    expires: Instant,
}

struct Grant {
    port: u16,
    ticket: String,
    origin: String,
    length: u32,
    download: bool,
}

impl Endpoint {
    pub(crate) fn bind(extension_id: &str, length: u32, download: bool) -> Result<Self, Error> {
        if extension_id.len() != 32 || !extension_id.bytes().all(|c| (b'a'..=b'p').contains(&c)) {
            return Err(Error::Denied);
        }
        if !(1..=MAX_LENGTH).contains(&length) {
            return Err(Error::Invalid);
        }
        let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))
            .map_err(|_| Error::Failed)?;
        listener.set_nonblocking(true).map_err(|_| Error::Failed)?;
        let address = listener.local_addr().map_err(|_| Error::Failed)?;
        if address.ip() != Ipv4Addr::LOCALHOST || address.port() < 1024 {
            return Err(Error::Denied);
        }
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes).map_err(|_| Error::Failed)?;
        Ok(Self {
            listener,
            grant: Grant {
                port: address.port(),
                ticket: URL_SAFE_NO_PAD.encode(bytes),
                origin: format!("chrome-extension://{extension_id}"),
                length,
                download,
            },
            expires: Instant::now() + LIFETIME,
        })
    }

    pub(crate) fn port(&self) -> u16 {
        self.grant.port
    }

    pub(crate) fn ticket(&self) -> &str {
        &self.grant.ticket
    }

    /// The caller rechecks the session and job, then commits the offset before returning.
    pub(crate) fn serve(
        self,
        cancel: &AtomicBool,
        exchange: impl FnOnce(Option<Vec<u8>>) -> Result<Vec<u8>, Error>,
    ) -> Result<(), Error> {
        let deadline = Deadline::new(cancel, self.expires);
        let (mut stream, input, cors) = self.receive(&deadline)?;
        // No second request can exchange a block, including while publication is pending.
        drop(self.listener);
        deadline.check()?;
        let response = match exchange(input) {
            Ok(block) if self.grant.download && block.len() == self.grant.length as usize => {
                Response::Download(block)
            }
            Ok(block) if !self.grant.download && block.is_empty() => Response::Uploaded,
            Ok(_) => return deadline.refuse(&mut stream, Error::Integrity),
            Err(error) => return deadline.refuse(&mut stream, error),
        };
        deadline.for_connection().respond(
            &mut stream,
            &response,
            cors.then_some(self.grant.origin.as_str()),
        )
    }

    fn receive(
        &self,
        deadline: &Deadline<'_>,
    ) -> Result<(TcpStream, Option<Vec<u8>>, bool), Error> {
        let mut preflight = false;
        loop {
            let (mut stream, peer) = deadline.retry(|| self.listener.accept())?;
            if peer.ip() != Ipv4Addr::LOCALHOST {
                return Err(Error::Denied);
            }
            stream.set_nonblocking(true).map_err(|_| Error::Failed)?;
            let transfer = deadline.for_connection();
            match transfer.receive(&mut stream, &self.grant) {
                Ok(Request::Preflight) if !preflight => {
                    preflight = true;
                    transfer.respond(
                        &mut stream,
                        &Response::Preflight(self.grant.download),
                        Some(&self.grant.origin),
                    )?;
                }
                Ok(Request::Preflight) => return transfer.refuse(&mut stream, Error::Denied),
                Ok(Request::Upload(block)) => return Ok((stream, Some(block), true)),
                Ok(Request::Download { cors }) => return Ok((stream, None, cors)),
                Err(error) => return transfer.refuse(&mut stream, error),
            }
        }
    }
}
