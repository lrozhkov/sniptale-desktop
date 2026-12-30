//! Window projection for screenshot review and manual delivery recovery.

use serde::{Deserialize, Serialize};

#[cfg(not(test))]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ResultSnapshot {
    #[serde(skip)]
    pub(crate) pending_count: Option<u32>,
    pub(crate) screenshots: Vec<ResultScreenshot>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) batch: Option<ReviewBatch>,
    pub(crate) pending: Vec<PendingResult>,
    pub(crate) sets: Vec<ResultSet>,
    pub(crate) more: bool,
    pub(crate) unavailable: bool,
    pub(crate) targets: Vec<ResultTarget>,
    pub(crate) default_target: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReviewBatch {
    pub(crate) count: usize,
    pub(crate) token: String,
}

#[cfg(not(test))]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ResultSet {
    pub(crate) id: String,
    pub(crate) created_ms: u64,
    pub(crate) windows: u8,
    pub(crate) cameras: u8,
    pub(crate) display: bool,
    pub(crate) target_id: Option<String>,
    pub(crate) stage: crate::recording::SetStage,
    pub(crate) ready: bool,
    pub(crate) open_editor: bool,
}

#[cfg(not(test))]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PendingResult {
    pub(crate) id: String,
    pub(crate) kind: crate::transfer::browser_delivery::BrowserMediaKind,
    pub(crate) target_id: Option<String>,
    pub(crate) saved: bool,
    pub(crate) rejected: bool,
    pub(crate) total_bytes: u64,
    pub(crate) duration_ms: Option<u64>,
    pub(crate) created_ms: u64,
    pub(crate) can_recover: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ResultScreenshot {
    pub(crate) id: String,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) saving: bool,
    pub(crate) rejected: bool,
    pub(crate) destination: Option<ResultDestination>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ResultDestination {
    pub(crate) target_id: String,
    pub(crate) open_editor: bool,
}

#[cfg(not(test))]
#[derive(Debug, Serialize)]
pub(crate) struct ResultTarget {
    pub(crate) id: String,
    pub(crate) label: String,
}

#[derive(Debug, Deserialize, Eq, PartialEq)]
#[serde(tag = "action", rename_all = "kebab-case", deny_unknown_fields)]
pub(crate) enum ResultAction {
    Recover,
    KeepSet,
    WithdrawSet,
    SendSet {
        #[serde(rename = "targetId")]
        target_id: String,
        #[serde(rename = "openEditor")]
        open_editor: bool,
    },
    Save,
    SendAll {
        #[serde(rename = "targetId")]
        target_id: String,
    },
    Browser {
        #[serde(rename = "targetId")]
        target_id: String,
        #[serde(rename = "openEditor")]
        open_editor: bool,
    },
}

/// The `WebView` label remains registered between `destroy()` and `Destroyed`.
/// Remember a later request and present it after the old label is free.
#[derive(Debug, Default)]
pub(crate) struct ResultPresentation {
    generation: u64,
    closing: bool,
    queued_focus: Option<bool>,
}

impl ResultPresentation {
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) fn request(&mut self, focus: bool) -> bool {
        self.generation = self.generation.wrapping_add(1);
        if self.closing {
            self.queued_focus = Some(self.queued_focus.unwrap_or(false) || focus);
            return false;
        }
        true
    }

    pub(crate) fn closing(&self) -> bool {
        self.closing
    }

    pub(crate) fn begin_close(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.closing = true;
        self.queued_focus = None;
    }

    pub(crate) fn destroyed(&mut self, registered: bool) -> Option<bool> {
        // A late worker for a former window must not consume the next one's requests.
        if registered {
            return None;
        }
        self.generation = self.generation.wrapping_add(1);
        self.closing = false;
        self.queued_focus.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_close_invalidates_a_pending_empty_check() {
        let mut state = ResultPresentation::default();
        assert!(state.request(true));
        let before = state.generation();
        assert_eq!(state.destroyed(false), None);
        assert_ne!(before, state.generation());
        assert!(state.request(false));
        state.begin_close();
        assert!(!state.request(true));
        assert_eq!(state.destroyed(true), None);
        assert!(state.closing());
        assert_eq!(state.destroyed(false), Some(true));
        assert!(!state.closing());
    }

    #[test]
    fn new_results_survive_a_late_empty_check_and_queued_destruction() {
        let mut state = ResultPresentation::default();
        assert!(state.request(false));
        let check = state.generation();
        assert!(state.request(false));
        assert_ne!(check, state.generation());
        state.begin_close();
        assert!(state.closing());
        assert!(!state.request(false));
        assert!(!state.request(true));
        assert!(!state.request(false));
        assert_eq!(state.destroyed(false), Some(true));
        assert!(!state.closing());
        assert_eq!(state.destroyed(false), None);
        state.begin_close();
        assert!(!state.request(false));
        assert_eq!(state.destroyed(false), Some(false));
        assert!(state.request(false));
    }
}
