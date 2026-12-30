//! Duplex pipe response writer.

use std::io::Write;

use serde_json::Value;

use super::logging::{AgentPipeSessionLogSink, log_pipe_session_event, response_type_summary};
use crate::app::bridge::session::{AgentPipeSessionError, write_response_batch};

pub(super) fn write_response_batch_with_log(
    connection: &mut super::authenticated::Connection<
        '_,
        impl Write,
        impl crate::app::responses::NativeHostSideEffects,
    >,
    responses: Vec<Value>,
    log: Option<&AgentPipeSessionLogSink>,
) -> Result<(), AgentPipeSessionError> {
    let super::authenticated::Connection {
        session,
        effects,
        writer,
    } = connection;
    // Both the browser reader and local dispatcher prepare complete batches.
    // Recheck each read grant after the last store scan, before writing any bytes.
    for value in &responses {
        if value["type"] == "agent.recording.set.read-grant" {
            let bytes = serde_json::to_vec(value).map_err(AgentPipeSessionError::Json)?;
            let valid = crate::protocol::recording_set::ReadGrant::parse(&bytes)
                .is_some_and(|grant| session.can_send_set(&grant, *effects));
            if !valid {
                return Err(AgentPipeSessionError::ResponseQueueClosed);
            }
        }
    }
    let response_count = responses.len();
    let response_types = response_type_summary(&responses);
    if let Err(write_error) = write_response_batch(writer, responses) {
        if is_closed_transport(&write_error) {
            log_pipe_session_event(
                log,
                "session-clean-close",
                "resident pipe writer observed closed transport",
                None,
            );
        }
        return Err(write_error);
    }
    let message = format!(
        "resident pipe wrote response batch responseCount={response_count} responseTypes={response_types}"
    );
    log_pipe_session_event(log, "response-batch-written", &message, None);
    Ok(())
}

pub(super) fn is_closed_transport(error: &AgentPipeSessionError) -> bool {
    matches!(error, AgentPipeSessionError::Frame(frame) if frame.is_closed_transport())
}
