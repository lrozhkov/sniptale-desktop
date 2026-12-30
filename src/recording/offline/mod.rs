//! Offline execution has a private composition surface and a synchronous frame handoff.

#[cfg(windows)]
mod assets;
#[cfg(any(windows, test))]
mod media;
mod web;

#[cfg(windows)]
use assets::asset;
#[cfg(windows)]
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU16, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OfflineError {
    Unsupported,
    Invalid,
    Integrity,
    Quota,
    Cancelled,
    Failed,
}

#[cfg(windows)]
pub(crate) struct RenderInput {
    pub(crate) prepare: Vec<u8>,
    pub(crate) recipe: Vec<u8>,
    pub(crate) source: Vec<u8>,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) frames: u32,
    pub(crate) progress: Arc<AtomicU16>,
    pub(crate) runtime: PathBuf,
}

#[cfg(windows)]
enum Event {
    Frame(u32, Vec<u8>),
    Complete,
}

#[cfg(windows)]
fn encode(
    input: &RenderInput,
    cancel: &AtomicBool,
    frames: &Receiver<Event>,
    ack: &SyncSender<Result<(), OfflineError>>,
) -> Result<Vec<u8>, OfflineError> {
    // The pinned compositor checks the source tracks before sending frame zero.
    // A refused composition must never submit the source to a second decoder.
    let mut encoder = None;
    while !cancel.load(Ordering::Acquire) {
        match frames.recv().map_err(|_| OfflineError::Cancelled)? {
            Event::Frame(index, rgba) => {
                if cancel.load(Ordering::Acquire) {
                    return Err(OfflineError::Cancelled);
                }
                let writer = match encoder.as_mut() {
                    Some(writer) => writer,
                    None if index == 0 => encoder.insert(media::Encoder::new(
                        &input.source,
                        input.width,
                        input.height,
                        input.frames,
                    )?),
                    None => return Err(OfflineError::Invalid),
                };
                let result = writer.write_rgba(index, &rgba);
                ack.send(result).map_err(|_| OfflineError::Cancelled)?;
                result?;
                let units = u16::try_from((index + 1) * 1000 / input.frames)
                    .map_err(|_| OfflineError::Invalid)?;
                input.progress.store(units, Ordering::Relaxed);
            }
            Event::Complete => return encoder.ok_or(OfflineError::Invalid)?.finish(),
        }
    }
    Err(OfflineError::Cancelled)
}

#[cfg(windows)]
fn received(
    receiver: &Receiver<Result<(), OfflineError>>,
    cancel: &AtomicBool,
) -> Result<(), OfflineError> {
    let start = Instant::now();
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err(OfflineError::Cancelled);
        }
        match receiver.recv_timeout(Duration::from_millis(25)) {
            Ok(ack) => return ack,
            Err(mpsc::RecvTimeoutError::Timeout) if start.elapsed() < Duration::from_secs(30) => (),
            Err(_) => return Err(OfflineError::Failed),
        }
    }
}

#[cfg(windows)]
pub(crate) fn render(
    input: &RenderInput,
    cancel: &Arc<AtomicBool>,
) -> Result<Vec<u8>, OfflineError> {
    thread::scope(|scope| {
        let (send, frames) = mpsc::sync_channel(1);
        let (ack, receiver) = mpsc::sync_channel(1);
        let encoder = thread::Builder::new()
            .spawn_scoped(scope, move || encode(input, cancel, &frames, &ack))
            .map_err(|_| OfflineError::Failed)?;
        let deliver = send.clone();
        let stopping = Arc::clone(cancel);
        let done = web::compose(input, cancel, move |index, bytes| {
            deliver
                .send(Event::Frame(index, bytes))
                .map_err(|_| OfflineError::Failed)?;
            received(&receiver, &stopping)
        })
        .and_then(|()| send.send(Event::Complete).map_err(|_| OfflineError::Failed));
        drop(send);
        let output = encoder.join().map_err(|_| OfflineError::Failed)?;
        if let Err(error) = done {
            return match output {
                Err(why) if why != OfflineError::Cancelled => Err(why),
                _ => Err(error),
            };
        }
        if cancel.load(Ordering::Acquire) {
            return Err(OfflineError::Cancelled);
        }
        output
    })
}

#[cfg(all(windows, not(test)))]
pub(crate) fn available() -> bool {
    asset("/index.html").is_some()
        && asset("/engine.js").is_some()
        && web::available()
        && thread::Builder::new()
            .spawn(media::available)
            .is_ok_and(|handle| handle.join().is_ok_and(|ok| ok))
}

#[cfg(all(windows, test))]
mod tests {
    use super::*;

    #[test]
    fn refusal_before_first_frame_never_opens_source() {
        let input = RenderInput {
            prepare: Vec::new(),
            recipe: Vec::new(),
            source: Vec::new(),
            width: 160,
            height: 90,
            frames: 360,
            progress: Arc::default(),
            runtime: PathBuf::new(),
        };
        let (sender, frames) = mpsc::sync_channel(1);
        let (ack, replies) = mpsc::sync_channel(1);
        drop(sender);
        let output = encode(&input, &AtomicBool::new(false), &frames, &ack);
        assert!(matches!(output, Err(OfflineError::Cancelled)));
        assert!(replies.try_recv().is_err());
        assert_eq!(input.progress.load(Ordering::Acquire), 0);
    }
}
