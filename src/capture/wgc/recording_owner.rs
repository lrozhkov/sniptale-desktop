//! Explicit teardown ordering for persistent WGC recording resources.

pub(super) const FRAME_POLL_FAILURE_LIMIT: usize = 40;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum RecordingBorder {
    System,
    Suppressed,
}

/// Still images can always keep the normal system indicator. Never ask a
/// second time after denial, and never cache a positive permission decision.
#[derive(Debug, Default)]
pub(super) struct ScreenshotBorderCheck(std::sync::atomic::AtomicBool);

impl ScreenshotBorderCheck {
    pub(super) fn allowed(
        &self,
        apis: Option<(bool, bool)>,
        request: impl FnOnce() -> Option<bool>,
    ) -> bool {
        use std::sync::atomic::Ordering;
        if apis != Some((true, true)) || self.0.load(Ordering::Acquire) {
            return false;
        }
        match request() {
            Some(true) => true,
            Some(false) => {
                self.0.store(true, Ordering::Release);
                false
            }
            None => false,
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct RecordingBorderCheck {
    selected: Option<RecordingBorder>,
}

impl RecordingBorderCheck {
    pub(super) fn show_window_marks(&self) -> bool {
        self.selected == Some(RecordingBorder::Suppressed)
    }

    pub(super) fn resolve(
        &mut self,
        apis: Option<(bool, bool)>,
        request: impl FnOnce() -> Option<bool>,
    ) -> Option<RecordingBorder> {
        // All targets of one recording must agree. Request permission only once.
        let mode = match apis? {
            (false, false) => RecordingBorder::System,
            (true, true) => RecordingBorder::Suppressed,
            _ => return None,
        };
        if let Some(previous) = self.selected {
            return (previous == mode).then_some(previous);
        }
        if mode == RecordingBorder::Suppressed && !request()? {
            return None;
        }
        self.selected = Some(mode);
        self.selected
    }
}

// windows-core 0.62 projects a successful nullable WinRT interface as Error::empty (code 0).
// Preserve the older E_POINTER empty-pool representation without hiding actual device failures.
pub(super) const fn is_empty_frame_poll_hresult(code: i32) -> bool {
    code == 0 || code == 0x8000_4003_u32.cast_signed()
}

#[derive(Debug, Default)]
pub(super) struct FramePollRecovery {
    consecutive_failures: usize,
}

impl FramePollRecovery {
    pub(super) fn observe_success(&mut self) {
        self.consecutive_failures = 0;
    }

    pub(super) fn observe_failure(&mut self) -> bool {
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        self.consecutive_failures >= FRAME_POLL_FAILURE_LIMIT
    }
}

pub(super) trait ReleaseCaptureFrame {
    fn release_capture_frame(&self);
}

#[derive(Debug)]
pub(super) struct CaptureFrameLease<F: ReleaseCaptureFrame>(F);

impl<F: ReleaseCaptureFrame> CaptureFrameLease<F> {
    pub(super) const fn new(frame: F) -> Self {
        Self(frame)
    }

    pub(super) const fn frame(&self) -> &F {
        &self.0
    }
}

impl<F: ReleaseCaptureFrame> Drop for CaptureFrameLease<F> {
    fn drop(&mut self) {
        self.0.release_capture_frame();
    }
}

#[derive(Debug)]
pub(super) struct RecordingCaptureOwners<S, D, A> {
    sessions: Option<S>,
    device: Option<D>,
    apartment: Option<A>,
}

impl<S, D, A> RecordingCaptureOwners<S, D, A> {
    pub(super) const fn new(sessions: S, device: D, apartment: A) -> Self {
        Self {
            sessions: Some(sessions),
            device: Some(device),
            apartment: Some(apartment),
        }
    }

    #[cfg(windows)]
    pub(super) fn sessions_and_device(&mut self) -> Option<(&mut S, &D)> {
        match (self.sessions.as_mut(), self.device.as_ref()) {
            (Some(sessions), Some(device)) => Some((sessions, device)),
            _ => None,
        }
    }
}

impl<S, D, A> Drop for RecordingCaptureOwners<S, D, A> {
    fn drop(&mut self) {
        drop(self.sessions.take());
        drop(self.device.take());
        drop(self.apartment.take());
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, rc::Rc};

    use super::*;

    #[test]
    fn screenshots_only_request_borderless_on_supported_and_permitted_sessions() {
        let gate = ScreenshotBorderCheck::default();
        let mut requested = false;
        for probe in [
            None,
            Some((false, false)),
            Some((false, true)),
            Some((true, false)),
        ] {
            assert!(!gate.allowed(probe, || {
                requested = true;
                Some(true)
            }));
        }
        assert!(!requested);
        let api = Some((true, true));
        assert!(!gate.allowed(api, || None));
        assert!(gate.allowed(api, || Some(true)));
        assert!(!gate.allowed(api, || Some(false)));
        assert!(!gate.allowed(api, || {
            requested = true;
            Some(true)
        }));
        assert!(!requested);
    }

    #[test]
    fn only_a_confirmed_borderless_session_admits_window_marks() {
        for (apis, answer, expected) in [
            (None, Some(true), false),
            (Some((true, false)), Some(true), false),
            (Some((false, false)), Some(true), false),
            (Some((true, true)), None, false),
            (Some((true, true)), Some(false), false),
            (Some((true, true)), Some(true), true),
        ] {
            let mut border = RecordingBorderCheck::default();
            assert!(!border.show_window_marks());
            let _ = border.resolve(apis, || answer);
            assert_eq!(border.show_window_marks(), expected);
        }
    }

    #[test]
    fn recording_keeps_system_border_when_both_borderless_apis_are_absent() {
        let mut requested = false;
        let border = RecordingBorderCheck::default().resolve(Some((false, false)), || {
            requested = true;
            None
        });
        assert_eq!(border, Some(RecordingBorder::System));
        assert!(!requested);
    }

    #[test]
    fn recording_rejects_partial_or_unknown_border_support_without_requesting_access() {
        for apis in [None, Some((true, false)), Some((false, true))] {
            let mut requested = false;
            let border = RecordingBorderCheck::default().resolve(apis, || {
                requested = true;
                Some(true)
            });
            assert_eq!(border, None);
            assert!(!requested);
        }
    }

    #[test]
    fn recording_does_not_fall_back_on_borderless_refusal_or_error() {
        let present = Some((true, true));
        assert_eq!(
            RecordingBorderCheck::default().resolve(present, || Some(false)),
            None
        );
        assert_eq!(
            RecordingBorderCheck::default().resolve(present, || None),
            None
        );
    }

    #[test]
    fn recording_checks_each_target_but_requests_borderless_access_once() {
        let present = Some((true, true));
        let absent = Some((false, false));
        let mut check = RecordingBorderCheck::default();
        let mut calls = 0;
        for apis in [present, present, absent, None] {
            let decision = check.resolve(apis, || {
                calls += 1;
                Some(true)
            });
            assert_eq!(
                decision,
                (apis == present).then_some(RecordingBorder::Suppressed)
            );
        }
        assert_eq!(calls, 1);
        let mut legacy = RecordingBorderCheck::default();
        assert_eq!(
            legacy.resolve(absent, || None),
            Some(RecordingBorder::System)
        );
        assert_eq!(legacy.resolve(present, || Some(true)), None);
    }

    #[derive(Debug)]
    struct DropProbe {
        name: &'static str,
        events: Rc<RefCell<Vec<&'static str>>>,
    }

    impl Drop for DropProbe {
        fn drop(&mut self) {
            self.events.borrow_mut().push(self.name);
        }
    }

    #[derive(Debug)]
    struct FrameProbe(Rc<RefCell<Vec<&'static str>>>);

    impl ReleaseCaptureFrame for FrameProbe {
        fn release_capture_frame(&self) {
            self.0.borrow_mut().push("frame-close");
        }
    }

    impl Drop for FrameProbe {
        fn drop(&mut self) {
            self.0.borrow_mut().push("frame-release");
        }
    }

    fn read_leased_frame(events: &Rc<RefCell<Vec<&'static str>>>, fail: bool) -> Result<(), ()> {
        let lease = CaptureFrameLease::new(FrameProbe(Rc::clone(events)));
        assert!(lease.frame().0.borrow().is_empty());
        if fail {
            return Err(());
        }
        Ok(())
    }

    #[test]
    fn acquired_frame_is_closed_once_before_release_on_success_and_readback_failure() {
        for fail in [false, true] {
            let events = Rc::new(RefCell::new(Vec::new()));
            assert_eq!(read_leased_frame(&events, fail).is_err(), fail);
            assert_eq!(events.borrow().as_slice(), ["frame-close", "frame-release"]);
        }
    }

    #[test]
    fn recording_capture_owners_close_sessions_before_device_and_apartment() {
        let events = Rc::new(RefCell::new(Vec::new()));
        let probe = |name| DropProbe {
            name,
            events: Rc::clone(&events),
        };
        let owners =
            RecordingCaptureOwners::new(probe("sessions"), probe("device"), probe("apartment"));

        drop(owners);

        assert_eq!(
            events.borrow().as_slice(),
            ["sessions", "device", "apartment"]
        );
    }

    #[test]
    fn frame_poll_recovery_is_bounded_and_resets_after_a_live_poll() {
        let mut recovery = FramePollRecovery::default();

        for _ in 1..FRAME_POLL_FAILURE_LIMIT {
            assert!(!recovery.observe_failure());
        }
        assert!(recovery.observe_failure());

        recovery.observe_success();
        assert!(!recovery.observe_failure());
    }

    #[test]
    fn empty_frame_projection_does_not_consume_device_failure_recovery_budget() {
        let mut recovery = FramePollRecovery::default();
        for code in [0, 0x8000_4003_u32.cast_signed()] {
            for _ in 0..FRAME_POLL_FAILURE_LIMIT * 2 {
                assert!(is_empty_frame_poll_hresult(code));
                recovery.observe_success();
            }
        }
        for code in [
            0x8000_4005_u32.cast_signed(),
            0x8007_0005_u32.cast_signed(),
            0x887a_0005_u32.cast_signed(),
        ] {
            assert!(!is_empty_frame_poll_hresult(code));
        }
        for _ in 1..FRAME_POLL_FAILURE_LIMIT {
            assert!(!recovery.observe_failure());
        }
        assert!(recovery.observe_failure());
    }
}
