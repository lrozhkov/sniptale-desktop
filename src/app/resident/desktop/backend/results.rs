//! Coordinates user actions against the durable protected screenshot and frozen route.

use super::super::super::assets_worker::{self, recovery};
use super::{ResidentDesktopBackend, WorkerCommand, batch};
use crate::transfer::browser_delivery::RetainedDelivery;
use crate::tray::desktop::result::PendingResult;
use crate::{
    assets::AssetJobId,
    capture::{PendingScreenshotTransfer, ScreenshotReview, ScreenshotTransferStore},
    transfer::browser_delivery::{BrowserDeliveryStore, BrowserMediaKind},
    tray::desktop::{
        model::DesktopError,
        result::{ResultAction, ResultDestination, ResultScreenshot, ResultSnapshot, ResultTarget},
    },
};

impl ResidentDesktopBackend {
    pub(super) fn result_snapshot(&self) -> Result<ResultSnapshot, DesktopError> {
        let _admission = self
            .result_admission
            .try_lock()
            .map_err(|_| DesktopError::Busy)?;
        let assignments = open_assignments()?;
        let (mut pending, mut unavailable) = recovery::retained();
        let mut items = open_screenshots()
            .and_then(|store| {
                store
                    .review_screenshots()
                    .map_err(|_| DesktopError::Unavailable)
            })
            .unwrap_or_else(|_| {
                unavailable = true;
                Vec::new()
            });
        let mut sets = super::recording_set::sets().unwrap_or_else(|_| {
            unavailable = true;
            Vec::new()
        });
        let more = items.len() > LIMIT || pending.len() > LIMIT || sets.len() > LIMIT;
        let pending_count = bounded_count(
            items.len(),
            pending.len().saturating_add(sets.len()),
            unavailable,
        );
        sets.truncate(LIMIT);
        items.sort_by_key(|item| std::cmp::Reverse(item.captured_at_epoch_ms));
        let mut screenshots = items
            .into_iter()
            .filter_map(|item| {
                project(item, &assignments)
                    .map_err(|_| unavailable = true)
                    .ok()
            })
            .collect::<Vec<_>>();
        let batch = (!unavailable)
            .then(|| batch::describe(&screenshots))
            .flatten();
        screenshots.truncate(LIMIT);
        pending.sort_by_key(|item| (!item.rejected, std::cmp::Reverse(item.created_ms)));
        let registry = self.settings.browser_targets().ok();
        unavailable |= registry.is_none();
        let targets = registry
            .iter()
            .flat_map(crate::settings::BrowserTargetRegistry::destinations)
            .map(|(id, label)| ResultTarget { id, label })
            .collect::<Vec<_>>();
        let service = assets_worker::default_asset_publish_service();
        let mut jobs = Vec::new();
        let mut ids = std::collections::BTreeMap::new();
        for entry in &pending {
            if let Some(id) = entry.route.local_asset_job_id() {
                *ids.entry(id).or_insert(0_usize) += 1;
            }
        }
        for item in pending.iter().take(LIMIT) {
            let Some(id) = item.route.local_asset_job_id() else {
                unavailable = true;
                continue;
            };
            if ids.get(id) != Some(&1) || AssetJobId::parse(id.to_owned()).is_err() {
                unavailable = true;
                continue;
            }
            let saved = service
                .as_ref()
                .and_then(|service| recovery::publication(service, item).ok());
            let target = recipient(&assignments, item);
            unavailable |= saved.is_none() || target.is_err();
            let known = target.as_ref().is_ok_and(|value| {
                value
                    .as_ref()
                    .is_none_or(|id| targets.iter().any(|entry| entry.id == *id))
            });
            jobs.push(PendingResult {
                id: id.to_owned(),
                kind: item.kind,
                target_id: target.ok().flatten(),
                saved: saved.as_ref().is_some_and(|(_, saved)| *saved),
                rejected: item.rejected,
                total_bytes: item.total_bytes,
                duration_ms: item.duration_ms,
                created_ms: item.created_ms,
                can_recover: self.operational && known && saved.is_some(),
            });
        }
        Ok(ResultSnapshot {
            pending_count,
            screenshots,
            batch,
            pending: jobs,
            sets,
            more,
            unavailable,
            targets,
            default_target: registry
                .and_then(|registry| registry.default_target_id().map(str::to_owned)),
        })
    }

