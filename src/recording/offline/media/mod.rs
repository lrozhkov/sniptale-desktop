//! One closed, in-memory AVC/AAC profile. The caller owns cancellation by dropping this encoder.

mod budget;
mod color;
mod container;
#[cfg(windows)]
mod formats;
#[cfg(windows)]
mod reader;
mod samples;
#[cfg(windows)]
mod stream;
#[cfg(windows)]
mod transform;
#[cfg(windows)]
mod writer;

use super::OfflineError;
use samples::STEREO_PER_FRAME;
#[cfg(windows)]
use samples::{HEIGHT, MAX_FRAMES, WIDTH, nv12};
#[cfg(windows)]
use writer::{Apartment, Writer};

const LIMIT: usize = 16 * 1024 * 1024;

#[cfg(windows)]
pub(super) struct Encoder {
    // All transforms and the sink must drop before MFShutdown and CoUninitialize.
    writer: Option<Writer>,
    pcm: Vec<u8>,
    frames: u32,
    next: u32,
    _apartment: Apartment,
}

#[cfg(windows)]
impl Encoder {
    pub(super) fn new(
        source: &[u8],
        width: u32,
        height: u32,
        frames: u32,
    ) -> Result<Self, OfflineError> {
        if width != WIDTH || height != HEIGHT || !(1..=MAX_FRAMES).contains(&frames) {
            return Err(OfflineError::Unsupported);
        }
        let priming = container::validate(source, frames)?;
        let apartment = Apartment::start()?;
        let pcm = reader::input(source, frames, priming)?;
        Ok(Self {
            writer: Some(Writer::new()?),
            pcm,
            frames,
            next: 0,
            _apartment: apartment,
        })
    }

    pub(super) fn write_rgba(&mut self, index: u32, frame: &[u8]) -> Result<(), OfflineError> {
        // Any partial submit invalidates both timelines. A retry must start a fresh job.
        let mut writer = self.writer.take().ok_or(OfflineError::Failed)?;
        let audio = frame_audio(&self.pcm, self.next, self.frames, index)?;
        writer.write(index, &nv12(frame)?, audio)?;
        self.next += 1;
        self.writer = Some(writer);
        Ok(())
    }

    pub(super) fn finish(mut self) -> Result<Vec<u8>, OfflineError> {
        if self.next != self.frames {
            return Err(OfflineError::Invalid);
        }
        let bytes = self
            .writer
            .take()
            .ok_or(OfflineError::Failed)?
            .finish(self.frames)?;
        drop(self.pcm);
        reader::verify(&bytes, self.frames)?;
        Ok(bytes)
    }
}

fn frame_audio(pcm: &[u8], next: u32, total: u32, index: u32) -> Result<&[u8], OfflineError> {
    if index != next || index >= total || total > samples::MAX_FRAMES {
        return Err(OfflineError::Invalid);
    }
    let start = index as usize * STEREO_PER_FRAME;
    pcm.get(start..start + STEREO_PER_FRAME)
        .ok_or(OfflineError::Integrity)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_out_of_order_duplicate_and_incomplete_audio_before_submit()
    -> Result<(), OfflineError> {
        let mut pcm = vec![1; STEREO_PER_FRAME * 2];
        pcm[STEREO_PER_FRAME..].fill(2);
        assert!(frame_audio(&pcm, 0, 2, 0)?.iter().all(|n| *n == 1));
        assert!(frame_audio(&pcm, 1, 2, 1)?.iter().all(|n| *n == 2));
        for (next, index) in [(0, 1), (1, 0), (2, 2), (0, u32::MAX)] {
            assert!(matches!(
                frame_audio(&pcm, next, 2, index),
                Err(OfflineError::Invalid)
            ));
        }
        pcm.pop();
        assert!(matches!(
            frame_audio(&pcm, 1, 2, 1),
            Err(OfflineError::Integrity)
        ));
        Ok(())
    }
}

#[cfg(all(windows, not(test)))]
pub(super) fn available() -> bool {
    let Ok(_apartment) = Apartment::start() else {
        return false;
    };
    transform::decoders_available() && Writer::new().is_ok()
}
