//! Windows WGC recording video source adapter.
#![cfg(windows)]

use super::{pause::PauseTimeline, windows_clock};
use std::sync::Arc;

use crate::{
    capture::{WgcRecordingFrameError, WindowsWgcRecordingSession},
    protocol::NativeRecordingSource,
    recording::{
        encoder::H264SinkWriterStreamPlan,
        runtime::{
            frame_clock::VideoFrameClock,
            worker::{
                OwnedBgraVideoSample, RecordingVideoPoll, RecordingVideoSource,
                RecordingWorkerError,
            },
        },
    },
};

#[derive(Clone, Debug)]
struct CachedBgraFrame {
    width: u32,
    height: u32,
    stride: u32,
    bgra_bytes: Arc<[u8]>,
}

#[derive(Debug)]
pub(crate) struct WindowsWgcRecordingVideoSource {
    session: WindowsWgcRecordingSession,
    plan: H264SinkWriterStreamPlan,
    clock: VideoFrameClock,
    last_frame: Option<CachedBgraFrame>,
    grouped: bool,
}

impl WindowsWgcRecordingVideoSource {
    pub(crate) fn start(
        source: &NativeRecordingSource,
        window: Option<crate::capture::PreparedWindow>,
        include_cursor: bool,
        plan: H264SinkWriterStreamPlan,
        audio_origin: Option<i64>,
        grouped: bool,
    ) -> Result<Self, RecordingWorkerError> {
        Ok(Self {
            session: WindowsWgcRecordingSession::start(source, window, include_cursor)
                .map_err(|_| RecordingWorkerError::VideoSource)?,
            clock: VideoFrameClock::new(plan.frame_duration_100ns, audio_origin)
                .map_err(|_| RecordingWorkerError::VideoSource)?,
            plan,
            last_frame: None,
            grouped,
        })
    }

    fn sample_from_last(
        &self,
        timestamp_100ns: i64,
    ) -> Result<RecordingVideoPoll, RecordingWorkerError> {
        let frame = self
            .last_frame
            .as_ref()
            .ok_or(RecordingWorkerError::VideoSource)?;
        let duration_100ns = i64::try_from(self.plan.frame_duration_100ns)
            .map_err(|_| RecordingWorkerError::VideoSource)?;
        Ok(RecordingVideoPoll::Sample(OwnedBgraVideoSample {
            width: frame.width,
            height: frame.height,
            stride: frame.stride,
            bgra_bytes: Arc::clone(&frame.bgra_bytes),
            timestamp_100ns,
            duration_100ns,
        }))
    }
}

impl RecordingVideoSource for WindowsWgcRecordingVideoSource {
    fn active_origin_100ns(&self) -> Option<i64> {
        self.clock.active_origin_100ns()
    }

    fn next_video_sample(
        &mut self,
        time: &PauseTimeline,
    ) -> Result<RecordingVideoPoll, RecordingWorkerError> {
        let captured = self
            .session
            .try_next_frame()
            .map_err(recording_frame_error)?;
        let timestamp_100ns = if let Some(captured) = captured {
            let frame = captured.frame;
            if frame.width != self.plan.width || frame.height != self.plan.height {
                return Err(RecordingWorkerError::VideoGeometry);
            }
            let Some(stamp) = time.active_at(captured.system_relative_time_100ns)? else {
                // In particular, never replace the repeat cache with a paused frame.
                return Ok(RecordingVideoPoll::Pending);
            };
            self.last_frame = Some(CachedBgraFrame {
                width: frame.width,
                height: frame.height,
                stride: frame.stride,
                bgra_bytes: frame.bgra_pixels.into(),
            });
            if self.grouped {
                self.clock
                    .timestamp_for_group_capture(stamp, self.plan.fps_numerator)
            } else {
                self.clock.timestamp_for_capture(stamp)
            }
            .map_err(|_| RecordingWorkerError::VideoClock)?
        } else {
            if self.last_frame.is_none() {
                return Ok(RecordingVideoPoll::Pending);
            }
            let Some(stamp) = time.active_at(windows_clock::now()?)? else {
                return Ok(RecordingVideoPoll::Pending);
            };
            self.clock
                .timestamp_for_repeat(stamp)
                .map_err(|_| RecordingWorkerError::VideoClock)?
        };
        match timestamp_100ns {
            Some(timestamp_100ns) => self.sample_from_last(timestamp_100ns),
            None => Ok(RecordingVideoPoll::Pending),
        }
    }
}

const fn recording_frame_error(error: WgcRecordingFrameError) -> RecordingWorkerError {
    match error {
        WgcRecordingFrameError::State => RecordingWorkerError::VideoSource,
        WgcRecordingFrameError::Poll(code) => RecordingWorkerError::VideoPoll(code),
        WgcRecordingFrameError::Timestamp(code) => RecordingWorkerError::VideoTimestamp(code),
        WgcRecordingFrameError::Surface(code) => RecordingWorkerError::VideoSurface(code),
        WgcRecordingFrameError::Interface(code) => RecordingWorkerError::VideoInterface(code),
        WgcRecordingFrameError::Readback => RecordingWorkerError::VideoReadback,
        WgcRecordingFrameError::Composite => RecordingWorkerError::VideoComposite,
    }
}
