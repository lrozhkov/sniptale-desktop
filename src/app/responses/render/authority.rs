//! A project grant can outlive its browser connection. Block tickets cannot.

use super::NativeHostSession;
use crate::{
    ipc::ControllerLeaseBook,
    protocol::{NativeControllerIdentity, render::RenderErrorCode as Error},
    settings::{ActiveSettings, BrowserTarget, ModeEpoch},
    transfer::hashing::sha256_hex,
};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub(super) struct Authority {
    settings: ActiveSettings,
    mode: ModeEpoch,
    selection: u64,
    pub(super) target: BrowserTarget,
    pub(super) owner: String,
}

impl Authority {
    pub(super) fn valid(&self) -> bool {
        self.settings
            .epoch()
            .is_ok_and(|mode| mode == self.mode && mode.allows_extension_ingress())
            && self.settings.browser_targets().is_ok_and(|state| {
                state.selected_target_id() == Some(self.target.id.as_str())
                    && state.selection_generation() == self.selection
            })
    }
}

#[derive(Clone)]
pub(super) struct Binding {
    pub(super) authority: Authority,
    pub(super) controller: NativeControllerIdentity,
    book: Arc<Mutex<ControllerLeaseBook>>,
    pub(super) lease: String,
}

impl Binding {
    pub(super) fn new(
        session: &NativeHostSession,
        identity: &NativeControllerIdentity,
    ) -> Result<Self, Error> {
        if !session.desktop_owned() || session.active_controller.as_ref() != Some(identity) {
            return Err(Error::Denied);
        }
        let settings = session.desktop_settings().ok_or(Error::Denied)?.clone();
        let lease = session.controller_lease_id.clone().ok_or(Error::Denied)?;
        let target = BrowserTarget::from_controller(identity).map_err(|_| Error::Denied)?;
        #[cfg(all(windows, not(test)))]
        let client = crate::install::current_desktop_client_id().map_err(|_| Error::Denied)?;
        #[cfg(test)]
        let client = "a".repeat(64);
        let owner = sha256_hex(format!("render-v1\0{client}\0{}", target.id).as_bytes());
        let binding = Self {
            authority: Authority {
                mode: settings.epoch().map_err(|_| Error::Denied)?,
                selection: settings
                    .browser_targets()
                    .map_err(|_| Error::Denied)?
                    .selection_generation(),
                settings,
                target,
                owner,
            },
            controller: identity.clone(),
            lease,
            book: Arc::clone(&session.shared_state.lease_book),
        };
        binding.check(session.current_epoch_ms())?;
        Ok(binding)
    }

    pub(super) fn check(&self, now: u64) -> Result<(), Error> {
        if !self.authority.valid() {
            return Err(Error::Denied);
        }
        self.book
            .lock()
            .map_err(|_| Error::Denied)?
            .validate(&self.controller, &self.lease, now)
            .map_err(|_| Error::Stale)
    }
}
