use super::{Error, LOCK, MAX_BYTES, PENDING, Record, SNAPSHOT, Store, acquire, io_error};
use std::{fs, io::Write as _, sync::Barrier, thread};

fn fixture() -> Result<(tempfile::TempDir, Store), Error> {
    let root = tempfile::tempdir().map_err(|error| io_error(&error))?;
    let store = Store::new(root.path().join("render"));
    Ok((root, store))
}

fn committed(store: &Store) -> Result<Record, Error> {
    store.load()?.ok_or(Error::Missing)
}

#[test]
fn parallel_writers_have_one_winner() -> Result<(), Error> {
    let (_root, store) = fixture()?;
    let expected = store.save(None, b"before startup")?;
    let start = Barrier::new(2);
    let write = |bytes: &[u8]| {
        let reopened = Store::new(store.root.clone());
        start.wait();
        reopened.save(Some(&expected), bytes)
    };
    let (a, b) = thread::scope(|scope| {
        let a = scope.spawn(|| write(b"recovered"));
        let b = write(b"resumed");
        (a.join(), b)
    });
    let current = committed(&store)?;
    let (winner, value) = match (a.map_err(|_| Error::Failed)?, b) {
        (Ok(version), Err(Error::Busy | Error::Stale)) => (version, b"recovered".as_slice()),
        (Err(Error::Busy | Error::Stale), Ok(version)) => (version, b"resumed".as_slice()),
        _ => return Err(Error::Conflict),
    };
    assert_eq!(current.version, winner);
    assert_eq!(current.bytes, value);
    Ok(())
}

#[test]
fn stale_update_after_replacement_fails() -> Result<(), Error> {
    let (_root, store) = fixture()?;
    let original = store.save(None, b"running")?;
    let deleted = store.save(Some(&original), b"cancelled")?;
    assert_eq!(store.save(Some(&original), b"late"), Err(Error::Stale));
    let restored = store.save(Some(&deleted), b"recovered")?;
    for stale in [None, Some(original.as_str()), Some(deleted.as_str())] {
        assert_eq!(store.save(stale, b"late"), Err(Error::Stale));
    }
    let record = committed(&Store::new(store.root.clone()))?;
    assert_eq!(record.version, restored);
    assert_eq!(record.bytes, b"recovered");
    Ok(())
}

#[test]
fn recreated_identity_has_new_version() -> Result<(), Error> {
    let (_root, store) = fixture()?;
    let first = store.save(None, b"job A")?;
    let path = store.root.join(SNAPSHOT);
    let previous = fs::read(&path).map_err(|error| io_error(&error))?;
    let retired = store.save(Some(&first), b"tombstone")?;
    let second = store.save(Some(&retired), b"job A")?;
    assert_ne!(first, second);
    assert_ne!(previous, fs::read(path).map_err(|error| io_error(&error))?);
    assert_eq!(store.save(Some(&first), b"late"), Err(Error::Stale));
    assert_eq!(committed(&store)?.version, second);
    Ok(())
}

#[test]
fn retry_preserves_last_commit() -> Result<(), Error> {
    let (_root, store) = fixture()?;
    let initial = store.save(None, b"acknowledged prefix")?;
    let lock = acquire(&store.root.join(LOCK), true)?;
    assert!(matches!(store.load(), Err(Error::Busy)));
    assert_eq!(store.save(Some(&initial), b"next"), Err(Error::Busy));
    let failed = store.replace(|file| {
        file.write_all(b"partial ciphertext")
            .map_err(|error| io_error(&error))?;
        Err(Error::Quota)
    });
    assert_eq!(failed, Err(Error::Quota));
    drop(lock);
    let pending = store.root.join(PENDING);
    assert!(!pending.exists());
    fs::write(&pending, b"interrupted ciphertext").map_err(|error| io_error(&error))?;
    assert_eq!(committed(&store)?.bytes, b"acknowledged prefix");
    assert_eq!(committed(&store)?.version, initial);
    assert!(pending.is_file());
    let retry = store.save(Some(&initial), b"next")?;
    assert_eq!(committed(&store)?.version, retry);
    assert!(!pending.exists());
    Ok(())
}

#[test]
fn tampering_cannot_be_loaded_or_overwritten() -> Result<(), Error> {
    let (_root, store) = fixture()?;
    assert!(store.load()?.is_none());
    assert!(!store.root.exists());
    let secret = b"private sample frame and document metadata";
    let version = store.save(None, secret)?;
    let path = store.root.join(SNAPSHOT);
    let sealed = fs::read(&path).map_err(|error| io_error(&error))?;
    assert!(!sealed.windows(secret.len()).any(|part| part == secret));
    let nonce = 2 + usize::from(u16::from_le_bytes([sealed[0], sealed[1]]));
    for index in [0, 2, nonce, nonce + 24, sealed.len() - 1] {
        let mut damaged = sealed.clone();
        damaged[index] ^= 1;
        fs::write(&path, &damaged).map_err(|error| io_error(&error))?;
        assert!(matches!(store.load(), Err(Error::Integrity)));
        assert_eq!(store.save(Some(&version), b"new"), Err(Error::Integrity));
        assert_eq!(store.save(None, b"new"), Err(Error::Integrity));
        assert_eq!(fs::read(&path).map_err(|error| io_error(&error))?, damaged);
    }
    for length in [0, 1, 2, nonce, sealed.len() - 1] {
        fs::write(&path, &sealed[..length]).map_err(|error| io_error(&error))?;
        assert!(matches!(store.load(), Err(Error::Integrity)));
    }
    fs::write(&path, &sealed).map_err(|error| io_error(&error))?;
    assert_eq!(committed(&store)?.bytes, secret);
    fs::remove_file(store.root.join(LOCK)).map_err(|error| io_error(&error))?;
    assert!(matches!(store.load(), Err(Error::Integrity)));
    assert!(!store.root.join(LOCK).exists());
    Ok(())
}

