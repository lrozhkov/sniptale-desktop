//! Encode the supplied samples on the calling MTA and mux compressed samples into memory.
#![allow(unsafe_code)]

use std::{marker::PhantomData, rc::Rc};

use windows::{
    Win32::{
        Media::MediaFoundation::{
            IMFAttributes, IMFByteStream, IMFSample, IMFSinkWriter, MF_E_INVALIDMEDIATYPE,
            MF_MT_MPEG_SEQUENCE_HEADER, MF_MT_USER_DATA, MF_READWRITE_DISABLE_CONVERTERS,
            MF_SINK_WRITER_DISABLE_THROTTLING, MF_TRANSCODE_CONTAINERTYPE,
            MFCreateSinkWriterFromURL, MFTranscodeContainerType_MPEG4,
        },
        System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize},
    },
    core::{PCWSTR, Result as Native},
};

use crate::recording::host_runtime::MediaFoundationRuntime;

use super::{
    OfflineError,
    budget::{Budget, MAX_CODEC_HEADER, Track},
    formats::attributes,
    samples::{AAC, MAX_FRAMES, RATE, frame_time, samples, ticks},
    stream::Output,
    transform::{Transform, raw_sample},
};

type Result<T> = std::result::Result<T, OfflineError>;

struct Com(PhantomData<Rc<()>>);

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: this non-Send owner balances one successful initialization on this MTA.
        unsafe { CoUninitialize() };
    }
}

pub(super) struct Apartment {
    _runtime: MediaFoundationRuntime,
    _com: Com,
}

impl Apartment {
    pub(super) fn start() -> Result<Self> {
        // SAFETY: the encoder is created and released on the caller's dedicated worker.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .map_err(|_| OfflineError::Failed)?;
        let com = Com(PhantomData);
        let runtime = MediaFoundationRuntime::startup().map_err(|_| OfflineError::Unsupported)?;
        Ok(Self {
            _runtime: runtime,
            _com: com,
        })
    }
}

pub(super) struct Writer {
    sink: IMFSinkWriter,
    video: Stream,
    audio: Stream,
    output: Output,
    budget: Budget,
    pending: [u8; AAC as usize * 4],
    used: usize,
    submitted: u32,
}

impl Writer {
    pub(super) fn new() -> Result<Self> {
        let (output, bytes) = Output::new()?;
        let (sink, video, audio) = mux(&bytes).map_err(|_| OfflineError::Unsupported)?;
        Ok(Self {
            sink,
            video,
            audio,
            output,
            budget: Budget::new(),
            pending: [0; AAC as usize * 4],
            used: 0,
            submitted: 0,
        })
    }

    pub(super) fn write(&mut self, index: u32, nv12: &[u8], mut pcm: &[u8]) -> Result<()> {
        let (pts, duration) = frame_time(index);
        let frame = raw_sample(nv12, pts, duration).map_err(|_| OfflineError::Failed)?;
        self.video
            .process(Some(&frame), &self.sink, &self.output, &mut self.budget)?;
        while !pcm.is_empty() {
            let count = pcm.len().min(self.pending.len() - self.used);
            self.pending[self.used..self.used + count].copy_from_slice(&pcm[..count]);
            self.used += count;
            pcm = &pcm[count..];
            if self.used == self.pending.len() {
                self.write_audio()?;
            }
        }
        Ok(())
    }

    fn write_audio(&mut self) -> Result<()> {
        let start = i64::from(self.submitted) * i64::from(AAC);
        let pts = ticks(start, RATE);
        let duration = ticks(start + i64::from(AAC), RATE) - pts;
        let sample = raw_sample(&self.pending, pts, duration).map_err(|_| OfflineError::Failed)?;
        self.audio
            .process(Some(&sample), &self.sink, &self.output, &mut self.budget)?;
        self.submitted += 1;
        self.used = 0;
        Ok(())
    }

    pub(super) fn finish(mut self, frames: u32) -> Result<Vec<u8>> {
        if self.used > 0 {
            self.pending[self.used..].fill(0);
            self.write_audio()?;
        }
        self.video
            .process(None, &self.sink, &self.output, &mut self.budget)?;
        self.audio
            .process(None, &self.sink, &self.output, &mut self.budget)?;
        if self.video.written != frames || self.audio.written != samples(frames).div_ceil(AAC) {
            return Err(OfflineError::Integrity);
        }
        // SAFETY: the writer was created without an asynchronous callback. Both encoders have
        // drained and this consuming method finalizes the MP4 container exactly once.
        unsafe { self.sink.Finalize() }.map_err(|_| self.output.error())?;
        drop(self.sink);
        let mut bytes = self.output.take()?;
        super::color::label(&mut bytes)?;
        Ok(bytes)
    }
}

