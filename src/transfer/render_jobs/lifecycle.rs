use super::{
    DELIVERY_MS, Error, JOB_LIMIT, Job, JobState, Jobs, Phase, REVISION_STEP, Receipt, Reply,
    State, Work, sha256_hex,
};
use std::sync::Arc;

impl Jobs {
    pub(crate) fn status(&self, owner: &str, id: &str) -> Result<Reply, Error> {
        self.authorized(owner, id)?
            .state(self.progress.load(std::sync::atomic::Ordering::Relaxed))
    }

    pub(crate) fn start(&mut self, owner: &str, id: &str, now: u64) -> Result<Option<Work>, Error> {
        let mut job = self.authorized(owner, id)?.clone();
        match job.header.state {
            State::Running | State::Ready(_) | State::Acknowledged(_) => return Ok(None),
            State::Cancelled | State::Released(_) => return Err(Error::Cancelled),
            State::Preparing | State::Failed(_) => (),
        }
        if job.upload_expired(now) {
            return Err(Error::Expired);
        }
        for (resource, data) in job.header.request.inputs()?.into_iter().zip(&job.data) {
            if resource.bytes != data.len() as u64 {
                return Err(Error::Missing);
            }
            if resource.sha256 != sha256_hex(data) {
                return Err(Error::Integrity);
            }
        }
        job.header.request.check_recipe(&job.data[0])?;
        let work = Work {
            job_id: job.header.id.clone(),
            sequence: job
                .header
                .sequence
                .checked_add(REVISION_STEP)
                .ok_or(Error::Integrity)?,
            prepare: serde_json::to_vec(&job.header.request).map_err(|_| Error::Failed)?,
            recipe: job.data[0].as_ref().clone(),
            source: job.data[1].as_ref().clone(),
            progress: Arc::default(),
        };
        job.header.state = State::Running;
        self.commit(job)?;
        self.progress = work.progress.clone();
        Ok(Some(work))
    }

    pub(crate) fn finish(
        &mut self,
        id: &str,
        sequence: u64,
        now: u64,
        output: Result<Vec<u8>, Error>,
    ) -> Result<(), Error> {
        let mut job = self.current.clone().ok_or(Error::Missing)?;
        if job.header.id != id
            || job.header.sequence != sequence
            || !matches!(job.header.state, State::Running)
        {
            return Err(Error::Stale);
        }
        let result = if self.approved {
            output
        } else {
            Err(Error::Denied)
        };
        job.header.state = match result {
            Ok(bytes) if (1..=JOB_LIMIT).contains(&(bytes.len() as u64)) => {
                let receipt = Receipt::verified_mp4(sha256_hex(&bytes), bytes.len() as u64);
                job.data = [Arc::default(), Arc::default(), Arc::new(bytes)];
                job.header.deadline = now.saturating_add(DELIVERY_MS);
                State::Ready(receipt)
            }
            Ok(bytes) if bytes.is_empty() => State::Failed(Error::Integrity),
            Ok(_) => State::Failed(Error::Quota),
            Err(error) => State::Failed(error),
        };
        let saved = self.commit(job);
        if let Err(code) = saved
            && let Some(previous) = &mut self.current
        {
            // Keep the last durable input. A restart treats interrupted execution as failed.
            previous.header.sequence += REVISION_STEP;
            previous.header.state = State::Failed(code);
        }
        saved
    }

    pub(crate) fn cancel(&mut self, owner: &str, id: &str) -> Result<Reply, Error> {
        let mut job = self.authorized(owner, id)?.clone();
        match job.header.state {
            State::Cancelled => return job.state(0),
            State::Ready(_) | State::Acknowledged(_) | State::Released(_) => {
                return Err(Error::Conflict);
            }
            State::Running | State::Preparing | State::Failed(_) => (),
        }
        job.cancel();
        self.commit(job)?;
        self.status(owner, id)
    }

    pub(crate) fn acknowledge(
        &mut self,
        owner: &str,
        id: &str,
        sha256: &str,
        bytes: u64,
        durable: bool,
    ) -> Result<Reply, Error> {
        let mut job = self.authorized(owner, id)?.clone();
        let (State::Ready(receipt) | State::Acknowledged(receipt) | State::Released(Some(receipt))) =
            &job.header.state
        else {
            return Err(Error::Conflict);
        };
        if !durable || receipt.sha256 != sha256 || receipt.bytes != bytes {
            return Err(Error::Integrity);
        }
        if matches!(job.header.state, State::Ready(_)) {
            job.header.state = State::Acknowledged(receipt.clone());
            self.commit(job)?;
        }
        Ok(Reply::Acknowledged {
            job_id: id.to_owned(),
        })
    }

    pub(crate) fn release(&mut self, owner: &str, id: &str) -> Result<Reply, Error> {
        let mut job = self.authorized(owner, id)?.clone();
        let receipt = match job.header.state {
            State::Acknowledged(receipt) => Some(receipt),
            State::Cancelled => None,
            State::Released(_) => {
                return Ok(Reply::Released {
                    job_id: id.to_owned(),
                });
            }
            _ => return Err(Error::Conflict),
        };
        job.header.state = State::Released(receipt);
        job.data = [Arc::default(), Arc::default(), Arc::default()];
        self.commit(job)?;
        Ok(Reply::Released {
            job_id: id.to_owned(),
        })
    }
}

impl Job {
    fn state(&self, accepted: u16) -> Result<Reply, Error> {
        let mut state = JobState {
            job_id: self.header.id.clone(),
            sequence: self.header.sequence,
            progress_permille: 0,
            phase: Phase::Preparing,
            result: None,
            expires_at_epoch_ms: None,
            code: None,
        };
        match &self.header.state {
            State::Preparing => (),
            State::Running => {
                let progress = accepted.min(1000);
                state.sequence += u64::from(progress);
                state.progress_permille = progress.min(999);
                state.phase = if progress == 1000 {
                    Phase::Verifying
                } else {
                    Phase::Running
                };
            }
            State::Failed(code) => {
                state.phase = Phase::Failed;
                state.code = Some(*code);
            }
            State::Ready(receipt) | State::Acknowledged(receipt) => {
                state.phase = Phase::Ready;
                state.result = Some(receipt.clone());
                state.expires_at_epoch_ms = Some(self.header.deadline);
                state.progress_permille = 1000;
            }
            State::Cancelled => state.phase = Phase::Cancelled,
            State::Released(_) => return Err(Error::Missing),
        }
        Ok(Reply::State { state })
    }
}
