//! Independent terminal results for a manual recording. No member enters
//! the single-file transfer or recovery queue.
use super::{RecordingLifecycleService, messages::recording_metadata};
use crate::{
    recording::{
        runtime::{
            FinishedSource, RecordingRuntime, RecordingRuntimeError as Error,
            RecordingRuntimeStopRequest,
        },
        service_contract::{ManualRecordingFinalizedEvent, RecordingCommandEvent},
        source_set::Member,
        transfer_store::{ActiveSet, LocalSet},
    },
    telemetry::RecordingTelemetrySource,
};

impl<R: RecordingRuntime, T: RecordingTelemetrySource> RecordingLifecycleService<R, T> {
    pub(super) fn finish_set(
        &mut self,
        active: ActiveSet,
        id: &str,
        now: u64,
        duration_ms: u64,
    ) -> Result<RecordingCommandEvent, Error> {
        let result = self.runtime.stop_set(RecordingRuntimeStopRequest {
            recording_id: id,
            #[cfg(test)]
            media_path: &active.paths().0,
            #[cfg(test)]
            requested_at_epoch_ms: now,
            duration_ms,
        });
        let set = active.finish();
        let token = set.token();
        let mut committed = 0usize;
        let mut primary = false;
        let mut staged = Vec::new();
        if let Ok(files) = result {
            for (member, file) in set.members().iter().copied().zip(files) {
                // One failed encoder or full destination cannot undo a sibling.
                let Ok(source) = file else { continue };
                if self.stage_member(&set, member, source, now).is_ok() {
                    staged.push(member);
                }
            }
            // Persist each completed encoder's identity before protecting larger siblings.
            for member in staged {
                if set.commit_staged(member).is_ok() {
                    committed += 1;
                    primary |= member.key == token.primary();
                }
            }
        }
        if !primary && self.telemetry_enabled {
            self.telemetry.discard_recording(id);
        }
        if committed == 0 {
            return Err(Error::TransferState);
        }
        self.session.mark_transferring()?;
        self.session.complete()?;
        Ok(RecordingCommandEvent::ManualFinalized(
            ManualRecordingFinalizedEvent {
                set: Some(token),
                recording_id: id.to_owned(),
                asset_job_id: token.primary().job(),
                delivery_route: set.members()[0].local_route(),
            },
        ))
    }

    fn stage_member(
        &mut self,
        set: &LocalSet,
        member: Member,
        source: FinishedSource,
        now: u64,
    ) -> Result<(), Error> {
        let id = member.key.recording();
        let mut metadata = recording_metadata(&id, source.artifact, false)?;
        let clock = set.inspect_clock(member);
        if let Some(time) = &clock {
            metadata.duration_ms = time.duration_us.div_ceil(1000);
        }
        let telemetry = if member.key == set.token().primary() {
            self.take_metadata_snapshot(&id, &mut metadata)
        } else {
            None
        };
        set.stage_member(member, source, clock, metadata, telemetry, now)?;
        Ok(())
    }
}
