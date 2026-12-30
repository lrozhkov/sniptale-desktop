//! Copy one sample per reader request. Callbacks retain no reference to the recorder.
#![allow(unsafe_code)]
use windows::Win32::Media::MediaFoundation::{
    IMFMediaEvent, IMFSample, IMFSourceReaderCallback_Impl,
    MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED, MF_SOURCE_READERF_ENDOFSTREAM,
    MF_SOURCE_READERF_ERROR, MF_SOURCE_READERF_NATIVEMEDIATYPECHANGED,
    MFSampleExtension_DeviceTimestamp,
};
use windows::core::{HRESULT, Ref};

use super::buffer;
pub(super) use generated::Callback;
use generated::Callback_Impl;

pub(super) struct Image {
    pub(super) stamp: i64,
    pub(super) bytes: Vec<u8>,
}

pub(super) enum Notice {
    Frame(Image),
    Empty,
    Error,
    Flushed,
}

// Keep handwritten methods outside the scope of the generated COM implementations.
#[expect(
    clippy::inline_always,
    clippy::ref_as_ptr,
    reason = "windows-implement 0.60.2 emits three inline attributes and a pointer cast on the interface span"
)]
mod generated {
    use super::Notice;
    use crate::recording::source_set::CameraMode;
    use std::sync::{Arc, OnceLock, mpsc::SyncSender};
    use windows::Win32::Media::MediaFoundation::IMFSourceReaderCallback;
    use windows::core::implement;

    #[implement(IMFSourceReaderCallback)]
    pub(in super::super) struct Callback {
        pub(in super::super) tx: SyncSender<Notice>,
        pub(in super::super) format: Arc<OnceLock<(CameraMode, i32)>>,
    }
}

impl Callback {
    fn read(&self, frame: &IMFSample) -> Option<Image> {
        // SAFETY: the source supplies a live sample during OnReadSample.
        let stamp = unsafe { frame.GetUINT64(&MFSampleExtension_DeviceTimestamp) }.ok()?;
        let (mode, pitch) = self.format.get()?;
        let bytes = buffer::pixels(frame, mode.width, mode.height, *pitch)?;
        Some(Image {
            stamp: i64::try_from(stamp).ok()?,
            bytes,
        })
    }
}

impl IMFSourceReaderCallback_Impl for Callback_Impl {
    fn OnReadSample(
        &self,
        status: HRESULT,
        _: u32,
        flags: u32,
        _: i64,
        sample: Ref<IMFSample>,
    ) -> windows::core::Result<()> {
        let fatal = MF_SOURCE_READERF_ERROR.0
            | MF_SOURCE_READERF_ENDOFSTREAM.0
            | MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0
            | MF_SOURCE_READERF_NATIVEMEDIATYPECHANGED.0;
        let reply = if status.is_err() || flags & fatal.cast_unsigned() != 0 {
            Notice::Error
        } else if let Some(frame) = sample.as_ref() {
            self.read(frame).map_or(Notice::Error, Notice::Frame)
        } else {
            Notice::Empty
        };
        let _ = self.tx.try_send(reply);
        Ok(())
    }

    fn OnFlush(&self, _: u32) -> windows::core::Result<()> {
        let _ = self.tx.try_send(Notice::Flushed);
        Ok(())
    }
    fn OnEvent(&self, _: u32, _: Ref<IMFMediaEvent>) -> windows::core::Result<()> {
        Ok(())
    }
}
