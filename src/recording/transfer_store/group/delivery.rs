//! Bound reads never reopen the user's copy. One live generation owns each grant.
use super::{
    Error, LocalSet, RecordingTransferStore, SetToken, directory, invalid, state::Decision,
};
use crate::{
    protocol::recording_set::{BlockRequest, Identity, Receipt},
    transfer::{
        chunks::{EncodedChunk, MediaTransferKind},
        protected_file::open_media_input,
        protected_read::read_protected_media_chunk,
    },
};

#[derive(Clone)]
pub(crate) struct SetOffer {
    pub(crate) token: SetToken,
    pub(crate) identity: Identity,
    pub(crate) manifest_json: String,
}

impl std::fmt::Debug for SetOffer {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("SetOffer(..)")
    }
}

impl super::SetReader {
    pub(crate) fn authorizes(&self, target: &str, id: &Identity) -> bool {
        self.0.authorizes(target, id)
    }

    pub(crate) fn read_set_chunk(
        &self,
        target: &str,
        id: &Identity,
        request: &BlockRequest,
    ) -> Result<EncodedChunk, Error> {
        self.0.read_set_chunk(target, id, request)
    }
}

impl RecordingTransferStore {
    /// A busy writer leaves the previous offer pending. A removed directory or
    /// a new generation retires it, even if cleanup has already removed the choice.
    pub(crate) fn offer_active(
        &self,
        token: SetToken,
        target: &str,
        id: &Identity,
    ) -> Result<bool, Error> {
        match self.set_for(token.primary()) {
            Ok(set) => Ok(set.token() == token && set.authorizes(target, id)),
            Err(error) => {
                if directory::candidates(self.disk.root())?.contains(&token.primary()) {
                    return Err(error);
                }
                Ok(false)
            }
        }
    }

    pub(crate) fn set_offer(
        &self,
        target: &str,
        cursor: bool,
        events: bool,
    ) -> Result<Option<SetOffer>, Error> {
        for key in directory::candidates(self.disk.root())? {
            let Ok(set) = self.set_for(key) else { continue };
            if let Some(offer) = set.offer(target, cursor, events) {
                return Ok(Some(offer));
            }
        }
        Ok(None)
    }
}

impl LocalSet {
    pub(crate) fn offer(&self, target: &str, cursor: bool, events: bool) -> Option<SetOffer> {
        let grant = match self.decision().ok()?? {
            Decision::Assigned { grant } if grant.live(self).is_ok() => grant,
            Decision::Received { grant, .. } if self.pending_history(&grant) => grant,
            _ => return None,
        };
        if grant.target != target
            || (!cursor && grant.manifest.cursor.is_some())
            || (!events && grant.manifest.events.is_some())
        {
            return None;
        }
        Some(SetOffer {
            token: self.token(),
            identity: grant.identity,
            manifest_json: grant.manifest.encode()?,
        })
    }

    pub(crate) fn authorizes(&self, target: &str, id: &Identity) -> bool {
        match self.decision() {
            Ok(Some(Decision::Assigned { grant })) => {
                grant.target == target && grant.identity == *id
            }
            Ok(Some(Decision::Received { grant, .. })) => {
                grant.target == target && grant.identity == *id && self.pending_history(&grant)
            }
            _ => false,
        }
    }

