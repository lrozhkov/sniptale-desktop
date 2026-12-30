use super::{
    BLOCK_LIMIT, Command, Consent, DELIVERY_MS, Direction, Error, JOB_LIMIT, Job, JobState, Jobs,
    Missing, Phase, Receipt, Reply, State, Store, UPLOAD_MS, Work, sha256_hex,
};
use crate::protocol::render::sample_job;
use std::{sync::Barrier, thread};
use tempfile::TempDir;

mod blocks;
mod recovery;

const OWNER: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OTHER: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const NEXT_KEY: &str = "7e59bfd4-7787-4240-9232-d2fe3a64bd15";
const NOW: u64 = 1_700_000_000_000;
const SOURCE: &[u8] = b"synthetic immutable source";
const OUTPUT: &[u8] = b"synthetic verified render output";

fn directory() -> Result<TempDir, Error> {
    tempfile::tempdir().map_err(|_| Error::Failed)
}

fn store(root: &TempDir) -> Store {
    Store::new(root.path().join("render"))
}

fn authorize(
    jobs: &mut Jobs,
    request: &Command,
    now: u64,
    expected: Option<Consent>,
) -> Result<(), Error> {
    let consent = jobs.consent(OWNER, request, now)?;
    assert!(consent == expected);
    jobs.authorize(OWNER, request, now, consent)
}

fn next_request(request: &Command) -> Result<Command, Error> {
    let mut next = request.clone();
    let Command::Prepare { key, .. } = &mut next else {
        return Err(Error::Invalid);
    };
    assert_ne!(key, NEXT_KEY);
    *key = NEXT_KEY.to_owned();
    Ok(next)
}

fn prepared(jobs: &Jobs, request: &Command) -> Result<(String, Vec<Missing>), Error> {
    let Reply::Prepared {
        key,
        job_id,
        missing,
    } = jobs.prepared(OWNER, request)?
    else {
        return Err(Error::Invalid);
    };
    assert!(matches!(request, Command::Prepare { key: original, .. } if *original == key));
    Ok((job_id, missing))
}

struct Fixture {
    root: TempDir,
    jobs: Jobs,
    request: Command,
    recipe: Vec<u8>,
    id: String,
    now: u64,
}

impl Fixture {
    fn new() -> Result<Self, Error> {
        let (request, recipe) = sample_job(SOURCE)?;
        Self::prepare(request, recipe)
    }

    fn prepare(request: Command, recipe: Vec<u8>) -> Result<Self, Error> {
        let root = directory()?;
        let mut jobs = Jobs::open(store(&root))?;
        authorize(&mut jobs, &request, NOW, Some(Consent::New))?;
        let (id, missing) = prepared(&jobs, &request)?;
        assert_eq!(missing.len(), 2);
        for (resource, item) in request.inputs()?.into_iter().zip(missing) {
            assert_eq!(resource.sha256, item.sha256);
            assert_eq!(item.offset, 0);
        }
        Ok(Self {
            root,
            jobs,
            request,
            recipe,
            id,
            now: NOW,
        })
    }

    fn reopen(&mut self) -> Result<(), Error> {
        self.jobs = Jobs::open(store(&self.root))?;
        assert!(matches!(
            self.jobs.status(OWNER, &self.id),
            Err(Error::Denied)
        ));
        Ok(())
    }

    fn saved(&self) -> Result<Job, Error> {
        let record = store(&self.root).load()?.ok_or(Error::Missing)?;
        Job::decode(&record.bytes)
    }

    fn missing(&mut self, consent: Option<Consent>) -> Result<Vec<Missing>, Error> {
        authorize(&mut self.jobs, &self.request, self.now, consent)?;
        let (id, missing) = prepared(&self.jobs, &self.request)?;
        assert_eq!(id, self.id);
        Ok(missing)
    }

    fn status(&mut self, consent: Option<Consent>) -> Result<JobState, Error> {
        let status = Command::Status {
            job_id: self.id.clone(),
        };
        authorize(&mut self.jobs, &status, self.now, consent)?;
        let Reply::State { state } = self.jobs.status(OWNER, &self.id)? else {
            return Err(Error::Invalid);
        };
        assert_eq!(state.job_id, self.id);
        Ok(state)
    }

    fn grant(&self, direction: Direction, digest: &str, offset: u64, length: u64) -> Command {
        Command::Grant {
            job_id: self.id.clone(),
            direction,
            sha256: digest.to_owned(),
            offset,
            length,
        }
    }

    fn check(&mut self, grant: &Command) -> Result<u64, Error> {
        authorize(&mut self.jobs, grant, self.now, None)?;
        self.jobs.check_grant(OWNER, grant, self.now)
    }

