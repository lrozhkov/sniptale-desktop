//! Monotonic WGC frame pacing for the recording runtime.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum VideoFrameClockError {
    InvalidFrameDuration,
    InvalidCaptureTimestamp,
    TimestampOverflow,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct VideoFrameClock {
    frame_duration: i64,
    capture_epoch: Option<i64>,
    last_capture_timestamp: Option<i64>,
    next_due: i64,
}

impl VideoFrameClock {
    pub(super) const fn active_origin_100ns(&self) -> Option<i64> {
        self.capture_epoch
    }

    pub(super) fn new(
        frame_duration_100ns: u64,
        audio_origin: Option<i64>,
    ) -> Result<Self, VideoFrameClockError> {
        let frame_duration = i64::try_from(frame_duration_100ns)
            .map_err(|_| VideoFrameClockError::InvalidFrameDuration)?;
        if frame_duration <= 0 {
            return Err(VideoFrameClockError::InvalidFrameDuration);
        }
        if audio_origin.is_some_and(|origin| origin < 0) {
            return Err(VideoFrameClockError::InvalidCaptureTimestamp);
        }
        Ok(Self {
            frame_duration,
            capture_epoch: audio_origin,
            last_capture_timestamp: None,
            next_due: 0,
        })
    }

    pub(super) fn timestamp_for_capture(
        &mut self,
        capture_timestamp_100ns: i64,
    ) -> Result<Option<i64>, VideoFrameClockError> {
        if capture_timestamp_100ns < 0
            || self
                .last_capture_timestamp
                .is_some_and(|last| capture_timestamp_100ns < last)
        {
            return Err(VideoFrameClockError::InvalidCaptureTimestamp);
        }
        // Keep audio that starts before the first composed frame. A queued frame may
        // also precede device startup. Choose the earlier timestamp only once.
        if self.last_capture_timestamp.is_none() {
            self.capture_epoch =
                Some(self.capture_epoch.map_or(capture_timestamp_100ns, |audio| {
                    audio.min(capture_timestamp_100ns)
                }));
        }
        let epoch = self
            .capture_epoch
            .ok_or(VideoFrameClockError::InvalidCaptureTimestamp)?;
        self.last_capture_timestamp = Some(capture_timestamp_100ns);
        let elapsed = capture_timestamp_100ns
            .checked_sub(epoch)
            .ok_or(VideoFrameClockError::TimestampOverflow)?;
        self.timestamp_for_elapsed(elapsed)
    }

    /// MF writes the AVC clock at 1000 ticks per frame. With earlier sound, its
    /// first video timestamp can land on half a tick. The writer rounds adjacent
    /// presentation boundaries in opposite directions at this exact phase.
    /// Snap only that first timestamp and keep the original pacing boundary.
    pub(super) fn timestamp_for_group_capture(
        &mut self,
        capture_100ns: i64,
        fps: u32,
    ) -> Result<Option<i64>, VideoFrameClockError> {
        let first = self.last_capture_timestamp.is_none();
        let stamp = self.timestamp_for_capture(capture_100ns)?;
        match stamp {
            Some(value) if first && value > 0 => {
                first_mp4_tick(value, self.next_due, fps).map(Some)
            }
            _ => Ok(stamp),
        }
    }

    pub(super) fn timestamp_for_repeat(
        &mut self,
        now_100ns: i64,
    ) -> Result<Option<i64>, VideoFrameClockError> {
        let (Some(epoch), Some(_)) = (self.capture_epoch, self.last_capture_timestamp) else {
            return Ok(None);
        };
        if now_100ns < epoch {
            return Ok(None);
        }
        self.timestamp_for_elapsed(now_100ns - epoch)
    }

    fn timestamp_for_elapsed(
        &mut self,
        elapsed_100ns: i64,
    ) -> Result<Option<i64>, VideoFrameClockError> {
        if elapsed_100ns < self.next_due {
            return Ok(None);
        }
        let intervals = elapsed_100ns
            .checked_sub(self.next_due)
            .and_then(|delta| delta.checked_div(self.frame_duration))
            .and_then(|skipped| skipped.checked_add(1))
            .ok_or(VideoFrameClockError::TimestampOverflow)?;
        self.next_due = intervals
            .checked_mul(self.frame_duration)
            .and_then(|advance| self.next_due.checked_add(advance))
            .ok_or(VideoFrameClockError::TimestampOverflow)?;
        Ok(Some(elapsed_100ns))
    }
}

