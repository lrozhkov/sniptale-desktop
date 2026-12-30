//! Resident adapter for durable Manual artifact publication.

mod group;
pub(super) mod recovery;

use std::sync::mpsc::{Receiver, SyncSender};

use crate::assets::AssetPublishService;

use super::{AgentComponent, WorkerCommand, WorkerEvent};

pub(super) fn run_asset_publisher_worker(
    component: AgentComponent,
    event_sender: &SyncSender<WorkerEvent>,
    command_receiver: &Receiver<WorkerCommand>,
    service: Option<&AssetPublishService>,
    tray_sender: Option<&SyncSender<WorkerCommand>>,
    events: Option<&super::AgentEventHub>,
) {
    let _ = event_sender.send(WorkerEvent::Started(component));
    loop {
        match command_receiver.recv() {
            Ok(WorkerCommand::RecoverPendingAssets(one)) => match (one, service) {
                (Some((expected, reply)), service) => {
                    let accepted = service.is_some_and(|service| {
                        recovery::recover_one(service, tray_sender, *expected).is_ok()
                    });
                    let _ = reply.send(accepted);
                }
                (None, Some(service)) => recovery::recover(service, tray_sender),
                (None, None) => {}
            },
            Ok(WorkerCommand::Stop) | Err(_) => break,
            Ok(WorkerCommand::PrepareManualAsset { job, result_sender }) => {
                let result = service.map_or_else(
                    || {
                        Err(crate::assets::AssetPublishServiceError::Store(
                            crate::assets::AssetJobStoreError::Io,
                        ))
                    },
                    |service| {
                        service.save_prepared(&job)?;
                        service.bind_prepared(job.id()).map(|_| ())
                    },
                );
                let _ = result_sender.send(result);
            }
            Ok(WorkerCommand::PublishManualSet(token)) => {
                let summary = service.and_then(|service| {
                    let store = crate::recording::RecordingTransferStore::open_default().ok()?;
                    group::publish(service, &store, token).ok()
                });
                if let Some(hub) = events {
                    hub.desktop.set_publication(&token.primary().job(), summary);
                    #[cfg(windows)]
                    if summary.is_some_and(|s| s.saved == s.total) {
                        group::show_choice(hub, token);
                    }
                }
                if summary.is_none_or(|status| status.saved < status.total)
                    && let Some(sender) = tray_sender
                {
                    let _ = sender.try_send(WorkerCommand::ShowTrayNotice {
                        kind: crate::tray::TrayNoticeKind::LocalSaveFailed,
                    });
                }
            }
            Ok(WorkerCommand::PublishManualAsset {
                job_id,
                mut source,
                delivery,
            }) => {
                let result = service.map_or_else(
                    || {
                        Err(crate::assets::AssetPublishServiceError::Store(
                            crate::assets::AssetJobStoreError::Io,
                        ))
                    },
                    |service| service.publish_finalized(&job_id, &mut *source),
                );
                if let Some(hub) = events {
                    hub.desktop.publication(job_id.as_str(), result.is_ok());
                }
                if let Some(request) = delivery
                    && let Some(sender) = tray_sender
                {
                    let _ = sender.try_send(WorkerCommand::ChooseMediaDestination {
                        request,
                        local_saved: result.is_ok(),
                        targeted_retry: false,
                    });
                }
                if result.is_err()
                    && let Some(sender) = tray_sender
                {
                    let _ = sender.try_send(WorkerCommand::ShowTrayNotice {
                        kind: crate::tray::TrayNoticeKind::ActionRejected,
                    });
                }
            }
            Ok(_) => {}
        }
    }
}

#[cfg(windows)]
pub(super) fn default_asset_publish_service() -> Option<AssetPublishService> {
    let root = std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)?
        .join("Sniptale")
        .join("NativeAgent")
        .join("asset-jobs");
    AssetPublishService::open(root).ok()
}

#[cfg(not(windows))]
pub(super) fn default_asset_publish_service() -> Option<AssetPublishService> {
    None
}

#[cfg(test)]
mod tests {
    use std::{sync::mpsc, thread};

    use tempfile::tempdir;

    use super::{AssetPublishService, run_asset_publisher_worker};
    use crate::{
        app::resident::{AgentComponent, WorkerCommand, WorkerEvent},
        assets::{
            AssetFormat, AssetJob, AssetJobId, FinalizedArtifactSource,
            FinalizedArtifactSourceError, ManualDestination,
        },
        transfer::hashing::sha256_hex,
        tray::TrayNoticeKind,
    };

    struct Source {
        bytes: Vec<u8>,
        sha256: String,
        read: bool,
    }

    impl FinalizedArtifactSource for Source {
        fn total_bytes(&self) -> u64 {
            self.bytes.len() as u64
        }
        fn sha256(&self) -> &str {
            &self.sha256
        }
        fn read_next(
            &mut self,
            _maximum_bytes: usize,
        ) -> Result<Option<Vec<u8>>, FinalizedArtifactSourceError> {
            if self.read {
                Ok(None)
            } else {
                self.read = true;
                Ok(Some(self.bytes.clone()))
            }
        }
    }

