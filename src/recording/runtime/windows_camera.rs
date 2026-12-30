//! A single asynchronous video source lives on its encoder thread.
#![allow(unsafe_code)]
mod buffer;
mod callback;
mod device;
mod frame;
mod reader;

use super::{
    frame_clock::VideoFrameClock,
    pause::PauseTimeline,
    worker::{
        OwnedBgraVideoSample, RecordingVideoPoll, RecordingVideoSource,
        RecordingWorkerError as Failure,
    },
};
use crate::recording::source_set::{CameraInput, CameraMode};
use callback::{Callback, Notice};
pub(crate) use device::{DeviceError, list};
use reader::VIDEO;
pub(crate) use reader::formats;
use std::{
    sync::{
        Arc, OnceLock,
        mpsc::{Receiver, TryRecvError, sync_channel},
    },
    time::{Duration, Instant},
};
use windows::Win32::Media::MediaFoundation::{IMFSourceReader, IMFSourceReaderCallback};

pub(super) struct Camera {
    reader: IMFSourceReader,
    _device: device::Source,
    _session: device::Session,
    replies: Receiver<Notice>,
    last_frame: Instant,
    clock: VideoFrameClock,
    mode: CameraMode,
    period: i64,
    pub(super) preview: Option<crate::recording::source_set::PreviewSender>,
    started: bool,
}

impl Camera {
    pub(super) fn prepare(input: &CameraInput) -> Result<Self, DeviceError> {
        let session = device::initialize()?;
        let source = device::open(&input.key)?;
        let (tx, replies) = sync_channel(2);
        let format = Arc::new(OnceLock::new());
        let callback: IMFSourceReaderCallback = Callback {
            tx,
            format: Arc::clone(&format),
        }
        .into();
        let reader = reader::create(&source, Some(&callback))?;
        let (mode, stride) = reader::configure(&reader, input)?;
        format
            .set((mode, stride))
            .map_err(|_| DeviceError::System)?;
        let period = 10_000_000 / u64::from(mode.fps);
        Ok(Self {
            reader,
            _device: source,
            _session: session,
            replies,
            preview: None,
            last_frame: Instant::now(),
            clock: VideoFrameClock::new(period, None).map_err(|_| DeviceError::NoModes)?,
            mode,
            period: i64::try_from(period).map_err(|_| DeviceError::NoModes)?,
            started: false,
        })
    }

    pub(super) const fn mode(&self) -> CameraMode {
        self.mode
    }

    pub(super) fn begin(&mut self) -> Result<(), Failure> {
        if self.started {
            return Err(Failure::VideoSource);
        }
        self.request()?;
        self.started = true;
        self.last_frame = Instant::now();
        Ok(())
    }

    fn request(&self) -> Result<(), Failure> {
        // SAFETY: the configured callback owns its sender. Only one request is outstanding.
        unsafe { self.reader.ReadSample(VIDEO, 0, None, None, None, None) }
            .map_err(|_| Failure::VideoSource)
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        // SAFETY: all callbacks own only a channel sender and geometry. No callback
        // can access the reader, source, recorder or any caller-owned pointers.
        if self.started && unsafe { self.reader.Flush(VIDEO) }.is_ok() {
            let limit = Instant::now() + Duration::from_millis(500);
            while let Ok(event) = self
                .replies
                .recv_timeout(limit.saturating_duration_since(Instant::now()))
            {
                if matches!(event, Notice::Flushed) {
                    break;
                }
            }
        }
    }
}

impl RecordingVideoSource for Camera {
    fn active_origin_100ns(&self) -> Option<i64> {
        self.clock.active_origin_100ns()
    }

    fn next_video_sample(&mut self, time: &PauseTimeline) -> Result<RecordingVideoPoll, Failure> {
        if !self.started || self.last_frame.elapsed() > Duration::from_secs(3) {
            return Err(Failure::VideoSource);
        }
        let image = match self.replies.try_recv() {
            Ok(Notice::Frame(frame)) => frame,
            Ok(Notice::Empty) => {
                self.request()?;
                return Ok(RecordingVideoPoll::Pending);
            }
            Err(TryRecvError::Empty) => return Ok(RecordingVideoPoll::Pending),
            _ => return Err(Failure::VideoSource),
        };
        self.last_frame = Instant::now();
        self.request()?;
        let Some(active) = time.active_at(image.stamp)? else {
            return Ok(RecordingVideoPoll::Pending);
        };
        let Some(timestamp) = self
            .clock
            .timestamp_for_capture(active)
            .map_err(|_| Failure::VideoClock)?
        else {
            return Ok(RecordingVideoPoll::Pending);
        };
        let pixels: Arc<[u8]> = image.bytes.into();
        if let Some(preview) = &self.preview {
            preview.offer(self.mode, &pixels);
        }
        Ok(RecordingVideoPoll::Sample(OwnedBgraVideoSample {
            width: self.mode.width,
            height: self.mode.height,
            stride: self.mode.width * 4,
            bgra_bytes: pixels,
            timestamp_100ns: timestamp,
            duration_100ns: self.period,
        }))
    }
}
