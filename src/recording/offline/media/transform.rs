//! Synchronous Microsoft transforms. No generic codec discovery or hardware fallback.
#![allow(unsafe_code)]

use std::mem::ManuallyDrop;

use windows::{
    Win32::{
        Foundation::E_INVALIDARG,
        Media::MediaFoundation::{
            AACMFTEncoder, CLSID_MSAACDecMFT, CLSID_MSH264DecoderMFT, CLSID_MSH264EncoderMFT,
            IMFMediaBuffer, IMFMediaType, IMFSample, IMFTransform, MF_E_TRANSFORM_NEED_MORE_INPUT,
            MF_E_TRANSFORM_STREAM_CHANGE, MFCreateAlignedMemoryBuffer, MFCreateSample,
            MFT_MESSAGE_COMMAND_DRAIN, MFT_MESSAGE_COMMAND_FLUSH,
            MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, MFT_MESSAGE_NOTIFY_END_OF_STREAM,
            MFT_MESSAGE_NOTIFY_END_STREAMING, MFT_MESSAGE_NOTIFY_START_OF_STREAM,
            MFT_OUTPUT_DATA_BUFFER, MFT_OUTPUT_DATA_BUFFER_INCOMPLETE,
            MFT_OUTPUT_STREAM_PROVIDES_SAMPLES,
        },
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
    },
    core::{GUID, Result as Native},
};

use super::{
    LIMIT, OfflineError,
    budget::Track,
    formats,
    samples::{AAC, MAX_FRAMES, samples},
};

type Result<T> = std::result::Result<T, OfflineError>;

pub(super) struct Transform {
    inner: IMFTransform,
    decoder: Option<(Track, u32)>,
}

impl Transform {
    pub(super) fn encoder(track: Track) -> Native<Self> {
        let class = match track {
            Track::Audio => AACMFTEncoder,
            Track::Video => CLSID_MSH264EncoderMFT,
        };
        let mft = activate(&class)?;
        formats::encoder(&mft, track)?;
        Self::start(mft, None)
    }

    pub(super) fn decoder(track: Track, ty: &IMFMediaType, channels: u32) -> Native<Self> {
        let class = match track {
            Track::Audio => CLSID_MSAACDecMFT,
            Track::Video => CLSID_MSH264DecoderMFT,
        };
        let mft = activate(&class)?;
        // SAFETY: the owner has checked the compressed type for the selected decoder.
        unsafe { mft.SetInputType(0, ty, 0)? };
        formats::decoder(&mft, track, channels)?;
        Self::start(mft, Some((track, channels)))
    }

    fn start(inner: IMFTransform, decoder: Option<(Track, u32)>) -> Native<Self> {
        let transform = Self { inner, decoder };
        // SAFETY: both types are set, and the RAII transform covers partial startup failures.
        unsafe {
            transform
                .inner
                .ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            transform
                .inner
                .ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
        }
        Ok(transform)
    }

    pub(super) fn output_type(&self) -> Native<IMFMediaType> {
        // SAFETY: this synchronous MFT has one configured output stream.
        unsafe { self.inner.GetOutputCurrentType(0) }
    }

    pub(super) fn process(
        &mut self,
        input: Option<&IMFSample>,
        mut consume: impl FnMut(&IMFSample) -> Result<()>,
    ) -> Result<()> {
        // SAFETY: input is live until ProcessInput returns. A null logical input requests one
        // final drain, without transferring a pointer to a sample or an apartment.
        unsafe {
            if let Some(sample) = input {
                self.inner.ProcessInput(0, sample, 0)
            } else {
                self.inner
                    .ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0)
                    .and_then(|()| self.inner.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0))
            }
        }
        .map_err(|_| OfflineError::Failed)?;
        let mut changed = false;
        // Bound even a stalled or malfunctioning MFT by the largest complete track, one priming
        // packet, one type notification and the final NEED_MORE_INPUT status.
        for _ in 0..samples(MAX_FRAMES).div_ceil(AAC) + 3 {
            match self.pull() {
                Ok(sample) => consume(&sample)?,
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
                Err(e) if !changed && e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    let (track, channels) = self.decoder.ok_or(OfflineError::Unsupported)?;
                    formats::decoder(&self.inner, track, channels)
                        .map_err(|_| OfflineError::Unsupported)?;
                    changed = true;
                }
                Err(_) => return Err(OfflineError::Failed),
            }
        }
        Err(OfflineError::Integrity)
    }

    fn pull(&self) -> Native<IMFSample> {
        // SAFETY: query the live transform before allocating a buffer for stream zero.
        let info = unsafe { self.inner.GetOutputStreamInfo(0)? };
        let provided = info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0.cast_unsigned() != 0;
        let sample = if provided {
            None
        } else {
            Some(allocated(info.cbSize, info.cbAlignment)?.0)
        };
        let mut output = MFT_OUTPUT_DATA_BUFFER {
            pSample: ManuallyDrop::new(sample),
            ..MFT_OUTPUT_DATA_BUFFER::default()
        };
        let mut status = 0;
        // SAFETY: the one-slot output and status live through ProcessOutput. Both COM fields
        // recover ownership immediately on return, including error and renegotiation paths.
        let result = unsafe {
            self.inner
                .ProcessOutput(0, std::slice::from_mut(&mut output), &raw mut status)
        };
        let sample = ManuallyDrop::into_inner(output.pSample);
        drop(ManuallyDrop::into_inner(output.pEvents));
        result?;
        if status != 0
            || output.dwStatus & !MFT_OUTPUT_DATA_BUFFER_INCOMPLETE.0.cast_unsigned() != 0
        {
            return Err(E_INVALIDARG.into());
        }
        sample.ok_or_else(|| E_INVALIDARG.into())
    }
}

