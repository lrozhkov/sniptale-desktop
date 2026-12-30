//! One protected set has one owner. A failed open cannot recreate its directory.
use serde::{Serialize, de::DeserializeOwned};
use std::{
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
};

use crate::{
    recording::source_set::SourceKey,
    transfer::protected_file::{open_media_input, pin_media_directory},
};

use super::{Error, invalid};

pub(super) struct Directory {
    path: PathBuf,
    parents: Vec<File>,
    lock: File,
}

fn io(_: std::io::Error) -> Error {
    Error::Disk(crate::recording::temp_media::TempStoreDiskError::Io)
}

fn pin_root(root: &Path, create: bool) -> Result<(Vec<File>, PathBuf), Error> {
    let mut pins = vec![pin_media_directory(root).map_err(io)?];
    let sets = root.join("groups");
    if create
        && let Err(error) = fs::create_dir(&sets)
        && error.kind() != ErrorKind::AlreadyExists
    {
        return Err(io(error));
    }
    pins.push(pin_media_directory(&sets).map_err(io)?);
    Ok((pins, sets))
}

pub(super) fn candidates(root: &Path) -> Result<Vec<SourceKey>, Error> {
    if !root.join("groups").try_exists().map_err(io)? {
        return Ok(Vec::new());
    }
    let (_pins, sets) = pin_root(root, false)?;
    Ok(fs::read_dir(sets)
        .map_err(io)?
        .filter_map(Result::ok)
        .filter_map(|entry| SourceKey::parse(entry.file_name().to_str()?))
        .collect())
}

impl Directory {
    pub(super) fn acquire(root: &Path, id: SourceKey, create: bool) -> Result<Self, Error> {
        Self::open(root, id, create, File::try_lock)
    }

    pub(super) fn read_existing(root: &Path, id: SourceKey) -> Result<Self, Error> {
        Self::open(root, id, false, File::try_lock_shared)
    }

    fn open(
        root: &Path,
        id: SourceKey,
        create: bool,
        acquire: fn(&File) -> Result<(), fs::TryLockError>,
    ) -> Result<Self, Error> {
        let (mut pins, sets) = pin_root(root, create)?;
        let path = sets.join(id.text());
        if create {
            fs::create_dir(&path).map_err(io)?;
        }
        pins.push(pin_media_directory(&path).map_err(io)?);
        let lock_path = path.join("owner.lock");
        let lock = if create {
            File::create_new(lock_path)
        } else {
            open_media_input(&lock_path)
        }
        .map_err(io)?;
        acquire(&lock).map_err(|_| invalid())?;
        let inputs = path.join("encoding");
        if create {
            fs::create_dir(&inputs).map_err(io)?;
        }
        pins.push(pin_media_directory(&inputs).map_err(io)?);
        Ok(Self {
            path,
            parents: pins,
            lock,
        })
    }

    pub(super) fn root(&self) -> &Path {
        &self.path
    }

    pub(super) fn raw(&self, key: SourceKey) -> PathBuf {
        self.path
            .join("encoding")
            .join(format!("{}.mp4", key.recording()))
    }

    pub(super) fn exists(&self, name: &str) -> Result<bool, Error> {
        match fs::symlink_metadata(self.path.join(name)) {
            Ok(meta) if meta.is_file() => Ok(true),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
            _ => Err(invalid()),
        }
    }

    pub(super) fn remove_if_present(&self, name: &str) -> Result<(), Error> {
        if self.exists(name)? {
            fs::remove_file(self.path.join(name)).map_err(io)?;
        }
        Ok(())
    }

    pub(super) fn write<T: Serialize>(
        &self,
        name: &str,
        value: &T,
        max: usize,
    ) -> Result<(), Error> {
        if self.exists(name)? {
            return Err(invalid());
        }
        self.replace(name, value, max)
    }

    /// The caller holds owner.lock and must verify the old record before replacement.
    pub(super) fn replace<T: Serialize>(
        &self,
        name: &str,
        value: &T,
        max: usize,
    ) -> Result<(), Error> {
        let bytes = serde_json::to_vec(value).map_err(|_| invalid())?;
        if bytes.len() > max {
            return Err(invalid());
        }
        let target = self.path.join(name);
        // A crash cannot block another attempt by leaving a partially written decision.
        let pending = if name == "delivery"
            || Path::new(name)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("saved"))
        {
            self.path.join(format!(
                "{name}.{}.partial",
                SourceKey::fresh().ok_or(Error::Protection)?.text()
            ))
        } else {
            self.path.join(format!("{name}.partial"))
        };
        let mut file = File::create_new(&pending).map_err(io)?;
        let result = file.write_all(&bytes).and_then(|()| file.sync_all());
        drop(file);
        if let Err(error) = result.and_then(|()| fs::rename(&pending, &target)) {
            let _ = fs::remove_file(pending);
            return Err(io(error));
        }
        Ok(())
    }

    pub(super) fn read<T: DeserializeOwned>(&self, name: &str, max: u64) -> Result<T, Error> {
        let path = self.path.join(name);
        let mut bytes = Vec::new();
        open_media_input(&path)
            .map_err(io)?
            .take(max + 1)
            .read_to_end(&mut bytes)
            .map_err(io)?;
        if bytes.len() as u64 > max {
            return Err(invalid());
        }
        serde_json::from_slice(&bytes).map_err(|_| invalid())
    }

    pub(super) fn remove_raw(&self, key: SourceKey) -> Result<(), Error> {
        match fs::remove_file(self.raw(key)) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(io(error)),
        }
    }

    /// Retire the plan under the owner lock. Do not remove any unknown entry.
    pub(super) fn retire_if_empty(self) {
        let encoding = self.path.join("encoding");
        let Ok(mut inputs) = fs::read_dir(&encoding) else {
            return;
        };
        let Ok(mut contents) = fs::read_dir(&self.path) else {
            return;
        };
        if inputs.next().is_some()
            || !contents.all(|item| {
                item.is_ok_and(|entry| {
                    matches!(
                        entry.file_name().to_str(),
                        Some("encoding" | "plan" | "owner.lock")
                    )
                })
            })
        {
            return;
        }
        drop(inputs);
        drop(contents);
        if fs::remove_file(self.path.join("plan")).is_err() {
            return;
        }
        let path = self.path;
        drop(self.lock);
        let _ = fs::remove_file(path.join("owner.lock"));
        drop(self.parents);
        let _ = fs::remove_dir(encoding);
        let _ = fs::remove_dir(path);
    }
}
