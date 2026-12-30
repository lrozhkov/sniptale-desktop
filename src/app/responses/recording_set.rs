//! Only the selected, negotiated controller can use a locally assigned set.
//! One outstanding offer limits memory even after repeated heartbeats.
use super::{NativeHostSession, NativeHostSideEffects};
use crate::{
    protocol::{
        WireMessage,
        recording_set::{Envelope, Identity, Offer, ReadGrant, Withdraw},
    },
    recording::{RecordingTransferStore, SetOffer, SetToken},
    settings::BrowserTarget,
};
use serde_json::Value;

// A quiet transfer may have lost a request or receipt. Reuse the original
// offer on a later heartbeat without starting a second delivery.
const RETRY_AFTER_MS: u64 = 30_000;

#[derive(Clone, Debug)]
pub(super) struct Active {
    token: SetToken,
    identity: Identity,
    target: String,
    lease: String,
    acknowledged: bool,
    retry_at_ms: u64,
}
impl Active {
    fn grant(&self, query: WireMessage) -> ReadGrant {
        ReadGrant {
            primary: self.token.primary().text(),
            generation: self.token.generation(),
            target: self.target.clone(),
            query,
        }
    }
    fn supports(&self, lease: &str, target: &str, id: &Identity) -> bool {
        self.target == target
            && self.lease == lease
            && self.identity.delivery_id == id.delivery_id
            && self.identity.revision == id.revision
            && self.identity.manifest_sha256 == id.manifest_sha256
            && (self.identity.accept_id.is_none() || self.identity.accept_id == id.accept_id)
    }
}

impl NativeHostSession {
    fn set_target(&self, lease: &str) -> Option<String> {
        if !self.handshake_accepted
            || !self.desktop_owned()
            || !self.recording_formats.sets
            || self.controller_lease_id() != Some(lease)
            || !self
                .validate_active_lease(lease, self.current_epoch_ms())
                .is_valid()
        {
            return None;
        }
        Some(
            BrowserTarget::from_controller(self.active_controller.as_ref()?)
                .ok()?
                .id,
        )
    }
    pub(crate) fn can_send_set(
        &mut self,
        grant: &ReadGrant,
        effects: &impl NativeHostSideEffects,
    ) -> bool {
        if self.connection_was_replaced(self.current_epoch_ms()) {
            return false;
        }
        let Some(active) = &self.active_set else {
            return false;
        };
        let Some(lease) = grant.lease() else {
            return false;
        };
        if lease != active.lease
            || grant.target != active.target
            || grant.primary != active.token.primary().text()
            || grant.generation != active.token.generation()
            || self.set_target(lease).as_deref() != Some(&active.target)
        {
            return false;
        }
        let identity = match &grant.query {
            WireMessage::AppSetOffer(v) => v.identity(),
            WireMessage::ExtensionSetHistory(v) if active.acknowledged => v.identity(),
            WireMessage::ExtensionSetRequest(v) if !active.acknowledged => v.identity(),
            _ => return false,
        };
        if identity != active.identity {
            return false;
        }
        effects
            .set_store(&active.target)
            .and_then(|store| store.read_set(active.token).ok())
            .is_some_and(|set| set.authorizes(&active.target, &identity))
    }
}

pub(super) fn pending(
    session: &mut NativeHostSession,
    effects: &impl NativeHostSideEffects,
    lease: &str,
) -> Option<Value> {
    let target = session.set_target(lease)?;
    let store = effects.set_store(&target)?;
    if let Some(active) = &session.active_set {
        if active.target == target && active.lease == lease {
            if store
                .offer_active(active.token, &target, &active.identity)
                .ok()?
            {
                if session.current_epoch_ms() < active.retry_at_ms {
                    return None;
                }
                let formats = &session.recording_formats;
                let offer = store.open_set(active.token).ok()?.offer(
                    &target,
                    formats.cursor_trajectory,
                    formats.recording_events,
                )?;
                if offer.identity != active.identity {
                    return None;
                }
                return start_offer(session, offer, lease, target);
            }
            let withdraw = WireMessage::AppSetWithdraw(Box::new(Envelope::new(
                lease,
                &active.identity,
                Withdraw {},
            )));
            session.active_set = None;
            return serde_json::to_value(withdraw).ok();
        }
        session.active_set = None;
    }
    let formats = &session.recording_formats;
    let offer = store
        .set_offer(&target, formats.cursor_trajectory, formats.recording_events)
        .ok()??;
    start_offer(session, offer, lease, target)
}

fn start_offer(
    session: &mut NativeHostSession,
    offer: SetOffer,
    lease: &str,
    target: String,
) -> Option<Value> {
    let body = Offer {
        manifest_json: offer.manifest_json,
    };
    let message = WireMessage::AppSetOffer(Box::new(Envelope::new(lease, &offer.identity, body)));
    let active = Active {
        token: offer.token,
        target,
        lease: lease.to_owned(),
        identity: offer.identity,
        acknowledged: false,
        retry_at_ms: session.current_epoch_ms().saturating_add(RETRY_AFTER_MS),
    };
    let value = active.grant(message).value()?;
    session.active_set = Some(active);
    Some(value)
}

