//! Windows recording runtime composition.
#![cfg(windows)]

mod active;
mod components;
mod errors;
mod group;
mod members;
mod native_error;
mod start;
mod worker_loop;

use std::sync::atomic::Ordering;

use super::{
    FinalizedRecordingArtifact, RecordingRuntime, RecordingRuntimeError,
    RecordingRuntimeStartRequest, RecordingRuntimeStopRequest, StartedRecordingRuntime,
    windows_clock, windows_preflight::windows_recording_runtime_plan,
};
use active::ActiveWindowsRecording;
use start::{spawn_worker, worker_start};

#[derive(Debug, Default)]
pub(crate) struct WindowsRecordingRuntime {
    active: Option<ActiveWindowsRecording>,
    group: Option<group::Group>,
}

impl RecordingRuntime for WindowsRecordingRuntime {
    fn primary_start_ns(&self) -> Option<u64> {
        self.group.as_ref().map(|g| g.primary_start_ns)
    }

    fn source_ended(&self) -> bool {
        self.group.as_ref().is_some_and(group::Group::ended)
            || self
                .active
                .as_ref()
                .and_then(|active| active.window.as_ref())
                .is_some_and(crate::capture::PreparedWindow::ended)
    }

    fn start_recording(
        &mut self,
        request: RecordingRuntimeStartRequest<'_>,
    ) -> Result<StartedRecordingRuntime, RecordingRuntimeError> {
        if self.active.is_some() || self.group.is_some() || !request.sources_match() {
            return Err(RecordingRuntimeError::InvalidState);
        }
        let window = request
            .request
            .window
            .as_ref()
            .map(crate::capture::PreparedWindow::new)
            .transpose()
            .map_err(|_| RecordingRuntimeError::RuntimeUnavailable)?;
        let plan = windows_recording_runtime_plan(request.request, window.as_ref())?;
        let bounds = match &window {
            Some(window) => window.bounds(),
            None => crate::capture::recording_source_bounds(&request.request.source)
                .map_err(|_| RecordingRuntimeError::UnsupportedMode)?,
        };
        let frame_geometry = Some(crate::telemetry::RecordingFrameGeometry {
            x: bounds.x,
            y: bounds.y,
            width: bounds.width,
            height: bounds.height,
        });
        let effective_quality = plan.effective_quality.clone();
        let start = worker_start(request.request, request.media_path, plan, window)?;
        if request.request.set.is_some() {
            let plans = members::member_plans(&request, start)?;
            self.group = Some(group::Group::start(request.recording_id, plans)?);
        } else {
            self.active = Some(spawn_worker(request.recording_id, start)?);
        }
        Ok(StartedRecordingRuntime {
            effective_quality,
            frame_geometry,
        })
    }

    fn stop_set(
        &mut self,
        request: RecordingRuntimeStopRequest<'_>,
    ) -> Result<super::FinishedSet, RecordingRuntimeError> {
        let group = self
            .group
            .take_if(|group| group.recording_id == request.recording_id)
            .ok_or(RecordingRuntimeError::InvalidState)?;
        Ok(group.finish(request.duration_ms))
    }

    fn stop_recording(
        &mut self,
        request: RecordingRuntimeStopRequest<'_>,
    ) -> Result<FinalizedRecordingArtifact, RecordingRuntimeError> {
        let active = self.take_active(request.recording_id)?;
        active
            .duration_ms
            .store(request.duration_ms, Ordering::Release);
        active.stop_requested.store(true, Ordering::Release);
        active.join()
    }

    fn pause_recording(&mut self, recording_id: &str) -> Result<(), RecordingRuntimeError> {
        if let Some(group) = self
            .group
            .as_ref()
            .filter(|group| group.recording_id == recording_id)
        {
            return group.pause();
        }
        let active = self.active_by_id(recording_id)?;
        let now = windows_clock::now().map_err(errors::worker_error)?;
        active.timeline.pause(now).map_err(errors::worker_error)
    }

    fn resume_recording(&mut self, recording_id: &str) -> Result<(), RecordingRuntimeError> {
        if let Some(group) = self
            .group
            .as_ref()
            .filter(|group| group.recording_id == recording_id)
        {
            return group.resume();
        }
        let active = self.active_by_id(recording_id)?;
        let now = windows_clock::now().map_err(errors::worker_error)?;
        active.timeline.resume(now).map_err(errors::worker_error)
    }

    fn cancel_recording(&mut self, recording_id: &str) -> Result<(), RecordingRuntimeError> {
        if self
            .group
            .take_if(|group| group.recording_id == recording_id)
            .is_some()
        {
            return Ok(());
        }
        let active = self.take_active(recording_id)?;
        active.cancel_requested.store(true, Ordering::Release);
        let _ = active.join();
        Ok(())
    }
}

impl WindowsRecordingRuntime {
    fn active_by_id(
        &self,
        recording_id: &str,
    ) -> Result<&ActiveWindowsRecording, RecordingRuntimeError> {
        self.active
            .as_ref()
            .filter(|active| active.recording_id == recording_id)
            .ok_or(RecordingRuntimeError::InvalidState)
    }

    fn take_active(
        &mut self,
        recording_id: &str,
    ) -> Result<ActiveWindowsRecording, RecordingRuntimeError> {
        let Some(active) = self.active.take() else {
            return Err(RecordingRuntimeError::InvalidState);
        };
        if active.recording_id == recording_id {
            Ok(active)
        } else {
            self.active = Some(active);
            Err(RecordingRuntimeError::InvalidState)
        }
    }
}
