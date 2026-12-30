//! Fixed-rate output timing, decoded PCM and opaque top-down RGBA conversion.

use super::OfflineError;

pub(super) const WIDTH: u32 = 160;
pub(super) const HEIGHT: u32 = 90;
pub(super) const MAX_FRAMES: u32 = 360;
pub(super) const FPS: u32 = 30;
pub(super) const RATE: u32 = 48_000;
pub(super) const AAC: u32 = 1024;
const PIXELS: usize = WIDTH as usize * HEIGHT as usize;
pub(super) const FRAME_BYTES: usize = PIXELS * 4;
pub(super) const YUV_BYTES: usize = PIXELS * 3 / 2;
pub(super) const STEREO_PER_FRAME: usize = (RATE / FPS) as usize * 4;

pub(super) fn samples(frame: u32) -> u32 {
    frame * (RATE / FPS)
}

pub(super) fn ticks(n: i64, rate: u32) -> i64 {
    n * 10_000_000 / i64::from(rate)
}

pub(super) fn frame_time(frame: u32) -> (i64, i64) {
    let n = i64::from(frame);
    let start = ticks(n, FPS);
    (start, ticks(n + 1, FPS) - start)
}

pub(super) struct Audio {
    channels: usize,
    wanted: u32,
    priming: u32,
    first: Option<i64>,
    pcm: Vec<u8>,
}

impl Audio {
    pub(super) fn new(channels: u32, frames: u32, priming: u32) -> Result<Self, OfflineError> {
        if !matches!(channels, 1 | 2) || !matches!(priming, 0 | AAC) {
            return Err(OfflineError::Unsupported);
        }
        let wanted = samples(frames);
        let mut pcm = Vec::new();
        let limit = wanted.div_ceil(AAC) * AAC + priming;
        pcm.try_reserve_exact(limit as usize * 4)
            .map_err(|_| OfflineError::Quota)?;
        Ok(Self {
            channels: channels as usize,
            wanted,
            priming,
            first: None,
            pcm,
        })
    }

    pub(super) fn append(&mut self, pts: i64, data: &[u8]) -> Result<(), OfflineError> {
        let block = self.channels * 2;
        let count = self.pcm.len() / 4;
        let limit = self.wanted.div_ceil(AAC) * AAC + self.priming;
        if data.is_empty()
            || !data.len().is_multiple_of(block)
            || data.len() / block > limit as usize - count
        {
            return Err(OfflineError::Integrity);
        }
        let first = *self.first.get_or_insert(pts);
        // A single AAC edit may remain in the demuxed sequence. Windows can stamp that
        // sequence starting at +1024 samples, while other readers start at -1024 or zero.
        // Only a declared edit permits an offset. Check the entire grid from that origin.
        let start = ticks(i64::from(self.priming) * first.signum(), RATE);
        let index = i64::try_from(count).map_err(|_| OfflineError::Quota)?;
        // One 100 ns tick covers the separate truncation of the edit and 48 kHz sample time.
        if (count == 0 && start == 0 && pts != 0) || pts.abs_diff(start + ticks(index, RATE)) > 1 {
            return Err(OfflineError::Integrity);
        }
        if self.channels == 2 {
            self.pcm.extend_from_slice(data);
        } else {
            for mono in data.as_chunks::<2>().0 {
                self.pcm.extend_from_slice(mono);
                self.pcm.extend_from_slice(mono);
            }
        }
        Ok(())
    }

    pub(super) fn finish(mut self) -> Result<Vec<u8>, OfflineError> {
        let count = self.pcm.len() / 4;
        let wanted = self.wanted as usize;
        let padded = (self.wanted.div_ceil(AAC) * AAC) as usize;
        // The container edit can already have been applied. Remove a whole priming unit only
        // when the decoded length proves it is still present. A nonzero edit-origin timestamp
        // requires a complete priming block as well as the entire useful interval.
        let skip = if count > padded || self.first.is_some_and(|t| t != 0) {
            self.priming as usize
        } else {
            0
        };
        if !(wanted + skip..=padded + skip).contains(&count) {
            return Err(OfflineError::Integrity);
        }
        self.pcm.copy_within(skip * 4..(skip + wanted) * 4, 0);
        self.pcm.truncate(wanted * 4);
        Ok(self.pcm)
    }
}

pub(super) fn nv12(frame: &[u8]) -> Result<Vec<u8>, OfflineError> {
    if frame.len() != FRAME_BYTES {
        return Err(OfflineError::Invalid);
    }
    let mut output = vec![0; YUV_BYTES];
    let (luma, chroma) = output.split_at_mut(PIXELS);
    let width = WIDTH as usize;
    for y in (0..HEIGHT as usize).step_by(2) {
        for x in (0..width).step_by(2) {
            let (mut cb, mut cr) = (0, 0);
            let start = y * width + x;
            for index in [start, start + 1, start + width, start + width + 1] {
                let p = index * 4;
                if frame[p + 3] != 255 {
                    return Err(OfflineError::Invalid);
                }
                let r = i32::from(frame[p]);
                let g = i32::from(frame[p + 1]);
                let b = i32::from(frame[p + 2]);
                // BT.709 non-linear RGB to studio range. Coefficients scaled by 2^16.
                let value = 11_966 * r + 40_254 * g + 4_064 * b;
                luma[index] = octet(16 + ((value + 32_768) >> 16))?;
                cb += -6_596 * r - 22_189 * g + 28_784 * b;
                cr += 28_784 * r - 26_145 * g - 2_639 * b;
            }
            // Average each 2x2 group before rounding the interleaved Cb, Cr sample.
            let uv = (y / 2) * width + x;
            chroma[uv] = octet(128 + ((cb + 131_072) >> 18))?;
            chroma[uv + 1] = octet(128 + ((cr + 131_072) >> 18))?;
        }
    }
    Ok(output)
}

