//! Authenticated resident-pipe session progress deadlines.

use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError},
    },
    time::{Duration, Instant},
};

use serde_json::Value;

use super::logging::AgentPipeSessionLogSink;
use crate::protocol::WireMessage;

const HELLO_TIMEOUT: Duration = Duration::from_secs(15);
const HUMAN_TRUST_TIMEOUT: Duration = Duration::from_secs(300);
const HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(45);

enum Stage {
    Hello(Instant),
    Trust(Instant),
    Heartbeat(Instant),
}

pub(crate) struct SessionProgress {
    stage: Mutex<Stage>,
}

impl Default for SessionProgress {
    fn default() -> Self {
        Self {
            stage: Mutex::new(Stage::Hello(Instant::now())),
        }
    }
}

pub(super) struct AuthenticatedSessionRuntime<'a, S> {
    pub(super) log: Option<&'a AgentPipeSessionLogSink>,
    pub(super) progress: &'a std::sync::Arc<SessionProgress>,
    pub(super) shutdown: S,
    pub(super) mode_epoch:
        Option<crate::app::resident::control::session_epoch::ExtensionSessionEpoch>,
}

impl SessionProgress {
    pub(crate) fn observe_result(&self, message: &WireMessage, responses: &[Value]) {
        self.observe_at(message, responses, Instant::now());
    }

    fn observe_at(&self, message: &WireMessage, responses: &[Value], now: Instant) {
        let Ok(mut stage) = self.stage.lock() else {
            return;
        };
        if matches!(message, WireMessage::ExtensionHello(_)) {
            // Leaving a registered session starts a new handshake budget. Until
            // registration, neither another hello nor a ping can restart it.
            let start = match *stage {
                Stage::Heartbeat(_) => now,
                Stage::Hello(start) | Stage::Trust(start) => start,
            };
            *stage = if responses.iter().any(|value| value["type"] == "app.hello") {
                Stage::Trust(start)
            } else {
                Stage::Hello(start)
            };
        } else if matches!(*stage, Stage::Heartbeat(_))
            || (matches!(message, WireMessage::ExtensionControllerAcquire(_))
                && responses
                    .iter()
                    .any(|value| value["type"] == "app.controller.lease"))
        {
            *stage = Stage::Heartbeat(now);
        }
    }

    fn timeout_category(&self, now: Instant) -> Option<&'static str> {
        let Ok(stage) = self.stage.lock() else {
            return Some("progress-unavailable");
        };
        let (start, timeout, category) = match *stage {
            Stage::Hello(start) => (start, HELLO_TIMEOUT, "hello-timeout"),
            Stage::Trust(start) => (start, HUMAN_TRUST_TIMEOUT, "trust-timeout"),
            Stage::Heartbeat(last) => (last, HEARTBEAT_TIMEOUT, "heartbeat-timeout"),
        };
        (now.saturating_duration_since(start) > timeout).then_some(category)
    }
}

pub(super) fn run_session_progress_watchdog(
    progress: &SessionProgress,
    running: &AtomicBool,
    shutdown: &impl crate::ipc::AgentPipeReadShutdown,
    stop: &Receiver<()>,
    log: Option<&AgentPipeSessionLogSink>,
) {
    while running.load(Ordering::Acquire) {
        if stop.recv_timeout(Duration::from_millis(100)) != Err(RecvTimeoutError::Timeout) {
            return;
        }
        if let Some(category) = progress.timeout_category(Instant::now()) {
            super::logging::log_pipe_session_event(
                log,
                category,
                "resident pipe session progress deadline expired",
                Some("resident_pipe.session_progress_timeout"),
            );
            shutdown.shutdown_agent_read();
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(value: &Value) -> Result<WireMessage, crate::protocol::ParseError> {
        crate::protocol::parse_browser_message(value.to_string().as_bytes())
    }

    #[test]
    fn old_controller_has_time_to_register_again() -> Result<(), Box<dyn std::error::Error>> {
        let data = crate::protocol::native_handshake_fixture()?;
        let hello = parse(&data["extensionHello"])?;
        let acquire = parse(&data["repeatHello"]["acquire"])?;
        let ping = parse(&data["repeatHello"]["ping"])?;
        let granted = std::slice::from_ref(&data["repeatHello"]["lease"]);
        let accepted = std::slice::from_ref(&data["appHello"]);
        let rejected = std::slice::from_ref(&data["failures"]["incompatible-settings"]);

        for (age, response, window, category) in [
            (16, rejected, HELLO_TIMEOUT, "hello-timeout"),
            (301, accepted, HUMAN_TRUST_TIMEOUT, "trust-timeout"),
        ] {
            let progress = SessionProgress::default();
            let start = Instant::now();
            progress.observe_at(&hello, accepted, start);
            progress.observe_at(&acquire, granted, start);
            for seconds in (30..age).step_by(30) {
                progress.observe_at(&ping, &[], start + Duration::from_secs(seconds));
            }
            let repeat = start + Duration::from_secs(age);
            assert_eq!(progress.timeout_category(repeat), None);
            progress.observe_at(&hello, response, repeat);
            assert_eq!(progress.timeout_category(repeat), None);
            let deadline = repeat + window;
            progress.observe_at(&ping, &[], repeat + Duration::from_secs(5));
            progress.observe_at(&hello, response, repeat + Duration::from_secs(10));
            assert_eq!(progress.timeout_category(deadline), None);
            assert_eq!(
                progress.timeout_category(deadline + Duration::from_millis(1)),
                Some(category)
            );
        }
        Ok(())
    }

    #[test]
    fn explicit_trust_wait_and_observer_heartbeat_have_separate_bounded_deadlines()
    -> Result<(), Box<dyn std::error::Error>> {
        let progress = SessionProgress::default();
        let data = crate::protocol::native_handshake_fixture()?;
        let hello = parse(&data["extensionHello"])?;
        let acquire = parse(&data["repeatHello"]["acquire"])?;
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        assert_eq!(progress.timeout_category(at(16)), Some("hello-timeout"));
        progress.observe_at(&hello, std::slice::from_ref(&data["appHello"]), at(10));
        assert_eq!(progress.timeout_category(at(60)), None);
        assert_eq!(progress.timeout_category(at(301)), Some("trust-timeout"));
        progress.observe_at(
            &acquire,
            std::slice::from_ref(&data["repeatHello"]["lease"]),
            at(30),
        );
        assert_eq!(progress.timeout_category(at(75)), None);
        let ping = parse(&data["repeatHello"]["ping"])?;
        progress.observe_at(&ping, &[], at(70));
        assert_eq!(progress.timeout_category(at(76)), None);
        assert_eq!(
            progress.timeout_category(at(116)),
            Some("heartbeat-timeout")
        );
        Ok(())
    }
}
