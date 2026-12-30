use super::super::Header;
use super::{
    Command, Consent, DELIVERY_MS, Direction, Error, Fixture, JOB_LIMIT, Job, Jobs, NOW, OTHER,
    OUTPUT, OWNER, Phase, Reply, SOURCE, State, authorize, next_request, store,
};

#[test]
fn restarting_a_running_job_requires_a_fresh_start_and_preserves_input() -> Result<(), Error> {
    let mut fixture = Fixture::new()?;
    let original = fixture.running()?;
    assert!(fixture.start()?.is_none());
    let running = fixture.status(None)?;
    assert!(running.phase == Phase::Running);
    assert_eq!(running.sequence, original.sequence);
    fixture.reopen()?;
    let failed = fixture.status(Some(Consent::Restore))?;
    assert!(failed.phase == Phase::Failed);
    assert_eq!(failed.code, Some(Error::Failed));
    assert!(failed.sequence > running.sequence);
    assert!(failed.result.is_none());
    let retry = fixture.start()?.ok_or(Error::Missing)?;
    assert!(retry.sequence > failed.sequence);
    assert_eq!(retry.job_id, original.job_id);
    assert_eq!(retry.recipe, original.recipe);
    assert_eq!(retry.source, original.source);
    assert_eq!(
        fixture.jobs.finish(
            &original.job_id,
            original.sequence,
            NOW,
            Ok(OUTPUT.to_vec())
        ),
        Err(Error::Stale)
    );
    fixture
        .jobs
        .finish(&retry.job_id, retry.sequence, NOW, Ok(OUTPUT.to_vec()))?;
    assert!(fixture.start()?.is_none());
    assert!(fixture.status(None)?.phase == Phase::Ready);
    assert_eq!(fixture.saved()?.header.sizes, [0, 0, OUTPUT.len() as u64]);
    Ok(())
}

#[test]
fn revocation_fences_the_worker_even_after_restoring_consent() -> Result<(), Error> {
    let mut fixture = Fixture::new()?;
    let work = fixture.running()?;
    fixture.jobs.revoke();
    assert!(matches!(
        fixture.jobs.status(OWNER, &work.job_id),
        Err(Error::Denied)
    ));
    let restored = fixture.status(Some(Consent::Restore))?;
    assert!(restored.phase == Phase::Failed);
    assert_eq!(restored.code, Some(Error::Denied));
    assert!(restored.sequence > work.sequence);
    assert_eq!(
        fixture
            .jobs
            .finish(&work.job_id, work.sequence, NOW, Ok(OUTPUT.to_vec())),
        Err(Error::Stale)
    );
    let next = fixture.start()?.ok_or(Error::Missing)?;
    assert!(next.sequence > restored.sequence);
    assert_eq!(next.source, SOURCE);
    Ok(())
}

#[test]
fn late_writer_cannot_replace_a_recovered_cancellation() -> Result<(), Error> {
    let mut fixture = Fixture::new()?;
    let work = fixture.running()?;
    let mut recovery = Jobs::open(store(&fixture.root))?;
    let cancel = Command::Cancel {
        job_id: work.job_id.clone(),
    };
    authorize(&mut recovery, &cancel, NOW, Some(Consent::Restore))?;
    recovery.cancel(OWNER, &work.job_id)?;
    let cancelled = fixture.saved()?;
    assert!(matches!(cancelled.header.state, State::Cancelled));
    // The original worker has the old snapshot and has not seen the cancellation.
    assert_eq!(
        fixture
            .jobs
            .finish(&work.job_id, work.sequence, NOW, Ok(OUTPUT.to_vec())),
        Err(Error::Stale)
    );
    fixture.reopen()?;
    let state = fixture.status(Some(Consent::Restore))?;
    assert!(state.phase == Phase::Cancelled);
    assert_eq!(state.sequence, cancelled.header.sequence);
    assert_eq!(fixture.saved()?.header.sizes, [0; 3]);
    Ok(())
}