impl Drop for Transform {
    fn drop(&mut self) {
        // SAFETY: this same-thread owner still holds the live transform. Flush discards pending
        // output on failure or cancellation. Neither operation can publish a partial MP4.
        unsafe {
            let _ = self.inner.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
            let _ = self
                .inner
                .ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
        }
    }
}

fn activate(class: &GUID) -> Native<IMFTransform> {
    // SAFETY: callers select only the four fixed system codec CLSIDs. COM and MF are active.
    unsafe { CoCreateInstance(class, None, CLSCTX_INPROC_SERVER) }
}

fn allocated(size: u32, alignment: u32) -> Native<(IMFSample, IMFMediaBuffer)> {
    if size == 0 || size as usize > LIMIT || alignment > 4096 {
        return Err(E_INVALIDARG.into());
    }
    // MFT stream info may use an alignment in bytes or an MF alignment mask.
    let mask = if alignment.is_power_of_two() {
        alignment - 1
    } else {
        alignment
    };
    if !(mask + 1).is_power_of_two() {
        return Err(E_INVALIDARG.into());
    }
    // SAFETY: MF allocates and owns the buffer. AddBuffer retains its own reference.
    unsafe {
        let sample = MFCreateSample()?;
        let buffer = MFCreateAlignedMemoryBuffer(size, mask)?;
        sample.AddBuffer(&buffer)?;
        Ok((sample, buffer))
    }
}

pub(super) fn raw_sample(bytes: &[u8], pts: i64, duration: i64) -> Native<IMFSample> {
    let len = u32::try_from(bytes.len()).map_err(|_| E_INVALIDARG)?;
    let (sample, buffer) = allocated(len, 16)?;
    let locked = Lock::new(&buffer)?;
    if len > locked.capacity {
        return Err(E_INVALIDARG.into());
    }
    // SAFETY: the fresh private buffer is locked with sufficient capacity and cannot overlap
    // the caller's initialized slice. The copy finishes before publishing the byte length.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), locked.data, bytes.len()) };
    locked.release()?;
    // SAFETY: the buffer contains exactly len initialized bytes. Timing comes from frame_time.
    unsafe {
        buffer.SetCurrentLength(len)?;
        sample.SetSampleTime(pts)?;
        sample.SetSampleDuration(duration)?;
    }
    Ok(sample)
}

pub(super) fn append_pcm(sample: &IMFSample, track: &mut super::samples::Audio) -> Result<()> {
    // SAFETY: the synchronous decode loop keeps the PCM sample live through this read.
    let (pts, buffer) = unsafe {
        let pts = sample
            .GetSampleTime()
            .map_err(|_| OfflineError::Integrity)?;
        let len = sample
            .GetTotalLength()
            .map_err(|_| OfflineError::Integrity)?;
        if len as usize > LIMIT {
            return Err(OfflineError::Quota);
        }
        (
            pts,
            sample
                .ConvertToContiguousBuffer()
                .map_err(|_| OfflineError::Failed)?,
        )
    };
    let locked = Lock::new(&buffer).map_err(|_| OfflineError::Failed)?;
    if locked.valid == 0 || locked.valid > locked.capacity || locked.valid as usize > LIMIT {
        return Err(OfflineError::Integrity);
    }
    // SAFETY: valid is nonzero and within initialized locked storage. Audio copies the samples
    // into its own bounded buffer before returning, without retaining any COM pointer.
    let bytes = unsafe { std::slice::from_raw_parts(locked.data, locked.valid as usize) };
    track.append(pts, bytes)?;
    locked.release().map_err(|_| OfflineError::Failed)
}

struct Lock<'a> {
    buffer: &'a IMFMediaBuffer,
    data: *mut u8,
    capacity: u32,
    valid: u32,
    held: bool,
}

impl<'a> Lock<'a> {
    fn new(buffer: &'a IMFMediaBuffer) -> Native<Self> {
        let mut locked = Self {
            buffer,
            data: std::ptr::null_mut(),
            capacity: 0,
            valid: 0,
            held: false,
        };
        // SAFETY: the three out-parameters are distinct fields, valid throughout Lock.
        unsafe {
            buffer.Lock(
                &raw mut locked.data,
                Some(&raw mut locked.capacity),
                Some(&raw mut locked.valid),
            )?;
        };
        locked.held = true;
        if locked.data.is_null() {
            return Err(E_INVALIDARG.into());
        }
        Ok(locked)
    }

    fn release(mut self) -> Native<()> {
        self.held = false;
        // SAFETY: this consuming method balances one successful Lock, disabling the drop fallback.
        unsafe { self.buffer.Unlock() }
    }
}

impl Drop for Lock<'_> {
    fn drop(&mut self) {
        if self.held {
            // SAFETY: an early return left this locked buffer owned by the active guard.
            let _ = unsafe { self.buffer.Unlock() };
        }
    }
}

#[cfg(all(windows, not(test)))]
pub(super) fn decoders_available() -> bool {
    activate(&CLSID_MSAACDecMFT).is_ok() && activate(&CLSID_MSH264DecoderMFT).is_ok()
}
