//! Windows capture frames use the performance counter in units of 100 ns.
#![allow(unsafe_code)]

use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

use super::worker::RecordingWorkerError;

pub(super) fn now() -> Result<i64, RecordingWorkerError> {
    let mut frequency = 0;
    let mut ticks = 0;
    // SAFETY: Each call receives a separate writable, aligned i64 on this stack.
    // Both calls finish synchronously and do not retain the pointer.
    unsafe {
        QueryPerformanceFrequency(&raw mut frequency)
            .map_err(|_| RecordingWorkerError::VideoClock)?;
        QueryPerformanceCounter(&raw mut ticks).map_err(|_| RecordingWorkerError::VideoClock)?;
    }
    if ticks < 0 || frequency <= 0 {
        return Err(RecordingWorkerError::VideoClock);
    }
    i64::try_from(i128::from(ticks) * 10_000_000 / i128::from(frequency))
        .map_err(|_| RecordingWorkerError::VideoClock)
}

#[cfg(test)]
mod tests {
    #[test]
    fn windows_performance_counter_is_monotonic() {
        let first = super::now();
        let second = super::now();
        assert!(matches!((first, second), (Ok(a), Ok(b)) if a >= 0 && b >= a));
    }
}
