//! A single listener and a single offline worker. No browser thread owns a codec.

use super::{
    WorkerEvent,
    authority::{Authority, Binding},
};
use crate::{
    app::responses::clock::system_epoch_ms,
    protocol::render::{Command, Direction, RenderErrorCode as Error, Reply},
    transfer::{
        render_channel::Endpoint,
        render_jobs::{Jobs, Work},
    },
};
use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
};

pub(super) struct Task {
    job_id: String,
    cancel: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Task {
    fn launch(id: &str, run: impl FnOnce(Arc<AtomicBool>) + Send + 'static) -> Result<Self, Error> {
        let cancel = Arc::<AtomicBool>::default();
        let token = Arc::clone(&cancel);
        let handle = thread::Builder::new()
            .spawn(move || run(token))
            .map_err(|_| Error::Failed)?;
        Ok(Self {
            job_id: id.to_owned(),
            cancel,
            handle: Some(handle),
        })
    }

    pub(super) fn start(
        work: Work,
        root: &Path,
        authority: &Authority,
        jobs: &Arc<Mutex<Jobs>>,
    ) -> Result<Self, Error> {
        let authority = authority.clone();
        let shared = Arc::clone(jobs);
        let id = work.job_id.clone();
        let directory = root.join("surface");
        Self::launch(&id, move |cancel| {
            let sequence = work.sequence;
            let id = work.job_id.clone();
            let result = if authority.valid() {
                run(work, &directory, &cancel)
            } else {
                Err(Error::Denied)
            };
            if let Ok(mut jobs) = shared.lock() {
                let output = if !authority.valid() {
                    Err(Error::Denied)
                } else if cancel.load(Ordering::Acquire) {
                    Err(Error::Busy)
                } else {
                    result
                };
                // A failed commit leaves the previous inputs available for explicit retry.
                if jobs
                    .finish(&id, sequence, system_epoch_ms(), output)
                    .is_err()
                {
                    WorkerEvent::CommitFailed.log();
                }
            }
        })
    }

    pub(super) fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
        if let Some(task) = &self.handle {
            task.thread().unpark();
        }
    }

    pub(super) fn running(&self, id: &str) -> bool {
        self.job_id == id && !self.cancel.load(Ordering::Acquire)
    }

    pub(super) fn finished(&self) -> bool {
        self.handle.as_ref().is_none_or(JoinHandle::is_finished)
    }
}

impl Drop for Task {
    fn drop(&mut self) {
        self.cancel();
        if let Some(task) = self.handle.take()
            && task.join().is_err()
        {
            WorkerEvent::WorkerStopped.log();
        }
    }
}

pub(super) struct Ticket {
    pub(super) lease: String,
    task: Task,
}

impl Ticket {
    pub(super) fn finished(&self) -> bool {
        self.task.finished()
    }

    pub(super) fn issue(
        binding: &Binding,
        request: &Command,
        sequence: u64,
        jobs: &Arc<Mutex<Jobs>>,
    ) -> Result<(Self, Reply), Error> {
        let Command::Grant {
            job_id,
            direction,
            sha256,
            offset,
            length,
        } = request
        else {
            return Err(Error::Invalid);
        };
        let bytes = u32::try_from(*length).map_err(|_| Error::Quota)?;
        let expires_at_epoch_ms = system_epoch_ms().saturating_add(30_000);
        let endpoint = Endpoint::bind(
            &binding.controller.extension_id,
            bytes,
            *direction == Direction::Download,
        )?;
        let reply = Reply::Granted {
            job_id: job_id.clone(),
            direction: direction.clone(),
            sha256: sha256.clone(),
            offset: *offset,
            length: *length,
            port: endpoint.port(),
            ticket: endpoint.ticket().to_owned(),
            expires_at_epoch_ms,
        };
        let lease = binding.lease.clone();
        let binding = binding.clone();
        let shared = Arc::clone(jobs);
        let command = request.clone();
        let task = Task::launch(job_id, move |cancel| {
            let exchanged = endpoint.serve(&cancel, |input| {
                let mut jobs = shared.lock().map_err(|_| Error::Failed)?;
                let now = system_epoch_ms();
                binding.check(now)?;
                if cancel.load(Ordering::Acquire) || now >= expires_at_epoch_ms {
                    return Err(Error::Expired);
                }
                jobs.exchange(&binding.authority.owner, &command, sequence, now, input)
            });
            if exchanged.is_err() && !cancel.load(Ordering::Acquire) {
                WorkerEvent::BlockFailed.log();
            }
        })?;
        Ok((Self { lease, task }, reply))
    }
}

#[cfg(windows)]
fn run(work: Work, directory: &Path, cancel: &Arc<AtomicBool>) -> Result<Vec<u8>, Error> {
    use crate::recording::offline::{self, OfflineError, RenderInput};
    let input = RenderInput {
        prepare: work.prepare,
        recipe: work.recipe,
        source: work.source,
        width: 160,
        height: 90,
        frames: 360,
        progress: work.progress,
        runtime: directory.to_owned(),
    };
    offline::render(&input, cancel).map_err(|error| match error {
        OfflineError::Unsupported => Error::Unsupported,
        OfflineError::Invalid => Error::Invalid,
        OfflineError::Integrity => Error::Integrity,
        OfflineError::Quota => Error::Quota,
        OfflineError::Cancelled => Error::Cancelled,
        OfflineError::Failed => Error::Failed,
    })
}

#[cfg(not(windows))]
fn run(_work: Work, _directory: &Path, _cancel: &Arc<AtomicBool>) -> Result<Vec<u8>, Error> {
    Err(Error::Unsupported)
}
