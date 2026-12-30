//! Browser status projection from the resident's local settings authority.

use super::NativeHostSession;
use crate::{
    protocol::{ExtensionSettingsSyncMessage, PROTOCOL_VERSION, SETTINGS_SCHEMA_VERSION},
    settings::desktop_settings_snapshot,
};
use serde_json::Value;

impl NativeHostSession {
    pub(in crate::app) fn delivery_settings(&self) -> Option<&crate::settings::ActiveSettings> {
        self.desktop_settings()
    }

    pub(super) fn is_selected_controller(
        &self,
        controller: &crate::protocol::NativeControllerIdentity,
    ) -> bool {
        let target = crate::settings::BrowserTarget::from_controller(controller);
        self.desktop_settings()
            .and_then(|settings| settings.browser_targets().ok())
            .is_some_and(|registry| {
                target.is_ok_and(|target| registry.selected_target_id() == Some(target.id.as_str()))
            })
    }

    /// The local producer is not a heartbeat. Never extend a lease, recover an
    /// expired one, or let a superseded connection take over on its notification.
    pub(in crate::app) fn delivery_ready(
        &mut self,
        effects: &mut impl super::NativeHostSideEffects,
    ) -> Vec<Value> {
        if !self.handshake_accepted || self.connection_retired || self.desktop_settings().is_none()
        {
            return Vec::new();
        }
        let Some(controller) = self.registered_controller.clone() else {
            return Vec::new();
        };
        let mut now = self.current_epoch_ms();
        let mut messages = Vec::new();
        if let Some(lease) = self.controller_lease_id.clone() {
            if self.validate_active_lease(&lease, now).is_valid() {
                append_pending(self, effects, &mut messages);
                now = self.current_epoch_ms();
                if self.validate_active_lease(&lease, now).is_valid() {
                    return messages;
                }
                // Discard the scan, but keep the same revocation path as a
                // selection change observed before the disk read.
                messages.clear();
            }
            if self.connection_was_replaced(now)
                || self.delivery_expires_ms.is_none_or(|end| now >= end)
            {
                self.active_set = None;
                self.announced_media.clear();
                return Vec::new();
            }
            messages.push(release_selection(self, effects, &controller, now));
        }
        // A different profile can take and release the lease between polls.
        // A failed new grant must not suppress the previous grant's revocation.
        let prior = messages.len();
        activate_selected(self, effects, controller, now, &mut messages);
        if let Some(lease) = self.controller_lease_id.as_ref()
            && !self
                .validate_active_lease(lease, self.current_epoch_ms())
                .is_valid()
        {
            self.connection_was_replaced(self.current_epoch_ms());
            if let Some(generation) = self.release_controller_lease() {
                let _ = effects.mark_tray_connection_disconnected(generation);
            }
            messages.truncate(prior);
        }
        messages
    }
}

pub(super) fn reconcile_selection(
    session: &mut NativeHostSession,
    effects: &mut impl super::NativeHostSideEffects,
) -> Vec<Value> {
    let now_ms = session.current_epoch_ms();
    let Some(controller) = session.registered_controller.clone() else {
        return Vec::new();
    };
    if let Some(decision) = session.renew_current_lease(now_ms) {
        session.delivery_expires_ms = Some(decision.expires_at_epoch_ms);
        let mut responses = vec![super::outbound::controller_lease(
            &decision,
            decision.granted_lease_id.as_deref().unwrap_or_default(),
        )];
        let revision = session
            .desktop_settings()
            .and_then(|settings| settings.profile_snapshot().ok())
            .map(|profile| format!("desktop:{}", profile.revision()));
        if revision.as_deref() != session.settings_revision()
            && let Some(snapshot) = accepted_snapshot(session, now_ms)
        {
            responses.push(snapshot);
        }
        append_pending(session, effects, &mut responses);
        return responses;
    }
    let mut responses = Vec::new();
    if session.controller_lease_id.is_some() {
        responses.push(release_selection(session, effects, &controller, now_ms));
    }
    activate_selected(session, effects, controller, now_ms, &mut responses);
    responses
}

fn release_selection(
    session: &mut NativeHostSession,
    effects: &mut impl super::NativeHostSideEffects,
    controller: &crate::protocol::NativeControllerIdentity,
    now_ms: u64,
) -> Value {
    let response = super::controller::observer_response(
        session,
        controller,
        now_ms,
        crate::protocol::TargetSelectionStatus::Available,
    );
    if let Some(generation) = session.release_controller_lease() {
        let _ = effects.mark_tray_connection_disconnected(generation);
    }
    response
}

fn activate_selected(
    session: &mut NativeHostSession,
    effects: &mut impl super::NativeHostSideEffects,
    controller: crate::protocol::NativeControllerIdentity,
    now_ms: u64,
    responses: &mut Vec<Value>,
) {
    if !session.connection_retired && session.is_selected_controller(&controller) {
        let acquire = crate::protocol::ExtensionControllerAcquireMessage {
            protocol_version: PROTOCOL_VERSION,
            connection_id: controller.connection_id,
            browser_family: controller.browser_family,
            profile_key: controller.profile_key,
            document_id: controller.document_id,
            requested_at_epoch_ms: now_ms,
            reason: crate::protocol::ControllerAcquireReason::InitialConnect,
        };
        responses.extend(super::controller::controller_acquire_responses(
            session,
            &acquire,
            super::controller::Acquisition::Selection,
            effects,
        ));
    }
}

