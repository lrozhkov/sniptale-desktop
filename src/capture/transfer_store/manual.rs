//! Manual-route plaintext reader port for frozen screenshot artifacts.

use super::super::transfer_record::{RecoveryDecision, ScreenshotTransferRecord};
use super::{ScreenshotTransferStore, ScreenshotTransferStoreError};
use crate::transfer::browser_delivery::{BrowserMediaKind, RetainedDelivery};
use crate::transfer::protected_read::ProtectedMediaReader;

impl ScreenshotTransferStore {
    pub(crate) fn retained_deliveries_at(
        &self,
        now: u64,
    ) -> Result<Vec<RetainedDelivery>, ScreenshotTransferStoreError> {
        let mut pending = Vec::new();
        for record in self.disk.scan_records()? {
            if let Some(item) = self.retained_delivery(&record, now)? {
                pending.push(item);
            }
        }
        Ok(pending)
    }

    fn retained_delivery(
        &self,
        record: &ScreenshotTransferRecord,
        now: u64,
    ) -> Result<Option<RetainedDelivery>, ScreenshotTransferStoreError> {
        let (
            None,
            Some(crate::protocol::OperationAuthority::Manual { .. }),
            Some(route @ crate::protocol::DeliveryRoute::DesktopDelivery { .. }),
        ) = (&record.review, &record.authority, &record.delivery_route)
        else {
            return Ok(None);
        };
        let rejected = match self.recovery_decision(record, now)? {
            RecoveryDecision::ReportPending => false,
            RecoveryDecision::RetainRejected => true,
            _ => return Ok(None),
        };
        Ok(Some(RetainedDelivery {
            media_id: record.capture_id.clone(),
            kind: BrowserMediaKind::Screenshot,
            route: route.clone(),
            rejected,
            created_ms: record.created_at_ms,
            total_bytes: record
                .total_bytes
                .ok_or(ScreenshotTransferStoreError::InvalidMetadata)?,
            sha256: record
                .sha256
                .clone()
                .ok_or(ScreenshotTransferStoreError::InvalidMetadata)?,
            duration_ms: None,
        }))
    }

    pub(crate) fn resume_delivery_at(
        &self,
        expected: &RetainedDelivery,
        now: u64,
    ) -> Result<(), ScreenshotTransferStoreError> {
        let mut record = self
            .disk
            .read_record(&expected.media_id)?
            .ok_or(ScreenshotTransferStoreError::InvalidMetadata)?;
        if self.retained_delivery(&record, now)?.as_ref() != Some(expected) {
            return Err(ScreenshotTransferStoreError::InvalidMetadata);
        }
        if expected.rejected {
            record.retry_rejected_desktop(now)?;
            self.disk.write_record(&record)?;
        }
        Ok(())
    }

    /// The resident serializes review decisions before it authorizes an effect.
    #[cfg(any(all(windows, not(test)), test))]
    pub(crate) fn choose_screenshot_local(
        &self,
        capture_id: &str,
    ) -> Result<(), ScreenshotTransferStoreError> {
        use super::super::transfer_record::{ScreenshotReview, ScreenshotTransferState};
        let mut record = self
            .disk
            .read_record(capture_id)?
            .ok_or(ScreenshotTransferStoreError::InvalidMetadata)?;
        if record.capture_id != capture_id
            || record.state != ScreenshotTransferState::Finalized
            || record.review.is_none()
        {
            return Err(ScreenshotTransferStoreError::InvalidMetadata);
        }
        if record.review == Some(ScreenshotReview::Awaiting) {
            record.review = Some(ScreenshotReview::SaveLocal);
            self.disk.write_record(&record)?;
        }
        Ok(())
    }

    pub(crate) fn retry_rejected_desktop(&self) -> Result<(), ScreenshotTransferStoreError> {
        self.retry_rejected_desktop_at(super::service::system_epoch_ms())
    }

    #[cfg(all(windows, not(test)))]
    pub(crate) fn retry_review_browser(
        &self,
        id: &str,
    ) -> Result<(), ScreenshotTransferStoreError> {
        use super::super::transfer_record::{ScreenshotReview, ScreenshotTransferState};
        let mut record = self
            .disk
            .read_record(id)?
            .filter(|record| {
                record.capture_id == id && record.review == Some(ScreenshotReview::Awaiting)
            })
            .ok_or(ScreenshotTransferStoreError::InvalidMetadata)?;
        if record.state == ScreenshotTransferState::Rejected {
            record.retry_rejected_desktop(super::service::system_epoch_ms())?;
            self.disk.write_record(&record)?;
        }
        Ok(())
    }

    /// Called only by the explicit resident recovery command; never on browser reconnect.
    pub(crate) fn retry_rejected_desktop_at(
        &self,
        now_ms: u64,
    ) -> Result<(), ScreenshotTransferStoreError> {
        let records = self.disk.scan_records()?;
        for mut record in records
            .into_iter()
            .filter(|record| {
                record.review.is_none()
                    && matches!(
                        (&record.state, &record.authority, &record.delivery_route),
                        (
                            super::super::transfer_record::ScreenshotTransferState::Rejected,
                            Some(crate::protocol::OperationAuthority::Manual { .. }),
                            Some(crate::protocol::DeliveryRoute::DesktopDelivery { .. })
                        )
                    )
            })
            .take(16)
        {
            record.retry_rejected_desktop(now_ms)?;
            self.disk.write_record(&record)?;
        }
        Ok(())
    }

    /// Opens a plaintext reader only for the exact Manual route frozen with this capture.
    #[cfg(any(windows, test))]
    pub(crate) fn manual_asset_reader(
        &self,
        capture_id: &str,
        asset_job_id: &str,
    ) -> Result<ProtectedMediaReader, ScreenshotTransferStoreError> {
        let record = self
            .disk
            .read_record(capture_id)?
            .ok_or(ScreenshotTransferStoreError::InvalidMetadata)?;
        if !matches!(
            (&record.authority, &record.delivery_route),
            (
                Some(crate::protocol::OperationAuthority::Manual { .. }),
                Some(crate::protocol::DeliveryRoute::LocalAsset { asset_job_id: bound } | crate::protocol::DeliveryRoute::DesktopDelivery { asset_job_id: bound, .. })
            ) if bound == asset_job_id
        ) {
            return Err(ScreenshotTransferStoreError::InvalidMetadata);
        }
        let total_bytes = record
            .total_bytes
            .ok_or(ScreenshotTransferStoreError::InvalidMetadata)?;
        let sha256 = record
            .sha256
            .ok_or(ScreenshotTransferStoreError::InvalidMetadata)?;
        let protection = record
            .media_protection
            .ok_or(ScreenshotTransferStoreError::InvalidMetadata)?;
        let path = self.disk.screenshot_media_path(capture_id)?;
        ProtectedMediaReader::open(path, &protection, total_bytes, sha256)
            .map_err(ScreenshotTransferStoreError::Transfer)
    }
}