    fn recover_result(&self, id: &str) -> Result<(), DesktopError> {
        let _admission = self
            .recovery_admission
            .try_lock()
            .map_err(|_| DesktopError::Busy)?;
        let id = AssetJobId::parse(id.to_owned()).map_err(|_| DesktopError::Rejected)?;
        let expected = recovery::selected(id.as_str()).ok_or(DesktopError::Rejected)?;
        if let Some(target) = recipient(&open_assignments()?, &expected)? {
            let registry = self
                .settings
                .browser_targets()
                .map_err(|_| DesktopError::Unavailable)?;
            if !registry.targets().iter().any(|entry| entry.id == target) {
                return Err(DesktopError::Rejected);
            }
        }
        let (reply, result) = std::sync::mpsc::sync_channel(1);
        self.tray
            .try_send(WorkerCommand::RecoverPendingAssets(Some((
                Box::new(expected),
                reply,
            ))))
            .map_err(|_| DesktopError::Busy)?;
        match result.recv() {
            Ok(true) => Ok(()),
            Ok(false) => Err(DesktopError::Rejected),
            Err(_) => Err(DesktopError::Unavailable),
        }
    }

    pub(super) fn result_image(&self, id: &str, thumbnail: bool) -> Result<Vec<u8>, DesktopError> {
        let _admission = self
            .result_admission
            .try_lock()
            .map_err(|_| DesktopError::Busy)?;
        let store = open_screenshots()?;
        let item = current(&store, id)?;
        let reader = store
            .manual_asset_reader(id, job(&item)?)
            .map_err(|_| DesktopError::Unavailable)?;
        if thumbnail {
            crate::capture::screenshot_thumbnail(reader, item.width, item.height)
        } else {
            crate::capture::screenshot_dib(reader, item.width, item.height)
        }
        .map_err(|()| DesktopError::Unavailable)
    }

    pub(super) fn result_action(&self, id: &str, action: ResultAction) -> Result<(), DesktopError> {
        if !self.operational {
            return Err(DesktopError::Unavailable);
        }
        if matches!(action, ResultAction::Recover) {
            return self.recover_result(id);
        }
        let _admission = self
            .result_admission
            .try_lock()
            .map_err(|_| DesktopError::Busy)?;
        if let Some(choice) = super::recording_set::choice(&action) {
            return super::recording_set::apply(&self.settings, id, choice);
        }
        let store = open_screenshots()?;
        let assignments = open_assignments()?;
        if let ResultAction::SendAll { target_id } = &action {
            return self.send_batch(&store, &assignments, id, target_id);
        }
        let item = current(&store, id)?;
        match action {
            ResultAction::Recover
            | ResultAction::SendAll { .. }
            | ResultAction::KeepSet
            | ResultAction::WithdrawSet
            | ResultAction::SendSet { .. } => Err(DesktopError::Rejected),
            ResultAction::Save => save(&store, &assignments, &item),
            ResultAction::Browser {
                target_id,
                open_editor,
            } => {
                self.assign_screenshot(&store, &assignments, &item, &target_id, open_editor)?;
                self.settings
                    .activate_browser_delivery(&target_id)
                    .map_err(|_| DesktopError::Unavailable)
            }
        }
    }

    fn send_batch(
        &self,
        store: &ScreenshotTransferStore,
        assignments: &BrowserDeliveryStore,
        token: &str,
        target: &str,
    ) -> Result<(), DesktopError> {
        batch::require_target(&self.settings, target)?;
        let rows = store
            .review_screenshots()
            .map_err(|_| DesktopError::Unavailable)?
            .into_iter()
            .map(|item| project(item, assignments))
            .collect::<Result<Vec<_>, _>>()?;
        batch::apply(
            &rows,
            token,
            |id| {
                current(store, id)
                    .and_then(|item| {
                        self.assign_screenshot(store, assignments, &item, target, false)
                    })
                    .is_ok()
            },
            || self.settings.activate_browser_delivery(target).is_ok(),
        )
    }

    fn assign_screenshot(
        &self,
        store: &ScreenshotTransferStore,
        assignments: &BrowserDeliveryStore,
        item: &PendingScreenshotTransfer,
        target_id: &str,
        open_editor: bool,
    ) -> Result<(), DesktopError> {
        batch::require_target(&self.settings, target_id)?;
        if item.review != Some(ScreenshotReview::Awaiting) {
            return Err(DesktopError::Rejected);
        }
        let route = item.delivery_route.as_ref().ok_or(DesktopError::Rejected)?;
        assignments
            .select_screenshot(&item.capture_id, route, target_id, open_editor, || {
                store.review_screenshot(&item.capture_id).is_ok_and(|live| {
                    live.review == Some(ScreenshotReview::Awaiting)
                        && live.delivery_route.as_ref() == Some(route)
                })
            })
            .map_err(|_| DesktopError::Rejected)?;
        if item.review_rejected {
            store
                .retry_review_browser(&item.capture_id)
                .map_err(|_| DesktopError::Unavailable)?;
        }
        Ok(())
    }
}

