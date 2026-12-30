//! One protected job. All transitions compare the last committed version.

use super::{hashing::sha256_hex, render_store::Store};
use crate::protocol::render::{
    BLOCK_LIMIT, Command, Direction, JOB_LIMIT, JobState, Missing, Phase, Receipt,
    RenderErrorCode as Error, Reply, valid_digest, valid_uuid,
};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, atomic::AtomicU16};

mod blocks;
mod lifecycle;
mod persistence;
#[cfg(test)]
mod tests;

const UPLOAD_MS: u64 = 24 * 60 * 60 * 1000;
const DELIVERY_MS: u64 = 7 * UPLOAD_MS;
// Reserve one in-memory sequence number per progress unit between durable states.
const REVISION_STEP: u64 = 1001;

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
enum State {
    Preparing,
    Running,
    Failed(Error),
    Ready(Receipt),
    Acknowledged(Receipt),
    Cancelled,
    Released(Option<Receipt>),
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Header {
    format: u8,
    owner: String,
    id: String,
    request: Command,
    sequence: u64,
    deadline: u64,
    state: State,
    sizes: [u64; 3],
}

#[derive(Clone)]
struct Job {
    header: Header,
    // Copy only the changed object before the durable commit.
    data: [Arc<Vec<u8>>; 3],
}

pub(crate) struct Jobs {
    store: Store,
    version: Option<String>,
    current: Option<Job>,
    approved: bool,
    progress: Arc<AtomicU16>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum Consent {
    New,
    Restore,
    Discard,
}

pub(crate) struct Work {
    pub(crate) job_id: String,
    pub(crate) sequence: u64,
    pub(crate) prepare: Vec<u8>,
    pub(crate) recipe: Vec<u8>,
    pub(crate) source: Vec<u8>,
    pub(crate) progress: Arc<AtomicU16>,
}

impl Jobs {
    pub(crate) fn open(store: Store) -> Result<Self, Error> {
        let saved = store.load()?;
        let (version, current) = if let Some(record) = saved {
            let mut job = Job::decode(&record.bytes)?;
            // Recovery never starts a worker. Only a new start can use a complete snapshot.
            if matches!(job.header.state, State::Running) {
                job.header.state = State::Failed(Error::Failed);
                job.header.sequence = job
                    .header
                    .sequence
                    .checked_add(REVISION_STEP)
                    .ok_or(Error::Integrity)?;
            }
            (Some(record.version), Some(job))
        } else {
            (None, None)
        };
        Ok(Self {
            store,
            version,
            current,
            approved: false,
            progress: Arc::default(),
        })
    }

    fn commit(&mut self, mut job: Job) -> Result<(), Error> {
        let header = &mut job.header;
        header.sequence = header
            .sequence
            .checked_add(REVISION_STEP)
            .ok_or(Error::Integrity)?;
        header.sizes = job.data.each_ref().map(|bytes| bytes.len() as u64);
        let version = self.store.save(self.version.as_deref(), &job.encode()?)?;
        self.current = Some(job);
        self.version = Some(version);
        Ok(())
    }

    pub(crate) fn revoke(&mut self) {
        if self.approved
            && let Some(job) = &mut self.current
        {
            job.header.sequence = job.header.sequence.saturating_add(REVISION_STEP);
            if matches!(job.header.state, State::Running) {
                job.header.state = State::Failed(Error::Denied);
            }
        }
        self.approved = false;
    }

