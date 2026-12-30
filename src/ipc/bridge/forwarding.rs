//! Native-host browser/agent frame forwarding.

use std::io::{Read, Write};

use super::{
    AGENT_PIPE_RESPONSE_HEADER_MAX_BYTES, BridgeForwardError, BridgeForwardLogSink,
    parse_agent_pipe_response_header,
};
use crate::{
    ipc::{read_payload, write_payload},
    protocol::{
        EXTENSION_TO_HOST_MAX_MESSAGE_BYTES, HOST_TO_EXTENSION_MAX_MESSAGE_BYTES, WireMessage,
        parse_browser_message, parse_wire_message_with_limit, recording_set::ReadGrant,
    },
};

use super::logging::{log_bridge_event, wire_message_type};

#[cfg(test)]
pub(super) fn forward_browser_payload(
    payload: &[u8],
    browser_writer: &mut impl Write,
    agent_pipe: &mut (impl Read + Write),
    log: Option<&BridgeForwardLogSink>,
) -> Result<(), BridgeForwardError> {
    let message = parse_browser_message(payload).map_err(BridgeForwardError::BrowserProtocol)?;
    let message_type = wire_message_type(&message);
    let message = format!("native-host bridge received browser message type={message_type}");
    log_bridge_event(log, "browser-frame-received", &message);
    write_payload(agent_pipe, payload, EXTENSION_TO_HOST_MAX_MESSAGE_BYTES)
        .map_err(BridgeForwardError::AgentFrame)?;
    let message = format!("native-host bridge forwarded agent message type={message_type}");
    log_bridge_event(log, "agent-frame-forwarded", &message);

    forward_agent_response_batch(agent_pipe, browser_writer, log).map(|_| ())
}

#[cfg(any(windows, test))]
pub(super) fn forward_browser_payloads_to_agent(
    browser_reader: &mut impl Read,
    agent_writer: &mut impl Write,
    log: Option<&BridgeForwardLogSink>,
) -> Result<usize, BridgeForwardError> {
    let mut forwarded: usize = 0;
    while let Some(payload) = read_payload(browser_reader, EXTENSION_TO_HOST_MAX_MESSAGE_BYTES)
        .map_err(BridgeForwardError::BrowserFrame)?
    {
        let message =
            parse_browser_message(&payload).map_err(BridgeForwardError::BrowserProtocol)?;
        if set_response(&message) || matches!(message, WireMessage::AppSetWithdraw(_)) {
            return Err(BridgeForwardError::AttachmentRead);
        }
        let message_type = wire_message_type(&message);
        let message = format!("native-host bridge received browser message type={message_type}");
        log_bridge_event(log, "browser-frame-received", &message);
        write_payload(agent_writer, &payload, EXTENSION_TO_HOST_MAX_MESSAGE_BYTES)
            .map_err(BridgeForwardError::AgentFrame)?;
        forwarded = forwarded.saturating_add(1);
        let message = format!("native-host bridge forwarded agent message type={message_type}");
        log_bridge_event(log, "agent-frame-forwarded", &message);
    }
    Ok(forwarded)
}

#[cfg(test)]
pub(super) fn forward_agent_response_batches(
    agent_reader: &mut impl Read,
    browser_writer: &mut impl Write,
    log: Option<&BridgeForwardLogSink>,
) -> Result<(), BridgeForwardError> {
    while forward_agent_response_batch(agent_reader, browser_writer, log)? {}
    Ok(())
}

pub(super) fn forward_agent_response_batches_with_attachment_reader(
    agent_reader: &mut impl Read,
    browser_writer: &mut impl Write,
    log: Option<&BridgeForwardLogSink>,
    reader: &mut dyn super::AgentAttachmentReader,
) -> Result<(), BridgeForwardError> {
    while forward_agent_response_batch_with_reader(agent_reader, browser_writer, log, reader)? {}
    Ok(())
}

#[cfg(test)]
pub(super) fn forward_agent_response_batch(
    agent_reader: &mut impl Read,
    browser_writer: &mut impl Write,
    log: Option<&BridgeForwardLogSink>,
) -> Result<bool, BridgeForwardError> {
    let mut runtime = super::BridgeForwardRuntime::without_attachments(None);
    forward_agent_response_batch_with_reader(
        agent_reader,
        browser_writer,
        log,
        runtime.attachment_reader.as_mut(),
    )
}

fn forward_agent_response_batch_with_reader(
    agent_reader: &mut impl Read,
    browser_writer: &mut impl Write,
    log: Option<&BridgeForwardLogSink>,
    reader: &mut dyn super::AgentAttachmentReader,
) -> Result<bool, BridgeForwardError> {
    let Some(header_payload) = read_payload(agent_reader, AGENT_PIPE_RESPONSE_HEADER_MAX_BYTES)
        .map_err(BridgeForwardError::AgentFrame)?
    else {
        return Ok(false);
    };
    let response_count = parse_agent_pipe_response_header(&header_payload)
        .map_err(BridgeForwardError::AgentResponseHeader)?;
    let message =
        format!("native-host bridge read agent response header responseCount={response_count}");
    log_bridge_event(log, "agent-response-header-read", &message);
    for _ in 0..response_count {
        let mut response_payload = read_payload(agent_reader, HOST_TO_EXTENSION_MAX_MESSAGE_BYTES)
            .map_err(BridgeForwardError::AgentFrame)?
            .ok_or(BridgeForwardError::AgentResponseMissing)?;
        match parse_wire_message_with_limit(&response_payload, HOST_TO_EXTENSION_MAX_MESSAGE_BYTES)
        {
            Ok(raw) if set_response(&raw) => return Err(BridgeForwardError::AttachmentRead),
            Ok(_) => {}
            Err(_) => {
                if let Some(grant) = ReadGrant::parse(&response_payload) {
                    reader.forward_set(&grant, &mut |message| {
                        if !grant.matches(message) {
                            return Err(BridgeForwardError::AttachmentRead);
                        }
                        let payload = serde_json::to_vec(message)
                            .map_err(|_| BridgeForwardError::AttachmentRead)?;
                        parse_wire_message_with_limit(
                            &payload,
                            HOST_TO_EXTENSION_MAX_MESSAGE_BYTES,
                        )
                        .map_err(BridgeForwardError::AgentProtocol)?;
                        write_payload(
                            browser_writer,
                            &payload,
                            HOST_TO_EXTENSION_MAX_MESSAGE_BYTES,
                        )
                        .map_err(BridgeForwardError::BrowserFrame)
                    })?;
                    continue;
                }
                response_payload = super::attachments::resolve_grant(&response_payload, reader)?;
            }
        }
        let message =
            parse_wire_message_with_limit(&response_payload, HOST_TO_EXTENSION_MAX_MESSAGE_BYTES)
                .map_err(BridgeForwardError::AgentProtocol)?;
        let message_type = wire_message_type(&message);
        let message = format!("native-host bridge writing browser message type={message_type}");
        log_bridge_event(log, "browser-frame-write-start", &message);
        write_payload(
            browser_writer,
            &response_payload,
            HOST_TO_EXTENSION_MAX_MESSAGE_BYTES,
        )
        .map_err(BridgeForwardError::BrowserFrame)?;
        let message = format!("native-host bridge wrote browser message type={message_type}");
        log_bridge_event(log, "browser-frame-written", &message);
    }
    Ok(true)
}

fn set_response(value: &WireMessage) -> bool {
    matches!(
        value,
        WireMessage::AppSetChunk(_) | WireMessage::AppSetHistory(_) | WireMessage::AppSetOffer(_)
    )
}
