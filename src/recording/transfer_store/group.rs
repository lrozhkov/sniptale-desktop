//! Manual sets live below their own directory. A single-recording scan cannot
//! expose a member to a previous client, even when it knows the recording ID.

mod assignment;
mod delivery;
mod directory;
mod history;
mod manifest;
mod state;
pub(crate) use assignment::{SetChoice, SetReview, SetStage};
pub(crate) use delivery::SetOffer;
mod recovery;
mod track;

use super::{RecordingTransferStore, RecordingTransferStoreError as Error};
use crate::{
    protocol::OperationAuthority,
    recording::{
        RecordingStartRequest,
        source_set::{MAX_SOURCES, Member, SourceKey, SourceRole},
        temp_media::TempStoreError,
    },
};
use directory::Directory;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const fn invalid() -> Error {
    Error::InvalidState(TempStoreError::InvalidTransition)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SetToken {
    primary: SourceKey,
    generation: SourceKey,
}

impl SetToken {
    #[cfg(test)]
    pub(crate) fn fixture() -> Option<Self> {
        Some(Self {
            primary: SourceKey::parse("01010101010101010101010101010101")?,
            generation: SourceKey::parse("02020202020202020202020202020202")?,
        })
    }

    pub(crate) fn from_parts(primary: &str, generation: &str) -> Option<Self> {
        Some(Self {
            primary: SourceKey::parse(primary)?,
            generation: SourceKey::parse(generation)?,
        })
    }
    pub(crate) fn generation(self) -> String {
        self.generation.text()
    }

    pub(crate) const fn primary(self) -> SourceKey {
        self.primary
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Plan {
    version: u8,
    token: SetToken,
    members: Vec<Member>,
    created_ms: u64,
    profile_revision: String,
    sound: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    ask: bool,
    destination: [u8; 32],
}

impl Plan {
    fn valid(&self, key: SourceKey) -> bool {
        if self.version != 1
            || self.token.primary != key
            || !(2..=MAX_SOURCES).contains(&self.members.len())
            || self.members[0].key != key
            || self.members[0].role == SourceRole::Camera
            || self.profile_revision.is_empty()
            || self.profile_revision.len() > 128
            || !self.profile_revision.bytes().all(|b| b.is_ascii_digit())
        {
            return false;
        }
        let mut cameras = false;
        for (i, item) in self.members.iter().enumerate().skip(1) {
            if self.members[..i].iter().any(|seen| seen.key == item.key) {
                return false;
            }
            match item.role {
                SourceRole::Camera => cameras = true,
                SourceRole::Window if !cameras && self.members[0].role == SourceRole::Window => {}
                _ => return false,
            }
        }
        true
    }
    fn authority(&self) -> OperationAuthority {
        OperationAuthority::Manual {
            profile_revision: self.profile_revision.clone(),
        }
    }
}

pub(crate) struct LocalSet {
    dir: Directory,
    plan: Plan,
    disk: crate::recording::temp_media::TempMediaDiskStore,
}

pub(crate) struct ActiveSet(LocalSet);

impl std::fmt::Debug for ActiveSet {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("ActiveSet(..)")
    }
}

impl RecordingTransferStore {
    pub(crate) fn start_set(&self, request: &RecordingStartRequest) -> Result<ActiveSet, Error> {
        let set = request
            .set
            .as_ref()
            .filter(|set| set.valid_for(request))
            .ok_or_else(invalid)?;
        let OperationAuthority::Manual { profile_revision } = &request.authority else {
            return Err(invalid());
        };
        let primary = set.primary().key;
        let plan = Plan {
            version: 1,
            token: SetToken {
                primary,
                generation: SourceKey::fresh().ok_or(Error::Protection)?,
            },
            members: set.members().collect(),
            created_ms: request.requested_at_epoch_ms,
            profile_revision: profile_revision.clone(),
            sound: request.audio_levels.is_some(),
            ask: set.ask,
            destination: set.destination().ok_or_else(invalid)?,
        };
        if !plan.valid(primary) {
            return Err(invalid());
        }
        let dir = Directory::acquire(self.disk.root(), primary, true)?;
        dir.write("plan", &plan, 4096)?;
        Ok(ActiveSet(LocalSet {
            dir,
            plan,
            disk: self.disk.clone(),
        }))
    }

    fn set_for(&self, key: SourceKey) -> Result<LocalSet, Error> {
        let dir = Directory::acquire(self.disk.root(), key, false)?;
        self.load_set(key, dir)
    }

    fn load_set(&self, key: SourceKey, dir: Directory) -> Result<LocalSet, Error> {
        let plan: Plan = dir.read("plan", 4096)?;
        if !plan.valid(key) {
            return Err(invalid());
        }
        Ok(LocalSet {
            dir,
            plan,
            disk: self.disk.clone(),
        })
    }

    pub(crate) fn pending_sets(&self) -> Result<Vec<SetToken>, Error> {
        let keys = directory::candidates(self.disk.root())?;
        let mut pending = Vec::new();
        for key in keys {
            // A writer, another recovery, or one damaged directory must not
            // block access to the other completed recordings.
            if let Ok(set) = self.set_for(key) {
                set.recover_members(false);
                if set.has_pending() {
                    pending.push((set.plan.created_ms, set.token()));
                }
            }
        }
        pending.sort_unstable_by_key(|item| item.0);
        Ok(pending.into_iter().map(|(_, token)| token).collect())
    }

    pub(crate) fn open_set(&self, token: SetToken) -> Result<LocalSet, Error> {
        let set = self.set_for(token.primary)?;
        if set.token() != token {
            return Err(invalid());
        }
        Ok(set)
    }

    pub(crate) fn read_set(&self, token: SetToken) -> Result<SetReader, Error> {
        let dir = Directory::read_existing(self.disk.root(), token.primary)?;
        let set = self.load_set(token.primary, dir)?;
        if set.token() != token {
            return Err(invalid());
        }
        Ok(SetReader(set))
    }
}

/// Concurrent deliveries can inspect the same plan. No plan, assignment,
/// video receipt or cleanup mutation is available through this guard.
pub(crate) struct SetReader(LocalSet);

impl ActiveSet {
    pub(crate) fn paths(&self) -> (PathBuf, Vec<PathBuf>) {
        let dir = &self.0.dir;
        let first = dir.raw(self.0.token().primary);
        let rest = self
            .0
            .plan
            .members
            .iter()
            .skip(1)
            .map(|item| dir.raw(item.key))
            .collect();
        (first, rest)
    }

    /// Four 80 Mbps video streams produce about 20 MB per 500 ms tick.
    /// Leave three ticks plus movie metadata for a clean stop. Encoder writes
    /// can be buffered, so the transfer owner still checks finalized sizes.
    pub(crate) fn at_budget(&self) -> bool {
        const SOFT_STOP: u64 = crate::protocol::RECORDING_MAX_TOTAL_BYTES - 64 * 1024 * 1024;
        let mut bytes = 0u64;
        for member in self.0.members() {
            let path = self.0.dir.raw(member.key);
            if let Ok(meta) = path.symlink_metadata() {
                bytes = bytes.saturating_add(meta.len());
            }
        }
        bytes >= SOFT_STOP
    }

    /// The caller stopped and joined all workers. No sealed track can be cancelled.
    pub(crate) fn cancel(self) -> Result<(), Error> {
        let mut result = Ok(());
        for item in self.0.members() {
            if let Err(error) = self.0.dir.remove_raw(item.key) {
                result = Err(error);
            }
        }
        result
    }

    pub(crate) fn finish(self) -> LocalSet {
        self.0
    }
}

impl LocalSet {
    pub(crate) const fn destination(&self) -> [u8; 32] {
        self.plan.destination
    }
    pub(crate) const fn token(&self) -> SetToken {
        self.plan.token
    }
    pub(crate) fn members(&self) -> &[Member] {
        &self.plan.members
    }

    fn check(&self, member: Member) -> Result<(), Error> {
        if self.plan.members.contains(&member) && self.dir.read::<Plan>("plan", 4096)? == self.plan
        {
            Ok(())
        } else {
            Err(invalid())
        }
    }

    fn has_pending(&self) -> bool {
        self.members().iter().any(|item| {
            self.track(*item)
                .is_ok_and(|track| matches!(self.published(&track), Ok(false)))
        })
    }
}
