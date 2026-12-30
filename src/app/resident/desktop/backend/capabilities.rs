//! Project owner facts onto each capture mode. No system probes run in the tray pump.

use crate::{
    capture::{RegionOverlayAvailability, WgcRuntimeAvailability},
    recording::RecordingRuntimeAvailability,
    tray::desktop::model::{
        Availability, CaptureCapabilities, CaptureOptions, CaptureTarget, CaptureTargets,
        ModeCapabilities, Permission, WindowSelection,
    },
};

pub(super) fn from_runtime(
    capture: WgcRuntimeAvailability,
    overlay: RegionOverlayAvailability,
    recording: RecordingRuntimeAvailability,
) -> CaptureCapabilities {
    let screen = capture == WgcRuntimeAvailability::Available;
    let region = matches!(
        overlay,
        RegionOverlayAvailability::SelectionAvailable | RegionOverlayAvailability::Available
    );
    let mode = |supported, window_selection| {
        let availability = Availability {
            supported,
            permission: Permission::NotRequired,
            source_available: supported,
        };
        ModeCapabilities {
            availability,
            window_selection,
            targets: CaptureTargets {
                display: availability,
                window: availability,
                region: Availability {
                    supported: supported && region,
                    source_available: supported && region,
                    ..availability
                },
            },
        }
    };
    CaptureCapabilities {
        screenshot: mode(screen, WindowSelection::Active),
        video: mode(
            screen && recording == RecordingRuntimeAvailability::Available,
            WindowSelection::List,
        ),
    }
}

pub(super) fn project(
    facts: &CaptureCapabilities,
    ready: bool,
    foreground: bool,
) -> CaptureCapabilities {
    let mut result = facts.clone();
    for mode in [&mut result.screenshot, &mut result.video] {
        mode.availability.source_available &= ready;
        mode.targets.display.source_available &= ready;
        mode.targets.region.source_available &= ready;
        mode.targets.window.source_available &=
            ready && (mode.window_selection == WindowSelection::System || foreground);
    }
    result
}

fn permitted(availability: Availability) -> bool {
    availability.supported && availability.permission != Permission::Denied
}

pub(super) fn ready(mode: &ModeCapabilities) -> bool {
    available(mode.availability)
}

// For a list the projected window availability describes the foreground fallback.
// The capture owner revalidates the actual pinned binding separately at dispatch.
pub(super) fn can_list_windows(video: &ModeCapabilities) -> bool {
    ready(video)
        && video.window_selection == WindowSelection::List
        && permitted(video.targets.window)
}

fn available(target: Availability) -> bool {
    permitted(target) && target.source_available
}

pub(super) fn offers_start(facts: &CaptureCapabilities) -> bool {
    [&facts.screenshot, &facts.video].into_iter().any(|mode| {
        ready(mode)
            && (available(mode.targets.region)
                || available(mode.targets.display)
                || available(mode.targets.window))
    }) || can_list_windows(&facts.video)
}

pub(super) fn admits(facts: &CaptureCapabilities, options: &CaptureOptions) -> bool {
    let (mode, target) = match options {
        CaptureOptions::Screenshot { target, .. } => (&facts.screenshot, target),
        CaptureOptions::Video {
            target, session, ..
        } => {
            if session.as_ref().is_some_and(|video| video.window.is_some()) {
                return *target == CaptureTarget::Window && can_list_windows(&facts.video);
            }
            (&facts.video, target)
        }
    };
    ready(mode)
        && available(match target {
            CaptureTarget::Region => mode.targets.region,
            CaptureTarget::Display => mode.targets.display,
            CaptureTarget::Window => mode.targets.window,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tray::desktop::model::{
        CaptureQuality, SessionWindow, VideoSession, WindowMode, WindowSize,
    };

    #[test]
    fn encoder_and_overlay_failures_leave_screen_snapshots_available()
    -> Result<(), serde_json::Error> {
        let facts = from_runtime(
            WgcRuntimeAvailability::Available,
            RegionOverlayAvailability::RuntimeUnavailable,
            RecordingRuntimeAvailability::EncoderUnavailable,
        );
        let view = project(&facts, true, true);
        assert!(offers_start(&view));
        assert!(ready(&view.screenshot));
        assert!(available(view.screenshot.targets.display));
        assert!(!available(view.screenshot.targets.region));
        assert!(!ready(&view.video));
        assert!(!can_list_windows(&view.video));
        let wire = serde_json::to_value(&view)?;
        assert!(wire.get("targets").is_none());
        assert_eq!(wire["screenshot"]["windowSelection"], "active");
        assert_eq!(wire["screenshot"]["sourceAvailable"], true);
        assert_eq!(wire["screenshot"]["targets"]["region"]["supported"], false);
        assert_eq!(wire["video"]["windowSelection"], "list");
        assert_eq!(wire["video"]["supported"], false);
        assert_eq!(wire["video"]["targets"]["window"]["sourceAvailable"], false);

        let missing = from_runtime(
            WgcRuntimeAvailability::ApiUnavailable,
            RegionOverlayAvailability::SelectionAvailable,
            RecordingRuntimeAvailability::Available,
        );
        assert!(!offers_start(&project(&missing, true, true)));
        Ok(())
    }

    fn video_window(pinned: bool) -> CaptureOptions {
        CaptureOptions::Video {
            target: CaptureTarget::Window,
            quality: CaptureQuality::High,
            session: pinned.then_some(VideoSession {
                window: Some(SessionWindow {
                    key: [1; 32],
                    size: WindowSize::Mode(WindowMode::Current),
                }),
                ..VideoSession::default()
            }),
        }
    }

    #[test]
    fn selection_does_not_override_revocation_or_allow_pins_in_a_system_picker()
    -> Result<(), serde_json::Error> {
        let mut facts = from_runtime(
            WgcRuntimeAvailability::Available,
            RegionOverlayAvailability::SelectionAvailable,
            RecordingRuntimeAvailability::Available,
        );
        let pinned = video_window(true);
        let current = video_window(false);
        let mut view = project(&facts, true, false);
        assert!(admits(&view, &pinned));
        assert!(!admits(&view, &current));
        assert!(admits(&project(&facts, true, true), &current));
        view.video.targets.window.permission = Permission::Denied;
        assert!(!admits(&view, &pinned));
        view.video.targets.window.permission = Permission::Granted;
        view.video.availability.permission = Permission::Denied;
        assert!(!admits(&view, &pinned));
        view.video.availability.permission = Permission::Granted;
        view.video.targets.window.supported = false;
        assert!(!admits(&view, &pinned));
        assert!(!admits(&project(&facts, false, true), &pinned));
        facts.video.window_selection = WindowSelection::System;
        facts.video.targets.window.permission = Permission::Prompt;
        let system = project(&facts, true, false);
        assert!(!can_list_windows(&system.video));
        assert!(!admits(&system, &pinned));
        assert!(admits(&system, &current));
        assert!(!available(system.screenshot.targets.window));
        let wire = serde_json::to_value(&system)?;
        assert_eq!(wire["video"]["windowSelection"], "system");
        assert_eq!(wire["video"]["targets"]["window"]["permission"], "prompt");
        Ok(())
    }
}
