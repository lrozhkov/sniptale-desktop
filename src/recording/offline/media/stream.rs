//! Byte-stream owners for the synchronous MP4 muxer. The writer reserves each packet before submission.
#![allow(unsafe_code)]

use windows::Win32::{
    Media::MediaFoundation::{
        IMFByteStream, MFBYTESTREAM_IS_READABLE, MFBYTESTREAM_IS_SEEKABLE,
        MFBYTESTREAM_IS_WRITABLE, MFCreateMFByteStreamOnStream,
    },
    System::Com::{IStream, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET},
    UI::Shell::SHCreateMemStream,
};

use super::{LIMIT, OfflineError};

type Result<T> = std::result::Result<T, OfflineError>;

fn wrap(stream: &IStream, access: u32) -> Result<IMFByteStream> {
    // SAFETY: MF takes an owning reference to the anonymous COM memory stream.
    let bytes =
        unsafe { MFCreateMFByteStreamOnStream(stream) }.map_err(|_| OfflineError::Unsupported)?;
    let needed = access | MFBYTESTREAM_IS_SEEKABLE;
    // SAFETY: the live stream reports scalar capabilities before any data is submitted.
    let caps = unsafe { bytes.GetCapabilities() }.map_err(|_| OfflineError::Unsupported)?;
    if caps & needed != needed {
        return Err(OfflineError::Unsupported);
    }
    Ok(bytes)
}

pub(super) fn input(bytes: &[u8]) -> Result<IMFByteStream> {
    if bytes.len() > LIMIT {
        return Err(OfflineError::Quota);
    }
    // SAFETY: the source fits in a u32 and remains readable until SHCreateMemStream copies it.
    let stream = unsafe { SHCreateMemStream(Some(bytes)) }.ok_or(OfflineError::Quota)?;
    wrap(&stream, MFBYTESTREAM_IS_READABLE)
}

pub(super) struct Output(IStream);

impl Output {
    pub(super) fn new() -> Result<(Self, IMFByteStream)> {
        // SAFETY: None creates an empty writable stream that owns its storage. The writer
        // checks a shared budget before every compressed packet. Recheck size after Finalize.
        let backing = unsafe { SHCreateMemStream(None) }.ok_or(OfflineError::Quota)?;
        let bytes = wrap(&backing, MFBYTESTREAM_IS_WRITABLE)?;
        Ok((Self(backing), bytes))
    }

    fn len(&self) -> Result<usize> {
        let mut stat = STATSTG::default();
        // SAFETY: Stat writes a stack-owned value. NONAME prevents a name allocation.
        unsafe { self.0.Stat(&raw mut stat, STATFLAG_NONAME) }.map_err(|_| OfflineError::Failed)?;
        let n = usize::try_from(stat.cbSize).map_err(|_| OfflineError::Quota)?;
        if n > LIMIT {
            return Err(OfflineError::Quota);
        }
        Ok(n)
    }

    pub(super) fn error(&self) -> OfflineError {
        match self.len() {
            Ok(LIMIT) | Err(OfflineError::Quota) => OfflineError::Quota,
            _ => OfflineError::Failed,
        }
    }

    pub(super) fn take(self) -> Result<Vec<u8>> {
        let len = self.len()?;
        if len == 0 {
            return Err(OfflineError::Integrity);
        }
        let count = u32::try_from(len).map_err(|_| OfflineError::Quota)?;
        let mut bytes = Vec::<u8>::new();
        bytes
            .try_reserve_exact(len)
            .map_err(|_| OfflineError::Quota)?;
        bytes.resize(len, 0);
        let mut actual = 0;
        // SAFETY: Finalize completed and the writer dropped. The destination contains count
        // writable bytes. Read and the out-parameter are synchronous, and partial reads fail.
        unsafe {
            self.0
                .Seek(0, STREAM_SEEK_SET, None)
                .map_err(|_| OfflineError::Failed)?;
            self.0
                .Read(bytes.as_mut_ptr().cast(), count, Some(&raw mut actual))
                .ok()
                .map_err(|_| OfflineError::Failed)?;
        }
        if actual != count {
            return Err(OfflineError::Integrity);
        }
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::super::writer::Apartment;
    use super::*;

    #[test]
    fn mf_can_patch_the_header_and_release_the_stream() -> Result<()> {
        let _apartment = Apartment::start()?;
        let (output, stream) = Output::new()?;
        // SAFETY: the calls are synchronous, and the fixed input slices remain live.
        unsafe {
            assert_eq!(stream.Write(&[1, 2, 3, 4]).ok(), Some(4));
            assert!(stream.SetCurrentPosition(1).is_ok());
            assert_eq!(stream.Write(&[7]).ok(), Some(1));
            assert!(stream.Flush().is_ok());
        }
        drop(stream);
        assert_eq!(output.take()?, [1, 7, 3, 4]);
        Ok(())
    }
}