const MAX_RECONNECT_MEDIA_PER_KIND: usize = 16;

pub(super) fn append_pending(
    session: &mut NativeHostSession,
    effects: &mut impl super::NativeHostSideEffects,
    responses: &mut Vec<Value>,
) {
    let Some(lease_id) = session.controller_lease_id.clone() else {
        return;
    };
    if let Some(value) = super::recording_set::pending(session, effects, &lease_id) {
        responses.push(value);
    }
    // Bound one delivery batch and forget acknowledged media instead of retaining every ID
    // for the lifetime of the browser connection. Later batches become visible after ACK.
    let mut pending = std::collections::BTreeSet::new();
    append_screenshots(session, effects, responses, &lease_id);
    pending.extend(
        session
            .announced_media
            .iter()
            .filter(|id| id.starts_with("screenshot:"))
            .cloned(),
    );
    if let Ok(items) = effects.pending_recordings_for_reconnect() {
        for item in items.into_iter().take(MAX_RECONNECT_MEDIA_PER_KIND) {
            let key = format!("recording:{}", item.recording_id);
            pending.insert(key.clone());
            if !session.announced_media.contains(&key)
                && let Ok(message) = super::reconnect::recording_stopped_message(
                    &lease_id,
                    item,
                    session.recording_formats.cursor_trajectory,
                    session.recording_formats.recording_events,
                )
            {
                session.announced_media.insert(key);
                responses.push(message);
            }
        }
    }
    super::reconnect::append_history_notifications(
        session,
        effects,
        responses,
        &mut pending,
        &lease_id,
    );
    session.announced_media.retain(|key| pending.contains(key));
}

fn append_screenshots(
    session: &mut NativeHostSession,
    effects: &mut impl super::NativeHostSideEffects,
    responses: &mut Vec<Value>,
    lease_id: &str,
) {
    let Ok(items) = effects.pending_screenshots_for_reconnect() else {
        // A transient store failure just after a page fills must not strand
        // later items until the heartbeat. Bound retries to one per outage.
        if !session.screenshot_retry_pending
            && let Some(settings) = session.desktop_settings()
        {
            settings.notify_delivery();
            session.screenshot_retry_pending = true;
        }
        return;
    };
    session.screenshot_retry_pending = false;
    // A rescan may return a different order. Do not evict an in-flight ID
    // merely because a new file now sorts ahead of it.
    let mut pending = std::collections::BTreeSet::new();
    for item in &items {
        let key = format!("screenshot:{}", item.capture_id);
        if session.announced_media.contains(&key) {
            pending.insert(key);
        }
    }
    for item in items {
        if pending.len() == MAX_RECONNECT_MEDIA_PER_KIND {
            break;
        }
        if pending.insert(format!("screenshot:{}", item.capture_id)) {
            responses.push(super::reconnect::screenshot_start_message(lease_id, item));
        }
    }
    session
        .announced_media
        .retain(|key| !key.starts_with("screenshot:"));
    session.announced_media.extend(pending);
}

pub(super) fn screenshot_finished(session: &mut NativeHostSession, id: &str) {
    let full = session
        .announced_media
        .iter()
        .filter(|key| key.starts_with("screenshot:"))
        .count()
        >= MAX_RECONNECT_MEDIA_PER_KIND;
    if session.announced_media.remove(&format!("screenshot:{id}"))
        && full
        && let Some(settings) = session.desktop_settings()
    {
        settings.notify_delivery();
    }
}

pub(super) fn accepted_snapshot(session: &mut NativeHostSession, now_ms: u64) -> Option<Value> {
    let profile = session.desktop_settings()?.profile_snapshot().ok()?;
    let controller_lease_id = session.controller_lease_id.clone()?;
    let settings = ExtensionSettingsSyncMessage {
        protocol_version: PROTOCOL_VERSION,
        controller_lease_id: controller_lease_id.clone(),
        revision: format!("desktop:{}", profile.revision()),
        schema_version: SETTINGS_SCHEMA_VERSION,
        generated_at_epoch_ms: now_ms.max(1),
        settings: desktop_settings_snapshot(&profile),
    };
    let value = serde_json::to_value(&settings.settings).ok()?;
    let snapshot = crate::settings::AcceptedSettingsSnapshot {
        controller_lease_id,
        revision: settings.revision.clone(),
        schema_version: SETTINGS_SCHEMA_VERSION,
        generated_at_epoch_ms: now_ms.max(1),
        max_recording_duration_ms: profile
            .manual_recording_settings()
            .map_or(3_600_000, |preferences| preferences.max_duration_ms),
        telemetry: crate::settings::AcceptedRecordingTelemetrySettings::default(),
        settings: value,
    };
    session
        .update_shared_accepted_state(|store, _, _| store.accept(snapshot).map(|_| ()))
        .ok()?
        .ok()?;
    Some(super::outbound::settings_accepted(&settings, now_ms))
}

#[cfg(test)]
mod tests;
