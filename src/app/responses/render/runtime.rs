//! Session-independent job lifetime, scoped to one resident broker.

use super::{
    authority::{Authority, Binding},
    tasks::{Task, Ticket},
};
use crate::{
    app::responses::{NativeHostSharedState, clock::system_epoch_ms},
    protocol::render::{Command, RenderErrorCode as Error, Reply},
    transfer::{
        render_jobs::{Consent, Jobs},
        render_store::Store,
    },
};
use std::{
    fmt,
    path::PathBuf,
    sync::{Arc, Mutex},
};

type Busy = Arc<dyn Fn() -> bool + Send + Sync>;
type SharedJobs = Arc<Mutex<Jobs>>;

#[derive(Default)]
pub(in crate::app::responses) struct Runtime(Mutex<Active>);

impl fmt::Debug for Runtime {
    fn fmt(&self, fmt: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt.debug_struct("Runtime").finish_non_exhaustive()
    }
}

#[derive(Default)]
struct Active {
    root: Option<PathBuf>,
    busy: Option<Busy>,
    stopped: bool,
    jobs: Option<SharedJobs>,
    consent: Option<Authority>,
    worker: Option<Task>,
    ticket: Option<Ticket>,
    #[cfg(all(windows, not(test)))]
    directories: Vec<crate::transfer::render_store::DirectoryGuard>,
    #[cfg(test)]
    answer: Option<bool>,
}

pub(crate) struct Guard(Arc<Runtime>);
impl Drop for Guard {
    fn drop(&mut self) {
        self.0.stop();
    }
}

impl NativeHostSharedState {
    pub(crate) fn attach_render_runtime(&self, busy: Option<Busy>) -> Guard {
        if let Ok(mut state) = self.render.0.lock() {
            state.busy = busy;
            #[cfg(all(windows, not(test)))]
            if state.busy.is_some() && crate::recording::offline::available() {
                state.prepare_storage();
            }
        }
        Guard(Arc::clone(&self.render))
    }

    pub(crate) fn poll_render_runtime(&self) {
        if let Ok(mut state) = self.render.0.try_lock() {
            state.poll();
        }
    }

    pub(crate) fn stop_render_runtime(&self) {
        self.render.stop();
    }
}

impl Active {
    #[cfg(all(windows, not(test)))]
    fn prepare_storage(&mut self) {
        let Some(root) = crate::app::platform::render_directory() else {
            return;
        };
        let mut guards = Vec::new();
        for directory in [root.clone(), root.join("jobs"), root.join("surface")] {
            let Ok(guard) = Store::new(directory.clone()).pin_directory() else {
                return;
            };
            if !crate::diagnostics::private_runtime_directory(&directory) {
                return;
            }
            guards.push(guard);
        }
        self.directories = guards;
        self.root = Some(root);
    }

    fn busy(&self) -> bool {
        self.busy.as_ref().is_none_or(|busy| busy())
    }

    fn poll(&mut self) {
        if self.worker.as_ref().is_some_and(Task::finished) {
            self.worker.take();
        }
        if self.ticket.as_ref().is_some_and(Ticket::finished) {
            self.ticket.take();
        }
        if self.stopped || self.consent.as_ref().is_some_and(|access| !access.valid()) {
            self.consent = None;
            self.ticket.take();
            if let Some(worker) = &self.worker {
                worker.cancel();
            }
            if let Some(jobs) = &self.jobs
                && let Ok(mut jobs) = jobs.lock()
            {
                jobs.revoke();
            }
        } else if let Some(worker) = &self.worker
            && self.busy()
        {
            worker.cancel();
        }
    }

    fn jobs(&mut self) -> Result<SharedJobs, Error> {
        if self.stopped {
            return Err(Error::Denied);
        }
        if let Some(jobs) = &self.jobs {
            return Ok(Arc::clone(jobs));
        }
        let root = self.root.as_ref().ok_or(Error::Unsupported)?;
        let jobs = Arc::new(Mutex::new(Jobs::open(Store::new(root.join("jobs")))?));
        self.jobs = Some(Arc::clone(&jobs));
        Ok(jobs)
    }

