//! Copy exactly the initialized RGB32 rows while the sample owns its lock.
#![allow(unsafe_code)]
use super::frame::Layout;
use windows::{
    Win32::Media::MediaFoundation::{
        IMF2DBuffer2, IMFMediaBuffer, IMFSample, MF2DBuffer_LockFlags_Read,
    },
    core::Interface,
};

struct Locked(IMF2DBuffer2);

impl Drop for Locked {
    fn drop(&mut self) {
        // SAFETY: this guard exists only after a successful read lock. No pointer
        // or borrowed slice escapes the synchronous call that creates the guard.
        let _ = unsafe { self.0.Unlock2D() };
    }
}

pub(super) fn pixels(
    sample: &IMFSample,
    width: u32,
    height: u32,
    default_pitch: i32,
) -> Option<Vec<u8>> {
    // SAFETY: the callback borrows the live sample throughout this operation.
    let bytes = unsafe {
        if sample.GetBufferCount().ok()? != 1 {
            return None;
        }
        sample.GetBufferByIndex(0).ok()?
    };
    let buffer = match bytes.cast::<IMF2DBuffer2>() {
        Ok(buffer) => buffer,
        Err(error) if error.code() == windows::Win32::Foundation::E_NOINTERFACE => {
            return contiguous(bytes, width, height, default_pitch);
        }
        Err(_) => return None,
    };
    let (mut top, mut pitch, mut base, mut len) =
        (std::ptr::null_mut(), 0, std::ptr::null_mut(), 0);
    // SAFETY: each output is a distinct, writable variable. The buffer remains
    // locked until the last row has been copied, including on an early return.
    unsafe {
        buffer.Lock2DSize(
            MF2DBuffer_LockFlags_Read,
            &raw mut top,
            &raw mut pitch,
            &raw mut base,
            &raw mut len,
        )
    }
    .ok()?;
    let _locked = Locked(buffer);
    if top.is_null() || base.is_null() {
        return None;
    }
    let first = top.addr().checked_sub(base.addr())?;
    let layout = Layout::checked(width, height, first, pitch, len as usize)?;
    let pixels = layout.copy_with(|at, row| {
        // SAFETY: Layout checks both extreme rows against the locked buffer and
        // the absolute pitch is at least the visible row size. The owned output
        // cannot alias this read-only sample. Do not copy padding.
        unsafe { std::ptr::copy_nonoverlapping(base.add(at), row.as_mut_ptr(), row.len()) };
    })?;
    Some(pixels)
}

struct Packed(IMFMediaBuffer);

impl Drop for Packed {
    fn drop(&mut self) {
        // SAFETY: this guard is created only after a successful Lock.
        let _ = unsafe { self.0.Unlock() };
    }
}

fn contiguous(buffer: IMFMediaBuffer, width: u32, height: u32, pitch: i32) -> Option<Vec<u8>> {
    let stride = width.checked_mul(4)?;
    if pitch.unsigned_abs() != stride {
        return None;
    }
    let length = stride.checked_mul(height)?;
    let (mut base, mut max, mut current) = (std::ptr::null_mut(), 0, 0);
    // SAFETY: all three outputs are writable and distinct. The sample and buffer
    // are live throughout this callback. The guard releases the pointer on return.
    unsafe { buffer.Lock(&raw mut base, Some(&raw mut max), Some(&raw mut current)) }.ok()?;
    let _locked = Packed(buffer);
    if base.is_null() || current > max || current != length {
        return None;
    }
    let first = if pitch < 0 {
        length.checked_sub(stride)?
    } else {
        0
    };
    let layout = Layout::checked(width, height, first as usize, pitch, current as usize)?;
    let pixels = layout.copy_with(|at, row| {
        // SAFETY: the pitch equals packed RGB32 stride and Layout proved each
        // row to be in the initialized portion of the buffer. Output is separate.
        unsafe { std::ptr::copy_nonoverlapping(base.add(at), row.as_mut_ptr(), row.len()) };
    })?;
    Some(pixels)
}
