//! Internal presentation DTOs. They do not extend the browser extension protocol.

use serde::{Deserialize, Serialize};
mod sources;
pub(crate) use sources::{AdditionalSource, CameraChoice, CameraFormat, SessionSources};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum CaptureTarget {
    Region,
    Display,
    Window,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum CaptureQuality {
    Low,
    Balanced,
    High,
    Ultra,
}

// Omission follows the active profile. A panel cannot name a browser or a path.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum SessionDelivery {
    Local,
    Ask,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ScreenshotSession {
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) cursor: Option<bool>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) delivery: Option<SessionDelivery>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum SessionAudio {
    System,
    Microphone,
    Mixed,
    Silent,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum SessionMicrophone {
    Default,
    Device([u8; 32]),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct PanelMicrophone {
    pub(crate) key: [u8; 32],
    pub(crate) label: String,
    pub(crate) default: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct PanelInputs {
    pub(crate) system: bool,
    pub(crate) microphones: Vec<PanelMicrophone>,
}

#[cfg(all(windows, not(test)))]
#[derive(Serialize)]
pub(crate) struct PanelWindow {
    pub(crate) key: [u8; 32],
    pub(crate) label: String,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) resizable: bool,
    pub(crate) maximizable: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum WindowMode {
    Current,
    Maximized,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(untagged, deny_unknown_fields)]
pub(crate) enum WindowSize {
    Mode(WindowMode),
    Exact { width: u16, height: u16 },
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SessionWindow {
    pub(crate) key: [u8; 32],
    #[serde(deserialize_with = "window_size")]
    pub(crate) size: WindowSize,
}

fn window_size<'de, D: serde::Deserializer<'de>>(input: D) -> Result<WindowSize, D::Error> {
    let size = WindowSize::deserialize(input)?;
    if let WindowSize::Exact { width, height } = size
        && (!(2..=7680).contains(&width)
            || !(2..=4320).contains(&height)
            || !width.is_multiple_of(2)
            || !height.is_multiple_of(2))
    {
        return Err(serde::de::Error::custom("invalid window size"));
    }
    Ok(size)
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct VideoSession {
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) additional: Option<SessionSources>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) window: Option<SessionWindow>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) cursor: Option<bool>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) delivery: Option<SessionDelivery>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) audio: Option<SessionAudio>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) microphone: Option<SessionMicrophone>,
    #[serde(
        default,
        deserialize_with = "session_level",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) microphone_level: Option<u8>,
    #[serde(
        default,
        deserialize_with = "session_level",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) system_level: Option<u8>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) collect_pointer_events: Option<bool>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) fps: Option<SessionFps>,
    #[serde(
        default,
        deserialize_with = "session_duration",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) max_duration_seconds: Option<u32>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum SessionFps {
    Fps24,
    Fps30,
    Fps60,
}

/// One resident toolbar session. Screenshot and video delivery are independent.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ToolbarOverrides {
    pub(crate) video: VideoSession,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) quality: Option<CaptureQuality>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) screenshot_cursor: Option<bool>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) screenshot_delivery: Option<SessionDelivery>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub(crate) struct ToolbarSession {
    pub(crate) revision: u64,
    pub(crate) overrides: ToolbarOverrides,
}

fn session_level<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<u8>, D::Error> {
    let value = u8::deserialize(input)?;
    if !(1..=100).contains(&value) {
        return Err(serde::de::Error::custom("invalid recording level"));
    }
    Ok(Some(value))
}

