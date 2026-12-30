//! Exercise set completion through the service, including partial encoder failures.
use super::super::{
    RecordingCommandEvent, RecordingDiskGuardError, RecordingDiskSpace, RecordingLifecycleService,
    RecordingRunner, RecordingRuntime, RecordingRuntimeError as RuntimeError,
    RecordingRuntimeStopRequest, RecordingStartPolicy, SharedLifecycleTelemetry,
    StartedRecordingRuntime, TelemetryLifecycleEvent, TestRecordingMonotonicClock,
    effective_quality_from_settings_policy, fixed_monotonic_ns, recording_control_command,
    recording_quality_limits, recording_transfer_store,
};
use super::{
    CameraInput, ExtraInput, FinalizedRecordingArtifact, FinishedSource,
    RecordingRuntimeStartRequest, SourceSet, VideoMode, camera, failure, request,
};
use crate::{
    protocol::RecordingControl,
    recording::{runtime::FinishedSet, source_set::PreviewSender},
};
use std::{fs, io, path::Path};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Both,
    NoScreen,
    NoCamera,
    Neither,
    StartFailed,
}

struct TwoSources(Outcome);

impl RecordingRuntime for TwoSources {
    fn primary_start_ns(&self) -> Option<u64> {
        Some(904_000_000)
    }

    fn start_recording(
        &mut self,
        req: RecordingRuntimeStartRequest<'_>,
    ) -> Result<StartedRecordingRuntime, RuntimeError> {
        assert!(req.sources_match());
        assert_eq!(req.additional.len(), 1);
        fs::write(req.media_path, b"screen").map_err(|_| RuntimeError::RuntimeFailed)?;
        fs::write(&req.additional[0], b"camera").map_err(|_| RuntimeError::RuntimeFailed)?;
        if self.0 == Outcome::StartFailed {
            return Err(RuntimeError::RuntimeFailed);
        }
        Ok(StartedRecordingRuntime {
            frame_geometry: None,
            effective_quality: effective_quality_from_settings_policy(
                &req.request.requested_quality,
                1280,
                720,
                recording_quality_limits(),
            )?,
        })
    }

    fn stop_set(
        &mut self,
        req: RecordingRuntimeStopRequest<'_>,
    ) -> Result<FinishedSet, RuntimeError> {
        let finished = |width, height| {
            Ok(FinishedSource {
                artifact: FinalizedRecordingArtifact {
                    width,
                    height,
                    fps: 30,
                    duration_ms: req.duration_ms,
                },
                offset_100ns: Some(1_000),
                interrupted: false,
            })
        };
        Ok(vec![
            if matches!(self.0, Outcome::NoScreen | Outcome::Neither) {
                Err(RuntimeError::RuntimeFailed)
            } else {
                finished(1280, 720)
            },
            if matches!(self.0, Outcome::NoCamera | Outcome::Neither) {
                Err(RuntimeError::RuntimeFailed)
            } else {
                finished(640, 480)
            },
        ])
    }

    fn stop_recording(
        &mut self,
        _req: RecordingRuntimeStopRequest<'_>,
    ) -> Result<FinalizedRecordingArtifact, RuntimeError> {
        Err(RuntimeError::InvalidState)
    }

    fn pause_recording(&mut self, _id: &str) -> Result<(), RuntimeError> {
        Ok(())
    }
    fn resume_recording(&mut self, _id: &str) -> Result<(), RuntimeError> {
        Ok(())
    }
    fn cancel_recording(&mut self, _id: &str) -> Result<(), RuntimeError> {
        Ok(())
    }
}

fn disk(path: &Path) -> Result<RecordingDiskSpace, RecordingDiskGuardError> {
    if path.extension().is_none_or(|ext| ext != "mp4") {
        return Err(RecordingDiskGuardError::ProbeFailed);
    }
    Ok(RecordingDiskSpace {
        available_bytes: 40 << 30,
        capacity_bytes: 100 << 30,
    })
}

