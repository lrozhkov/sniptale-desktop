use super::super::runtime::{RecordingRuntime, RecordingRuntimeError, RecordingRuntimeStopRequest};
use super::{
    RecordingLifecycleService,
    messages::{recording_metadata, recording_stopped_event},
    progress_tick::progress_message,
};
use crate::{
    protocol::{DeliveryRoute, RecordingProgressStatus},
    recording::progress::RecordingProgressSnapshot,
    recording::service_contract::{ManualRecordingFinalizedEvent, RecordingCommandEvent},
    telemetry::RecordingTelemetrySource,
};

impl<R, T> RecordingLifecycleService<R, T>
where
    R: RecordingRuntime,
    T: RecordingTelemetrySource,
{
    pub(super) fn finalize_recording_at(
        &mut self,
        recording_id: &str,
        requested_at_epoch_ms: u64,
        duration_ms: u64,
    ) -> Result<Vec<RecordingCommandEvent>, RecordingRuntimeError> {
        self.session.mark_finalizing()?;
        let finalizing_progress = self.progress.force_emit(
            requested_at_epoch_ms,
            RecordingProgressSnapshot {
                duration_ms,
                status: RecordingProgressStatus::Finalizing,
            },
        );
        if let Some(active) = self.active_set.take() {
            let event = self.finish_set(active, recording_id, requested_at_epoch_ms, duration_ms);
            self.reset();
            return Ok(vec![
                progress_message(recording_id, finalizing_progress),
                event?,
            ]);
        }
        #[cfg(test)]
        let media_path = self.transfer_store.recording_media_path(recording_id)?;
        let artifact = match self.runtime.stop_recording(RecordingRuntimeStopRequest {
            recording_id,
            #[cfg(test)]
            media_path: &media_path,
            #[cfg(test)]
            requested_at_epoch_ms,
            duration_ms,
        }) {
            Ok(artifact) => artifact,
            Err(error) => {
                self.discard_and_reset(recording_id);
                return Err(error);
            }
        };
        let mut metadata =
            match recording_metadata(recording_id, artifact, self.open_editor.unwrap_or(false)) {
                Ok(metadata) => metadata,
                Err(error) => {
                    self.discard_and_reset(recording_id);
                    return Err(error);
                }
            };
        let route = self.delivery_route.clone();
        let telemetry = self.take_metadata_snapshot(recording_id, &mut metadata);
        let terminal = match route.clone() {
            Some(DeliveryRoute::ExtensionTransfer) => self
                .transfer_store
                .finalize_recording_at(recording_id, metadata, requested_at_epoch_ms)
                .map(|pending| {
                    RecordingCommandEvent::Stopped(Box::new(recording_stopped_event(
                        pending,
                        telemetry.clone(),
                    )))
                }),
            Some(
                DeliveryRoute::LocalAsset { asset_job_id }
                | DeliveryRoute::DesktopDelivery { asset_job_id, .. },
            ) => self
                .transfer_store
                .finalize_manual_recording_with_telemetry_at(
                    recording_id,
                    metadata,
                    requested_at_epoch_ms,
                    telemetry,
                )
                .map(|()| {
                    RecordingCommandEvent::ManualFinalized(ManualRecordingFinalizedEvent {
                        set: None,
                        delivery_route: self.delivery_route.clone().unwrap_or(
                            DeliveryRoute::LocalAsset {
                                asset_job_id: asset_job_id.clone(),
                            },
                        ),
                        recording_id: recording_id.to_owned(),
                        asset_job_id,
                    })
                }),
            None => Err(crate::recording::RecordingTransferStoreError::InvalidState(
                crate::recording::temp_media::TempStoreError::InvalidTransition,
            )),
        };
        let terminal = match terminal {
            Ok(event) => event,
            Err(error) => {
                self.discard_and_reset(recording_id);
                return Err(error.into());
            }
        };
        self.session.mark_transferring()?;
        self.session.complete()?;
        self.reset();
        let mut messages = vec![progress_message(recording_id, finalizing_progress)];
        messages.push(terminal);
        Ok(messages)
    }

    pub(super) fn take_metadata_snapshot(
        &mut self,
        recording_id: &str,
        metadata: &mut crate::recording::temp_media::RecordingMediaMetadata,
    ) -> Option<crate::protocol::NativeRecordingTelemetrySnapshot> {
        if self.telemetry_enabled {
            self.telemetry
                .snapshot_for_recording(recording_id, metadata.duration_ms)
                .and_then(|mut snapshot| {
                    metadata.cursor_trajectory = snapshot.take_cursor_trajectory();
                    metadata.recording_events = snapshot.take_recording_events();
                    snapshot.for_finalized_media(
                        self.frame_geometry,
                        metadata.width,
                        metadata.height,
                        metadata.duration_ms,
                    )
                })
        } else {
            None
        }
    }
}
