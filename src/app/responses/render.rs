//! Render discovery is independent of capture selection and recording capabilities.

use serde_json::{Value, json};

#[cfg(any(windows, test))]
mod authority;
#[cfg(any(windows, test))]
mod runtime;
#[cfg(any(windows, test))]
mod tasks;
#[cfg(any(windows, test))]
pub(super) use runtime::Runtime;

use crate::protocol::{
    ExtensionHelloMessage, NativeControllerIdentity, OperationalErrorKind,
    render::{ExtensionRenderRequestMessage, RENDER_JOBS_CAPABILITY, RenderErrorCode},
};

use super::{HandshakeFailure, NativeHostSession, handshake_failure};

#[cfg(any(windows, test))]
enum WorkerEvent {
    CommitFailed,
    WorkerStopped,
    BlockFailed,
}

#[cfg(any(windows, test))]
impl WorkerEvent {
    fn log(self) {
        match self {
            Self::CommitFailed => tracing::warn!("offline completion was not committed"),
            Self::WorkerStopped => tracing::warn!("offline worker terminated unexpectedly"),
            Self::BlockFailed => tracing::debug!("offline block was not delivered"),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) enum Negotiation {
    #[default]
    Legacy,
    Requested,
    Registered(NativeControllerIdentity),
}

impl Negotiation {
    pub(super) fn from_hello(hello: &ExtensionHelloMessage) -> Self {
        if hello
            .capabilities
            .iter()
            .any(|name| name == RENDER_JOBS_CAPABILITY)
        {
            Self::Requested
        } else {
            Self::Legacy
        }
    }

    pub(super) fn offer(
        &self,
        session: &NativeHostSession,
    ) -> Option<crate::protocol::render::RenderOffer> {
        if matches!(self, Self::Legacy) {
            return None;
        }
        #[cfg(any(windows, test))]
        if session.shared_state.render.available() {
            return Some(crate::protocol::render::RenderOffer::background());
        }
        #[cfg(not(any(windows, test)))]
        let _ = session;
        None
    }

    pub(super) fn register(&mut self, controller: Option<&NativeControllerIdentity>) {
        if !matches!(self, Self::Legacy) {
            *self = controller.map_or(Self::Requested, |id| Self::Registered(id.clone()));
        }
    }
}

pub(super) fn responses(
    session: &mut NativeHostSession,
    request: &ExtensionRenderRequestMessage,
) -> Vec<Value> {
    if !session.handshake_accepted || matches!(session.render, Negotiation::Legacy) {
        return vec![handshake_failure(
            HandshakeFailure {
                kind: OperationalErrorKind::UnsupportedCapability,
                message: "render capability was not requested",
            },
            None,
        )];
    }
    let response = match handle(session, request) {
        Ok(reply) => request.respond(reply),
        Err(error) => request.error_reply(error),
    };
    vec![json!(response)]
}

fn handle(
    session: &mut NativeHostSession,
    request: &ExtensionRenderRequestMessage,
) -> Result<crate::protocol::render::Reply, RenderErrorCode> {
    #[cfg(any(windows, test))]
    if session.connection_was_replaced(session.current_epoch_ms()) {
        return Err(RenderErrorCode::Stale);
    }
    let Negotiation::Registered(identity) = &session.render else {
        return Err(RenderErrorCode::Stale);
    };
    if identity.connection_id != request.connection_id {
        return Err(RenderErrorCode::Stale);
    }
    if session.registered_controller.as_ref() != Some(identity)
        || session.extension_id.as_ref() != Some(&identity.extension_id)
        || !session.accepts_extension_id(&identity.extension_id)
    {
        return Err(RenderErrorCode::Denied);
    }
    #[cfg(any(windows, test))]
    if let Some(offer) = session.render.offer(session) {
        use crate::protocol::render::{Command, Reply};
        let binding = authority::Binding::new(session, identity)?;
        if matches!(request.request, Command::Capabilities {}) {
            return Ok(Reply::Capabilities { offer });
        }
        return session
            .shared_state
            .render
            .process(&binding, &request.request);
    }
    Err(RenderErrorCode::Unsupported)
}

#[cfg(any(windows, test))]
impl NativeHostSession {
    pub(in crate::app::responses) fn invalidate_render_grant(&self) {
        if let Some(lease) = self.controller_lease_id.as_deref() {
            self.shared_state.render.disconnect(lease);
        }
    }
}

#[cfg(test)]
mod tests;