    fn put(&mut self, index: usize, offset: u64, bytes: &[u8]) -> Result<(), Error> {
        let input = self.request.inputs()?[index];
        let grant = self.grant(Direction::Upload, &input.sha256, offset, bytes.len() as u64);
        let sequence = self.check(&grant)?;
        let response =
            self.jobs
                .exchange(OWNER, &grant, sequence, self.now, Some(bytes.to_vec()))?;
        assert_eq!(response.len(), 0);
        Ok(())
    }

    fn complete_inputs(&mut self) -> Result<(), Error> {
        self.put(0, 0, &self.recipe.clone())?;
        self.put(1, 0, SOURCE)?;
        assert!(self.missing(None)?.is_empty());
        Ok(())
    }

    fn start(&mut self) -> Result<Option<Work>, Error> {
        let start = Command::Start {
            job_id: self.id.clone(),
        };
        authorize(&mut self.jobs, &start, self.now, None)?;
        self.jobs.start(OWNER, &self.id, self.now)
    }

    fn running(&mut self) -> Result<Work, Error> {
        self.complete_inputs()?;
        let work = self.start()?.ok_or(Error::Missing)?;
        assert_eq!(work.job_id, self.id);
        assert_eq!(work.source, SOURCE);
        assert_eq!(work.recipe, self.recipe);
        assert_eq!(
            work.prepare,
            serde_json::to_vec(&self.request).map_err(|_| Error::Invalid)?
        );
        Ok(work)
    }

    fn ready(&mut self) -> Result<Receipt, Error> {
        let work = self.running()?;
        self.jobs
            .finish(&work.job_id, work.sequence, self.now, Ok(OUTPUT.to_vec()))?;
        let state = self.status(None)?;
        assert!(state.phase == Phase::Ready);
        assert!(state.sequence > work.sequence);
        assert_eq!(state.progress_permille, 1000);
        assert_eq!(state.expires_at_epoch_ms, Some(self.now + DELIVERY_MS));
        let receipt = state.result.ok_or(Error::Missing)?;
        assert_eq!(receipt.sha256, sha256_hex(OUTPUT));
        assert_eq!(receipt.bytes, OUTPUT.len() as u64);
        Ok(receipt)
    }

    fn cancel(&mut self, consent: Option<Consent>) -> Result<Reply, Error> {
        let cancel = Command::Cancel {
            job_id: self.id.clone(),
        };
        authorize(&mut self.jobs, &cancel, self.now, consent)?;
        self.jobs.cancel(OWNER, &self.id)
    }

    fn ack(
        &mut self,
        receipt: &Receipt,
        durable: bool,
        consent: Option<Consent>,
    ) -> Result<Reply, Error> {
        let ack = Command::Ack {
            job_id: self.id.clone(),
            sha256: receipt.sha256.clone(),
            bytes: receipt.bytes,
            durable,
        };
        authorize(&mut self.jobs, &ack, self.now, consent)?;
        self.jobs
            .acknowledge(OWNER, &self.id, &receipt.sha256, receipt.bytes, durable)
    }

    fn release(&mut self) -> Result<Reply, Error> {
        let release = Command::Release {
            job_id: self.id.clone(),
        };
        authorize(&mut self.jobs, &release, self.now, None)?;
        self.jobs.release(OWNER, &self.id)
    }
}

#[test]
fn parallel_prepare_has_one_owner() -> Result<(), Error> {
    let root = directory()?;
    let (a, _) = sample_job(SOURCE)?;
    let b = next_request(&a)?;
    let mut first = Jobs::open(store(&root))?;
    let mut second = Jobs::open(store(&root))?;
    let start = Barrier::new(2);
    let prepare = |jobs: &mut Jobs, request: &Command| {
        let consent = jobs.consent(OWNER, request, NOW);
        start.wait();
        let consent = consent?;
        assert!(consent == Some(Consent::New));
        jobs.authorize(OWNER, request, NOW, consent)?;
        prepared(jobs, request)
    };
    let (left, right) = thread::scope(|scope| {
        let left = scope.spawn(|| prepare(&mut first, &a));
        let right = prepare(&mut second, &b);
        (left.join(), right)
    });
    let (winner, loser, committed) = match (left.map_err(|_| Error::Failed)?, right) {
        (Ok(data), Err(Error::Busy | Error::Stale)) => (&a, &b, data),
        (Err(Error::Busy | Error::Stale), Ok(data)) => (&b, &a, data),
        _ => return Err(Error::Conflict),
    };
    let mut restored = Jobs::open(store(&root))?;
    assert!(matches!(
        restored.consent(OTHER, winner, NOW),
        Err(Error::Denied)
    ));
    assert!(matches!(
        restored.consent(OWNER, loser, NOW),
        Err(Error::Busy)
    ));
    authorize(&mut restored, winner, NOW, Some(Consent::Restore))?;
    assert!(prepared(&restored, winner)? == committed);
    authorize(&mut restored, winner, NOW, None)?;
    assert!(prepared(&restored, winner)? == committed);
    Ok(())
}

