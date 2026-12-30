//! Only the local results window can assign a recipient. Enumeration grants no access.
use super::{
    Error, LocalSet, RecordingTransferStore, SourceKey, SourceRole, directory, invalid,
    state::{Decision, Grant},
};
use crate::{protocol::recording_set::Identity, transfer::hashing::sha256_hex};

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum SetStage {
    Waiting,
    Assigned,
    Rejected,
    History,
}

pub(crate) struct SetReview {
    pub(crate) id: String,
    pub(crate) created_ms: u64,
    pub(crate) roles: Vec<SourceRole>,
    pub(crate) target_id: Option<String>,
    pub(crate) stage: SetStage,
    pub(crate) ready: bool,
    pub(crate) open_editor: bool,
}

pub(crate) enum SetChoice<'a> {
    Send { target: &'a str, open_editor: bool },
    Keep,
    Withdraw,
}

impl LocalSet {
    fn review_key(&self, choice: Option<&Decision>, ready: bool) -> Result<String, Error> {
        let tag = match choice {
            None => ("waiting", ""),
            Some(Decision::Received { grant, .. }) => {
                ("history", grant.identity.delivery_id.as_str())
            }
            Some(Decision::Assigned { grant }) => ("assigned", grant.identity.delivery_id.as_str()),
            Some(Decision::Withdrawn { grant }) => {
                ("withdrawn", grant.identity.delivery_id.as_str())
            }
            Some(Decision::Rejected { grant }) => ("rejected", grant.identity.delivery_id.as_str()),
            _ => return Err(invalid()),
        };
        let bytes = serde_json::to_vec(&(self.token(), tag, ready)).map_err(|_| invalid())?;
        Ok(sha256_hex(&bytes))
    }

    pub(crate) fn review(&self) -> Result<Option<SetReview>, Error> {
        if !self.plan.ask {
            return Ok(None);
        }
        let decision = self.decision()?;
        let (grant, stage) = match &decision {
            Some(Decision::Received { grant, .. }) if self.pending_history(grant) => {
                (Some(grant), SetStage::History)
            }
            Some(Decision::Local | Decision::Received { .. }) => return Ok(None),
            Some(Decision::Assigned { grant }) => (Some(grant), SetStage::Assigned),
            Some(Decision::Rejected { grant }) => (Some(grant), SetStage::Rejected),
            Some(Decision::Withdrawn { .. }) | None => (None, SetStage::Waiting),
        };
        // The user can revoke a grant even if a member is no longer readable.
        // Before assignment, show partial results only after a real folder receipt.
        let ready =
            stage == SetStage::History || self.manifest(self.token().generation, false).is_ok();
        if grant.is_none()
            && !ready
            && !self.members().iter().any(|m| {
                self.track(*m)
                    .is_ok_and(|t| matches!(self.published(&t), Ok(true)))
            })
        {
            return Ok(None);
        }
        Ok(Some(SetReview {
            id: self.review_key(decision.as_ref(), ready)?,
            created_ms: self.plan.created_ms,
            roles: self.members().iter().map(|m| m.role).collect(),
            target_id: grant.map(|v| v.target.clone()),
            stage,
            ready,
            open_editor: grant.is_some_and(|v| v.manifest.open_editor),
        }))
    }

    fn choose(&self, id: &str, action: SetChoice<'_>) -> Result<(), Error> {
        let current = self.decision()?;
        let review = self.review()?.filter(|v| v.id == id).ok_or_else(invalid)?;
        let next = match (&current, action) {
            (None | Some(Decision::Withdrawn { .. }), SetChoice::Keep)
            | (Some(Decision::Received { .. }), SetChoice::Withdraw) => Decision::Local,
            (
                None | Some(Decision::Withdrawn { .. }),
                SetChoice::Send {
                    target,
                    open_editor,
                },
            ) if review.ready => {
                let delivery_id = SourceKey::fresh().ok_or(Error::Protection)?;
                let manifest = self.manifest(delivery_id, open_editor)?;
                let text = manifest.encode().ok_or_else(invalid)?;
                let identity = Identity {
                    delivery_id: delivery_id.text(),
                    revision: 1,
                    manifest_sha256: sha256_hex(text.as_bytes()),
                    accept_id: None,
                };
                Decision::Assigned {
                    grant: Grant {
                        target: target.to_owned(),
                        identity,
                        manifest,
                    },
                }
            }
            (
                Some(Decision::Rejected { grant }),
                SetChoice::Send {
                    target,
                    open_editor,
                },
            ) if review.ready
                && target == grant.target
                && open_editor == grant.manifest.open_editor =>
            {
                grant.live(self)?;
                Decision::Assigned {
                    grant: grant.clone(),
                }
            }
            (
                Some(Decision::Assigned { grant } | Decision::Rejected { grant }),
                SetChoice::Withdraw,
            ) => Decision::Withdrawn {
                grant: grant.clone(),
            },
            _ => return Err(invalid()),
        };
        self.decide(current.as_ref(), next)?;
        self.release_confirmed();
        Ok(())
    }
}

impl RecordingTransferStore {
    pub(crate) fn set_reviews(&self) -> Result<Vec<SetReview>, Error> {
        let mut result = Vec::new();
        for key in directory::candidates(self.disk.root())? {
            if let Ok(set) = self.set_for(key)
                && let Ok(Some(review)) = set.review()
            {
                result.push(review);
            }
        }
        result.sort_unstable_by_key(|r| std::cmp::Reverse(r.created_ms));
        Ok(result)
    }
    pub(crate) fn choose_set(&self, id: &str, action: SetChoice<'_>) -> Result<(), Error> {
        if id.len() != 64 {
            return Err(invalid());
        }
        for key in directory::candidates(self.disk.root())? {
            if let Ok(set) = self.set_for(key)
                && set.review().is_ok_and(|v| v.is_some_and(|r| r.id == id))
            {
                return set.choose(id, action);
            }
        }
        Err(invalid())
    }
}
