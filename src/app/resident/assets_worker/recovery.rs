//! Explicit recovery uses frozen destination jobs and retained protected sources.

use super::super::{WorkerCommand, delivery::DesktopMediaDelivery};
use crate::{
    assets::{AssetFormat, AssetJobId, AssetPublishService},
    transfer::browser_delivery::{BrowserMediaKind, RetainedDelivery},
};
use std::sync::mpsc::SyncSender;

fn now_ms() -> Result<u64, ()> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| ())?
        .as_millis()
        .try_into()
        .map_err(|_| ())
}

/// One unavailable owner must not hide another owner's retained work.
pub(in crate::app::resident) fn retained() -> (Vec<RetainedDelivery>, bool) {
    let Ok(now) = now_ms() else {
        return (Vec::new(), true);
    };
    let screenshots = crate::capture::ScreenshotTransferStore::open_default()
        .and_then(|store| store.retained_deliveries_at(now));
    let recordings = crate::recording::RecordingTransferStore::open_default()
        .and_then(|store| store.retained_deliveries_at(now));
    let partial = screenshots.is_err() || recordings.is_err();
    let mut items = screenshots.unwrap_or_default();
    items.extend(recordings.unwrap_or_default());
    (items, partial)
}

pub(in crate::app::resident) fn publication(
    service: &AssetPublishService,
    item: &RetainedDelivery,
) -> Result<(AssetJobId, bool), ()> {
    let job =
        AssetJobId::parse(item.route.local_asset_job_id().ok_or(())?.to_owned()).map_err(|_| ())?;
    let format = match item.kind {
        BrowserMediaKind::Screenshot => AssetFormat::Png,
        BrowserMediaKind::Recording => AssetFormat::Mp4,
    };
    let saved = service
        .recorded_publication(&job, format, item.total_bytes, &item.sha256)
        .map_err(|_| ())?;
    Ok((job, saved))
}

fn unique_delivery<'a>(items: &'a [RetainedDelivery], id: &str) -> Option<&'a RetainedDelivery> {
    let mut matching = items
        .iter()
        .filter(|item| item.route.local_asset_job_id() == Some(id));
    let item = matching.next()?;
    matching.next().is_none().then_some(item)
}

pub(in crate::app::resident) fn selected(id: &str) -> Option<RetainedDelivery> {
    unique_delivery(&retained().0, id).cloned()
}

pub(super) fn recover_one(
    service: &AssetPublishService,
    tray: Option<&SyncSender<WorkerCommand>>,
    expected: RetainedDelivery,
) -> Result<(), ()> {
    let sender = tray.ok_or(())?;
    let (job, _) = publication(service, &expected)?;
    if selected(job.as_str()).as_ref() != Some(&expected) {
        return Err(());
    }
    let mut reader = match expected.kind {
        BrowserMediaKind::Screenshot => {
            let store = crate::capture::ScreenshotTransferStore::open_default().map_err(|_| ())?;
            let reader = store
                .manual_asset_reader(&expected.media_id, job.as_str())
                .map_err(|_| ())?;
            store
                .resume_delivery_at(&expected, now_ms()?)
                .map_err(|_| ())?;
            reader
        }
        BrowserMediaKind::Recording => {
            let store = crate::recording::RecordingTransferStore::open_default().map_err(|_| ())?;
            let reader = store
                .manual_asset_reader(&expected.media_id, job.as_str())
                .map_err(|_| ())?;
            store
                .resume_delivery_at(&expected, now_ms()?)
                .map_err(|_| ())?;
            reader
        }
    };
    let local_saved = service.publish_finalized(&job, &mut reader).is_ok();
    drop(reader);
    sender
        .try_send(WorkerCommand::ChooseMediaDestination {
            request: Box::new(DesktopMediaDelivery {
                media_id: expected.media_id,
                kind: expected.kind,
                route: expected.route,
            }),
            local_saved,
            targeted_retry: true,
        })
        .map_err(|_| ())
}

pub(super) fn recover(service: &AssetPublishService, tray: Option<&SyncSender<WorkerCommand>>) {
    if let Ok(store) = crate::capture::ScreenshotTransferStore::open_default()
        && store.retry_rejected_desktop().is_ok()
        && let Ok(pending) = store.pending_screenshots_for_reconnect()
    {
        for item in pending
            .into_iter()
            .filter(|item| item.review.is_none())
            .take(16)
        {
            let Some(route @ crate::protocol::DeliveryRoute::DesktopDelivery { .. }) =
                item.delivery_route
            else {
                continue;
            };
            let Some(bound_job) = route.local_asset_job_id() else {
                continue;
            };
            let (Ok(job_id), Ok(mut reader)) = (
                AssetJobId::parse(bound_job.to_owned()),
                store.manual_asset_reader(&item.capture_id, bound_job),
            ) else {
                continue;
            };
            let result = service.publish_finalized(&job_id, &mut reader);
            if let Some(sender) = tray {
                let _ = sender.try_send(WorkerCommand::ChooseMediaDestination {
                    request: Box::new(DesktopMediaDelivery {
                        media_id: item.capture_id,
                        kind: BrowserMediaKind::Screenshot,
                        route,
                    }),
                    local_saved: result.is_ok(),
                    targeted_retry: false,
                });
            }
        }
    }
    recover_recordings(service, tray);
    super::group::recover(service);
}

fn recover_recordings(service: &AssetPublishService, tray: Option<&SyncSender<WorkerCommand>>) {
    if let Ok(store) = crate::recording::RecordingTransferStore::open_default()
        && store.retry_rejected_desktop().is_ok()
        && let Ok(pending) = store.pending_recordings_for_reconnect()
    {
        for item in pending.into_iter().take(16) {
            let Some(route @ crate::protocol::DeliveryRoute::DesktopDelivery { .. }) =
                item.delivery_route
            else {
                continue;
            };
            let Some(bound_job) = route.local_asset_job_id() else {
                continue;
            };
            let (Ok(job_id), Ok(mut reader)) = (
                AssetJobId::parse(bound_job.to_owned()),
                store.manual_asset_reader(&item.recording_id, bound_job),
            ) else {
                continue;
            };
            let result = service.publish_finalized(&job_id, &mut reader);
            if let Some(sender) = tray {
                let _ = sender.try_send(WorkerCommand::ChooseMediaDestination {
                    request: Box::new(DesktopMediaDelivery {
                        media_id: item.recording_id,
                        kind: BrowserMediaKind::Recording,
                        route,
                    }),
                    local_saved: result.is_ok(),
                    targeted_retry: false,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::DeliveryRoute;

    #[test]
    fn recovery_matches_only_the_original_route() {
        let item = RetainedDelivery {
            media_id: "capture".into(),
            kind: BrowserMediaKind::Screenshot,
            route: DeliveryRoute::DesktopDelivery {
                asset_job_id: "job".into(),
                target_id: None,
                ask_after_capture: false,
            },
            rejected: true,
            created_ms: 2_000,
            total_bytes: 64,
            sha256: "a".repeat(64),
            duration_ms: None,
        };
        let mut other = item.clone();
        other.media_id = "other".into();
        assert_eq!(
            unique_delivery(std::slice::from_ref(&item), "job"),
            Some(&item)
        );
        assert_eq!(
            unique_delivery(std::slice::from_ref(&item), "capture"),
            None
        );
        assert_eq!(unique_delivery(&[item, other], "job"), None);
        assert_eq!(unique_delivery(&[], "job"), None);
    }
}
