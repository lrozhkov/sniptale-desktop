//! An encoder completion is recoverable before the first protected copy is made.
//! Only the explicit save command can publish recovered files.
use super::{
    Error, LocalSet, RecordingTransferStore, directory, invalid,
    track::{LocalTrack, MAX_META, descriptor},
};
use crate::{
    protocol::RECORDING_MAX_TOTAL_BYTES,
    recording::source_set::Member,
    transfer::{hashing::Sha256Accumulator, protected_file::open_media_input},
};
use std::{
    fs::{self, File},
    io::Read,
};

pub(super) fn journal(member: Member) -> String {
    format!("{}.sealing", member.key.text())
}

pub(super) fn fingerprint(file: &mut File) -> Result<(u64, String), Error> {
    let bytes = file.metadata().map_err(|_| invalid())?.len();
    if !(1..=RECORDING_MAX_TOTAL_BYTES).contains(&bytes) {
        return Err(invalid());
    }
    let mut sha = Sha256Accumulator::new();
    let mut buffer = vec![0; 128 * 1024];
    let mut input = file.take(bytes + 1);
    let mut read = 0u64;
    loop {
        let n = input.read(&mut buffer).map_err(|_| invalid())?;
        if n == 0 {
            break;
        }
        sha.update(&buffer[..n]);
        read += n as u64;
    }
    if read != bytes {
        return Err(invalid());
    }
    Ok((bytes, sha.finalize_hex()))
}

impl LocalSet {
    fn check_input(track: &LocalTrack, file: &mut File) -> Result<(), Error> {
        let (bytes, hash) = fingerprint(file)?;
        if track.facts()? != (bytes, hash.as_str()) {
            return Err(invalid());
        }
        Ok(())
    }

    pub(in crate::recording) fn commit_staged(&self, member: Member) -> Result<(), Error> {
        self.check(member)?;
        let name = descriptor(member);
        if self.dir.exists(&name)? {
            return Err(invalid());
        }
        let mut track: LocalTrack = self.dir.read(&journal(member), MAX_META as u64)?;
        track.validate(self, member, false)?;
        let mut file = open_media_input(&self.dir.raw(member.key)).map_err(|_| invalid())?;
        let path = self.path(member);
        if path.try_exists().map_err(|_| invalid())? {
            // The previous writer stopped before committing the key. Its copy is
            // unusable. Replace it only with the exact source of this generation.
            Self::check_input(&track, &mut file)?;
            let previous = open_media_input(&path).map_err(|_| invalid())?;
            drop(previous);
            fs::remove_file(&path).map_err(|_| invalid())?;
        }
        let (info, wrapped) = super::super::protection::protect_member(&mut file, &path)?;
        let commit = || {
            if track.facts()? != (info.plaintext_bytes, info.plaintext_sha256.as_str()) {
                return Err(invalid());
            }
            self.check(member)?;
            self.dir.remove_if_present(&format!("{name}.partial"))?;
            track.record.media_protection = Some(wrapped);
            track.validate(self, member, true)?;
            self.dir.write(&name, &track, MAX_META)
        };
        if let Err(error) = commit() {
            let _ = fs::remove_file(&path);
            return Err(error);
        }
        drop(file);
        // Keep the journal until the raw copy is gone. On a cleanup failure
        // the protected, committed track is still readable.
        if self.dir.remove_raw(member.key).is_ok() {
            let _ = self.dir.remove_if_present(&journal(member));
        }
        Ok(())
    }

    pub(super) fn clear_staging(&self, track: &LocalTrack) -> Result<(), Error> {
        let key = track.member.key;
        let path = self.dir.raw(key);
        if path.try_exists().map_err(|_| invalid())? {
            let mut input = open_media_input(&path).map_err(|_| invalid())?;
            Self::check_input(track, &mut input)?;
            drop(input);
            self.dir.remove_raw(key)?;
        }
        self.dir.remove_if_present(&journal(track.member))
    }

    fn maintain_member(&self, member: Member, expired: bool) -> Result<(), Error> {
        let staged = journal(member);
        if self.dir.exists(&descriptor(member))? {
            if self.dir.exists(&staged)? {
                let track = self.track(member)?;
                let _reader = self.reader(&track)?;
                self.clear_staging(&track)?;
            }
        } else if self.dir.exists(&staged)? {
            self.commit_staged(member)?;
        } else if expired && !self.dir.exists(&format!("{staged}.partial"))? {
            self.dir.remove_raw(member.key)?;
        }
        Ok(())
    }

    pub(super) fn recover_members(&self, expired: bool) {
        for &member in self.members() {
            // A missing camera file must not block a completed window.
            let _ = self.maintain_member(member, expired);
        }
    }
}

impl RecordingTransferStore {
    pub(in crate::recording::transfer_store) fn maintain_sets(&self, now_ms: u64) {
        let Ok(keys) = directory::candidates(self.disk.root()) else {
            return;
        };
        for key in keys {
            if let Ok(set) = self.set_for(key) {
                let expired =
                    now_ms.saturating_sub(set.plan.created_ms) >= self.config.writing_expiry;
                set.recover_members(expired);
                if set.plan.ask {
                    set.release_confirmed();
                    if expired {
                        set.retire_delivery();
                    }
                }
                if expired {
                    set.dir.retire_if_empty();
                }
            }
        }
    }
}