#[test]
fn frame_progress_cannot_publish_or_survive_restart() -> Result<(), Error> {
    use std::sync::atomic::Ordering;
    let mut fixture = Fixture::new()?;
    let first = fixture.running()?;
    first.progress.store(500, Ordering::Relaxed);
    let half = fixture.status(None)?;
    assert_eq!(half.progress_permille, 500);
    assert!(half.phase == Phase::Running && half.sequence > first.sequence);
    first.progress.store(1000, Ordering::Relaxed);
    let verifying = fixture.status(None)?;
    assert!(verifying.phase == Phase::Verifying && verifying.sequence > half.sequence);
    assert!(verifying.result.is_none() && verifying.progress_permille < 1000);
    assert_eq!(fixture.saved()?.header.sequence, first.sequence);
    fixture.reopen()?;
    let failed = fixture.status(Some(Consent::Restore))?;
    assert!(failed.phase == Phase::Failed && failed.sequence > verifying.sequence);
    let retry = fixture.start()?.ok_or(Error::Missing)?;
    first.progress.store(850, Ordering::Relaxed);
    let state = fixture.status(None)?;
    assert_eq!(state.progress_permille, 0);
    assert_eq!(state.sequence, retry.sequence);
    retry.progress.store(1000, Ordering::Relaxed);
    let before = fixture.status(None)?;
    fixture.cancel(None)?;
    let cancelled = fixture.status(None)?;
    assert!(cancelled.phase == Phase::Cancelled && cancelled.sequence > before.sequence);
    Ok(())
}

#[test]
fn failed_or_empty_output_never_becomes_a_receipt() -> Result<(), Error> {
    let mut fixture = Fixture::new()?;
    fixture.complete_inputs()?;
    let oversized = usize::try_from(JOB_LIMIT + 1).map_err(|_| Error::Quota)?;
    for (result, code) in [
        (Err(Error::Failed), Error::Failed),
        (Ok(Vec::new()), Error::Integrity),
        (Ok(vec![0; oversized]), Error::Quota),
    ] {
        let work = fixture.start()?.ok_or(Error::Missing)?;
        fixture
            .jobs
            .finish(&work.job_id, work.sequence, NOW, result)?;
        fixture.reopen()?;
        let state = fixture.status(Some(Consent::Restore))?;
        assert!(state.phase == Phase::Failed);
        assert_eq!(state.code, Some(code));
        assert!(state.result.is_none());
        let saved = fixture.saved()?;
        assert_eq!(saved.data[0].as_slice(), fixture.recipe);
        assert_eq!(saved.data[1].as_slice(), SOURCE);
        assert!(saved.data[2].is_empty());
        assert!(matches!(fixture.release(), Err(Error::Conflict)));
    }
    Ok(())
}

#[test]
fn expired_ready_output_survives_until_the_owner_restores_or_discards_it() -> Result<(), Error> {
    let mut fixture = Fixture::new()?;
    let receipt = fixture.ready()?;
    let read = fixture.grant(Direction::Download, &receipt.sha256, 0, receipt.bytes);
    fixture.now += DELIVERY_MS - 1;
    let old = fixture.check(&read)?;
    fixture.now += 1;
    assert_eq!(
        fixture.jobs.exchange(OWNER, &read, old, fixture.now, None),
        Err(Error::Expired)
    );
    assert_eq!(fixture.check(&read), Err(Error::Expired));
    let next = next_request(&fixture.request)?;
    assert!(matches!(
        fixture.jobs.consent(OWNER, &next, fixture.now),
        Err(Error::Busy)
    ));
    assert_eq!(
        fixture
            .jobs
            .authorize(OWNER, &fixture.request, fixture.now, None),
        Err(Error::Denied)
    );
    fixture.reopen()?;
    assert!(matches!(fixture.status(None), Err(Error::Expired)));
    assert_eq!(fixture.saved()?.data[2].as_slice(), OUTPUT);
    assert!(fixture.missing(Some(Consent::Restore))?.is_empty());
    let renewed = fixture.status(None)?;
    assert_eq!(renewed.expires_at_epoch_ms, Some(fixture.now + DELIVERY_MS));
    assert!(renewed.result.as_ref() == Some(&receipt));
    assert_eq!(
        fixture.jobs.exchange(OWNER, &read, old, fixture.now, None),
        Err(Error::Stale)
    );
    let sequence = fixture.check(&read)?;
    assert_eq!(
        fixture
            .jobs
            .exchange(OWNER, &read, sequence, fixture.now, None)?,
        OUTPUT
    );
    Ok(())
}