    fn execute(
        &mut self,
        binding: &Binding,
        request: &Command,
        agreed: Option<Consent>,
    ) -> Result<Reply, Error> {
        self.poll();
        let shared = self.jobs()?;
        let owner = &binding.authority.owner;
        let now = system_epoch_ms();
        binding.check(now)?;
        if !matches!(request, Command::Status { .. }) {
            self.ticket.take();
        }
        let mut jobs = shared.lock().map_err(|_| Error::Failed)?;
        jobs.authorize(owner, request, now, agreed)?;
        self.consent = Some(binding.authority.clone());
        match request {
            Command::Capabilities {} => Err(Error::Invalid),
            Command::Prepare { .. } => jobs.prepared(owner, request),
            Command::Grant { .. } => {
                let sequence = jobs.check_grant(owner, request, now)?;
                drop(jobs);
                let (ticket, reply) = Ticket::issue(binding, request, sequence, &shared)?;
                self.ticket = Some(ticket);
                Ok(reply)
            }
            Command::Start { job_id } => {
                if self.busy() {
                    return Err(Error::Busy);
                }
                if self
                    .worker
                    .as_ref()
                    .is_some_and(|worker| !worker.running(job_id))
                {
                    return Err(Error::Busy);
                }
                if let Some(work) = jobs.start(owner, job_id, now)? {
                    let root = self.root.as_ref().ok_or(Error::Unsupported)?;
                    let sequence = work.sequence;
                    match Task::start(work, root, &binding.authority, &shared) {
                        Ok(worker) => self.worker = Some(worker),
                        Err(error) => {
                            jobs.finish(job_id, sequence, now, Err(error))?;
                            return Err(error);
                        }
                    }
                }
                jobs.status(owner, job_id)
            }
            Command::Status { job_id } => jobs.status(owner, job_id),
            Command::Cancel { job_id } => {
                let reply = jobs.cancel(owner, job_id)?;
                if let Some(worker) = &self.worker {
                    worker.cancel();
                }
                Ok(reply)
            }
            Command::Ack {
                job_id,
                sha256,
                bytes,
                durable,
            } => jobs.acknowledge(owner, job_id, sha256, *bytes, *durable),
            Command::Release { job_id } => jobs.release(owner, job_id),
        }
    }
}

impl Runtime {
    pub(super) fn available(&self) -> bool {
        self.0
            .lock()
            .is_ok_and(|state| !state.stopped && state.root.is_some())
    }

    pub(super) fn disconnect(&self, lease: &str) {
        if let Ok(mut state) = self.0.lock()
            && state
                .ticket
                .as_ref()
                .is_some_and(|ticket| ticket.lease == lease)
        {
            state.ticket.take();
        }
    }

    fn stop(&self) {
        if let Ok(mut state) = self.0.lock() {
            state.stopped = true;
            state.poll();
            state.worker.take();
            #[cfg(all(windows, not(test)))]
            state.directories.clear();
        }
    }

    pub(super) fn process(&self, binding: &Binding, request: &Command) -> Result<Reply, Error> {
        let consent = {
            let mut state = self.0.lock().map_err(|_| Error::Failed)?;
            state.poll();
            let shared = state.jobs()?;
            let jobs = shared.lock().map_err(|_| Error::Failed)?;
            jobs.consent(&binding.authority.owner, request, system_epoch_ms())?
        };
        if let Some(action) = consent
            && !self.prompt(binding, action)
        {
            return Err(Error::Denied);
        }
        self.0
            .lock()
            .map_err(|_| Error::Failed)?
            .execute(binding, request, consent)
    }

    fn prompt(&self, binding: &Binding, action: Consent) -> bool {
        if !self.available() || binding.check(system_epoch_ms()).is_err() {
            return false;
        }
        #[cfg(test)]
        if let Ok(state) = self.0.lock()
            && let Some(answer) = state.answer
        {
            return answer;
        }
        #[cfg(windows)]
        {
            use crate::tray::desktop::{prompts::PromptContent, show_prompt};
            let profile = binding.authority.target.label();
            let content = match action {
                Consent::New => PromptContent::ExportJob { profile },
                Consent::Restore => PromptContent::RestoreExport { profile },
                Consent::Discard => PromptContent::DiscardExport { profile },
            };
            show_prompt(content, std::time::Duration::from_secs(30)) == Some(1)
        }
        #[cfg(not(windows))]
        {
            let _ = (binding, action);
            false
        }
    }

    #[cfg(test)]
    pub(super) fn configure(&self, root: PathBuf, answer: bool) -> Result<(), Error> {
        let mut state = self.0.lock().map_err(|_| Error::Failed)?;
        state.busy = Some(Arc::new(|| false));
        state.root = Some(root);
        state.answer = Some(answer);
        Ok(())
    }
}