pub(super) fn responses(
    session: &mut NativeHostSession,
    message: &WireMessage,
    effects: &impl NativeHostSideEffects,
) -> Option<Vec<Value>> {
    let (lease, id) = match message {
        WireMessage::ExtensionSetRequest(v) => (&v.controller_lease_id, v.identity()),
        WireMessage::ExtensionSetAck(v) => (&v.controller_lease_id, v.identity()),
        WireMessage::ExtensionSetReject(v) => (&v.controller_lease_id, v.identity()),
        WireMessage::ExtensionSetHistory(v) => (&v.controller_lease_id, v.identity()),
        _ => return None,
    };
    let mut values = Vec::new();
    if !session.connection_was_replaced(session.current_epoch_ms())
        && let Some(target) = session.set_target(lease)
        && let Some(active) = &session.active_set
        && active.supports(lease, &target, &id)
        && let Some(store) = effects.set_store(&target)
    {
        let next = session.current_epoch_ms().saturating_add(RETRY_AFTER_MS);
        if let Some(value) = handle(&mut session.active_set, store, id, message, next) {
            values.push(value);
        }
    }
    Some(values)
}

fn handle(
    current: &mut Option<Active>,
    store: &RecordingTransferStore,
    id: Identity,
    message: &WireMessage,
    retry_at_ms: u64,
) -> Option<Value> {
    let active = current.as_mut()?;
    let target = &active.target;
    match message {
        WireMessage::ExtensionSetRequest(request) if !active.acknowledged => {
            let set = store.open_set(active.token).ok()?;
            set.authorize_chunk(target, &id, &request.body).ok()?;
            active.retry_at_ms = retry_at_ms;
            active.identity = id;
            active.grant(message.clone()).value()
        }
        WireMessage::ExtensionSetReject(_) if !active.acknowledged => {
            let set = store.open_set(active.token).ok()?;
            set.reject_set(target, &id).ok()?;
            *current = None;
            None
        }
        WireMessage::ExtensionSetAck(ack) => {
            let set = store.open_set(active.token).ok()?;
            set.acknowledge_set(target, &id, &ack.body.receipt).ok()?;
            if set.authorizes(target, &id) {
                active.acknowledged = true;
                active.retry_at_ms = retry_at_ms;
            } else {
                *current = None;
            }
            None
        }
        WireMessage::ExtensionSetHistory(request) if active.acknowledged => {
            let set = store.read_set(active.token).ok()?;
            let read = history_request(&set, target, &id, &request.body)?;
            active.retry_at_ms = retry_at_ms;
            if read {
                return active.grant(message.clone()).value();
            }
            if !set.authorizes(target, &id) {
                *current = None;
            }
            None
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;

fn history_request(
    set: &crate::recording::SetReader,
    target: &str,
    id: &Identity,
    body: &crate::protocol::recording_set::History,
) -> Option<bool> {
    match &*body.message {
        WireMessage::ExtensionRecordingAttachmentAck(r) => {
            let mut store = set
                .set_cursor(target, id, body, &r.recording_id, &r.trajectory_id, true)
                .ok()?;
            store.accept_attachment_receipt(&r.receipt).ok()?;
            Some(false)
        }
        WireMessage::ExtensionRecordingAttachmentManifestRequest(r) => {
            set.set_cursor(target, id, body, &r.recording_id, &r.trajectory_id, false)
                .ok()?;
            Some(true)
        }
        WireMessage::ExtensionRecordingAttachmentChunkRequest(r) => {
            let mut store = set
                .set_cursor(target, id, body, &r.recording_id, &r.trajectory_id, false)
                .ok()?;
            let entry = store.block_entry(r.sequence).ok()?;
            (u32::from(r.chunk_index) < entry.byte_length.div_ceil(32768)).then_some(true)
        }

        WireMessage::ExtensionRecordingEventsAck(r) => {
            let mut store = set
                .set_events(target, id, body, &r.recording_id, &r.event_stream_id, true)
                .ok()?;
            store.accept_event_receipt(&r.receipt).ok()?;
            Some(false)
        }
        WireMessage::ExtensionRecordingEventsManifestRequest(r) => {
            set.set_events(target, id, body, &r.recording_id, &r.event_stream_id, false)
                .ok()?;
            Some(true)
        }
        WireMessage::ExtensionRecordingEventsChunkRequest(r) => {
            let mut store = set
                .set_events(target, id, body, &r.recording_id, &r.event_stream_id, false)
                .ok()?;
            let entry = store.block_entry(r.sequence).ok()?;
            (u32::from(r.chunk_index) < entry.byte_length.div_ceil(32768)).then_some(true)
        }
        _ => None,
    }
}
