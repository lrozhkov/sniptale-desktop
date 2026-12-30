use super::{
    BLOCK_LIMIT, Command, Direction, Error, Job, Jobs, Missing, Reply, State, UPLOAD_MS, sha256_hex,
};
use std::sync::Arc;

impl Jobs {
    pub(crate) fn prepared(&self, owner: &str, request: &Command) -> Result<Reply, Error> {
        let Command::Prepare { key, .. } = request else {
            return Err(Error::Invalid);
        };
        let current = self.current.as_ref().ok_or(Error::Missing)?;
        let job = self.authorized(owner, &current.header.id)?;
        if *request != job.header.request {
            return Err(Error::Conflict);
        }
        let mut missing = Vec::new();
        if matches!(job.header.state, State::Preparing) {
            for (resource, bytes) in request.inputs()?.into_iter().zip(&job.data) {
                let offset = bytes.len() as u64;
                if offset < resource.bytes {
                    missing.push(Missing {
                        sha256: resource.sha256.clone(),
                        offset,
                    });
                }
            }
        }
        Ok(Reply::Prepared {
            key: key.clone(),
            job_id: job.header.id.clone(),
            missing,
        })
    }

    pub(crate) fn check_grant(
        &self,
        owner: &str,
        request: &Command,
        now: u64,
    ) -> Result<u64, Error> {
        let Command::Grant { job_id, .. } = request else {
            return Err(Error::Invalid);
        };
        let job = self.authorized(owner, job_id)?;
        job.object_index(request, now)?;
        Ok(job.header.sequence)
    }

    pub(crate) fn exchange(
        &mut self,
        owner: &str,
        request: &Command,
        sequence: u64,
        now: u64,
        body: Option<Vec<u8>>,
    ) -> Result<Vec<u8>, Error> {
        let Command::Grant {
            job_id,
            offset,
            length,
            ..
        } = request
        else {
            return Err(Error::Invalid);
        };
        let job = self.authorized(owner, job_id)?;
        if job.header.sequence != sequence {
            return Err(Error::Stale);
        }
        let index = job.object_index(request, now)?;
        if index == 2 {
            if body.is_some() {
                return Err(Error::Invalid);
            }
            let start = usize::try_from(*offset).map_err(|_| Error::Invalid)?;
            let end = usize::try_from(offset + length).map_err(|_| Error::Invalid)?;
            return job.data[2]
                .get(start..end)
                .map(<[u8]>::to_vec)
                .ok_or(Error::Integrity);
        }
        let block = body.ok_or(Error::Invalid)?;
        if block.len() as u64 != *length {
            return Err(Error::Integrity);
        }
        let mut next = job.clone();
        let data = Arc::make_mut(&mut next.data[index]);
        data.extend_from_slice(&block);
        let resource = next.header.request.inputs()?[index];
        if data.len() as u64 == resource.bytes {
            if sha256_hex(data) != resource.sha256 {
                // A correct block digest cannot establish the validity of an earlier prefix.
                next.data[index] = Arc::default();
                self.commit(next)?;
                return Err(Error::Integrity);
            }
            if index == 0 {
                next.header.request.check_recipe(data)?;
            }
        }
        next.header.deadline = now.saturating_add(UPLOAD_MS);
        self.commit(next)?;
        Ok(Vec::new())
    }
}

impl Job {
    fn object_index(&self, request: &Command, now: u64) -> Result<usize, Error> {
        let Command::Grant {
            direction,
            sha256,
            offset,
            length,
            ..
        } = request
        else {
            return Err(Error::Invalid);
        };
        if !(1..=BLOCK_LIMIT).contains(length) {
            return Err(Error::Quota);
        }
        let end = offset.checked_add(*length).ok_or(Error::Invalid)?;
        if now >= self.header.deadline {
            return Err(Error::Expired);
        }
        match (direction, &self.header.state) {
            (Direction::Upload, State::Preparing) => {
                let (index, resource) = self
                    .header
                    .request
                    .inputs()?
                    .into_iter()
                    .enumerate()
                    .find(|(_, item)| item.sha256 == *sha256)
                    .ok_or(Error::Missing)?;
                if end > resource.bytes {
                    return Err(Error::Invalid);
                }
                if *offset != self.header.sizes[index] {
                    return Err(Error::Conflict);
                }
                Ok(index)
            }
            (Direction::Download, State::Ready(receipt)) => {
                if receipt.sha256 != *sha256 {
                    return Err(Error::Integrity);
                }
                if end > receipt.bytes {
                    return Err(Error::Invalid);
                }
                Ok(2)
            }
            _ => Err(Error::Conflict),
        }
    }
}
