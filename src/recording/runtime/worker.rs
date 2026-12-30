//! Platform-neutral recording media pump.

use std::sync::Arc;

use super::pause::PauseTimeline;

use crate::{
    audio::PcmFormat,
    recording::encoder::samples::{
        BgraVideoSample, PCM_BYTES_PER_SAMPLE, PcmAudioSample, SinkWriterSampleError,
    },
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct OwnedBgraVideoSample {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) stride: u32,
    pub(crate) bgra_bytes: Arc<[u8]>,
    pub(crate) timestamp_100ns: i64,
    pub(crate) duration_100ns: i64,
}

impl OwnedBgraVideoSample {
    pub(crate) fn as_borrowed(&self) -> BgraVideoSample<'_> {
        BgraVideoSample {
            width: self.width,
            height: self.height,
            stride: self.stride,
            bgra_bytes: self.bgra_bytes.as_ref(),
            timestamp_100ns: self.timestamp_100ns,
            duration_100ns: self.duration_100ns,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct OwnedPcmAudioSample {
    pub(crate) bytes: Vec<u8>,
    pub(crate) timestamp_100ns: i64,
    pub(crate) duration_100ns: i64,
}

impl OwnedPcmAudioSample {
    pub(crate) fn as_borrowed(&self) -> PcmAudioSample<'_> {
        PcmAudioSample {
            bytes: &self.bytes,
            timestamp_100ns: self.timestamp_100ns,
            duration_100ns: self.duration_100ns,
        }
    }
}

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct RecordingPumpProgress {
    pub(crate) video_samples: u32,
    pub(crate) audio_samples: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RecordingWorkerError {
    VideoSource,
    #[cfg(windows)]
    VideoPoll(i32),
    #[cfg(windows)]
    VideoTimestamp(i32),
    #[cfg(windows)]
    VideoSurface(i32),
    #[cfg(windows)]
    VideoInterface(i32),
    #[cfg(windows)]
    VideoReadback,
    #[cfg(windows)]
    VideoComposite,
    #[cfg(windows)]
    VideoGeometry,
    VideoClock,
    AudioSource,
    Sink(SinkWriterSampleError),
    SinkFailed,
    #[cfg(windows)]
    SinkNative(i32),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum RecordingAudioPoll {
    Sample(OwnedPcmAudioSample),
    Pending,
    Drained,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum RecordingVideoPoll {
    Sample(OwnedBgraVideoSample),
    Pending,
}

pub(crate) trait RecordingVideoSource {
    /// Active capture time at the shared MP4 origin.
    fn active_origin_100ns(&self) -> Option<i64>;

    fn next_video_sample(
        &mut self,
        time: &PauseTimeline,
    ) -> Result<RecordingVideoPoll, RecordingWorkerError>;
}

pub(crate) trait RecordingAudioSource {
    fn next_audio_sample(&mut self) -> Result<RecordingAudioPoll, RecordingWorkerError>;
}

pub(crate) trait RecordingMediaSink {
    fn write_video_sample(
        &mut self,
        sample: BgraVideoSample<'_>,
    ) -> Result<(), RecordingWorkerError>;

    fn write_audio_sample(
        &mut self,
        sample: PcmAudioSample<'_>,
    ) -> Result<(), RecordingWorkerError>;
}

#[derive(Debug)]
pub(crate) struct RecordingMediaPump<V, A, S> {
    video: V,
    audio: A,
    sink: S,
    audio_drained: bool,
    pending_audio: Option<OwnedPcmAudioSample>,
    video_timeline_end_100ns: i64,
    audio_timeline_end_100ns: Option<i64>,
    audio_format: Option<PcmFormat>,
}

// WASAPI commonly exposes several short capture packets between 30 fps video frames. Reading
// only one packet before blocking for the next frame lets the bounded endpoint buffer overflow
// and leaves the MP4 with only its first AAC frames. Keep the batch bounded so a malformed or
// synthetic source cannot starve video processing.
const MAX_AUDIO_SAMPLES_PER_TICK: u32 = 256;

impl<V, A, S> RecordingMediaPump<V, A, S> {
    pub(crate) const fn new(video: V, audio: A, sink: S, audio_format: Option<PcmFormat>) -> Self {
        Self {
            video,
            audio,
            sink,
            audio_drained: false,
            pending_audio: None,
            video_timeline_end_100ns: 0,
            audio_timeline_end_100ns: None,
            audio_format,
        }
    }

    pub(crate) fn into_parts(self) -> (V, A, S) {
        (self.video, self.audio, self.sink)
    }

    pub(crate) fn finalized_duration_ms(&self, requested_duration_ms: u64) -> u64 {
        // Only successfully written, pause-compacted video samples define playable media time.
        // The stop clock remains an upper bound when a final sample extends past the request.
        u64::try_from(self.video_timeline_end_100ns / 10_000)
            .unwrap_or(0)
            .min(requested_duration_ms)
    }
}

impl<V, A, S> RecordingMediaPump<V, A, S>
where
    V: RecordingVideoSource,
    A: RecordingAudioSource,
    S: RecordingMediaSink,
{
    #[cfg(windows)]
    pub(super) fn video_origin(&self) -> Option<i64> {
        self.video.active_origin_100ns()
    }

    #[cfg(test)]
    pub(crate) fn pump_once(&mut self) -> Result<RecordingPumpProgress, RecordingWorkerError> {
        self.pump_once_with_timeline(&PauseTimeline::default())
    }

    pub(crate) fn pump_once_with_timeline(
        &mut self,
        time: &PauseTimeline,
    ) -> Result<RecordingPumpProgress, RecordingWorkerError> {
        let mut progress = RecordingPumpProgress::default();
        if let RecordingVideoPoll::Sample(sample) = self.video.next_video_sample(time)? {
            let sample_end = sample
                .timestamp_100ns
                .checked_add(sample.duration_100ns)
                .ok_or(RecordingWorkerError::Sink(
                    SinkWriterSampleError::InvalidTime,
                ))?;
            self.sink.write_video_sample(sample.as_borrowed())?;
            self.video_timeline_end_100ns = self.video_timeline_end_100ns.max(sample_end);
            progress.video_samples = 1;
        }
        progress.audio_samples = self.pump_ready_audio(time, MAX_AUDIO_SAMPLES_PER_TICK)?;
        Ok(progress)
    }

    fn pump_ready_audio(
        &mut self,
        time: &PauseTimeline,
        limit: u32,
    ) -> Result<u32, RecordingWorkerError> {
        let mut processed = 0_u32;
        let mut written = 0_u32;
        while !self.audio_drained && processed < limit {
            let poll = self.pending_audio.take().map_or_else(
                || self.audio.next_audio_sample(),
                |sample| Ok(RecordingAudioPoll::Sample(sample)),
            )?;
            match poll {
                RecordingAudioPoll::Sample(mut sample) => {
                    processed = processed.saturating_add(1);
                    // Pending audio keeps its original capture time across a pause. The
                    // device may have been running well before the first video frame.
                    let Some((stamp, paused)) =
                        time.audio_at(sample.timestamp_100ns, sample.duration_100ns)?
                    else {
                        continue;
                    };
                    let Some(origin) = self.video.active_origin_100ns() else {
                        if paused {
                            continue;
                        }
                        self.pending_audio = Some(sample);
                        break;
                    };
                    if stamp < origin {
                        continue;
                    }
                    let relative = stamp - origin;
                    let end = relative.checked_add(sample.duration_100ns).ok_or(
                        RecordingWorkerError::Sink(SinkWriterSampleError::InvalidTime),
                    )?;
                    if end > self.video_timeline_end_100ns {
                        if paused {
                            continue;
                        }
                        self.pending_audio = Some(sample);
                        break;
                    }
                    if let Some(previous) = self.audio_timeline_end_100ns
                        && let Some(silence) = pcm_gap(previous, relative, self.audio_format)?
                    {
                        self.sink.write_audio_sample(silence.as_borrowed())?;
                        self.audio_timeline_end_100ns = Some(previous + silence.duration_100ns);
                        self.pending_audio = Some(sample);
                        written += 1;
                        continue;
                    }
                    sample.timestamp_100ns = relative;
                    self.sink.write_audio_sample(sample.as_borrowed())?;
                    self.audio_timeline_end_100ns = Some(end);
                    written = written.saturating_add(1);
                }
                RecordingAudioPoll::Pending => break,
                RecordingAudioPoll::Drained => self.audio_drained = true,
            }
        }
        Ok(written)
    }
}

// AAC decoders can concatenate packets across a timestamp gap. Keep the missing
// active time as PCM silence instead of stretching one encoded packet at resume.
fn pcm_gap(
    from: i64,
    to: i64,
    format: Option<PcmFormat>,
) -> Result<Option<OwnedPcmAudioSample>, RecordingWorkerError> {
    if to <= from {
        return Ok(None);
    }
    let format = format.ok_or(RecordingWorkerError::AudioSource)?;
    if !matches!(format.channels, 1 | 2) || !matches!(format.sample_rate_hz, 44_100 | 48_000) {
        return Err(RecordingWorkerError::AudioSource);
    }
    // Both supported rates have an integral frame count per 10 ms. Only the
    // last partial chunk needs rounding, to within half a sample.
    let duration = (to - from).min(100_000);
    let frames = (duration * i64::from(format.sample_rate_hz) + 5_000_000) / 10_000_000;
    if frames == 0 {
        return Ok(None);
    }
    let bytes = frames * i64::from(format.channels) * i64::from(PCM_BYTES_PER_SAMPLE);
    let count = usize::try_from(bytes).map_err(|_| RecordingWorkerError::AudioSource)?;
    Ok(Some(OwnedPcmAudioSample {
        bytes: vec![0; count],
        timestamp_100ns: from,
        duration_100ns: duration,
    }))
}
