//! Coordinate a single manual recording with independently finalized media files.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread::{self, JoinHandle},
};

use crate::recording::runtime::{
    FinalizedRecordingArtifact, FinishedSet, FinishedSource, RecordingRuntimeError as Error,
    RecordingRuntimeFailure, pause::PauseTimeline, windows_camera::Camera, windows_clock,
};

use super::{
    errors::worker_error, members::PendingWorker, worker_loop::run_windows_recording_worker,
};

pub(super) struct Barrier {
    ready: SyncSender<()>,
    begin: Receiver<()>,
    pub(super) camera: Option<Camera>,
}

impl Barrier {
    /// Called on the encoder thread, before the first live input is opened.
    pub(super) fn wait(self) -> Result<Option<Camera>, Error> {
        self.ready.send(()).map_err(|_| Error::RuntimeFailed)?;
        self.begin.recv().map_err(|_| Error::RuntimeFailed)?;
        Ok(self.camera)
    }
}

struct Start {
    ready: Receiver<()>,
    begin: SyncSender<()>,
    started: Receiver<Result<Option<i64>, Error>>,
}

#[derive(Debug, Default)]
struct Signals {
    stop: AtomicBool,
    cancel: AtomicBool,
    interval: PauseTimeline,
    duration_ms: AtomicU64,
}

#[derive(Debug)]
pub(super) struct Finished {
    pub(super) artifact: FinalizedRecordingArtifact,
    pub(super) origin: Option<i64>,
    pub(super) interrupted: bool,
}

type Job = JoinHandle<Result<Finished, Error>>;

#[derive(Debug)]
pub(super) struct Group {
    pub(super) recording_id: String,
    start_100ns: i64,
    pub(super) primary_start_ns: u64,
    state: Arc<Signals>,
    jobs: Vec<Job>,
    primary: Option<crate::capture::PreparedWindow>,
}

impl Drop for Group {
    fn drop(&mut self) {
        self.state.cancel.store(true, Ordering::Release);
        for job in self.jobs.drain(..) {
            let _ = job.join();
        }
    }
}

impl Group {
    fn spawn(&mut self, plan: PendingWorker) -> Result<Start, Error> {
        let state = Arc::clone(&self.state);
        let (ready_tx, ready) = mpsc::sync_channel(1);
        let (begin, begin_rx) = mpsc::sync_channel(1);
        let (reply, started) = mpsc::sync_channel(1);
        let job = thread::Builder::new()
            .spawn(move || {
                let (plan, camera) = plan.prepare().inspect_err(|error| {
                    let _ = reply.send(Err(*error));
                })?;
                let barrier = Barrier {
                    ready: ready_tx,
                    begin: begin_rx,
                    camera,
                };
                run_windows_recording_worker(
                    plan,
                    &reply,
                    &state.stop,
                    &state.cancel,
                    &state.interval,
                    &state.duration_ms,
                    Some(barrier),
                )
            })
            .map_err(|_| Error::RuntimeUnavailable)?;
        self.jobs.push(job);
        Ok(Start {
            ready,
            begin,
            started,
        })
    }

    pub(super) fn start(recording_id: &str, plans: Vec<PendingWorker>) -> Result<Self, Error> {
        if !(2..=crate::recording::source_set::MAX_SOURCES).contains(&plans.len()) {
            return Err(Error::UnsupportedMode);
        }
        let mut group = Self {
            recording_id: recording_id.to_owned(),
            primary: plans.first().and_then(PendingWorker::window),
            start_100ns: 0,
            primary_start_ns: 0,
            state: Arc::default(),
            jobs: Vec::with_capacity(plans.len()),
        };
        // These senders drop before the group joins its workers on any early return.
        let mut pending = Vec::new();
        for plan in plans {
            pending.push(group.spawn(plan)?);
        }
        let warmup = std::time::Instant::now() + std::time::Duration::from_secs(20);
        for item in &pending {
            let time_left = warmup.saturating_duration_since(std::time::Instant::now());
            if item.ready.recv_timeout(time_left).is_err() {
                return Err(item
                    .started
                    .try_recv()
                    .ok()
                    .and_then(Result::err)
                    .unwrap_or(Error::RuntimeFailed));
            }
        }
        group.start_100ns = windows_clock::now().map_err(worker_error)?;
        let admitted = crate::recording::recording_monotonic_ns();
        for item in &pending {
            item.begin.send(()).map_err(|_| Error::RuntimeFailed)?;
        }
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(8);
        for (index, item) in pending.into_iter().enumerate() {
            let time_left = limit.saturating_duration_since(std::time::Instant::now());
            let stamp = item
                .started
                .recv_timeout(time_left)
                .map_err(|_| Error::RuntimeFailed)??;
            let offset = stamp
                .and_then(|t| t.checked_sub(group.start_100ns))
                .and_then(|n| u64::try_from(n).ok())
                .ok_or(Error::RuntimeFailed)?;
            if index == 0 {
                // Capture observations start only after all tracks are ready.
                // Their timebase, including any leading AAC, belongs to file zero.
                group.primary_start_ns = offset
                    .checked_mul(100)
                    .and_then(|ns| admitted.checked_add(ns))
                    .ok_or(Error::RuntimeFailed)?;
            }
        }
        if group.jobs.iter().any(JoinHandle::is_finished) || group.ended() {
            return Err(Error::RuntimeFailed);
        }
        Ok(group)
    }

    pub(super) fn ended(&self) -> bool {
        self.jobs.first().is_none_or(JoinHandle::is_finished)
            || self
                .primary
                .as_ref()
                .is_some_and(crate::capture::PreparedWindow::ended)
    }

    pub(super) fn pause(&self) -> Result<(), Error> {
        self.state
            .interval
            .pause(windows_clock::now().map_err(worker_error)?)
            .map_err(worker_error)
    }

    pub(super) fn resume(&self) -> Result<(), Error> {
        self.state
            .interval
            .resume(windows_clock::now().map_err(worker_error)?)
            .map_err(worker_error)
    }

    pub(super) fn finish(mut self, duration_ms: u64) -> FinishedSet {
        self.state.duration_ms.store(duration_ms, Ordering::Release);
        self.state.stop.store(true, Ordering::Release);
        let zero = self.start_100ns;
        self.jobs
            .drain(..)
            .map(|job| {
                let file = job.join().map_err(|_| {
                    Error::RuntimeFailure(RecordingRuntimeFailure::WorkerPanicked)
                })??;
                let offset_100ns = file
                    .origin
                    .and_then(|t| t.checked_sub(zero))
                    .and_then(|v| u64::try_from(v).ok());
                Ok(FinishedSource {
                    artifact: file.artifact,
                    offset_100ns,
                    interrupted: file.interrupted,
                })
            })
            .collect()
    }
}