#[test]
fn discarding_the_only_ready_copy_requires_explicit_owner_consent() -> Result<(), Error> {
    let mut fixture = Fixture::new()?;
    fixture.ready()?;
    let discard = Command::Cancel {
        job_id: fixture.id.clone(),
    };
    assert!(matches!(
        fixture.jobs.consent(OTHER, &discard, NOW),
        Err(Error::Denied)
    ));
    assert!(matches!(
        fixture.jobs.cancel(OWNER, &fixture.id),
        Err(Error::Conflict)
    ));
    for wrong in [None, Some(Consent::New), Some(Consent::Restore)] {
        assert_eq!(
            fixture.jobs.authorize(OWNER, &discard, NOW, wrong),
            Err(Error::Denied)
        );
    }
    assert!(matches!(fixture.release(), Err(Error::Conflict)));
    assert_eq!(fixture.saved()?.data[2].as_slice(), OUTPUT);
    fixture.now += DELIVERY_MS;
    fixture.reopen()?;
    let reply = fixture.cancel(Some(Consent::Discard))?;
    assert!(matches!(reply, Reply::State { state } if state.phase == Phase::Cancelled));
    assert_eq!(fixture.saved()?.header.sizes, [0; 3]);
    assert!(matches!(fixture.release()?, Reply::Released { .. }));
    assert!(matches!(
        fixture.saved()?.header.state,
        State::Released(None)
    ));
    Ok(())
}

#[test]
fn malformed_persisted_state_is_not_treated_as_a_new_job() -> Result<(), Error> {
    let mut fixture = Fixture::new()?;
    fixture.running()?;
    let saved = fixture.saved()?;
    let encoded = saved.encode()?;
    for prefix in [0, 1, 2, encoded.len() - 1] {
        assert!(matches!(
            Job::decode(&encoded[..prefix]),
            Err(Error::Integrity)
        ));
    }
    let mut extra = encoded.clone();
    extra.push(0);
    assert!(matches!(Job::decode(&extra), Err(Error::Integrity)));
    let mut corrupt = encoded;
    *corrupt.last_mut().ok_or(Error::Missing)? ^= 1;
    assert!(matches!(Job::decode(&corrupt), Err(Error::Integrity)));
    for header in [
        Header {
            format: 2,
            ..saved.header.clone()
        },
        Header {
            sequence: 0,
            ..saved.header.clone()
        },
        Header {
            deadline: 0,
            ..saved.header.clone()
        },
        Header {
            owner: String::new(),
            ..saved.header.clone()
        },
        Header {
            sizes: [JOB_LIMIT + 1, 0, 0],
            ..saved.header.clone()
        },
    ] {
        let malformed = Job {
            header,
            ..saved.clone()
        };
        assert!(matches!(
            Job::decode(&malformed.encode()?),
            Err(Error::Integrity)
        ));
    }
    let storage = store(&fixture.root);
    let record = storage.load()?.ok_or(Error::Missing)?;
    let version = storage.save(Some(&record.version), &corrupt)?;
    assert!(matches!(
        Jobs::open(store(&fixture.root)),
        Err(Error::Integrity)
    ));
    assert_eq!(storage.load()?.ok_or(Error::Missing)?.version, version);
    Ok(())
}

#[test]
fn recovery_rejects_inconsistent_phase_and_bytes() -> Result<(), Error> {
    let mut fixture = Fixture::new()?;
    let work = fixture.running()?;
    let snapshot = fixture.saved()?;
    assert!(matches!(
        Job::decode(&u16::MAX.to_le_bytes()),
        Err(Error::Integrity)
    ));
    for size in [SOURCE.len() - 1, SOURCE.len() + 1] {
        let mut malformed = snapshot.clone();
        malformed.data[1] = vec![1; size].into();
        malformed.header.sizes[1] = size as u64;
        assert!(matches!(
            Job::decode(&malformed.encode()?),
            Err(Error::Integrity)
        ));
    }
    let mut oversized = snapshot.clone();
    oversized.header.owner = "a".repeat(16 * 1024);
    assert!(matches!(oversized.encode(), Err(Error::Quota)));
    fixture
        .jobs
        .finish(&work.job_id, work.sequence, NOW, Ok(OUTPUT.to_vec()))?;
    let mut ready = fixture.saved()?;
    ready.data[2] = vec![0; OUTPUT.len()].into();
    assert!(matches!(
        Job::decode(&ready.encode()?),
        Err(Error::Integrity)
    ));
    fixture.reopen()?;
    assert!(fixture.status(Some(Consent::Restore))?.phase == Phase::Ready);
    assert_eq!(fixture.saved()?.data[2].as_slice(), OUTPUT);
    Ok(())
}