#[test]
fn manual_set_recovers_only_successful_sources_after_stop() -> io::Result<()> {
    for (outcome, expected) in [
        (Outcome::Both, [true, true]),
        (Outcome::NoScreen, [false, true]),
        (Outcome::NoCamera, [true, false]),
        (Outcome::Neither, [false, false]),
    ] {
        let temp = tempfile::tempdir()?;
        let telemetry = SharedLifecycleTelemetry::default();
        let mut service = RecordingLifecycleService::new_with_test_inputs_and_telemetry(
            recording_transfer_store(temp.path()).map_err(failure)?,
            TwoSources(outcome),
            telemetry.clone(),
            disk,
            TestRecordingMonotonicClock::fixed(fixed_monotonic_ns),
        );
        let command = request()?;
        let primary = command
            .set
            .as_ref()
            .ok_or_else(|| io::Error::other("set"))?
            .primary();
        let id = primary.key.recording();
        let started = service
            .start_recording(&command, RecordingStartPolicy::default())
            .map_err(failure)?;
        assert!(
            matches!(&started[0],RecordingCommandEvent::Started(v) if v.recording_id==id && v.timebase.started_at_monotonic_ns=="904000000")
        );
        assert_eq!(service.progress_tick(4_100).map_err(failure)?, []);
        let mut stop = recording_control_command(RecordingControl::Stop, &id, 6000);
        assert!(matches!(
            service.control_recording(&stop),
            Err(RuntimeError::InvalidState)
        ));
        stop.delivery_session.controller_lease_id = None;
        let response = service.control_recording(&stop);
        let store = recording_transfer_store(temp.path()).map_err(failure)?;
        let pending = store.pending_sets().map_err(failure)?;
        assert_eq!(
            telemetry
                .events()
                .contains(&TelemetryLifecycleEvent::Discard(id.clone())),
            !expected[0]
        );
        assert_eq!(
            store
                .pending_recordings_for_reconnect_at(6100)
                .map_err(failure)?,
            []
        );
        if outcome == Outcome::Neither {
            assert!(matches!(response, Err(RuntimeError::TransferState)));
            assert_eq!(pending, []);
            service
                .start_recording(&request()?, RecordingStartPolicy::default())
                .map_err(failure)?;
            continue;
        }
        let events = response.map_err(failure)?;
        let Some(RecordingCommandEvent::ManualFinalized(done)) = events.last() else {
            return Err(io::Error::other("missing local result"));
        };
        let token = done.set.ok_or_else(|| io::Error::other("missing set"))?;
        assert_eq!(pending, [token]);
        assert_eq!(done.recording_id, id);
        assert_eq!(done.asset_job_id, primary.key.job());
        let set = store.open_set(token).map_err(failure)?;
        assert_eq!(set.destination(), [9; 32]);
        for (index, member) in set.members().iter().enumerate() {
            let track = set.track(*member);
            assert_eq!(track.is_ok(), expected[index]);
            if let Ok(track) = track {
                let mut reader = set.reader(&track).map_err(failure)?;
                assert_eq!(
                    reader.read_next_plaintext(64).map_err(failure)?.as_deref(),
                    Some([b"screen", b"camera"][index].as_slice())
                );
            }
        }
    }
    Ok(())
}

#[test]
fn failed_start_and_manual_cancel_have_no_recoverable_member() -> io::Result<()> {
    for outcome in [Outcome::StartFailed, Outcome::Both] {
        let temp = tempfile::tempdir()?;
        let store = recording_transfer_store(temp.path()).map_err(failure)?;
        let mut service = RecordingLifecycleService::new_with_test_inputs(
            store.clone(),
            TwoSources(outcome),
            disk,
            TestRecordingMonotonicClock::fixed(fixed_monotonic_ns),
        );
        let command = request()?;
        let primary = command
            .set
            .as_ref()
            .ok_or_else(|| io::Error::other("set"))?
            .primary();
        let start = service.start_recording(&command, RecordingStartPolicy::default());
        if outcome == Outcome::StartFailed {
            assert!(matches!(start, Err(RuntimeError::RuntimeFailed)));
        } else {
            start.map_err(failure)?;
            let mut cancel =
                recording_control_command(RecordingControl::Cancel, &primary.key.recording(), 5000);
            cancel.delivery_session.controller_lease_id = None;
            let events = service.control_recording(&cancel).map_err(failure)?;
            assert!(
                !events
                    .iter()
                    .any(|e| matches!(e, RecordingCommandEvent::ManualFinalized(_)))
            );
        }
        assert_eq!(store.pending_sets().map_err(failure)?, []);
        let path = temp
            .path()
            .join("groups")
            .join(primary.key.text())
            .join("encoding");
        assert!(!path.try_exists()? || fs::read_dir(path)?.next().is_none());
    }
    Ok(())
}

#[test]
fn preview_belongs_to_one_selected_camera_and_filenames_keep_source_order() -> io::Result<()> {
    let mut command = request()?;
    let mut set = SourceSet::new(
        &VideoMode::Screen,
        vec![
            camera(4),
            ExtraInput::Camera(CameraInput {
                key: [5; 32],
                mode: None,
                preview: true,
            }),
        ],
    )
    .ok_or_else(|| io::Error::other("set"))?;
    assert!(set.bind_destination([9; 32]));
    let primary = set.primary();
    command.operation_id = primary.key.operation();
    command.delivery_route = primary.local_route();
    assert!(!set.valid_for(&command));
    let (tx, _rx) = std::sync::mpsc::sync_channel(1);
    set.preview = Some(PreviewSender::new(tx));
    assert!(set.valid_for(&command));
    let mut other = set.clone();
    assert_eq!(set, other);
    let (other_tx, _other_rx) = std::sync::mpsc::sync_channel(1);
    other.preview = Some(PreviewSender::new(other_tx));
    assert_ne!(set, other);
    let names = set
        .members()
        .enumerate()
        .map(|(i, m)| m.filename(primary.key, i))
        .collect::<Vec<_>>();
    for (name, ending) in names
        .iter()
        .zip(["1-screen.mp4", "2-camera.mp4", "3-camera.mp4"])
    {
        assert_eq!(name, &format!("sniptale-{}-{ending}", primary.key.text()));
    }
    assert!(SourceSet::new(&VideoMode::Screen, vec![]).is_none());
    assert!(
        SourceSet::new(
            &VideoMode::Screen,
            vec![camera(1), camera(2), camera(3), camera(4)]
        )
        .is_none()
    );
    let mut duplicate = SourceSet::new(&VideoMode::Screen, vec![camera(7), camera(7)])
        .ok_or_else(|| io::Error::other("duplicate"))?;
    assert!(duplicate.bind_destination([9; 32]));
    command.operation_id = duplicate.primary().key.operation();
    command.delivery_route = duplicate.primary().local_route();
    assert!(!duplicate.valid_for(&command));
    Ok(())
}
