use super::{
    BLOCK_LIMIT, Command, Consent, Direction, Error, Fixture, NOW, OTHER, OUTPUT, OWNER, Phase,
    SOURCE, UPLOAD_MS, authorize, next_request, prepared, sample_job, sha256_hex,
};

#[test]
fn grants_are_bound_to_the_owner_object_and_committed_offset() -> Result<(), Error> {
    let mut fixture = Fixture::new()?;
    let hash = sha256_hex(SOURCE);
    let grant = fixture.grant(Direction::Upload, &hash, 0, 7);
    let sequence = fixture.check(&grant)?;
    assert_eq!(
        fixture.jobs.check_grant(OTHER, &grant, NOW),
        Err(Error::Denied)
    );
    assert_eq!(
        fixture
            .jobs
            .exchange(OTHER, &grant, sequence, NOW, Some(SOURCE[..7].to_vec())),
        Err(Error::Denied)
    );
    for (offset, length, error) in [
        (0, 0, Error::Quota),
        (0, BLOCK_LIMIT + 1, Error::Quota),
        (1, 7, Error::Conflict),
        (u64::MAX, 1, Error::Invalid),
        (0, SOURCE.len() as u64 + 1, Error::Invalid),
    ] {
        let invalid = fixture.grant(Direction::Upload, &hash, offset, length);
        assert_eq!(fixture.check(&invalid), Err(error));
    }
    let unknown = fixture.grant(Direction::Upload, &sha256_hex(OUTPUT), 0, 1);
    let reversed = fixture.grant(Direction::Download, &hash, 0, 7);
    assert_eq!(fixture.check(&unknown), Err(Error::Missing));
    assert_eq!(fixture.check(&reversed), Err(Error::Conflict));
    assert_eq!(
        fixture.jobs.exchange(OWNER, &grant, sequence, NOW, None),
        Err(Error::Invalid)
    );
    let sequence = fixture.check(&grant)?;
    assert_eq!(
        fixture
            .jobs
            .exchange(OWNER, &grant, sequence, NOW, Some(SOURCE[..6].to_vec())),
        Err(Error::Integrity)
    );
    assert!(matches!(fixture.start(), Err(Error::Missing)));
    assert!(fixture.missing(None)?.iter().all(|item| item.offset == 0));
    fixture.put(1, 0, &SOURCE[..7])?;
    assert_eq!(fixture.check(&grant), Err(Error::Conflict));
    assert_eq!(
        fixture
            .jobs
            .exchange(OWNER, &grant, sequence, NOW, Some(SOURCE[..7].to_vec())),
        Err(Error::Stale)
    );
    // The PUT completed, but its response did not reach the browser.
    fixture.reopen()?;
    let missing = fixture.missing(Some(Consent::Restore))?;
    assert_eq!(missing.len(), 2);
    assert!(
        missing
            .iter()
            .any(|entry| entry.sha256 == hash && entry.offset == 7)
    );
    fixture.put(1, 7, &SOURCE[7..])?;
    fixture.put(0, 0, &fixture.recipe.clone())?;
    assert!(fixture.missing(None)?.is_empty());
    assert_eq!(fixture.start()?.ok_or(Error::Missing)?.source, SOURCE);
    Ok(())
}

#[test]
fn wrong_whole_hash_discards_only_the_unverified_object() -> Result<(), Error> {
    let mut fixture = Fixture::new()?;
    fixture.put(0, 0, &fixture.recipe.clone())?;
    let mut changed = SOURCE[..7].to_vec();
    changed[0] ^= 1;
    fixture.put(1, 0, &changed)?;
    assert_eq!(fixture.put(1, 7, &SOURCE[7..]), Err(Error::Integrity));
    assert!(matches!(fixture.start(), Err(Error::Missing)));
    fixture.reopen()?;
    let missing = fixture.missing(Some(Consent::Restore))?;
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].sha256, sha256_hex(SOURCE));
    assert_eq!(missing[0].offset, 0);
    fixture.put(1, 0, SOURCE)?;
    let work = fixture.start()?.ok_or(Error::Missing)?;
    assert_eq!(work.source, SOURCE);
    assert_eq!(work.recipe, fixture.recipe);
    Ok(())
}

#[test]
fn matching_hash_does_not_authorize_an_invalid_recipe() -> Result<(), Error> {
    let (mut request, mut recipe) = sample_job(SOURCE)?;
    recipe[0] = b'!';
    let Command::Prepare { snapshot, .. } = &mut request else {
        return Err(Error::Invalid);
    };
    snapshot.recipe.sha256 = sha256_hex(&recipe);
    let mut fixture = Fixture::prepare(request, recipe.clone())?;
    fixture.put(1, 0, SOURCE)?;
    assert_eq!(fixture.put(0, 0, &recipe), Err(Error::Invalid));
    fixture.reopen()?;
    let missing = fixture.missing(Some(Consent::Restore))?;
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].sha256, sha256_hex(&recipe));
    assert_eq!(missing[0].offset, 0);
    assert!(matches!(fixture.start(), Err(Error::Missing)));
    Ok(())
}

