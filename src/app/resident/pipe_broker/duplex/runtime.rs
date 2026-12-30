//! Resident pipe server runtime configuration.

use super::super::logging::AgentPipeServerLogSink;
use crate::app::{bridge::session::AgentPipeConnectionConsent, responses::NativeHostSideEffects};

#[derive(Clone)]
pub(crate) struct AgentPipeServerRuntime<'a> {
    pub(crate) log: Option<&'a AgentPipeServerLogSink>,
    pub(crate) consent: Option<&'a dyn AgentPipeConnectionConsent>,
    pub(crate) active_settings: Option<crate::settings::ActiveSettings>,
    pub(crate) recording_busy: Option<std::sync::Arc<dyn Fn() -> bool + Send + Sync>>,
}

pub(crate) trait AgentPipeSessionEffectsFactory: Clone + Send {
    type Effects: NativeHostSideEffects + Send;

    fn create_effects(&self) -> Self::Effects;
}

impl<F, E> AgentPipeSessionEffectsFactory for F
where
    F: Fn() -> E + Clone + Send,
    E: NativeHostSideEffects + Send,
{
    type Effects = E;

    fn create_effects(&self) -> Self::Effects {
        self()
    }
}