    pub(crate) fn consent(
        &self,
        owner: &str,
        request: &Command,
        now: u64,
    ) -> Result<Option<Consent>, Error> {
        if !valid_digest(owner) {
            return Err(Error::Denied);
        }
        let id = match request {
            Command::Prepare { key, .. } => {
                request.inputs()?;
                let Some(job) = &self.current else {
                    return Ok(Some(Consent::New));
                };
                let Command::Prepare { key: existing, .. } = &job.header.request else {
                    return Err(Error::Integrity);
                };
                if key != existing {
                    if matches!(job.header.state, State::Released(_) | State::Cancelled)
                        || job.upload_expired(now)
                    {
                        return Ok(Some(Consent::New));
                    }
                    return Err(Error::Busy);
                }
                if job.header.owner != owner {
                    return Err(Error::Denied);
                }
                if job.header.request != *request {
                    return Err(Error::Conflict);
                }
                if matches!(job.header.state, State::Released(_) | State::Cancelled) {
                    return Err(Error::Cancelled);
                }
                &job.header.id
            }
            Command::Grant { job_id, .. }
            | Command::Start { job_id }
            | Command::Cancel { job_id }
            | Command::Status { job_id }
            | Command::Ack { job_id, .. }
            | Command::Release { job_id } => job_id,
            Command::Capabilities {} => return Err(Error::Invalid),
        };
        let job = self.lookup(owner, id)?;
        if matches!(request, Command::Cancel { .. }) && matches!(job.header.state, State::Ready(_))
        {
            return Ok(Some(Consent::Discard));
        }
        if job.upload_expired(now) && !matches!(request, Command::Cancel { .. }) {
            return Err(Error::Expired);
        }
        if matches!(job.header.state, State::Ready(_))
            && now >= job.header.deadline
            && !matches!(request, Command::Ack { .. })
        {
            if !matches!(request, Command::Prepare { .. }) {
                return Err(Error::Expired);
            }
            return Ok(Some(Consent::Restore));
        }
        Ok((!self.approved).then_some(Consent::Restore))
    }

    fn lookup(&self, owner: &str, id: &str) -> Result<&Job, Error> {
        let job = self.current.as_ref().ok_or(Error::Missing)?;
        if job.header.owner != owner {
            return Err(Error::Denied);
        }
        if job.header.id != id {
            return Err(Error::Stale);
        }
        Ok(job)
    }

    pub(crate) fn authorize(
        &mut self,
        owner: &str,
        request: &Command,
        now: u64,
        consent: Option<Consent>,
    ) -> Result<(), Error> {
        if self.consent(owner, request, now)? != consent {
            return Err(Error::Denied);
        }
        match consent {
            Some(Consent::New) => {
                self.commit(Job::new(owner, request, now)?)?;
            }
            Some(Consent::Restore) => {
                let mut job = self.current.clone().ok_or(Error::Missing)?;
                if matches!(job.header.state, State::Ready(_)) && now >= job.header.deadline {
                    job.header.deadline = now.saturating_add(DELIVERY_MS);
                    self.commit(job)?;
                }
            }
            Some(Consent::Discard) => {
                let mut job = self.current.clone().ok_or(Error::Missing)?;
                job.cancel();
                self.commit(job)?;
            }
            None => (),
        }
        self.approved = true;
        Ok(())
    }

    fn authorized(&self, owner: &str, id: &str) -> Result<&Job, Error> {
        if !self.approved {
            return Err(Error::Denied);
        }
        self.lookup(owner, id)
    }
}

impl Job {
    fn new(owner: &str, request: &Command, now: u64) -> Result<Self, Error> {
        let mut bytes = [0_u8; 16];
        getrandom::fill(&mut bytes).map_err(|_| Error::Failed)?;
        bytes[6] = 0x40 | (bytes[6] & 15);
        bytes[8] = 0x80 | (bytes[8] & 63);
        let serial = format!("{:032x}", u128::from_be_bytes(bytes));
        let id = format!(
            "{}-{}-{}-{}-{}",
            &serial[..8],
            &serial[8..12],
            &serial[12..16],
            &serial[16..20],
            &serial[20..]
        );
        Ok(Self {
            header: Header {
                format: 1,
                owner: owner.to_owned(),
                id,
                request: request.clone(),
                sequence: 0,
                deadline: now.saturating_add(UPLOAD_MS),
                state: State::Preparing,
                sizes: [0; 3],
            },
            data: [Arc::default(), Arc::default(), Arc::default()],
        })
    }

    fn upload_expired(&self, now: u64) -> bool {
        matches!(self.header.state, State::Preparing | State::Failed(_))
            && now >= self.header.deadline
    }

    fn cancel(&mut self) {
        self.header.state = State::Cancelled;
        self.data = [Arc::default(), Arc::default(), Arc::default()];
    }
}