fn first_mp4_tick(value: i64, next: i64, fps: u32) -> Result<i64, VideoFrameClockError> {
    const UNITS: i128 = 10_000_000;
    if !matches!(fps, 24 | 30 | 60) || value < 0 || next <= value {
        return Err(VideoFrameClockError::InvalidCaptureTimestamp);
    }
    let scale = i128::from(fps) * 1000;
    let nearest = (i128::from(value) * scale + UNITS / 2) / UNITS;
    let time = |tick: i128| (tick * UNITS + scale / 2) / scale;
    let snapped = if time(nearest) < i128::from(next) {
        time(nearest)
    } else {
        time(nearest - 1)
    };
    if snapped < 0 || snapped >= i128::from(next) {
        return Err(VideoFrameClockError::InvalidCaptureTimestamp);
    }
    i64::try_from(snapped).map_err(|_| VideoFrameClockError::TimestampOverflow)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_first_group_video_timestamp_moves_to_a_whole_mp4_tick()
    -> Result<(), VideoFrameClockError> {
        for (rate, half) in [(24, 585_625), (30, 585_500), (60, 585_750)] {
            let duration = 10_000_000 / u64::from(rate);
            let step =
                i64::try_from(duration).map_err(|_| VideoFrameClockError::InvalidFrameDuration)?;
            for first in [0, 1, half - 1, half, half + 1, step - 1] {
                let mut clock = VideoFrameClock::new(duration, Some(300))?;
                let stamp = clock
                    .timestamp_for_group_capture(300 + first, rate)?
                    .ok_or(VideoFrameClockError::InvalidCaptureTimestamp)?;
                assert_eq!(clock.active_origin_100ns(), Some(300));
                // One tick covers the boundary case where rounding up would cross
                // the next sample. Allow half of a 100-ns unit for reconversion.
                let scale = i64::from(rate) * 1000;
                assert!((first - stamp).abs() * scale <= 10_000_000 + scale / 2);
                assert_eq!(first_mp4_tick(stamp, clock.next_due, rate)?, stamp);
                assert!(stamp >= 0 && stamp < clock.next_due);
                let next = clock.next_due + 11;
                assert_eq!(
                    clock.timestamp_for_group_capture(300 + next, rate)?,
                    Some(next)
                );
            }
        }
        assert!(first_mp4_tick(0, 0, 30).is_err());
        assert!(first_mp4_tick(0, 1, 0).is_err());
        Ok(())
    }

    #[test]
    fn first_frame_keeps_earlier_audio_and_never_rewinds_the_origin()
    -> Result<(), VideoFrameClockError> {
        let mut clock = VideoFrameClock::new(333_333, Some(1_000_000))?;
        assert_eq!(clock.timestamp_for_repeat(1_200_000), Ok(None));
        assert_eq!(clock.timestamp_for_capture(1_800_000), Ok(Some(800_000)));
        assert_eq!(clock.active_origin_100ns(), Some(1_000_000));
        let mut queued = VideoFrameClock::new(333_333, Some(1_000_000))?;
        assert_eq!(queued.timestamp_for_capture(950_000), Ok(Some(0)));
        assert_eq!(queued.active_origin_100ns(), Some(950_000));
        assert!(VideoFrameClock::new(333_333, Some(-1)).is_err());
        Ok(())
    }

    #[test]
    fn frame_clock_uses_capture_elapsed_time_and_drops_early_frames()
    -> Result<(), VideoFrameClockError> {
        let mut clock = VideoFrameClock::new(333_333, None)?;
        assert_eq!(clock.active_origin_100ns(), None);
        assert_eq!(clock.timestamp_for_capture(50_000_000), Ok(Some(0)));
        assert_eq!(clock.active_origin_100ns(), Some(50_000_000));
        assert_eq!(clock.timestamp_for_capture(50_100_000), Ok(None));
        assert_eq!(clock.timestamp_for_capture(50_340_000), Ok(Some(340_000)));
        assert_eq!(
            clock.timestamp_for_capture(75_000_000),
            Ok(Some(25_000_000))
        );
        Ok(())
    }

    #[test]
    fn frame_clock_rejects_invalid_duration_and_backwards_capture_time()
    -> Result<(), VideoFrameClockError> {
        assert_eq!(
            VideoFrameClock::new(0, None),
            Err(VideoFrameClockError::InvalidFrameDuration)
        );
        let mut clock = VideoFrameClock::new(333_333, None)?;
        assert_eq!(clock.timestamp_for_capture(10), Ok(Some(0)));
        assert_eq!(
            clock.timestamp_for_capture(9),
            Err(VideoFrameClockError::InvalidCaptureTimestamp)
        );
        Ok(())
    }

    #[test]
    fn frame_clock_repeats_the_last_frame_only_when_the_next_frame_is_due()
    -> Result<(), VideoFrameClockError> {
        let mut clock = VideoFrameClock::new(333_333, None)?;
        assert_eq!(clock.timestamp_for_repeat(333_333), Ok(None));
        assert_eq!(clock.timestamp_for_capture(50_000_000), Ok(Some(0)));
        assert_eq!(clock.timestamp_for_repeat(50_100_000), Ok(None));
        assert_eq!(clock.timestamp_for_repeat(50_333_333), Ok(Some(333_333)));
        assert_eq!(clock.timestamp_for_repeat(50_340_000), Ok(None));
        assert_eq!(clock.timestamp_for_repeat(51_000_000), Ok(Some(1_000_000)));
        Ok(())
    }
}