fn session_duration<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<u32>, D::Error> {
    let seconds = u32::deserialize(input)?;
    if !(1..=43_200).contains(&seconds) {
        return Err(serde::de::Error::custom("invalid recording duration"));
    }
    Ok(Some(seconds))
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub(crate) enum CaptureOptions {
    Screenshot {
        target: CaptureTarget,
        #[serde(
            default,
            deserialize_with = "present",
            skip_serializing_if = "Option::is_none"
        )]
        session: Option<ScreenshotSession>,
    },
    Video {
        target: CaptureTarget,
        quality: CaptureQuality,
        #[serde(
            default,
            deserialize_with = "present",
            skip_serializing_if = "Option::is_none"
        )]
        session: Option<VideoSession>,
    },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(
    tag = "command",
    rename_all = "lowercase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(crate) enum CaptureRequest {
    #[serde(rename = "open-folder")]
    OpenFolder {
        expected_epoch: u64,
    },
    Inputs {},
    Windows {},
    Cameras {},
    Formats {
        key: [u8; 32],
    },
    Configure {
        expected_session: u64,
        overrides: ToolbarOverrides,
    },
    Start {
        options: CaptureOptions,
        expected_session: u64,
        expected_epoch: u64,
    },
    Pause {
        expected_epoch: u64,
    },
    Resume {
        expected_epoch: u64,
    },
    Stop {
        expected_epoch: u64,
    },
    Discard {
        expected_epoch: u64,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum CaptureKind {
    Screenshot,
    Video,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum CapturePhase {
    Idle,
    Selecting,
    Starting,
    Recording,
    Paused,
    Saving,
    Complete,
    Failed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum CaptureCommand {
    Start,
    Pause,
    Resume,
    Stop,
    Discard,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum CaptureOutcome {
    Saved,
    Partial,
    SetFailed,
    Discarded,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Shared capability contract; Windows capture currently requires no system permission prompt."
        )
    )]
    PermissionDenied,
    SaveFailed,
    CaptureFailed,
    Cancelled,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Permission {
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Shared capability contract; Windows capture currently requires no system permission prompt."
        )
    )]
    Granted,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Shared capability contract; Windows capture currently requires no system permission prompt."
        )
    )]
    Prompt,
    Denied,
    NotRequired,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Availability {
    pub(crate) supported: bool,
    pub(crate) permission: Permission,
    pub(crate) source_available: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct CaptureTargets {
    pub(crate) region: Availability,
    pub(crate) display: Availability,
    pub(crate) window: Availability,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum WindowSelection {
    Active,
    List,
    System,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModeCapabilities {
    #[serde(flatten)]
    pub(crate) availability: Availability,
    pub(crate) targets: CaptureTargets,
    pub(crate) window_selection: WindowSelection,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct CaptureCapabilities {
    pub(crate) screenshot: ModeCapabilities,
    pub(crate) video: ModeCapabilities,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CaptureSetup {
    pub(crate) audio: SessionAudio,
    pub(crate) microphone: SessionMicrophone,
    pub(crate) inputs: Option<PanelInputs>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) cameras: Option<Vec<CameraChoice>>,
    pub(crate) fps: u16,
    #[serde(flatten)]
    pub(crate) pointer: PointerSetup,
    pub(crate) max_duration_seconds: u64,
    pub(crate) ask: bool,
    pub(crate) target_label: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PointerSetup {
    pub(crate) video_cursor: bool,
    pub(crate) screenshot_cursor: bool,
    pub(crate) collect_pointer_events: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CaptureSnapshot {
    pub(crate) revision: u64,
    pub(crate) operation_epoch: u64,
    pub(crate) default_quality: CaptureQuality,
    pub(crate) setup_required: bool,
    pub(crate) setup: Option<CaptureSetup>,
    pub(crate) toolbar: ToolbarSession,
    pub(crate) phase: CapturePhase,
    pub(crate) kind: CaptureKind,
    pub(crate) elapsed_ms: u64,
    pub(crate) commands: Vec<CaptureCommand>,
    pub(crate) capabilities: CaptureCapabilities,
    pub(crate) outcome: Option<CaptureOutcome>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) files: Option<PublishedFiles>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct PublishedFiles {
    pub(crate) saved: u8,
    pub(crate) total: u8,
    pub(crate) interrupted: u8,
}

impl PublishedFiles {
    pub(crate) const fn complete(self) -> bool {
        self.total > 0 && self.saved == self.total && self.interrupted == 0
    }
}

pub(crate) use crate::settings::{AppearancePreferences as UiPreferences, UiLocale};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct PreferencesPatch {
    #[serde(default, deserialize_with = "present")]
    pub(crate) theme: Option<crate::settings::AppearanceThemePreference>,
    #[serde(default, deserialize_with = "present")]
    pub(crate) locale: Option<UiLocale>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum DesktopError {
    Unavailable,
    Busy,
    Rejected,
    UntrustedWindow,
    InvalidPreferences,
    InvalidLayout,
    SourceUnavailable,
    InvalidSettings,
    StaleSettings,
    RecordingBusy,
    HotkeyUnavailable,
    MicrophoneUnavailable,
    CameraUnavailable,
    PreviewUnavailable,
    WindowLost,
}

/// Application coordination supplies validated state and admission. No OS handles cross this seam.
pub(crate) trait DesktopBackend: Send + Sync {
    #[cfg(all(windows, not(test)))]
    fn windows(&self) -> Result<Vec<PanelWindow>, DesktopError>;
    #[cfg(all(windows, not(test)))]
    fn pending_count(&self) -> Option<u32>;
    #[cfg(all(windows, not(test)))]
    fn result_snapshot(&self) -> Result<super::result::ResultSnapshot, DesktopError>;
    #[cfg(all(windows, not(test)))]
    fn result_image(&self, id: &str, thumbnail: bool) -> Result<Vec<u8>, DesktopError>;
    #[cfg(all(windows, not(test)))]
    fn result_action(
        &self,
        id: &str,
        action: super::result::ResultAction,
    ) -> Result<(), DesktopError>;
    fn snapshot(&self) -> Result<CaptureSnapshot, DesktopError>;
    fn command(&self, request: CaptureRequest) -> Result<(), DesktopError>;
    fn settings(
        &self,
        request: super::settings::SettingsRequest,
    ) -> Result<super::settings::SettingsSnapshot, DesktopError>;
    fn preferences(&self) -> Result<UiPreferences, DesktopError>;
    fn save_preferences(&self, patch: PreferencesPatch) -> Result<(), DesktopError>;
}

#[cfg(test)]
mod tests;

fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

#[cfg(test)]
mod wire_tests {
    use super::{CaptureOutcome, DesktopError, Permission};

    #[test]
    fn capability_and_refusal_categories_keep_the_shared_web_wire_values()
    -> Result<(), serde_json::Error> {
        for (value, wire) in [
            (Permission::Granted, "granted"),
            (Permission::Prompt, "prompt"),
            (Permission::Denied, "denied"),
            (Permission::NotRequired, "not-required"),
        ] {
            assert_eq!(serde_json::to_value(value)?, wire);
        }
        assert_eq!(
            serde_json::to_value(CaptureOutcome::PermissionDenied)?,
            "permission-denied"
        );
        assert_eq!(
            serde_json::to_value(DesktopError::UntrustedWindow)?,
            "untrusted-window"
        );
        Ok(())
    }
}
