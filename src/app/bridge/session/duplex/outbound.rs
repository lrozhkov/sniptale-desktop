//! Resident pipe outbound event forwarder.

use std::{
    io::Write,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError},
    },
    time::Duration,
};

use crate::app::{
    resident::{AgentOutboundEvent, control::session_epoch::ExtensionSessionEpoch},
    responses::NativeHostSideEffects,
};

use super::{
    authenticated::Connection,
    events::responses_for_agent_event,
    logging::{AgentPipeSessionLogSink, log_pipe_session_event, response_type_summary},
    writer::write_response_batch_with_log,
};
use crate::app::bridge::session::AgentPipeSessionError;

const OUTBOUND_POLL_INTERVAL: Duration = Duration::from_millis(25);

pub(super) fn run_outbound_event_forwarder(
    events: &Receiver<AgentOutboundEvent>,
    connection: &Mutex<Connection<'_, impl Write, impl NativeHostSideEffects>>,
    running: &Arc<AtomicBool>,
    error: &Arc<Mutex<Option<AgentPipeSessionError>>>,
    log: Option<&AgentPipeSessionLogSink>,
    mode_epoch: Option<&ExtensionSessionEpoch>,
) {
    let settings = connection
        .lock()
        .ok()
        .and_then(|state| state.session.delivery_settings().cloned());
    let mut revision = 0;
    while running.load(Ordering::Acquire) {
        let event = match events.recv_timeout(OUTBOUND_POLL_INTERVAL) {
            Ok(event) => Some(event),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        // An idle delivery poll only loads an atomic. Do not contend with an
        // incoming frame or hold a lock while waiting for the producer.
        let next = settings
            .as_ref()
            .map_or(0, crate::settings::ActiveSettings::delivery_revision);
        if event.is_none() {
            if next == revision {
                continue;
            }
            revision = next;
        }
        let result = forward(event, connection, log, mode_epoch);
        if let Err(failure) = result {
            if let Ok(mut slot) = error.lock() {
                *slot = Some(failure);
            }
            break;
        }
    }
}

fn forward(
    event: Option<AgentOutboundEvent>,
    connection: &Mutex<Connection<'_, impl Write, impl NativeHostSideEffects>>,
    log: Option<&AgentPipeSessionLogSink>,
    mode_epoch: Option<&ExtensionSessionEpoch>,
) -> Result<(), AgentPipeSessionError> {
    let mut state = connection
        .lock()
        .map_err(|_| AgentPipeSessionError::ResponseQueueClosed)?;
    let Connection {
        session, effects, ..
    } = &mut *state;
    if mode_epoch.is_some_and(|gate| !gate.remains_current()) {
        return Err(AgentPipeSessionError::ModeEpochChanged);
    }
    let completion = match &event {
        Some(AgentOutboundEvent::ConnectionClosed(receipt)) => Some(receipt.clone()),
        _ => None,
    };
    let responses = if let Some(event) = event {
        log_pipe_session_event(
            log,
            "outbound-event-received",
            "resident pipe outbound event received",
            None,
        );
        responses_for_agent_event(session, event)
    } else {
        session.delivery_ready(*effects)
    };
    if responses.is_empty() {
        if let Some(receipt) = completion {
            receipt.acknowledge();
        }
        return Ok(());
    }
    let response_count = responses.len();
    let response_types = response_type_summary(&responses);
    let message = format!(
        "resident pipe starting outbound response write responseCount={response_count} responseTypes={response_types}"
    );
    log_pipe_session_event(log, "outbound-write-start", &message, None);
    if mode_epoch.is_some_and(|gate| !gate.remains_current()) {
        return Err(AgentPipeSessionError::ModeEpochChanged);
    }
    write_response_batch_with_log(&mut state, responses, log)?;
    if let Some(receipt) = completion {
        receipt.acknowledge();
    }
    let message = format!(
        "resident pipe wrote outbound response batch responseCount={response_count} responseTypes={response_types}"
    );
    log_pipe_session_event(log, "outbound-response-written", &message, None);
    Ok(())
}

#[cfg(test)]
mod tests;
