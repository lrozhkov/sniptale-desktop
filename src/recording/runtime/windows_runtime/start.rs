use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64},
        mpsc,
    },
    thread,
};

use crate::{
    protocol::NativeRecordingSource,
    recording::{
        encoder::{Mp4SinkWriterPlan, build_mp4_sink_writer_plan},
        runtime::{
            FinalizedRecordingArtifact, RecordingRuntimeError, RecordingRuntimeFailure,
            pause::PauseTimeline,
            plan::{RecordingAudioPlan, RecordingRuntimePlan},
        },
    },
};

use super::{
    active::ActiveWindowsRecording, errors::sink_plan_error,
    worker_loop::run_windows_recording_worker,
};

#[derive(Debug)]
pub(super) struct WindowsRecordingWorkerStart {
    pub(super) source: NativeRecordingSource,
    pub(super) window: Option<crate::capture::PreparedWindow>,
    pub(super) include_cursor: bool,
    pub(super) audio: Option<RecordingAudioPlan>,
    pub(super) sink_plan: Mp4SinkWriterPlan,
    pub(super) media_path: PathBuf,
    pub(super) artifact: FinalizedRecordingArtifact,
}

pub(super) fn worker_start(
    request: &crate::recording::RecordingStartRequest,
    path: &Path,
    plan: RecordingRuntimePlan,
    window: Option<crate::capture::PreparedWindow>,
) -> Result<WindowsRecordingWorkerStart, RecordingRuntimeError> {
    let sink_plan =
        build_mp4_sink_writer_plan(plan.encoder, plan.audio.as_ref().map(|audio| &audio.mix))
            .map_err(sink_plan_error)?;
    Ok(WindowsRecordingWorkerStart {
        source: request.source.clone(),
        window,
        include_cursor: request.include_cursor,
        audio: plan.audio,
        sink_plan,
        media_path: path.to_path_buf(),
        artifact: FinalizedRecordingArtifact {
            duration_ms: 0,
            width: plan.source.width,
            height: plan.source.height,
            fps: plan.encoder.fps,
        },
    })
}

pub(super) fn spawn_worker(
    recording_id: &str,
    start: WindowsRecordingWorkerStart,
) -> Result<ActiveWindowsRecording, RecordingRuntimeError> {
    let stop_requested = Arc::new(AtomicBool::new(false));
    let cancel_requested = Arc::new(AtomicBool::new(false));
    let timeline = Arc::new(PauseTimeline::default());
    let duration_ms = Arc::new(AtomicU64::new(0));
    let (startup_tx, startup_rx) = mpsc::sync_channel(1);
    let worker_stop = Arc::clone(&stop_requested);
    let worker_cancel = Arc::clone(&cancel_requested);
    let worker_time = Arc::clone(&timeline);
    let worker_duration = Arc::clone(&duration_ms);
    let window = start.window.clone();
    let join = thread::spawn(move || {
        run_windows_recording_worker(
            start,
            &startup_tx,
            &worker_stop,
            &worker_cancel,
            &worker_time,
            &worker_duration,
            None,
        )
        .map(|done| done.artifact)
    });
    match startup_rx.recv().map_err(|_| {
        RecordingRuntimeError::RuntimeFailure(RecordingRuntimeFailure::WorkerPanicked)
    })? {
        Ok(_) => Ok(ActiveWindowsRecording {
            window,
            recording_id: recording_id.to_owned(),
            stop_requested,
            cancel_requested,
            timeline,
            duration_ms,
            join: Some(join),
        }),
        Err(error) => {
            let _ = join.join();
            Err(error)
        }
    }
}
