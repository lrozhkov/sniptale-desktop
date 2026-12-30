//! Resident pipe forwarded-message reader.

use std::{
    io::{Read, Write},
    sync::Mutex,
};

use serde_json::Value;

use super::logging::{AgentPipeSessionLogSink, log_pipe_session_event, response_type_summary};
use super::writer::write_response_batch_with_log;
use super::{SessionProgress, authenticated::Connection};
use crate::{
    app::{
        bridge::session::AgentPipeSessionError,
        resident::control::session_epoch::ExtensionSessionEpoch,
        responses::{NativeHostSession, NativeHostSideEffects, responses_for_message_with_effects},
    },
    ipc::{AuthenticatedPipeSession, read_payload},
    protocol::{EXTENSION_TO_HOST_MAX_MESSAGE_BYTES, parse_browser_message},
};

pub(super) struct ForwardedPayloadRuntime<'a> {
    pub(super) log: Option<&'a AgentPipeSessionLogSink>,
    pub(super) progress: &'a SessionProgress,
    pub(super) mode_epoch: Option<&'a ExtensionSessionEpoch>,
}

pub(super) fn run_forwarded_payload_reader(
    reader: &mut impl Read,
    connection: &Mutex<Connection<'_, impl Write, impl NativeHostSideEffects>>,
    authenticated: &mut AuthenticatedPipeSession,
    runtime: &ForwardedPayloadRuntime<'_>,
) -> Result<(), AgentPipeSessionError> {
    loop {
        if runtime
            .mode_epoch
            .is_some_and(|gate| !gate.remains_current())
        {
            return Err(AgentPipeSessionError::ModeEpochChanged);
        }
        authenticated
            .enqueue_forwarded_message()
            .map_err(AgentPipeSessionError::Backpressure)?;
        let Some(payload) = read_forwarded_payload_with_permit(reader, authenticated)? else {
            break;
        };
        let mut state = connection
            .lock()
            .map_err(|_| AgentPipeSessionError::ResponseQueueClosed)?;
        let Connection {
            session, effects, ..
        } = &mut *state;
        if runtime
            .mode_epoch
            .is_some_and(|gate| !gate.remains_current())
        {
            authenticated.complete_forwarded_message();
            return Err(AgentPipeSessionError::ModeEpochChanged);
        }
        let result = responses_for_forwarded_payload(session, &payload, *effects, runtime.progress);
        authenticated.complete_forwarded_message();
        let (message_type, responses) = result?;
        let response_count = responses.len();
        let response_types = response_type_summary(&responses);
        let message = format!("resident pipe received message type={message_type}");
        log_pipe_session_event(runtime.log, "message-received", &message, None);
        let message = format!(
            "resident pipe prepared response batch responseCount={response_count} responseTypes={response_types}"
        );
        log_pipe_session_event(runtime.log, "response-batch-prepared", &message, None);
        if let Err(error) = write_response_batch_with_log(&mut state, responses, runtime.log) {
            if super::writer::is_closed_transport(&error) {
                break;
            }
            return Err(error);
        }
    }
    log_pipe_session_event(
        runtime.log,
        "session-clean-close",
        "resident pipe reader observed closed transport",
        None,
    );
    Ok(())
}

fn read_forwarded_payload_with_permit(
    reader: &mut impl Read,
    authenticated: &mut AuthenticatedPipeSession,
) -> Result<Option<Vec<u8>>, AgentPipeSessionError> {
    match read_forwarded_payload(reader) {
        Ok(Some(payload)) => Ok(Some(payload)),
        Ok(None) => {
            authenticated.complete_forwarded_message();
            Ok(None)
        }
        Err(error) => {
            authenticated.complete_forwarded_message();
            Err(error)
        }
    }
}

fn read_forwarded_payload(
    reader: &mut impl Read,
) -> Result<Option<Vec<u8>>, AgentPipeSessionError> {
    match read_payload(reader, EXTENSION_TO_HOST_MAX_MESSAGE_BYTES) {
        Ok(payload) => Ok(payload),
        Err(error) if error.is_closed_transport() => Ok(None),
        Err(error) => Err(AgentPipeSessionError::Frame(error)),
    }
}

fn responses_for_forwarded_payload(
    session: &mut NativeHostSession,
    payload: &[u8],
    effects: &mut impl NativeHostSideEffects,
    progress: &SessionProgress,
) -> Result<(String, Vec<Value>), AgentPipeSessionError> {
    let message = parse_browser_message(payload).map_err(|error| {
        session.reset_handshake(effects);
        AgentPipeSessionError::Protocol(error)
    })?;
    let value: Value = serde_json::from_slice(payload).map_err(AgentPipeSessionError::Json)?;
    let message_type = value
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_owned();
    let responses = responses_for_message_with_effects(session, &message, &value, effects);
    progress.observe_result(&message, &responses);
    Ok((message_type, responses))
}
