//! Shared, coalescing recording state for the tray projection.

use std::sync::{Arc, Mutex, mpsc::SyncSender};

use crate::tray::{TrayCommandSource, TrayRecordingStatus};

use super::{AgentShutdownSignal, TrayWorker};

#[derive(Clone, Debug)]
pub(crate) struct TrayRecordingState(Arc<Mutex<Projection>>);

#[derive(Clone, Copy, Debug)]
struct Projection {
    status: TrayRecordingStatus,
    elapsed_ms: u64,
    session: u64,
}

impl Projection {
    const IDLE: Self = Self {
        status: TrayRecordingStatus::Idle,
        elapsed_ms: 0,
        session: 0,
    };
}

impl Default for TrayRecordingState {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(Projection::IDLE)))
    }
}

impl TrayRecordingState {
    pub(crate) fn status(&self) -> TrayRecordingStatus {
        self.projection().status
    }

    fn projection(&self) -> Projection {
        self.0.lock().map_or(Projection::IDLE, |current| *current)
    }

    pub(crate) fn progress(&self, elapsed_ms: u64) {
        if let Ok(mut current) = self.0.lock() {
            current.elapsed_ms = elapsed_ms;
        }
    }

    #[cfg(test)]
    pub(crate) fn elapsed_ms(&self) -> u64 {
        self.projection().elapsed_ms
    }

    pub(crate) fn set(&self, status: TrayRecordingStatus) {
        if let Ok(mut current) = self.0.lock() {
            if status == TrayRecordingStatus::Preparing {
                current.session = current.session.wrapping_add(1);
            }
            if matches!(
                status,
                TrayRecordingStatus::Idle | TrayRecordingStatus::Preparing
            ) {
                current.elapsed_ms = 0;
            }
            current.status = status;
        }
    }
}

impl TrayWorker {
    pub(super) fn sync_recording_status(
        &mut self,
        shutdown_sender: &SyncSender<AgentShutdownSignal>,
        source: &mut impl TrayCommandSource,
    ) {
        let Projection {
            status,
            elapsed_ms,
            session,
        } = self.recording_state.projection();
        if self.icon_state.recording != status {
            self.apply_recording_status(status, shutdown_sender, source);
        }
        source.refresh_recording_icon(elapsed_ms / 1000, session);
        source.refresh_camera_preview(status == TrayRecordingStatus::Recording);
    }

    pub(super) fn apply_recording_status(
        &mut self,
        status: TrayRecordingStatus,
        shutdown_sender: &SyncSender<AgentShutdownSignal>,
        source: &mut impl TrayCommandSource,
    ) {
        self.icon_state.recording = status;
        self.render_current_menu(source);
        if matches!(status, TrayRecordingStatus::Idle) && self.exit_after_recording {
            self.exit_after_recording = false;
            let _ = shutdown_sender.try_send(AgentShutdownSignal::Stop);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::TrayRecordingState;
    use crate::tray::TrayRecordingStatus;

    #[test]
    fn recording_state_coalesces_to_the_latest_projection() {
        let state = TrayRecordingState::default();
        let observer = state.clone();

        state.set(TrayRecordingStatus::Recording);
        state.set(TrayRecordingStatus::Finalizing);
        state.set(TrayRecordingStatus::Idle);

        assert_eq!(observer.status(), TrayRecordingStatus::Idle);
    }
}
