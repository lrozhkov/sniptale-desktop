use std::{
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use crate::recording::runtime::{
    RecordingRuntimeError,
    pause::PauseTimeline,
    worker::{RecordingMediaPump, RecordingVideoSource},
};

use super::{
    components::create_worker_components,
    errors::{sink_writer_finalize_error, worker_error},
    start::WindowsRecordingWorkerStart,
};

const RECORDING_IDLE_POLL_INTERVAL: Duration = Duration::from_millis(2);

pub(super) fn run_windows_recording_worker(
    start: WindowsRecordingWorkerStart,
    startup_tx: &mpsc::SyncSender<Result<Option<i64>, RecordingRuntimeError>>,
    stop_requested: &AtomicBool,
    cancel_requested: &AtomicBool,
    timeline: &PauseTimeline,
    duration_ms: &AtomicU64,
    barrier: Option<super::group::Barrier>,
) -> Result<super::group::Finished, RecordingRuntimeError> {
    let mut artifact = start.artifact;
    let audio_format = start.audio.as_ref().map(|plan| plan.mix.target_format);
    let grouped = barrier.is_some();
    let mut announce = grouped;
    let window = if grouped { start.window.clone() } else { None };
    let mut interrupted = false;
    let mut inspect_at = std::time::Instant::now();
    let components = create_worker_components(start, barrier);
    match components {
        Ok((video, audio, sink)) => {
            if !announce {
                let _ = startup_tx.send(Ok(None));
            }
            let mut pump = RecordingMediaPump::new(video, audio, sink, audio_format);
            loop {
                if cancel_requested.load(Ordering::Acquire) {
                    return Ok(super::group::Finished {
                        artifact,
                        origin: None,
                        interrupted: true,
                    });
                }
                if stop_requested.load(Ordering::Acquire) {
                    // Do not poll a live WASAPI endpoint after stop. The regular pump drains every
                    // ready packet between video frames; a final synchronous drain can keep
                    // producing packets and block Media Foundation interleaving before Finalize.
                    break;
                }
                if let Some(window) = window.as_ref()
                    && std::time::Instant::now() >= inspect_at
                {
                    if window.ended() {
                        interrupted = true;
                        break;
                    }
                    // Capture checks content bounds on frames. This only handles a
                    // closed or idle secondary window when no new frame arrives.
                    inspect_at = std::time::Instant::now() + Duration::from_millis(100);
                }
                let progress = match pump.pump_once_with_timeline(timeline) {
                    Ok(progress) => progress,
                    Err(error) if grouped && !announce => {
                        // Finalize already accepted samples. Other encoders continue.
                        let _ = worker_error(error);
                        interrupted = true;
                        break;
                    }
                    Err(error) => return Err(worker_error(error)),
                };
                if announce && progress.video_samples > 0 {
                    startup_tx
                        .send(Ok(pump.video_origin()))
                        .map_err(|_| RecordingRuntimeError::RuntimeFailed)?;
                    announce = false;
                }
                if progress.video_samples == 0 && progress.audio_samples == 0 {
                    thread::sleep(RECORDING_IDLE_POLL_INTERVAL);
                } else {
                    thread::yield_now();
                }
            }
            tracing::info!(
                target: "sniptale_native_agent::recording",
                phase = "recording-stop-observed",
                "recording worker stopped media pumping"
            );
            artifact.duration_ms = pump.finalized_duration_ms(duration_ms.load(Ordering::Acquire));
            let (video, audio, mut sink) = pump.into_parts();
            let origin = video.active_origin_100ns();
            drop(video);
            drop(audio);
            tracing::info!(
                target: "sniptale_native_agent::recording",
                phase = "recording-sources-stopped",
                "recording capture sources stopped"
            );
            tracing::info!(
                target: "sniptale_native_agent::recording",
                phase = "recording-finalize-start",
                "recording sink finalization started"
            );
            sink.finalize().map_err(sink_writer_finalize_error)?;
            tracing::info!(
                target: "sniptale_native_agent::recording",
                phase = "recording-finalize-finish",
                "recording sink finalization completed"
            );
            Ok(super::group::Finished {
                artifact,
                origin,
                interrupted,
            })
        }
        Err(error) => {
            let _ = startup_tx.send(Err(error));
            Err(error)
        }
    }
}