#[test]
fn allocation_limits_and_path_checks_precede_publication() -> Result<(), Error> {
    let (_root, store) = fixture()?;
    let relative = Store::new("render".into());
    assert!(matches!(relative.load(), Err(Error::Denied)));
    let version = store.save(None, b"committed")?;
    assert_eq!(
        store.save(Some(&version), &vec![0; MAX_BYTES + 1]),
        Err(Error::Quota)
    );
    let pending = store.root.join(PENDING);
    fs::create_dir(&pending).map_err(|error| io_error(&error))?;
    assert_eq!(store.save(Some(&version), b"new"), Err(Error::Denied));
    assert_eq!(committed(&store)?.version, version);
    fs::File::create(store.root.join(SNAPSHOT))
        .and_then(|file| file.set_len(35 * 1024 * 1024))
        .map_err(|error| io_error(&error))?;
    assert!(matches!(store.load(), Err(Error::Quota)));
    assert_eq!(store.save(None, b"new"), Err(Error::Quota));
    Ok(())
}

#[cfg(unix)]
#[test]
fn links_in_private_paths_cannot_redirect_reads_or_writes() -> Result<(), Error> {
    use std::os::unix::fs::symlink;
    let (root, store) = fixture()?;
    let version = store.save(None, b"committed")?;
    let alias = root.path().join("alias");
    symlink(&store.root, &alias).map_err(|error| io_error(&error))?;
    let linked = Store::new(alias.join("nested"));
    assert!(matches!(linked.load(), Err(Error::Denied)));
    assert_eq!(linked.save(None, b"bad"), Err(Error::Denied));
    let outside = root.path().join("outside");
    fs::write(&outside, b"untouched").map_err(|error| io_error(&error))?;
    for name in [PENDING, SNAPSHOT, LOCK] {
        let path = store.root.join(name);
        if name != PENDING {
            fs::remove_file(&path).map_err(|error| io_error(&error))?;
        }
        symlink(&outside, &path).map_err(|error| io_error(&error))?;
        assert_eq!(store.save(Some(&version), b"bad"), Err(Error::Denied));
        if name != PENDING {
            assert!(matches!(store.load(), Err(Error::Denied)));
        }
        assert_eq!(
            fs::read(&outside).map_err(|error| io_error(&error))?,
            b"untouched"
        );
        fs::remove_file(path).map_err(|error| io_error(&error))?;
    }
    Ok(())
}

#[cfg(windows)]
#[test]
fn directory_pins_prevent_renaming_during_a_transaction() -> Result<(), Error> {
    let (root, store) = fixture()?;
    let version = store.save(None, b"committed")?;
    let relocated = root.path().join("relocated");
    let pins = store.pin_directory()?;
    assert!(fs::rename(&store.root, &relocated).is_err());
    drop(pins);
    fs::rename(&store.root, &relocated).map_err(|error| io_error(&error))?;
    assert_eq!(committed(&Store::new(relocated))?.version, version);
    Ok(())
}

#[test]
fn damaged_lock_refuses_both_access_modes_until_repaired() -> Result<(), Error> {
    let (_root, store) = fixture()?;
    fs::write(&store.root, b"other data").map_err(|error| io_error(&error))?;
    assert!(matches!(store.load(), Err(Error::Denied)));
    assert_eq!(store.save(None, b"job"), Err(Error::Denied));
    assert_eq!(
        fs::read(&store.root).map_err(|error| io_error(&error))?,
        b"other data"
    );
    fs::remove_file(&store.root).map_err(|error| io_error(&error))?;
    fs::create_dir(&store.root).map_err(|error| io_error(&error))?;
    assert!(store.load()?.is_none());
    let saved = store.save(None, b"before")?;
    let lock = store.root.join(LOCK);
    fs::write(&lock, b"unexpected").map_err(|error| io_error(&error))?;
    assert!(matches!(store.load(), Err(Error::Integrity)));
    assert_eq!(store.save(Some(&saved), b"after"), Err(Error::Integrity));
    fs::write(&lock, []).map_err(|error| io_error(&error))?;
    let restored = committed(&store)?;
    assert_eq!(restored.version, saved);
    assert_eq!(restored.bytes, b"before");
    store.save(Some(&saved), b"after")?;
    assert_eq!(committed(&store)?.bytes, b"after");
    Ok(())
}