fn save(
    store: &ScreenshotTransferStore,
    assignments: &BrowserDeliveryStore,
    item: &PendingScreenshotTransfer,
) -> Result<(), DesktopError> {
    let id = &item.capture_id;
    if assignments
        .target(id, BrowserMediaKind::Screenshot)
        .map_err(|_| DesktopError::Unavailable)?
        .is_some()
    {
        return Err(DesktopError::Rejected);
    }
    let job = job(item)?;
    let mut reader = store
        .manual_asset_reader(id, job)
        .map_err(|_| DesktopError::Unavailable)?;
    let job_id = AssetJobId::parse(job.to_owned()).map_err(|_| DesktopError::Rejected)?;
    let service = super::super::super::assets_worker::default_asset_publish_service()
        .ok_or(DesktopError::Unavailable)?;
    store
        .choose_screenshot_local(id)
        .map_err(|_| DesktopError::Unavailable)?;
    service
        .publish_finalized(&job_id, &mut reader)
        .map_err(|_| DesktopError::Unavailable)?;
    drop(reader);
    store
        .discard_screenshot(id)
        .map_err(|_| DesktopError::Unavailable)
}

fn project(
    item: PendingScreenshotTransfer,
    assignments: &BrowserDeliveryStore,
) -> Result<ResultScreenshot, DesktopError> {
    let destination = assignments
        .screenshot_intent(&item.capture_id)
        .map_err(|_| DesktopError::Unavailable)?
        .map(|(target_id, open_editor)| ResultDestination {
            target_id,
            open_editor,
        });
    Ok(ResultScreenshot {
        id: item.capture_id,
        width: item.width,
        height: item.height,
        saving: item.review == Some(ScreenshotReview::SaveLocal),
        rejected: item.review_rejected,
        destination,
    })
}

fn current(
    store: &ScreenshotTransferStore,
    id: &str,
) -> Result<PendingScreenshotTransfer, DesktopError> {
    if id.is_empty() || id.len() > 128 {
        return Err(DesktopError::Rejected);
    }
    store
        .review_screenshot(id)
        .map_err(|_| DesktopError::Rejected)
}

fn job(item: &PendingScreenshotTransfer) -> Result<&str, DesktopError> {
    item.delivery_route
        .as_ref()
        .and_then(crate::protocol::DeliveryRoute::local_asset_job_id)
        .ok_or(DesktopError::Rejected)
}

fn open_screenshots() -> Result<ScreenshotTransferStore, DesktopError> {
    ScreenshotTransferStore::open_default().map_err(|_| DesktopError::Unavailable)
}

fn open_assignments() -> Result<BrowserDeliveryStore, DesktopError> {
    BrowserDeliveryStore::open_default().map_err(|_| DesktopError::Unavailable)
}

const LIMIT: usize = 32;

pub(super) fn pending_count() -> Option<u32> {
    let (items, partial) = recovery::retained();
    let review = open_screenshots().ok()?.review_screenshots().ok()?;
    let sets = super::recording_set::sets().ok()?;
    bounded_count(
        review.len(),
        items.len().saturating_add(sets.len()),
        partial,
    )
}

fn bounded_count(reviews: usize, pending: usize, partial: bool) -> Option<u32> {
    if partial {
        return None;
    }
    u32::try_from(reviews.saturating_add(pending).min(2 * LIMIT + 1)).ok()
}

fn recipient(
    assignments: &BrowserDeliveryStore,
    item: &RetainedDelivery,
) -> Result<Option<String>, DesktopError> {
    let assigned = assignments
        .target(&item.media_id, item.kind)
        .map_err(|_| DesktopError::Unavailable)?;
    let crate::protocol::DeliveryRoute::DesktopDelivery {
        target_id,
        ask_after_capture,
        ..
    } = &item.route
    else {
        return Err(DesktopError::Rejected);
    };
    if *ask_after_capture {
        Ok(assigned)
    } else if assigned.is_none() || &assigned == target_id {
        Ok(target_id.clone())
    } else {
        Err(DesktopError::Rejected)
    }
}
