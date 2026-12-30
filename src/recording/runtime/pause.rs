//! Project native media timestamps onto active recording time.

use std::sync::Mutex;

use super::worker::RecordingWorkerError;

#[derive(Debug, Default)]
struct Intervals {
    paused_at: Option<i64>,
    active_since: i64,
    excluded: i64,
}

/// All producers see the same pair of edges, even if a driver delivers no frames between them.
#[derive(Debug, Default)]
pub(crate) struct PauseTimeline(Mutex<Intervals>);

impl PauseTimeline {
    pub(crate) fn pause(&self, now: i64) -> Result<(), RecordingWorkerError> {
        let mut state = self
            .0
            .lock()
            .map_err(|_| RecordingWorkerError::VideoClock)?;
        if state.paused_at.is_some() || now < state.active_since {
            return Err(RecordingWorkerError::VideoClock);
        }
        state.paused_at = Some(now);
        Ok(())
    }

    pub(crate) fn resume(&self, now: i64) -> Result<(), RecordingWorkerError> {
        let mut state = self
            .0
            .lock()
            .map_err(|_| RecordingWorkerError::VideoClock)?;
        let start = state.paused_at.ok_or(RecordingWorkerError::VideoClock)?;
        if now < start {
            return Err(RecordingWorkerError::VideoClock);
        }
        // Every accepted interval is nonnegative, disjoint, and bounded by now.
        state.excluded += now - start;
        state.active_since = now;
        state.paused_at = None;
        Ok(())
    }

    /// A frame can be dequeued after resume even though it was composed during a pause.
    pub(crate) fn active_at(&self, qpc_100ns: i64) -> Result<Option<i64>, RecordingWorkerError> {
        if qpc_100ns < 0 {
            return Err(RecordingWorkerError::VideoClock);
        }
        let state = self
            .0
            .lock()
            .map_err(|_| RecordingWorkerError::VideoClock)?;
        if state.paused_at.is_some() || qpc_100ns < state.active_since {
            return Ok(None);
        }
        Ok(Some(qpc_100ns - state.excluded))
    }

    /// The capture queue can still contain complete audio packets from before the pause.
    /// Never retain a packet across the boundary if it could contain paused samples.
    pub(super) fn audio_at(
        &self,
        start: i64,
        duration: i64,
    ) -> Result<Option<(i64, bool)>, RecordingWorkerError> {
        let end = start
            .checked_add(duration)
            .filter(|_| start >= 0 && duration > 0)
            .ok_or(RecordingWorkerError::AudioSource)?;
        let state = self
            .0
            .lock()
            .map_err(|_| RecordingWorkerError::VideoClock)?;
        if start < state.active_since || state.paused_at.is_some_and(|pause| end > pause) {
            return Ok(None);
        }
        Ok(Some((start - state.excluded, state.paused_at.is_some())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_frames_stay_out_after_resume_and_only_active_time_advances() {
        let time = PauseTimeline::default();
        assert_eq!(time.active_at(3), Ok(Some(3)));
        assert_eq!(time.pause(4), Ok(()));
        assert_eq!(time.active_at(6), Ok(None));
        assert_eq!(time.resume(10), Ok(()));
        assert_eq!(time.active_at(9), Ok(None));
        assert_eq!(time.active_at(10), Ok(Some(4)));
        assert_eq!(time.pause(15), Ok(()));
        assert_eq!(time.resume(27), Ok(()));
        assert_eq!(time.active_at(14), Ok(None));
        assert_eq!(time.active_at(31), Ok(Some(13)));
    }

    #[test]
    fn invalid_commands_leave_pause_boundaries_intact() {
        let time = PauseTimeline::default();
        assert!(time.active_at(-1).is_err());
        assert!(time.pause(-1).is_err());
        assert!(time.resume(0).is_err());
        assert_eq!(time.pause(18), Ok(()));
        assert!(time.pause(19).is_err());
        assert!(time.resume(17).is_err());
        assert_eq!(time.active_at(30), Ok(None));
        assert_eq!(time.resume(31), Ok(()));
        assert!(time.resume(32).is_err());
        assert!(time.pause(30).is_err());
        assert_eq!(time.active_at(32), Ok(Some(19)));
        assert_eq!(time.pause(32), Ok(()));
        assert_eq!(time.resume(i64::MAX), Ok(()));
        assert_eq!(time.active_at(i64::MAX), Ok(Some(19)));
    }

    #[test]
    fn queued_packets_must_fit_the_active_interval_entirely() -> Result<(), RecordingWorkerError> {
        let time = PauseTimeline::default();
        time.pause(50)?;
        assert_eq!(time.audio_at(30, 20)?, Some((30, true)));
        assert_eq!(time.audio_at(30, 21)?, None);
        time.resume(100)?;
        assert_eq!(time.audio_at(99, 5)?, None);
        assert_eq!(time.audio_at(100, 5)?, Some((50, false)));
        assert!(time.audio_at(i64::MAX, 1).is_err());
        assert!(time.audio_at(0, 0).is_err());
        Ok(())
    }
}
