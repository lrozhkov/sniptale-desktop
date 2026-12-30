//! Admission for the two compressed streams of the fixed in-memory profile.

use super::{
    LIMIT, OfflineError,
    samples::{AAC, FRAME_BYTES, MAX_FRAMES, samples},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Track {
    Video,
    Audio,
}

// Only our fixed two-track MP4 enters the muxer. Each codec header is limited to 4 KiB.
// Reserve a further 56 KiB for the static boxes, including the final colour description.
// No job-supplied metadata or third stream is passed to the sink.
pub(super) const MAX_CODEC_HEADER: u32 = 4096;
const HEADER_RESERVE: usize = 56 * 1024 + 2 * MAX_CODEC_HEADER as usize;
// Allow one entry per packet in stts, ctts, stsc, stsz, co64 and stss (44 bytes)
// plus 20 bytes for alignment and optional sample flags.
const TABLE_ENTRY: usize = 64;

pub(super) struct Budget {
    used: usize,
}

impl Budget {
    pub(super) fn new() -> Self {
        Self {
            used: HEADER_RESERVE,
        }
    }

    pub(super) fn reserve(
        &mut self,
        track: Track,
        index: u32,
        length: u32,
    ) -> Result<(), OfflineError> {
        let bytes = length as usize;
        let (max_count, max_sample, extra) = match track {
            // AVC start codes have at least three bytes. Replacing each with a four-byte
            // length can add at most one byte per three bytes of input.
            Track::Video => (MAX_FRAMES, FRAME_BYTES, bytes.div_ceil(3)),
            Track::Audio => (samples(MAX_FRAMES).div_ceil(AAC), AAC as usize * 4, 0),
        };
        if bytes == 0 || index >= max_count {
            return Err(OfflineError::Integrity);
        }
        // Reject any compressed packet larger than one raw frame of the same kind.
        if bytes > max_sample {
            return Err(OfflineError::Quota);
        }
        self.used = self
            .used
            .checked_add(bytes)
            .and_then(|total| total.checked_add(extra))
            .and_then(|total| total.checked_add(TABLE_ENTRY))
            .filter(|total| *total <= LIMIT)
            .ok_or(OfflineError::Quota)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_bad_packets_before_debiting_the_mux_budget() -> Result<(), OfflineError> {
        let mut budget = Budget::new();
        for (track, index, length) in [
            (Track::Video, MAX_FRAMES, 10),
            (Track::Audio, 563, 10),
            (Track::Audio, 0, AAC * 4 + 1),
            (Track::Video, 0, u32::MAX),
            (Track::Audio, 0, 0),
        ] {
            assert!(budget.reserve(track, index, length).is_err());
            assert_eq!(budget.used, HEADER_RESERVE);
        }
        budget.reserve(Track::Video, 0, 7)?;
        budget.reserve(Track::Audio, 0, 100)?;
        assert_eq!(budget.used, HEADER_RESERVE + 2 * TABLE_ENTRY + 7 + 3 + 100);
        Ok(())
    }

    #[test]
    fn exact_limit_is_accepted_and_overflow_is_terminal() -> Result<(), OfflineError> {
        let mut budget = Budget {
            used: LIMIT - TABLE_ENTRY - 12,
        };
        budget.reserve(Track::Video, MAX_FRAMES - 1, 9)?;
        assert_eq!(budget.used, LIMIT);
        assert!(matches!(
            budget.reserve(Track::Audio, 562, 1),
            Err(OfflineError::Quota)
        ));
        assert_eq!(budget.used, LIMIT);
        let mut overflow = Budget { used: usize::MAX };
        assert!(overflow.reserve(Track::Audio, 0, 1).is_err());
        Ok(())
    }
}
