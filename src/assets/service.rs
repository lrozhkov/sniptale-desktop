//! Durable publication service joining a private job store and bounded publisher.

use std::path::PathBuf;

use super::{
    AssetJob, AssetJobId, AssetJobStore, AssetJobStoreError, AssetPublishError, AssetPublisher,
    FinalizedArtifactSource, PublishReceipt,
};

#[derive(Debug)]
pub(crate) struct AssetPublishService {
    store: AssetJobStore,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AssetPublishServiceError {
    Store(AssetJobStoreError),
    Publish(AssetPublishError),
}

impl AssetPublishService {
    pub(crate) fn open(root: PathBuf) -> Result<Self, AssetPublishServiceError> {
        Ok(Self {
            store: AssetJobStore::open(root).map_err(AssetPublishServiceError::Store)?,
        })
    }

    pub(crate) fn publish(
        &self,
        job: &mut AssetJob,
        source: &mut dyn FinalizedArtifactSource,
    ) -> Result<PublishReceipt, AssetPublishServiceError> {
        self.store
            .save(job)
            .map_err(AssetPublishServiceError::Store)?;
        let result = AssetPublisher::publish(job, source);
        self.store
            .save(job)
            .map_err(AssetPublishServiceError::Store)?;
        result.map_err(AssetPublishServiceError::Publish)
    }

    pub(crate) fn save_prepared(&self, job: &AssetJob) -> Result<(), AssetPublishServiceError> {
        self.store
            .save(job)
            .map_err(AssetPublishServiceError::Store)
    }

    /// Persists the pre-media route acknowledgement for an already durable Prepared job.
    pub(crate) fn bind_prepared(
        &self,
        job_id: &AssetJobId,
    ) -> Result<AssetJob, AssetPublishServiceError> {
        let mut job = self.load(job_id)?;
        job.bind_operation()
            .map_err(|_| AssetPublishServiceError::Store(AssetJobStoreError::InvalidJob))?;
        self.store
            .save(&job)
            .map_err(AssetPublishServiceError::Store)?;
        Ok(job)
    }

    /// Rehydrates a route-bound job, attaches finalized artifact facts, and publishes it.
    pub(crate) fn publish_finalized(
        &self,
        job_id: &AssetJobId,
        source: &mut dyn FinalizedArtifactSource,
    ) -> Result<PublishReceipt, AssetPublishServiceError> {
        let mut job = self.load(job_id)?;
        job.prepare_recovery(source.total_bytes(), source.sha256())
            .map_err(|_| AssetPublishServiceError::Store(AssetJobStoreError::InvalidJob))?;
        if let Some(receipt) =
            super::recovery::existing_receipt(&job).map_err(AssetPublishServiceError::Publish)?
        {
            job.begin_publish()
                .and_then(|()| job.mark_published())
                .map_err(|_| AssetPublishServiceError::Store(AssetJobStoreError::InvalidJob))?;
            self.store
                .save(&job)
                .map_err(AssetPublishServiceError::Store)?;
            return Ok(receipt);
        }
        self.publish(&mut job, source)
    }

    /// A recovered set may release a protected member only after reading its
    /// exact destination. A previously published file can be missing by choice.
    #[cfg(any(windows, test))]
    pub(crate) fn publish_recording_member(
        &self,
        id: &AssetJobId,
        leaf: &str,
        destination: [u8; 32],
        source: &mut dyn FinalizedArtifactSource,
    ) -> Result<PublishReceipt, AssetPublishServiceError> {
        use super::{AssetFormat, job::AssetJobState};
        let mut job = self.load(id)?;
        let invalid = AssetPublishServiceError::Store(AssetJobStoreError::InvalidJob);
        if job.id() != id
            || job.format() != AssetFormat::Mp4
            || job.destination_stamp() != destination
            || job.destination_leaf() != leaf
            || job.state() == AssetJobState::Prepared
        {
            return Err(invalid);
        }
        let committed = job.state() == AssetJobState::Published;
        job.prepare_recovery(source.total_bytes(), source.sha256())
            .map_err(|_| invalid)?;
        let existing =
            super::recovery::existing_receipt(&job).map_err(AssetPublishServiceError::Publish)?;
        if let Some(receipt) = existing {
            if !committed {
                job.begin_publish()
                    .and_then(|()| job.mark_published())
                    .map_err(|_| invalid)?;
                self.store
                    .save(&job)
                    .map_err(AssetPublishServiceError::Store)?;
            }
            return Ok(receipt);
        }
        if committed {
            return Err(invalid);
        }
        self.publish(&mut job, source)?;
        super::recovery::existing_receipt(&job)
            .map_err(AssetPublishServiceError::Publish)?
            .ok_or(AssetPublishServiceError::Publish(
                AssetPublishError::IntegrityMismatch,
            ))
    }

    /// Reports a committed publication, without opening the user's destination or media.
    #[cfg(any(windows, test))]
    pub(crate) fn recorded_publication(
        &self,
        id: &AssetJobId,
        format: super::AssetFormat,
        bytes: u64,
        sha256: &str,
    ) -> Result<bool, AssetPublishServiceError> {
        use super::job::AssetJobState;
        let job = self.load(id)?;
        if job.id() != id
            || job.format() != format
            || job.state() == AssetJobState::Prepared
            || (job.state() != AssetJobState::BoundAwaitingArtifact
                && (job.expected_bytes() != Some(bytes) || job.expected_sha256() != Some(sha256)))
        {
            return Err(AssetPublishServiceError::Store(
                AssetJobStoreError::InvalidJob,
            ));
        }
        Ok(job.state() == AssetJobState::Published)
    }

    /// Resolve a saved receipt against its original publication, even after a profile edit.
    #[cfg(any(windows, test))]
    pub(crate) fn published_destination(
        &self,
        id: &AssetJobId,
    ) -> Option<super::ManualDestination> {
        let job = self.load(id).ok()?;
        if job.id() != id || job.state() != super::job::AssetJobState::Published {
            return None;
        }
        super::ManualDestination::open(
            job.destination_id().to_owned(),
            PathBuf::from(job.destination_root()),
        )
        .ok()
    }

    fn load(&self, job_id: &AssetJobId) -> Result<AssetJob, AssetPublishServiceError> {
        self.store
            .load(job_id)
            .map_err(AssetPublishServiceError::Store)?
            .ok_or(AssetPublishServiceError::Store(
                AssetJobStoreError::InvalidJob,
            ))
    }
}