#[test]
fn cancellation_wins_over_late_finish() -> Result<(), Error> {
    let mut fixture = Fixture::new()?;
    let work = fixture.running()?;
    let cancelled = fixture.cancel(None)?;
    assert!(matches!(&cancelled, Reply::State {state} if state.phase == Phase::Cancelled));
    assert!(cancelled == fixture.cancel(None)?);
    assert_eq!(
        fixture
            .jobs
            .finish(&work.job_id, work.sequence, NOW, Ok(OUTPUT.to_vec())),
        Err(Error::Stale)
    );
    fixture.reopen()?;
    assert!(fixture.status(Some(Consent::Restore))?.phase == Phase::Cancelled);
    assert!(matches!(fixture.start(), Err(Error::Cancelled)));
    assert!(matches!(fixture.missing(None), Err(Error::Cancelled)));
    assert!(matches!(fixture.release()?, Reply::Released { .. }));
    assert_eq!(fixture.saved()?.header.sizes, [0; 3]);
    let next = next_request(&fixture.request)?;
    authorize(&mut fixture.jobs, &next, NOW, Some(Consent::New))?;
    let (id, missing) = prepared(&fixture.jobs, &next)?;
    assert_ne!(id, work.job_id);
    assert_eq!(missing.len(), 2);
    assert_eq!(
        fixture
            .jobs
            .finish(&work.job_id, work.sequence, NOW, Ok(OUTPUT.to_vec())),
        Err(Error::Stale)
    );
    assert_eq!(fixture.saved()?.header.id, id);
    Ok(())
}

#[test]
fn same_key_requires_same_snapshot() -> Result<(), Error> {
    let mut fixture = Fixture::new()?;
    fixture.put(1, 0, &SOURCE[..7])?;
    let before = fixture.missing(None)?;
    let generation = fixture.request.with_test_generation(NEXT_KEY)?;
    let (other_bytes, _) = sample_job(b"different source")?;
    for changed in [generation, other_bytes] {
        assert!(matches!(
            fixture.jobs.consent(OWNER, &changed, NOW),
            Err(Error::Conflict)
        ));
        assert!(matches!(
            fixture.jobs.prepared(OWNER, &changed),
            Err(Error::Conflict)
        ));
    }
    assert!(matches!(
        fixture.jobs.consent(OTHER, &fixture.request, NOW),
        Err(Error::Denied)
    ));
    fixture.reopen()?;
    assert!(before == fixture.missing(Some(Consent::Restore))?);
    Ok(())
}

#[test]
fn acknowledgement_is_exact_and_repeatable() -> Result<(), Error> {
    let mut fixture = Fixture::new()?;
    let receipt = fixture.ready()?;
    assert!(matches!(
        fixture
            .jobs
            .acknowledge(OTHER, &fixture.id, &receipt.sha256, receipt.bytes, true),
        Err(Error::Denied)
    ));
    let mut stale_id = fixture.id.clone();
    stale_id.replace_range(
        ..1,
        if fixture.id.starts_with('0') {
            "1"
        } else {
            "0"
        },
    );
    assert!(matches!(
        fixture
            .jobs
            .acknowledge(OWNER, &stale_id, &receipt.sha256, receipt.bytes, true),
        Err(Error::Stale)
    ));
    let mut wrong_hash = receipt.clone();
    wrong_hash.sha256 = sha256_hex(SOURCE);
    let mut wrong_size = receipt.clone();
    wrong_size.bytes += 1;
    for (candidate, durable) in [(&wrong_hash, true), (&wrong_size, true), (&receipt, false)] {
        assert!(matches!(
            fixture.ack(candidate, durable, None),
            Err(Error::Integrity)
        ));
    }
    assert!(matches!(fixture.release(), Err(Error::Conflict)));
    assert_eq!(fixture.saved()?.data[2].as_slice(), OUTPUT);
    let reply = fixture.ack(&receipt, true, None)?;
    assert!(matches!(&reply, Reply::Acknowledged {job_id} if *job_id == fixture.id));
    let sequence = fixture.saved()?.header.sequence;
    // The durable ACK response was lost. Reconnect and repeat the same receipt.
    fixture.reopen()?;
    assert!(reply == fixture.ack(&receipt, true, Some(Consent::Restore))?);
    assert_eq!(fixture.saved()?.header.sequence, sequence);
    assert!(matches!(
        fixture.ack(&wrong_size, true, None),
        Err(Error::Integrity)
    ));
    let released = fixture.release()?;
    assert!(matches!(&released, Reply::Released {job_id} if *job_id == fixture.id));
    assert!(released == fixture.release()?);
    assert_eq!(fixture.saved()?.header.sizes, [0; 3]);
    fixture.reopen()?;
    assert!(reply == fixture.ack(&receipt, true, Some(Consent::Restore))?);
    assert!(matches!(
        fixture.ack(&wrong_hash, true, None),
        Err(Error::Integrity)
    ));
    assert!(matches!(fixture.status(None), Err(Error::Missing)));
    Ok(())
}