#[test]
fn cancelled_upload_refuses_the_outstanding_block() -> Result<(), Error> {
    let mut fixture = Fixture::new()?;
    fixture.put(1, 0, &SOURCE[..7])?;
    let grant = fixture.grant(Direction::Upload, &sha256_hex(SOURCE), 7, 3);
    let sequence = fixture.check(&grant)?;
    fixture.cancel(None)?;
    assert_eq!(
        fixture
            .jobs
            .exchange(OWNER, &grant, sequence, NOW, Some(SOURCE[7..10].to_vec())),
        Err(Error::Stale)
    );
    assert_eq!(fixture.check(&grant), Err(Error::Conflict));
    fixture.reopen()?;
    assert!(fixture.status(Some(Consent::Restore))?.phase == Phase::Cancelled);
    assert_eq!(fixture.saved()?.header.sizes, [0; 3]);
    Ok(())
}

#[test]
fn upload_expiration_follows_the_last_durable_block() -> Result<(), Error> {
    let mut fixture = Fixture::new()?;
    fixture.now += UPLOAD_MS - 1;
    fixture.put(1, 0, &SOURCE[..7])?;
    let deadline = fixture.now + UPLOAD_MS;
    fixture.now = deadline - 1;
    let grant = fixture.grant(Direction::Upload, &sha256_hex(SOURCE), 7, 3);
    let sequence = fixture.check(&grant)?;
    fixture.now = deadline;
    assert_eq!(
        fixture.jobs.exchange(
            OWNER,
            &grant,
            sequence,
            deadline,
            Some(SOURCE[7..10].to_vec())
        ),
        Err(Error::Expired)
    );
    assert_eq!(fixture.check(&grant), Err(Error::Expired));
    assert!(matches!(fixture.missing(None), Err(Error::Expired)));
    assert_eq!(fixture.saved()?.data[1].as_slice(), &SOURCE[..7]);
    let next = next_request(&fixture.request)?;
    authorize(&mut fixture.jobs, &next, deadline, Some(Consent::New))?;
    let (id, missing) = prepared(&fixture.jobs, &next)?;
    assert_ne!(id, fixture.id);
    assert!(missing.iter().all(|item| item.offset == 0));
    assert_eq!(
        fixture.jobs.check_grant(OWNER, &grant, deadline),
        Err(Error::Stale)
    );
    Ok(())
}

#[test]
fn ready_blocks_require_the_receipt_and_a_fresh_grant_after_revocation() -> Result<(), Error> {
    let mut fixture = Fixture::new()?;
    let receipt = fixture.ready()?;
    let read = fixture.grant(Direction::Download, &receipt.sha256, 2, 5);
    let reversed = fixture.grant(Direction::Upload, &receipt.sha256, 2, 5);
    let wrong = fixture.grant(Direction::Download, &sha256_hex(SOURCE), 2, 5);
    let past_end = fixture.grant(Direction::Download, &receipt.sha256, receipt.bytes, 1);
    assert_eq!(fixture.check(&reversed), Err(Error::Conflict));
    assert_eq!(fixture.check(&wrong), Err(Error::Integrity));
    assert_eq!(fixture.check(&past_end), Err(Error::Invalid));
    let sequence = fixture.check(&read)?;
    assert_eq!(
        fixture
            .jobs
            .exchange(OWNER, &read, sequence, NOW, Some(vec![1; 5])),
        Err(Error::Invalid)
    );
    let old = fixture.check(&read)?;
    fixture.jobs.revoke();
    assert_eq!(
        fixture.jobs.exchange(OWNER, &read, old, NOW, None),
        Err(Error::Denied)
    );
    assert!(matches!(
        fixture.jobs.consent(OTHER, &read, NOW),
        Err(Error::Denied)
    ));
    assert_eq!(
        fixture.jobs.authorize(OWNER, &read, NOW, None),
        Err(Error::Denied)
    );
    authorize(&mut fixture.jobs, &read, NOW, Some(Consent::Restore))?;
    assert_eq!(
        fixture.jobs.exchange(OWNER, &read, old, NOW, None),
        Err(Error::Stale)
    );
    let fresh = fixture.check(&read)?;
    assert_eq!(
        fixture.jobs.exchange(OWNER, &read, fresh, NOW, None)?,
        OUTPUT[2..7]
    );
    fixture.reopen()?;
    let state = fixture.status(Some(Consent::Restore))?;
    assert!(state.result.as_ref() == Some(&receipt));
    let all = fixture.grant(Direction::Download, &receipt.sha256, 0, receipt.bytes);
    let fresh = fixture.check(&all)?;
    assert_eq!(
        fixture.jobs.exchange(OWNER, &all, fresh, NOW, None)?,
        OUTPUT
    );
    assert!(matches!(fixture.release(), Err(Error::Conflict)));
    Ok(())
}
