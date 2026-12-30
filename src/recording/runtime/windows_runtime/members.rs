//! Resolve additional sources only for a locally authorized manual recording.
use super::start::{WindowsRecordingWorkerStart, worker_start};
use crate::{
    capture::PreparedWindow,
    protocol::recording::NativeVideoFrameRate,
    recording::{
        RecordingStartRequest,
        runtime::{
            RecordingRuntimeError as Error, RecordingRuntimeStartRequest,
            windows_camera::Camera,
            windows_preflight::{camera_plan, windows_recording_runtime_plan},
        },
        source_set::{CameraInput, ExtraInput, PreviewSender},
    },
};
use std::path::PathBuf;

pub(super) enum PendingWorker {
    Display(Box<WindowsRecordingWorkerStart>),
    Camera(
        CameraInput,
        Box<RecordingStartRequest>,
        PathBuf,
        Option<PreviewSender>,
    ),
}

impl PendingWorker {
    pub(super) fn window(&self) -> Option<PreparedWindow> {
        match self {
            Self::Display(plan) => plan.window.clone(),
            Self::Camera(..) => None,
        }
    }

    pub(super) fn prepare(self) -> Result<(WindowsRecordingWorkerStart, Option<Camera>), Error> {
        match self {
            Self::Display(plan) => Ok((*plan, None)),
            Self::Camera(selection, mut request, path, preview) => {
                let mut camera =
                    Camera::prepare(&selection).map_err(|_| Error::RuntimeUnavailable)?;
                camera.preview = preview;
                let mode = camera.mode();
                request.requested_quality.frame_rate = match mode.fps {
                    24 => NativeVideoFrameRate::Fps24,
                    30 => NativeVideoFrameRate::Fps30,
                    60 => NativeVideoFrameRate::Fps60,
                    _ => return Err(Error::UnsupportedMode),
                };
                let plan = camera_plan(&request, mode)?;
                Ok((worker_start(&request, &path, plan, None)?, Some(camera)))
            }
        }
    }
}

pub(super) fn member_plans(
    request: &RecordingRuntimeStartRequest<'_>,
    primary: WindowsRecordingWorkerStart,
) -> Result<Vec<PendingWorker>, Error> {
    let set = request
        .request
        .set
        .as_ref()
        .filter(|s| s.valid_for(request.request))
        .ok_or(Error::InvalidState)?;
    if set.additional().len() != request.additional.len() {
        return Err(Error::InvalidState);
    }
    let mut plans = vec![PendingWorker::Display(Box::new(primary))];
    for ((_, selection), path) in set.additional().iter().zip(request.additional) {
        let mut silent = request.request.clone();
        silent.audio_levels = None;
        silent.source.microphone_device_id = None;
        silent.window = None;
        silent.set = None;
        let worker = match selection {
            ExtraInput::Window(choice) => {
                let window = PreparedWindow::new(choice).map_err(|_| Error::RuntimeUnavailable)?;
                let plan = windows_recording_runtime_plan(&silent, Some(&window))?;
                let start = worker_start(&silent, path, plan, Some(window))?;
                PendingWorker::Display(Box::new(start))
            }
            ExtraInput::Camera(selection) => PendingWorker::Camera(
                *selection,
                Box::new(silent),
                path.clone(),
                if selection.preview {
                    set.preview.clone()
                } else {
                    None
                },
            ),
        };
        plans.push(worker);
    }
    Ok(plans)
}
