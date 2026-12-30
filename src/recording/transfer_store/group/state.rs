//! The set owner lock serializes publication, recipient choice, refusal and receipts.
use super::{Error, LocalSet, SetToken, SourceKey, invalid, track::LocalTrack};
use crate::{
    protocol::recording_set::{Identity, Manifest, Receipt},
    transfer::{browser_delivery::valid_target_id, hashing::sha256_hex},
};
use serde::{Deserialize, Serialize};

const CHOICE: &str = "delivery";
const MAX_CHOICE: usize = 1024 * 1024;

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Saved {
    token: SetToken,
    key: SourceKey,
    bytes: u64,
    sha256: String,
}

impl Saved {
    fn from_track(set: &LocalSet, track: &LocalTrack) -> Result<Self, Error> {
        let (bytes, digest) = track.facts()?;
        Ok(Self {
            token: set.token(),
            key: track.member.key,
            bytes,
            sha256: digest.to_owned(),
        })
    }
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Grant {
    pub(super) target: String,
    pub(super) identity: Identity,
    pub(super) manifest: Manifest,
}

impl Grant {
    pub(super) fn validate(&self, set: &LocalSet) -> Result<(), Error> {
        let text = self.manifest.encode().ok_or_else(invalid)?;
        if !valid_target_id(&self.target)
            || !self.identity.valid(false)
            || self.identity.delivery_id != self.manifest.delivery_id
            || self.identity.manifest_sha256 != sha256_hex(text.as_bytes())
            || self.manifest.primary_key != set.token().primary().text()
            || self.manifest.members.len() != set.members().len()
            || self
                .manifest
                .members
                .iter()
                .zip(set.members())
                .any(|(m, owner)| m.key != owner.key.text())
        {
            return Err(invalid());
        }
        Ok(())
    }
    pub(super) fn live(&self, set: &LocalSet) -> Result<(), Error> {
        let id = SourceKey::parse(&self.identity.delivery_id).ok_or_else(invalid)?;
        if self.manifest != set.manifest(id, self.manifest.open_editor)? {
            return Err(invalid());
        }
        Ok(())
    }
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Record {
    version: u8,
    token: SetToken,
    decision: Decision,
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "state", deny_unknown_fields, rename_all = "camelCase")]
pub(super) enum Decision {
    Local,
    Assigned { grant: Grant },
    Rejected { grant: Grant },
    Withdrawn { grant: Grant },
    Received { grant: Grant, receipt: Receipt },
}

impl Decision {
    fn validate(&self, set: &LocalSet) -> Result<(), Error> {
        match self {
            Self::Local => Ok(()),
            Self::Assigned { grant } | Self::Rejected { grant } | Self::Withdrawn { grant } => {
                grant.validate(set)
            }
            Self::Received { grant, receipt } => {
                grant.validate(set)?;
                if grant.identity.accept_id.is_some() && receipt.matches(&grant.manifest) {
                    Ok(())
                } else {
                    Err(invalid())
                }
            }
        }
    }
}
impl LocalSet {
    pub(crate) fn published(&self, track: &LocalTrack) -> Result<bool, Error> {
        let path = format!("{}.saved", track.member.key.text());
        if !self.plan.ask || !self.dir.exists(&path)? {
            return Ok(false);
        }
        let saved: Saved = self.dir.read(&path, 1024)?;
        if saved != Saved::from_track(self, track)? {
            return Err(invalid());
        }
        Ok(true)
    }
    pub(super) fn save_receipt(&self, track: &LocalTrack) -> Result<(), Error> {
        if self.published(track)? {
            return Ok(());
        }
        self.dir.write(
            &format!("{}.saved", track.member.key.text()),
            &Saved::from_track(self, track)?,
            1024,
        )
    }
    pub(super) fn decision(&self) -> Result<Option<Decision>, Error> {
        self.check(self.plan.members[0])?;
        if !self.plan.ask {
            return Err(invalid());
        }
        if !self.dir.exists(CHOICE)? {
            return Ok(None);
        }
        let record: Record = self.dir.read(CHOICE, MAX_CHOICE as u64)?;
        if record.version != 1 || record.token != self.token() {
            return Err(invalid());
        }
        record.decision.validate(self)?;
        Ok(Some(record.decision))
    }

    pub(super) fn retire_delivery(&self) {
        let Ok(Some(state)) = self.decision() else {
            return;
        };
        match &state {
            Decision::Local => {}
            Decision::Received { grant, .. } if !self.pending_history(grant) => {}
            _ => return,
        }
        for member in self.members() {
            let name = super::track::descriptor(*member);
            if !matches!(self.dir.exists(&name), Ok(false))
                || !matches!(self.path(*member).try_exists(), Ok(false))
            {
                return;
            }
        }
        for member in self.members() {
            if self
                .dir
                .remove_if_present(&format!("{}.saved", member.key.text()))
                .is_err()
            {
                return;
            }
        }
        let _ = self.dir.remove_if_present(CHOICE);
    }

    pub(super) fn decide(
        &self,
        previous: Option<&Decision>,
        decision: Decision,
    ) -> Result<(), Error> {
        if self.decision()?.as_ref() != previous {
            return Err(invalid());
        }
        decision.validate(self)?;
        let record = Record {
            version: 1,
            token: self.token(),
            decision,
        };
        self.dir.replace(CHOICE, &record, MAX_CHOICE)
    }
}
