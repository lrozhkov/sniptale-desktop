//! Match an entire native mode on the selected source. Enumeration never reads a sample.
#![allow(unsafe_code)]
use super::device::{self, DeviceError, Source};
use crate::recording::source_set::{CameraInput, CameraMode};
use std::collections::BTreeMap;
use windows::Win32::Media::MediaFoundation::{
    IMFMediaType, IMFSourceReader, IMFSourceReaderCallback, MF_E_NO_MORE_TYPES,
    MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_ASYNC_CALLBACK,
    MF_SOURCE_READER_DISCONNECT_MEDIASOURCE_ON_SHUTDOWN, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
    MF_SOURCE_READER_FIRST_VIDEO_STREAM, MFCreateAttributes, MFCreateMediaType,
    MFCreateSourceReaderFromMediaSource, MFMediaType_Video, MFVideoFormat_RGB32,
};

pub(super) const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0.cast_unsigned();
type Modes = BTreeMap<CameraMode, IMFMediaType>;

pub(super) fn create(
    source: &Source,
    callback: Option<&IMFSourceReaderCallback>,
) -> Result<IMFSourceReader, DeviceError> {
    // SAFETY: the source remains active for the lifetime of the reader. The callback
    // is a reference-counted COM object retained by the asynchronous reader.
    unsafe {
        let mut settings = None;
        MFCreateAttributes(&raw mut settings, 3).map_err(|_| DeviceError::System)?;
        let settings = settings.ok_or(DeviceError::System)?;
        settings
            .SetUINT32(&MF_SOURCE_READER_DISCONNECT_MEDIASOURCE_ON_SHUTDOWN, 1)
            .map_err(|_| DeviceError::System)?;
        if let Some(callback) = callback {
            settings
                .SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)
                .map_err(|_| DeviceError::System)?;
            settings
                .SetUnknown(&MF_SOURCE_READER_ASYNC_CALLBACK, callback)
                .map_err(|_| DeviceError::System)?;
        }
        let reader = MFCreateSourceReaderFromMediaSource(&source.0, &settings)
            .map_err(|_| DeviceError::Unavailable)?;
        reader
            .SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0.cast_unsigned(), false)
            .map_err(|_| DeviceError::Unavailable)?;
        reader
            .SetStreamSelection(VIDEO, true)
            .map_err(|_| DeviceError::Unavailable)?;
        Ok(reader)
    }
}

fn describe(item: &IMFMediaType) -> Option<CameraMode> {
    // SAFETY: these two scalar attributes belong to this particular native type.
    let (size, rate) = unsafe {
        (
            item.GetUINT64(&MF_MT_FRAME_SIZE).ok()?,
            item.GetUINT64(&MF_MT_FRAME_RATE).ok()?,
        )
    };
    let (n, d) = (rate >> 32, rate & 0xffff_ffff);
    if d == 0 || !n.is_multiple_of(d) {
        return None;
    }
    let mode = CameraMode {
        width: u32::try_from(size >> 32).ok()?,
        height: u32::try_from(size & 0xffff_ffff).ok()?,
        fps: u16::try_from(n / d).ok()?,
    };
    mode.valid().then_some(mode)
}

fn modes(reader: &IMFSourceReader) -> Result<Modes, DeviceError> {
    let mut result = Modes::new();
    for index in 0..256 {
        // SAFETY: the bounded index is passed by value. The reader owns the enumeration.
        let item = match unsafe { reader.GetNativeMediaType(VIDEO, index) } {
            Ok(item) => item,
            Err(error) if error.code() == MF_E_NO_MORE_TYPES => break,
            Err(_) => return Err(DeviceError::Unavailable),
        };
        if let Some(mode) = describe(&item) {
            result.entry(mode).or_insert(item);
        }
    }
    if result.is_empty() {
        return Err(DeviceError::NoModes);
    }
    Ok(result)
}

pub(crate) fn formats(key: &[u8; 32]) -> Result<Vec<CameraMode>, DeviceError> {
    let _session = device::initialize()?;
    let source = device::open(key)?;
    let reader = create(&source, None)?;
    Ok(modes(&reader)?.into_keys().collect())
}

pub(super) fn configure(
    reader: &IMFSourceReader,
    input: &CameraInput,
) -> Result<(CameraMode, i32), DeviceError> {
    let available = modes(reader)?;
    let selected = input
        .mode
        .or_else(|| CameraMode::preferred(available.keys().copied()))
        .ok_or(DeviceError::NoModes)?;
    let native = available.get(&selected).ok_or(DeviceError::NoModes)?;
    // SAFETY: select the reader's own native type and verify the conversion on this
    // stream before issuing any asynchronous sample request.
    let (actual, pitch) = unsafe {
        reader
            .SetCurrentMediaType(VIDEO, None, native)
            .map_err(|_| DeviceError::Unavailable)?;
        let output = MFCreateMediaType().map_err(|_| DeviceError::System)?;
        output
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(|_| DeviceError::System)?;
        output
            .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
            .map_err(|_| DeviceError::System)?;
        reader
            .SetCurrentMediaType(VIDEO, None, &output)
            .map_err(|_| DeviceError::Unavailable)?;
        let actual = reader
            .GetCurrentMediaType(VIDEO)
            .map_err(|_| DeviceError::Unavailable)?;
        let pitch = actual
            .GetUINT32(&MF_MT_DEFAULT_STRIDE)
            .map_err(|_| DeviceError::NoModes)?
            .cast_signed();
        if actual
            .GetGUID(&MF_MT_SUBTYPE)
            .map_err(|_| DeviceError::NoModes)?
            != MFVideoFormat_RGB32
        {
            return Err(DeviceError::NoModes);
        }
        (actual, pitch)
    };
    if describe(&actual) != Some(selected) || pitch.unsigned_abs() != selected.width * 4 {
        return Err(DeviceError::NoModes);
    }
    Ok((selected, pitch))
}
