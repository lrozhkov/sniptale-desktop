//! One authenticated render snapshot in the installation's private media directory.

#[cfg(windows)]
use super::windows_files::{pin_render_directory, render_file_options};
use crate::protocol::render::RenderErrorCode as Error;
#[cfg(not(windows))]
use std::fs::OpenOptions;
use std::{
    fs::{self, File, Metadata},
    io::{self, ErrorKind},
    path::{Component, Path, PathBuf},
};

mod envelope;
#[cfg(test)]
mod tests;

const SNAPSHOT: &str = "render-v1.enc";
const PENDING: &str = "render-v1.pending";
const LOCK: &str = "render-v1.lock";
const MAX_BYTES: usize = 34 * 1024 * 1024;

pub(crate) struct Store {
    root: PathBuf,
}

#[cfg(windows)]
pub(crate) struct DirectoryGuard {
    _pins: Vec<File>,
}

pub(crate) struct Record {
    pub(crate) version: String,
    pub(crate) bytes: Vec<u8>,
}

impl Store {
    pub(crate) fn new(root: PathBuf) -> Self {
        Self { root }
    }

    #[cfg(windows)]
    pub(crate) fn pin_directory(&self) -> Result<DirectoryGuard, Error> {
        let pins = self.directory(true)?.ok_or(Error::Failed)?;
        Ok(DirectoryGuard { _pins: pins })
    }

    pub(crate) fn load(&self) -> Result<Option<Record>, Error> {
        let Some(_pins) = self.directory(false)? else {
            return Ok(None);
        };
        let lock = self.root.join(LOCK);
        if !regular_file(&lock)? {
            if !regular_file(&self.root.join(SNAPSHOT))? {
                return Ok(None);
            }
            // The first writer may have committed between the two probes.
            if !regular_file(&lock)? {
                return Err(Error::Integrity);
            }
        }
        let _reader = acquire(&lock, false)?;
        self.read_locked()
    }

    pub(crate) fn save(&self, expected: Option<&str>, bytes: &[u8]) -> Result<String, Error> {
        if bytes.len() > MAX_BYTES {
            return Err(Error::Quota);
        }
        let _pins = self.directory(true)?.ok_or(Error::Failed)?;
        let lock = self.root.join(LOCK);
        regular_file(&lock)?;
        let _writer = acquire(&lock, true)?;
        let current = self.read_locked()?.map(|record| record.version);
        if expected != current.as_deref() {
            return Err(Error::Stale);
        }
        self.replace(|file| envelope::write(file, bytes))
    }

    // Keep Windows directories open without delete sharing until the operation finishes.
    fn directory(&self, create: bool) -> Result<Option<Vec<File>>, Error> {
        if !self.root.is_absolute()
            || self
                .root
                .components()
                .any(|part| part == Component::ParentDir)
        {
            return Err(Error::Denied);
        }
        let ancestors: Vec<_> = self.root.ancestors().collect();
        #[cfg(windows)]
        let mut pins = Vec::with_capacity(ancestors.len());
        #[cfg(not(windows))]
        let pins = Vec::new();
        for path in ancestors.into_iter().rev() {
            let entry = match metadata(path)? {
                Some(entry) => entry,
                None if !create => return Ok(None),
                None => {
                    match fs::create_dir(path) {
                        Ok(()) => (),
                        Err(error) if error.kind() == ErrorKind::AlreadyExists => (),
                        Err(error) => return Err(io_error(&error)),
                    }
                    metadata(path)?.ok_or(Error::Denied)?
                }
            };
            if !entry.is_dir() {
                return Err(Error::Denied);
            }
            #[cfg(windows)]
            pins.push(pin_render_directory(path).map_err(|error| io_error(&error))?);
        }
        Ok(Some(pins))
    }

    fn read_locked(&self) -> Result<Option<Record>, Error> {
        let path = self.root.join(SNAPSHOT);
        if !regular_file(&path)? {
            return Ok(None);
        }
        let file = render_file_options()
            .read(true)
            .open(path)
            .map_err(|error| io_error(&error))?;
        let size = checked_file(&file)?.len();
        envelope::read(file, size).map(Some)
    }

    // The writer lock covers the comparison, orphan cleanup and atomic replacement.
    fn replace(
        &self,
        write: impl FnOnce(&mut File) -> Result<String, Error>,
    ) -> Result<String, Error> {
        let pending = self.root.join(PENDING);
        if regular_file(&pending)? {
            fs::remove_file(&pending).map_err(|error| io_error(&error))?;
        }
        let mut file = render_file_options()
            .write(true)
            .create_new(true)
            .open(&pending)
            .map_err(|error| io_error(&error))?;
        let result = write(&mut file).and_then(|version| {
            file.sync_all().map_err(|error| io_error(&error))?;
            Ok(version)
        });
        drop(file);
        let published = result.and_then(|version| {
            let path = self.root.join(SNAPSHOT);
            regular_file(&path)?;
            if !regular_file(&pending)? {
                return Err(Error::Integrity);
            }
            fs::rename(&pending, path).map_err(|error| io_error(&error))?;
            Ok(version)
        });
        if published.is_err() && regular_file(&pending)? {
            fs::remove_file(&pending).map_err(|error| io_error(&error))?;
        }
        let version = published?;
        #[cfg(not(windows))]
        File::open(&self.root)
            .and_then(|directory| directory.sync_all())
            .map_err(|error| io_error(&error))?;
        Ok(version)
    }
}

#[cfg(not(windows))]
fn render_file_options() -> OpenOptions {
    OpenOptions::new()
}

fn acquire(path: &Path, write: bool) -> Result<File, Error> {
    let lock = render_file_options()
        .read(true)
        .write(write)
        .create(write)
        .truncate(false)
        .open(path)
        .map_err(|error| io_error(&error))?;
    if checked_file(&lock)?.len() != 0 {
        return Err(Error::Integrity);
    }
    if write {
        lock.try_lock()
    } else {
        lock.try_lock_shared()
    }
    .map_err(|error| match error {
        fs::TryLockError::WouldBlock => Error::Busy,
        fs::TryLockError::Error(error) => io_error(&error),
    })?;
    Ok(lock)
}

fn regular_file(path: &Path) -> Result<bool, Error> {
    match metadata(path)? {
        Some(entry) if entry.is_file() => Ok(true),
        Some(_) => Err(Error::Denied),
        None => Ok(false),
    }
}

fn metadata(path: &Path) -> Result<Option<Metadata>, Error> {
    match fs::symlink_metadata(path) {
        Ok(entry) => reject_link(entry).map(Some),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io_error(&error)),
    }
}

fn checked_file(file: &File) -> Result<Metadata, Error> {
    let entry = reject_link(file.metadata().map_err(|error| io_error(&error))?)?;
    if !entry.is_file() {
        return Err(Error::Denied);
    }
    Ok(entry)
}

fn reject_link(entry: Metadata) -> Result<Metadata, Error> {
    if entry.is_symlink() {
        return Err(Error::Denied);
    }
    #[cfg(windows)]
    if super::windows_files::is_reparse_point(&entry) {
        return Err(Error::Denied);
    }
    Ok(entry)
}

fn io_error(error: &io::Error) -> Error {
    match error.kind() {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => Error::Quota,
        ErrorKind::UnexpectedEof => Error::Integrity,
        ErrorKind::PermissionDenied => Error::Denied,
        _ => Error::Failed,
    }
}
