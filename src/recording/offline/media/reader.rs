//! Demultiplex the closed MP4 profile and decode the source audio or both completed tracks.
#![allow(unsafe_code)]

use windows::{
    Win32::{
        Media::MediaFoundation::{
            IMFMediaSource, IMFMediaType, IMFSample, IMFSourceReader, MF_E_ATTRIBUTENOTFOUND,
            MF_E_INVALIDSTREAMNUMBER, MF_OBJECT_MEDIASOURCE, MF_OBJECT_TYPE,
            MF_READWRITE_DISABLE_CONVERTERS, MF_RESOLUTION_DISABLE_LOCAL_PLUGINS,
            MF_RESOLUTION_MEDIASOURCE, MF_RESOLUTION_PLUGIN_CONTROL_POLICY_APPROVED_ONLY,
            MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_DISCONNECT_MEDIASOURCE_ON_SHUTDOWN,
            MF_SOURCE_READER_FIRST_AUDIO_STREAM, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
            MF_SOURCE_READERF_ENDOFSTREAM, MFCreateSourceReaderFromMediaSource,
            MFCreateSourceResolver, MFSampleExtension_DecodeTimestamp,
        },
        UI::Shell::PropertiesSystem::IPropertyStore,
    },
    core::{Interface, Result as Native, w},
};

use super::{
    LIMIT, OfflineError,
    budget::Track,
    formats,
    samples::{AAC, Audio, YUV_BYTES, frame_time, samples},
    stream,
    transform::{Transform, append_pcm},
};

type Result<T> = std::result::Result<T, OfflineError>;
const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0.cast_unsigned();
const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0.cast_unsigned();

pub(super) fn input(bytes: &[u8], frames: u32, priming: u32) -> Result<Vec<u8>> {
    let reader = Reader::open(bytes, AUDIO)?;
    let (ty, channels) = reader.types()?;
    reader.audio(&ty, channels, frames, priming)
}

pub(super) fn verify(bytes: &[u8], frames: u32) -> Result<()> {
    if bytes.get(4..8) != Some(b"ftyp") {
        return Err(OfflineError::Integrity);
    }
    {
        let reader = Reader::open(bytes, VIDEO)?;
        let ty = reader.native(VIDEO)?;
        formats::compressed(&ty, Track::Video).map_err(|_| OfflineError::Integrity)?;
        reader.video(&ty, frames)?;
    }
    let reader = Reader::open(bytes, AUDIO)?;
    let (ty, channels) = reader.types()?;
    if channels != 2 {
        return Err(OfflineError::Integrity);
    }
    reader.audio(&ty, channels, frames, 0)?;
    Ok(())
}

struct Source(IMFMediaSource);

impl Drop for Source {
    fn drop(&mut self) {
        // SAFETY: this wrapper owns source shutdown, even if reader construction failed. Any
        // live IMFSourceReader is released first and is configured to leave shutdown to us.
        let _ = unsafe { self.0.Shutdown() };
    }
}

impl Source {
    fn open(bytes: &[u8]) -> Result<Self> {
        let stream = stream::input(bytes)?;
        let mut kind = MF_OBJECT_TYPE::default();
        let mut object = None;
        let flags = MF_RESOLUTION_MEDIASOURCE
            | MF_RESOLUTION_DISABLE_LOCAL_PLUGINS
            | MF_RESOLUTION_PLUGIN_CONTROL_POLICY_APPROVED_ONLY;
        // SAFETY: resolution starts on our owned byte stream. The constant extension is only
        // a media-type hint. No job value is passed as a file name, URL or property store.
        unsafe {
            let resolver = MFCreateSourceResolver().map_err(|_| OfflineError::Unsupported)?;
            resolver
                .CreateObjectFromByteStream(
                    &stream,
                    w!(".mp4"),
                    flags.0.cast_unsigned(),
                    None::<&IPropertyStore>,
                    &raw mut kind,
                    &raw mut object,
                )
                .map_err(|_| OfflineError::Unsupported)?;
        }
        if kind != MF_OBJECT_MEDIASOURCE {
            return Err(OfflineError::Invalid);
        }
        let source = object
            .ok_or(OfflineError::Invalid)?
            .cast()
            .map_err(|_| OfflineError::Invalid)?;
        Ok(Self(source))
    }

    fn reader(&self, stream: u32) -> Native<IMFSourceReader> {
        let attrs = formats::attributes()?;
        // SAFETY: only native compressed types are requested. Select one stream at a time so
        // the reader cannot accumulate an entire unconsumed second track in its queue.
        unsafe {
            attrs.SetUINT32(&MF_READWRITE_DISABLE_CONVERTERS, 1)?;
            attrs.SetUINT32(&MF_SOURCE_READER_DISCONNECT_MEDIASOURCE_ON_SHUTDOWN, 1)?;
            let reader = MFCreateSourceReaderFromMediaSource(&self.0, &attrs)?;
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0.cast_unsigned(), false)?;
            reader.SetStreamSelection(stream, true)?;
            Ok(reader)
        }
    }
}

struct Reader {
    inner: IMFSourceReader,
    _source: Source,
    stream: u32,
}

impl Reader {
    fn open(bytes: &[u8], stream: u32) -> Result<Self> {
        let source = Source::open(bytes)?;
        let reader = source
            .reader(stream)
            .map_err(|_| OfflineError::Unsupported)?;
        Ok(Self {
            inner: reader,
            _source: source,
            stream,
        })
    }