    pub(crate) fn authorize_chunk(
        &self,
        target: &str,
        id: &Identity,
        request: &BlockRequest,
    ) -> Result<(), Error> {
        let previous = self.decision()?.ok_or_else(invalid)?;
        let Decision::Assigned { grant } = &previous else {
            return Err(invalid());
        };
        if grant.target != target || !id.valid(true) {
            return Err(invalid());
        }
        let mut accepted = grant.clone();
        if accepted.identity.accept_id.is_none() {
            accepted.identity.accept_id.clone_from(&id.accept_id);
        }
        if accepted.identity != *id {
            return Err(invalid());
        }
        let (index, meta) = accepted
            .manifest
            .members
            .iter()
            .enumerate()
            .find(|(_, m)| m.key == request.key && request.chunk_index < m.chunk_count)
            .ok_or_else(invalid)?;
        let member = self.members()[index];
        let track = self.track(member)?;
        if !self.published(&track)? || track.facts()? != (meta.total_bytes, meta.sha256.as_str()) {
            return Err(invalid());
        }
        let path = self.path(member);
        let _input = open_media_input(&path).map_err(|_| invalid())?;
        if grant.identity.accept_id.is_none() {
            accepted.live(self)?;
            self.decide(Some(&previous), Decision::Assigned { grant: accepted })?;
        }
        Ok(())
    }
    pub(crate) fn read_set_chunk(
        &self,
        target: &str,
        id: &Identity,
        request: &BlockRequest,
    ) -> Result<EncodedChunk, Error> {
        let Some(Decision::Assigned { grant }) = self.decision()? else {
            return Err(invalid());
        };
        if grant.target != target || !id.valid(true) || grant.identity != *id {
            return Err(invalid());
        }
        let (index, meta) = grant
            .manifest
            .members
            .iter()
            .enumerate()
            .find(|(_, m)| m.key == request.key && request.chunk_index < m.chunk_count)
            .ok_or_else(invalid)?;
        let member = self.members()[index];
        let track = self.track(member)?;
        if !self.published(&track)? || track.facts()? != (meta.total_bytes, meta.sha256.as_str()) {
            return Err(invalid());
        }
        let path = self.path(member);
        let _input = open_media_input(&path).map_err(|_| invalid())?;
        read_protected_media_chunk(
            MediaTransferKind::Recording,
            &path,
            track.record.media_protection.as_ref().ok_or_else(invalid)?,
            track.facts()?.0,
            request.chunk_index,
            1024,
        )
        .map_err(Error::Transfer)
    }

    pub(crate) fn reject_set(&self, target: &str, id: &Identity) -> Result<(), Error> {
        let previous = self.decision()?.ok_or_else(invalid)?;
        let Decision::Assigned { grant } = &previous else {
            return Err(invalid());
        };
        if grant.target != target || grant.identity != *id {
            return Err(invalid());
        }
        self.decide(
            Some(&previous),
            Decision::Rejected {
                grant: grant.clone(),
            },
        )
    }

    pub(crate) fn acknowledge_set(
        &self,
        target: &str,
        id: &Identity,
        receipt: &Receipt,
    ) -> Result<(), Error> {
        let previous = self.decision()?.ok_or_else(invalid)?;
        match &previous {
            Decision::Received {
                grant,
                receipt: earlier,
            } if grant.target == target && grant.identity == *id && earlier == receipt => {}
            Decision::Assigned { grant }
                if grant.target == target
                    && grant.identity == *id
                    && id.accept_id.is_some()
                    && receipt.matches(&grant.manifest) =>
            {
                grant.live(self)?;
                self.decide(
                    Some(&previous),
                    Decision::Received {
                        grant: grant.clone(),
                        receipt: receipt.clone(),
                    },
                )?;
            }
            _ => return Err(invalid()),
        }
        let Some(Decision::Received { grant, .. }) = self.decision()? else {
            return Err(invalid());
        };
        self.bind_history(&grant)?;
        self.release_confirmed();
        Ok(())
    }

    pub(super) fn release_confirmed(&self) {
        let Ok(Some(decision)) = self.decision() else {
            return;
        };
        let manifest = match &decision {
            Decision::Local => None,
            Decision::Received { grant, .. } if self.bind_history(grant).is_ok() => {
                Some(&grant.manifest)
            }
            _ => return,
        };
        for (index, &member) in self.members().iter().enumerate() {
            let Ok(track) = self.track(member) else {
                continue;
            };
            if let Some(expected) = manifest.map(|m| &m.members[index])
                && !track
                    .facts()
                    .is_ok_and(|(len, sha)| len == expected.total_bytes && sha == expected.sha256)
            {
                continue;
            }
            if self.published(&track).is_ok_and(|saved| saved)
                && self.decision().is_ok_and(|v| v.as_ref() == Some(&decision))
            {
                let _ = self.remove_protected(&track);
            }
        }
    }
}
