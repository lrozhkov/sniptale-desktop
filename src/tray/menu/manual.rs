//! First-party Manual-mode tray menu tree.

use super::{
    actions::{ShellActionId, TrayActionKind},
    model::{TrayMenu, TrayMenuEntry, TrayMenuItem},
};
use crate::tray::{
    TrayRecordingStatus,
    localization::{Localizer, TrayText},
};
use std::collections::BTreeMap;

#[must_use]
pub(crate) fn build_manual_menu(
    recording: TrayRecordingStatus,
    copy: &Localizer,
    shortcuts: &BTreeMap<String, String>,
) -> TrayMenu {
    let labels = MenuLabels { copy, shortcuts };
    let idle = recording == TrayRecordingStatus::Idle;
    let open = |id, label| labels.item(id, label, TrayActionKind::OpenSettings);
    TrayMenu::new(vec![
        TrayMenuEntry::item(
            TrayMenuItem::configured(
                "manual-status",
                "Sniptale Desktop",
                TrayActionKind::OpenSettings,
            )
            .with_enabled(false),
        ),
        TrayMenuEntry::item(
            TrayMenuItem::configured(
                manual_status_id(recording),
                copy.tray(TrayText::Status(recording)),
                TrayActionKind::OpenSettings,
            )
            .with_enabled(false),
        ),
        TrayMenuEntry::Separator,
        TrayMenuEntry::item(labels.item(
            ShellActionId::OpenCapturePanel,
            TrayText::OpenPanel,
            TrayActionKind::OpenCapturePanel,
        )),
        TrayMenuEntry::submenu(
            "manual-screenshot",
            copy.tray(TrayText::Screenshot),
            idle,
            labels.screenshots(idle),
        ),
        TrayMenuEntry::submenu(
            "manual-video",
            copy.tray(TrayText::Video),
            true,
            labels.video(recording),
        ),
        TrayMenuEntry::Separator,
        TrayMenuEntry::item(labels.item(
            ShellActionId::OpenResults,
            TrayText::Results,
            TrayActionKind::OpenResults,
        )),
        TrayMenuEntry::item(
            open(ShellActionId::RetryPendingSaves, TrayText::RetryPending).with_enabled(idle),
        ),
        TrayMenuEntry::item(labels.item(
            ShellActionId::OpenSaveFolder,
            TrayText::OpenFolder,
            TrayActionKind::OpenSaveFolder,
        )),
        TrayMenuEntry::item(open(ShellActionId::OpenSettings, TrayText::Settings)),
        TrayMenuEntry::Separator,
        TrayMenuEntry::item(labels.item(ShellActionId::Quit, TrayText::Quit, TrayActionKind::Quit)),
    ])
}

struct MenuLabels<'a> {
    copy: &'a Localizer,
    shortcuts: &'a BTreeMap<String, String>,
}

impl MenuLabels<'_> {
    fn item(&self, id: ShellActionId, label: TrayText, kind: TrayActionKind) -> TrayMenuItem {
        let shortcut = match id {
            ShellActionId::RecordingPause | ShellActionId::RecordingResume => {
                crate::settings::ManualHotkeyAction::RecordingPauseResume.as_str()
            }
            _ => id.as_str(),
        };
        TrayMenuItem::configured(id.as_str(), self.copy.tray(label), kind)
            .with_shortcut_label(self.shortcuts.get(shortcut).cloned())
            .with_offline_capable(true)
    }

    fn screenshots(&self, enabled: bool) -> Vec<TrayMenuEntry> {
        [
            (ShellActionId::ScreenshotScreen, TrayText::Screen),
            (
                ShellActionId::ScreenshotActiveWindow,
                TrayText::ActiveWindow,
            ),
            (ShellActionId::ScreenshotAllScreens, TrayText::AllScreens),
            (ShellActionId::ScreenshotRegion, TrayText::Region),
        ]
        .into_iter()
        .map(|(id, label)| {
            TrayMenuEntry::item(
                self.item(id, label, TrayActionKind::CaptureScreenshot)
                    .with_enabled(enabled),
            )
        })
        .collect()
    }

    fn video(&self, recording: TrayRecordingStatus) -> Vec<TrayMenuEntry> {
        let active = recording == TrayRecordingStatus::Recording;
        let paused = recording == TrayRecordingStatus::Paused;
        let start = |id, label| {
            TrayMenuEntry::item(
                self.item(id, label, TrayActionKind::StartRecording)
                    .with_enabled(recording == TrayRecordingStatus::Idle),
            )
        };
        vec![
            start(ShellActionId::RecordingStartScreen, TrayText::RecordScreen),
            start(
                ShellActionId::RecordingStartActiveWindow,
                TrayText::RecordWindow,
            ),
            start(ShellActionId::RecordingStartRegion, TrayText::RecordRegion),
            TrayMenuEntry::Separator,
            TrayMenuEntry::item(
                self.item(
                    ShellActionId::RecordingPause,
                    TrayText::Pause,
                    TrayActionKind::PauseRecording,
                )
                .with_enabled(active),
            ),
            TrayMenuEntry::item(
                self.item(
                    ShellActionId::RecordingResume,
                    TrayText::Resume,
                    TrayActionKind::ResumeRecording,
                )
                .with_enabled(paused),
            ),
            TrayMenuEntry::item(
                self.item(
                    ShellActionId::RecordingStop,
                    TrayText::Stop,
                    TrayActionKind::StopRecording,
                )
                .with_enabled(active || paused || recording == TrayRecordingStatus::Preparing),
            ),
            TrayMenuEntry::Separator,
            TrayMenuEntry::item(
                self.item(
                    ShellActionId::RecordingCancel,
                    TrayText::Discard,
                    TrayActionKind::StopRecording,
                )
                .with_enabled(active || paused),
            ),
        ]
    }
}

const fn manual_status_id(status: TrayRecordingStatus) -> &'static str {
    match status {
        TrayRecordingStatus::Idle => "manual-idle",
        TrayRecordingStatus::Preparing => "manual-preparing",
        TrayRecordingStatus::Recording => "manual-recording",
        TrayRecordingStatus::Paused => "manual-paused",
        TrayRecordingStatus::Finalizing => "manual-finalizing",
    }
}