    fn native(&self, stream: u32) -> Result<IMFMediaType> {
        // SAFETY: synchronous lookup on a live reader. The returned interface owns its reference.
        unsafe { self.inner.GetNativeMediaType(stream, 0) }.map_err(|_| OfflineError::Invalid)
    }

    fn types(&self) -> Result<(IMFMediaType, u32)> {
        // SAFETY: query only whether the reader exposes a third stream. Unexpected errors fail.
        let third = unsafe { self.inner.GetNativeMediaType(2, 0) };
        if !matches!(third, Err(e) if e.code() == MF_E_INVALIDSTREAMNUMBER) {
            return Err(OfflineError::Unsupported);
        }
        formats::compressed(&self.native(VIDEO)?, Track::Video)
            .map_err(|_| OfflineError::Unsupported)?;
        let ty = self.native(AUDIO)?;
        let channels =
            formats::compressed(&ty, Track::Audio).map_err(|_| OfflineError::Unsupported)?;
        Ok((ty, channels))
    }

    fn packets(
        &self,
        limit: u32,
        mut accept: impl FnMut(&IMFSample, u32, i64) -> Result<()>,
    ) -> Result<()> {
        let end = MF_SOURCE_READERF_ENDOFSTREAM.0.cast_unsigned();
        for n in 0..=limit {
            let (mut flags, mut pts, mut sample) = (0, 0, None);
            // SAFETY: the reader is synchronous. All output slots are distinct and remain live
            // until the call returns. No borrowed sample data escapes this iteration.
            unsafe {
                self.inner.ReadSample(
                    self.stream,
                    0,
                    None,
                    Some(&raw mut flags),
                    Some(&raw mut pts),
                    Some(&raw mut sample),
                )
            }
            .map_err(|_| OfflineError::Integrity)?;
            if flags & !end != 0 {
                return Err(OfflineError::Integrity);
            }
            if let Some(packet) = sample {
                // SAFETY: packet is an owned compressed sample from the selected local stream.
                let len =
                    unsafe { packet.GetTotalLength() }.map_err(|_| OfflineError::Integrity)?;
                if n >= limit || len == 0 || len as usize > LIMIT {
                    return Err(OfflineError::Integrity);
                }
                accept(&packet, n, pts)?;
            } else if flags & end == 0 {
                return Err(OfflineError::Integrity);
            }
            if flags & end != 0 {
                return Ok(());
            }
        }
        Err(OfflineError::Integrity)
    }

    fn audio(
        &self,
        ty: &IMFMediaType,
        channels: u32,
        frames: u32,
        priming: u32,
    ) -> Result<Vec<u8>> {
        let mut decoder = Transform::decoder(Track::Audio, ty, channels)
            .map_err(|_| OfflineError::Unsupported)?;
        let mut audio = Audio::new(channels, frames, priming)?;
        let limit = samples(frames).div_ceil(AAC) + priming / AAC;
        self.packets(limit, |packet, _, _| {
            decoder.process(Some(packet), |sample| append_pcm(sample, &mut audio))
        })?;
        decoder.process(None, |sample| append_pcm(sample, &mut audio))?;
        audio.finish()
    }

    fn video(&self, ty: &IMFMediaType, frames: u32) -> Result<()> {
        let mut decoder =
            Transform::decoder(Track::Video, ty, 0).map_err(|_| OfflineError::Unsupported)?;
        let mut received = 0;
        let mut check = |sample: &IMFSample| {
            if received >= frames {
                return Err(OfflineError::Integrity);
            }
            // SAFETY: the decoder has negotiated a visible 160x90 NV12 output at each change.
            unsafe {
                let pts = sample
                    .GetSampleTime()
                    .map_err(|_| OfflineError::Integrity)?;
                let len = sample
                    .GetTotalLength()
                    .map_err(|_| OfflineError::Integrity)?;
                if !(YUV_BYTES..=LIMIT).contains(&(len as usize)) || !on_grid(received, pts) {
                    return Err(OfflineError::Integrity);
                }
            }
            received += 1;
            Ok(())
        };
        let mut packets = 0;
        self.packets(frames, |packet, index, pts| {
            verify_video_time(packet, index, pts)?;
            decoder.process(Some(packet), &mut check)?;
            packets += 1;
            Ok(())
        })?;
        decoder.process(None, &mut check)?;
        if packets != frames || received != frames {
            return Err(OfflineError::Integrity);
        }
        Ok(())
    }
}

fn on_grid(index: u32, pts: i64) -> bool {
    // At most one 100 ns tick separates integer truncation from rounding. Zero must be exact.
    if index == 0 {
        pts == 0
    } else {
        pts.abs_diff(frame_time(index).0) <= 1
    }
}

fn verify_video_time(packet: &IMFSample, index: u32, pts: i64) -> Result<()> {
    // SAFETY: read only scalar timing metadata, without retaining any sample pointer.
    let (duration, dts) = unsafe {
        (
            packet
                .GetSampleDuration()
                .map_err(|_| OfflineError::Integrity)?,
            packet.GetUINT64(&MFSampleExtension_DecodeTimestamp),
        )
    };
    if !on_grid(index, pts) || duration.abs_diff(frame_time(index).1) > 1 {
        return Err(OfflineError::Integrity);
    }
    match dts {
        Ok(value) if i64::try_from(value).is_ok_and(|v| on_grid(index, v)) => Ok(()),
        Err(e) if e.code() == MF_E_ATTRIBUTENOTFOUND => Ok(()),
        _ => Err(OfflineError::Integrity),
    }
}