fn octet(value: i32) -> Result<u8, OfflineError> {
    u8::try_from(value).map_err(|_| OfflineError::Integrity)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rational_frames_end_on_the_pcm_boundary() {
        let mut position = 0;
        for i in 0..MAX_FRAMES {
            let (pts, duration) = frame_time(i);
            assert_eq!(pts, position);
            assert_eq!(pts, ticks(i64::from(samples(i)), RATE));
            assert!(matches!(duration, 333_333 | 333_334));
            position += duration;
        }
        assert_eq!(position, 120_000_000);
        assert_eq!(samples(MAX_FRAMES), 576_000);
    }

    #[test]
    fn preserves_nonzero_mono_samples_and_trims_declared_priming_and_padding()
    -> Result<(), OfflineError> {
        for first in [0, -i64::from(AAC)] {
            let mut audio = Audio::new(1, 1, AAC)?;
            audio.append(ticks(first, RATE), &[0; 2048])?;
            audio.append(ticks(first + 1024, RATE), &[9; 2048])?;
            audio.append(ticks(first + 2048, RATE), &[5; 2048])?;
            let pcm = audio.finish()?;
            assert_eq!(pcm.len(), STEREO_PER_FRAME);
            assert!(pcm[..4096].iter().all(|b| *b == 9));
            assert!(pcm[4096..].iter().all(|b| *b == 5));
        }
        let mut mono = Audio::new(1, 1, AAC)?;
        mono.append(0, &[1, 2].repeat(1600))?;
        assert_eq!(mono.finish()?, [1, 2, 1, 2].repeat(1600));
        let mut stereo = Audio::new(2, 1, 0)?;
        stereo.append(0, &[1, 2, 3, 4].repeat(1600))?;
        assert_eq!(stereo.finish()?, [1, 2, 3, 4].repeat(1600));
        Ok(())
    }

    #[test]
    fn windows_keeps_the_priming_packet_and_shifts_its_clock() -> Result<(), OfflineError> {
        let mut audio = Audio::new(1, MAX_FRAMES, AAC)?;
        let observed = [213_333, 426_666, 639_999, 853_333];
        for packet in 0_u32..564 {
            let time = 213_333 + ticks(i64::from(packet) * i64::from(AAC), RATE);
            if let Some(pts) = observed.get(packet as usize) {
                assert_eq!(time, *pts);
            }
            if packet == 563 {
                assert_eq!(time, 120_319_999);
            }
            let value = match packet {
                0 => 9,
                1 => 3,
                563 => 5,
                _ => 1,
            };
            audio.append(time, &[value; 2048])?;
        }
        let pcm = audio.finish()?;
        assert_eq!(pcm.len(), 576_000 * 4);
        assert!(pcm[..4096].iter().all(|n| *n == 3));
        assert!(pcm[pcm.len() - 2048..].iter().all(|n| *n == 5));
        assert!(!pcm.contains(&9));
        let mut short = Audio::new(1, 1, AAC)?;
        short.append(213_333, &[1; 4096])?;
        assert!(short.finish().is_err());
        assert!(Audio::new(1, 1, 0)?.append(213_333, &[1; 2048]).is_err());
        Ok(())
    }

    #[test]
    fn rejects_bad_pcm_lengths_gaps_and_unannounced_priming() -> Result<(), OfflineError> {
        let mut audio = Audio::new(2, 1, 0)?;
        assert!(audio.append(0, &[0; 3]).is_err());
        assert!(audio.append(0, &[0; 8196]).is_err());
        audio.append(0, &[0; 4096])?;
        assert!(audio.append(0, &[0; 4096]).is_err());
        assert!(audio.finish().is_err());
        assert!(Audio::new(1, 1, 0)?.append(-213_333, &[0; 2048]).is_err());
        Ok(())
    }

    #[test]
    fn rgba_is_top_down_studio_range_with_interleaved_chroma() -> Result<(), OfflineError> {
        let mut pixels = [0, 0, 0, 255].repeat(PIXELS);
        for at in [0, 1, WIDTH as usize, WIDTH as usize + 1] {
            pixels[at * 4] = 255;
        }
        pixels[FRAME_BYTES - 4..].fill(255);
        let plane = nv12(&pixels)?;
        assert_eq!(plane.len(), YUV_BYTES);
        assert_eq!(plane[0], 63);
        assert_eq!(plane[2], 16);
        assert_eq!(plane[PIXELS - 1], 235);
        assert_eq!(plane[PIXELS..PIXELS + 4], [102, 240, 128, 128]);
        pixels[3] = 254;
        assert!(nv12(&pixels).is_err());
        assert!(nv12(&pixels[..FRAME_BYTES - 1]).is_err());
        Ok(())
    }
}
