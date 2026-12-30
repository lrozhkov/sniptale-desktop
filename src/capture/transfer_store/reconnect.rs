//! Reconnect reporting projection for recovered screenshots.

use super::{
    super::transfer_record::{
        RecoveryDecision, ScreenshotTransferRecord, ScreenshotTransferRecordError,
        ScreenshotTransferState,
    },
    ScreenshotTransferStore, ScreenshotTransferStoreError,
    service::system_epoch_ms,
};
use crate::{protocol::ScreenshotMode, transfer::chunks::chunk_count};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PendingScreenshotTransfer {
    pub(crate) delivery_route: Option<crate::protocol::DeliveryRoute>,
    pub(crate) capture_id: String,
    pub(crate) mode: ScreenshotMode,
    pub(crate) filename: String,
    pub(crate) total_bytes: u64,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) sha256: String,
    pub(crate) chunk_count: u32,
    pub(crate) open_editor: bool,
    pub(crate) captured_at_epoch_ms: u64,
    pub(crate) review_rejected: bool,
    pub(crate) review: Option<super::super::transfer_record::ScreenshotReview>,
}

impl ScreenshotTransferStore {
    pub(crate) fn pending_screenshots_for_reconnect(
        &self,
    ) -> Result<Vec<PendingScreenshotTransfer>, ScreenshotTransferStoreError> {
        self.pending_screenshots_for_reconnect_at(system_epoch_ms())
    }

    pub(crate) fn pending_screenshots_for_reconnect_at(
        &self,
        now_ms: u64,
    ) -> Result<Vec<PendingScreenshotTransfer>, ScreenshotTransferStoreError> {
        let mut pending = Vec::new();
        for record in self.disk.scan_records()? {
            if self.recovery_decision(&record, now_ms)? != RecoveryDecision::ReportPending {
                continue;
            }
            if !matches!(
                (&record.authority, &record.delivery_route),
                (None, None)
                    | (
                        Some(crate::protocol::OperationAuthority::ExtensionManaged { .. }),
                        Some(crate::protocol::DeliveryRoute::ExtensionTransfer),
                    )
                    | (
                        Some(crate::protocol::OperationAuthority::Manual { .. }),
                        Some(crate::protocol::DeliveryRoute::DesktopDelivery { .. })
                    )
            ) {
                continue;
            }
            pending.push(project(record)?);
        }
        Ok(pending)
    }

    #[cfg(all(windows, not(test)))]
    pub(crate) fn review_screenshots(
        &self,
    ) -> Result<Vec<PendingScreenshotTransfer>, ScreenshotTransferStoreError> {
        self.disk
            .scan_records()?
            .into_iter()
            .filter(|record| record.review.is_some() && !record.is_writing())
            .map(project)
            .collect()
    }

    #[cfg(all(windows, not(test)))]
    pub(crate) fn review_screenshot(
        &self,
        id: &str,
    ) -> Result<PendingScreenshotTransfer, ScreenshotTransferStoreError> {
        let record = self
            .disk
            .read_record(id)?
            .filter(|record| {
                record.capture_id == id && record.review.is_some() && !record.is_writing()
            })
            .ok_or(ScreenshotTransferStoreError::InvalidMetadata)?;
        project(record)
    }
}

fn project(
    record: ScreenshotTransferRecord,
) -> Result<PendingScreenshotTransfer, ScreenshotTransferStoreError> {
    let total_bytes = record
        .total_bytes
        .ok_or(ScreenshotTransferRecordError::InvalidState)?;
    let chunks = chunk_count(total_bytes).map_err(ScreenshotTransferStoreError::Transfer)?;
    Ok(PendingScreenshotTransfer {
        delivery_route: record.delivery_route,
        capture_id: record.capture_id,
        mode: record.mode,
        filename: record.filename,
        total_bytes,
        width: record.width,
        height: record.height,
        sha256: record
            .sha256
            .ok_or(ScreenshotTransferRecordError::InvalidState)?,
        chunk_count: u32::try_from(chunks)
            .map_err(|_| ScreenshotTransferRecordError::InvalidState)?,
        open_editor: record.open_editor,
        captured_at_epoch_ms: record.created_at_ms,
        review: record.review,
        review_rejected: record.state == ScreenshotTransferState::Rejected,
    })
}