    #[test]
    fn asset_worker_publishes_a_bound_manual_job() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let bytes = b"\x89PNG\r\n\x1a\npixels".to_vec();
        let (output, job) = prepared_job(directory.path())?;
        let service = AssetPublishService::open(directory.path().join("jobs"))
            .map_err(|_| std::io::Error::other("service"))?;
        let (events_tx, events_rx) = mpsc::sync_channel(1);
        let (commands_tx, commands_rx) = mpsc::sync_channel(1);
        let (tray_tx, tray_rx) = mpsc::sync_channel(1);
        let publisher_events = crate::app::resident::AgentEventHub::default();
        let projection = publisher_events.desktop.clone();
        projection.begin(
            "operation",
            Some(job.id().as_str()),
            crate::tray::desktop::model::CaptureKind::Screenshot,
            crate::tray::desktop::model::CapturePhase::Saving,
            None,
        );
        let worker = thread::spawn(move || {
            run_asset_publisher_worker(
                AgentComponent::AssetPublisher,
                &events_tx,
                &commands_rx,
                Some(&service),
                Some(&tray_tx),
                Some(&publisher_events),
            );
        });
        assert_eq!(
            events_rx.recv()?,
            WorkerEvent::Started(AgentComponent::AssetPublisher)
        );
        let sha256 = sha256_hex(&bytes);
        let (prepared_tx, prepared_rx) = mpsc::sync_channel(1);
        commands_tx.send(WorkerCommand::PrepareManualAsset {
            job: Box::new(job),
            result_sender: prepared_tx,
        })?;
        prepared_rx
            .recv()?
            .map_err(|_| std::io::Error::other("prepare"))?;
        let job_id = job_id()?;
        let persisted = AssetPublishService::open(directory.path().join("jobs"))
            .map_err(|_| std::io::Error::other("service"))?;
        let digest = sha256.clone();
        let size = bytes.len() as u64;
        assert_eq!(
            persisted.recorded_publication(&job_id, AssetFormat::Png, size, &digest),
            Ok(false)
        );
        assert!(persisted.published_destination(&job_id).is_none());
        commands_tx.send(WorkerCommand::PublishManualAsset {
            delivery: None,
            job_id: job_id.clone(),
            source: Box::new(Source {
                bytes,
                sha256,
                read: false,
            }),
        })?;
        commands_tx.send(WorkerCommand::Stop)?;
        worker.join().map_err(|_| std::io::Error::other("worker"))?;
        assert!(output.join("capture-1.png").is_file());
        assert_eq!(
            persisted
                .published_destination(&job_id)
                .as_ref()
                .map(ManualDestination::root),
            Some(output.as_path())
        );
        assert_eq!(
            persisted.recorded_publication(&job_id, AssetFormat::Png, size, &digest),
            Ok(true)
        );
        assert!(
            persisted
                .recorded_publication(&job_id, AssetFormat::Mp4, size, &digest)
                .is_err()
        );
        assert!(
            persisted
                .recorded_publication(&job_id, AssetFormat::Png, size + 1, &digest)
                .is_err()
        );
        let snapshot = projection
            .snapshot(
                crate::app::resident::desktop::projection::tests::capabilities(),
                crate::tray::desktop::model::CaptureQuality::Balanced,
            )
            .map_err(|_| std::io::Error::other("projection"))?;
        assert_eq!(
            snapshot.outcome,
            Some(crate::tray::desktop::model::CaptureOutcome::Saved)
        );
        assert!(matches!(
            tray_rx.try_recv(),
            Err(mpsc::TryRecvError::Empty | mpsc::TryRecvError::Disconnected)
        ));
        Ok(())
    }

    #[test]
    fn asset_worker_notifies_once_when_manual_publication_fails()
    -> Result<(), Box<dyn std::error::Error>> {
        let (events_tx, events_rx) = mpsc::sync_channel(1);
        let (commands_tx, commands_rx) = mpsc::sync_channel(1);
        let (tray_tx, tray_rx) = mpsc::sync_channel(1);
        let worker = thread::spawn(move || {
            run_asset_publisher_worker(
                AgentComponent::AssetPublisher,
                &events_tx,
                &commands_rx,
                None,
                Some(&tray_tx),
                None,
            );
        });
        assert_eq!(
            events_rx.recv()?,
            WorkerEvent::Started(AgentComponent::AssetPublisher)
        );
        commands_tx.send(WorkerCommand::PublishManualAsset {
            delivery: None,
            job_id: AssetJobId::parse("asset-job-failed".to_owned())
                .map_err(|_| std::io::Error::other("id"))?,
            source: Box::new(Source {
                bytes: b"unpublished".to_vec(),
                sha256: sha256_hex(b"unpublished"),
                read: false,
            }),
        })?;
        commands_tx.send(WorkerCommand::Stop)?;
        worker.join().map_err(|_| std::io::Error::other("worker"))?;
        assert!(matches!(
            tray_rx.recv()?,
            WorkerCommand::ShowTrayNotice {
                kind: TrayNoticeKind::ActionRejected
            }
        ));
        assert!(matches!(
            tray_rx.try_recv(),
            Err(mpsc::TryRecvError::Empty | mpsc::TryRecvError::Disconnected)
        ));
        Ok(())
    }

    fn job_id() -> Result<AssetJobId, std::io::Error> {
        AssetJobId::parse("asset-job-1".to_owned()).map_err(|_| std::io::Error::other("id"))
    }

    fn prepared_job(
        path: &std::path::Path,
    ) -> Result<(std::path::PathBuf, AssetJob), std::io::Error> {
        let output = path.join("output");
        std::fs::create_dir(&output)?;
        let destination = ManualDestination::open("destination-1".to_owned(), output.clone())
            .map_err(|_| std::io::Error::other("destination"))?;
        let job = AssetJob::prepare(
            AssetJobId::parse("asset-job-1".to_owned()).map_err(|_| std::io::Error::other("id"))?,
            AssetFormat::Png,
            &destination,
            "capture-1.png".to_owned(),
        )
        .map_err(|_| std::io::Error::other("job"))?;
        Ok((output, job))
    }
}

#[cfg(test)]
#[path = "assets_worker/protected_publish_tests.rs"]
mod protected_publish_tests;