fn mux(bytes: &IMFByteStream) -> Native<(IMFSinkWriter, Stream, Stream)> {
    let store = attributes()?;
    // SAFETY: a null URL plus an owned byte stream and explicit MP4 container never selects a
    // file destination. Both streams are pre-encoded by fixed MFTs, with converters disabled.
    let sink = unsafe {
        store.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
        store.SetUINT32(&MF_READWRITE_DISABLE_CONVERTERS, 1)?;
        store.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
        MFCreateSinkWriterFromURL(PCWSTR::null(), bytes, &store)?
    };
    let video = Stream::new(&sink, Track::Video)?;
    let audio = Stream::new(&sink, Track::Audio)?;
    // SAFETY: both compressed input types match their corresponding output streams.
    unsafe { sink.BeginWriting()? };
    Ok((sink, video, audio))
}

struct Stream {
    encoder: Transform,
    id: u32,
    track: Track,
    written: u32,
}

impl Stream {
    fn new(sink: &IMFSinkWriter, track: Track) -> Native<Self> {
        let encoder = Transform::encoder(track)?;
        let ty = encoder.output_type()?;
        // SAFETY: the MFT's negotiated output includes the codec header. The returned stream
        // index belongs to this writer. No encoder or decoder is selected by the muxer.
        let stream = unsafe {
            let header = match track {
                Track::Video => &MF_MT_MPEG_SEQUENCE_HEADER,
                Track::Audio => &MF_MT_USER_DATA,
            };
            if !(1..=MAX_CODEC_HEADER).contains(&ty.GetBlobSize(header)?) {
                return Err(MF_E_INVALIDMEDIATYPE.into());
            }
            let id = sink.AddStream(&ty)?;
            sink.SetInputMediaType(id, &ty, None::<&IMFAttributes>)?;
            id
        };
        Ok(Self {
            encoder,
            id: stream,
            track,
            written: 0,
        })
    }

    fn process(
        &mut self,
        input: Option<&IMFSample>,
        sink: &IMFSinkWriter,
        output: &Output,
        budget: &mut Budget,
    ) -> Result<()> {
        self.encoder.process(input, |packet| {
            let index = self.written;
            let (time, duration) = match self.track {
                Track::Video if index < MAX_FRAMES => frame_time(index),
                Track::Audio if index < samples(MAX_FRAMES).div_ceil(AAC) => {
                    let start = i64::from(index) * i64::from(AAC);
                    let time = ticks(start, RATE);
                    (time, ticks(start + i64::from(AAC), RATE) - time)
                }
                _ => return Err(OfflineError::Integrity),
            };
            // SAFETY: the encoder still owns a live, single-stream packet. Establish rational
            // durations before passing the sample to the sink, which retains its own reference.
            unsafe {
                let length = packet
                    .GetTotalLength()
                    .map_err(|_| OfflineError::Integrity)?;
                budget.reserve(self.track, index, length)?;
                let pts = packet
                    .GetSampleTime()
                    .map_err(|_| OfflineError::Integrity)?;
                // A codec may round its 100 ns sample time instead of truncating it.
                if pts.abs_diff(time) > 1 {
                    return Err(OfflineError::Integrity);
                }
                packet
                    .SetSampleTime(time)
                    .map_err(|_| OfflineError::Failed)?;
                packet
                    .SetSampleDuration(duration)
                    .map_err(|_| OfflineError::Failed)?;
                sink.WriteSample(self.id, packet)
                    .map_err(|_| output.error())?;
            }
            self.written += 1;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        reader,
        samples::{HEIGHT, STEREO_PER_FRAME, WIDTH, nv12},
    };
    use super::*;

    #[test]
    fn cancelled_writer_restarts_and_all_avc_frames_decode_in_order() -> Result<()> {
        let _apartment = Apartment::start()?;
        let mut pixels = [12, 24, 36, 255].repeat((WIDTH * HEIGHT) as usize);
        let mut aborted = Writer::new()?;
        let stereo = [0; STEREO_PER_FRAME];
        aborted.write(0, &nv12(&pixels)?, &stereo)?;
        drop(aborted);

        let mut writer = Writer::new()?;
        for index in 0..30 {
            for (p, rgba) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let x = p % WIDTH as usize;
                let y = p / WIDTH as usize;
                rgba[0] = if (x + index as usize * 4 + y / 2) % 80 < 40 {
                    240
                } else {
                    12
                };
            }
            writer.write(index, &nv12(&pixels)?, &stereo)?;
        }
        let bytes = writer.finish(30)?;
        reader::verify(&bytes, 30)?;
        assert!(reader::verify(&bytes, 29).is_err());
        Ok(())
    }
}
