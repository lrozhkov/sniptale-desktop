//! The result window chooses an entire local recording. Individual members never become targets.
use crate::{
    recording::{RecordingTransferStore, SetChoice, SetReview, source_set::SourceRole},
    settings::ActiveSettings,
    tray::desktop::{
        model::DesktopError,
        result::{ResultAction, ResultSet},
    },
};

fn project(item: SetReview) -> ResultSet {
    let mut row = ResultSet {
        id: item.id,
        created_ms: item.created_ms,
        windows: 0,
        cameras: 0,
        display: false,
        target_id: item.target_id,
        stage: item.stage,
        ready: item.ready,
        open_editor: item.open_editor,
    };
    for role in item.roles {
        match role {
            SourceRole::Camera => row.cameras += 1,
            SourceRole::Window => row.windows += 1,
            SourceRole::Screen | SourceRole::Region => row.display = true,
        }
    }
    row
}

pub(super) fn sets() -> Result<Vec<ResultSet>, DesktopError> {
    let items = RecordingTransferStore::open_default()
        .and_then(|store| store.set_reviews())
        .map_err(|_| DesktopError::Unavailable)?;
    Ok(items.into_iter().map(project).collect())
}

pub(super) fn choice(action: &ResultAction) -> Option<SetChoice<'_>> {
    match action {
        ResultAction::KeepSet => Some(SetChoice::Keep),
        ResultAction::WithdrawSet => Some(SetChoice::Withdraw),
        ResultAction::SendSet {
            target_id,
            open_editor,
        } => Some(SetChoice::Send {
            target: target_id,
            open_editor: *open_editor,
        }),
        _ => None,
    }
}

pub(super) fn apply(
    settings: &ActiveSettings,
    id: &str,
    action: SetChoice<'_>,
) -> Result<(), DesktopError> {
    let selected = if let SetChoice::Send { target, .. } = &action {
        let registry = settings
            .browser_targets()
            .map_err(|_| DesktopError::Unavailable)?;
        if !registry.targets().iter().any(|entry| entry.id == *target) {
            return Err(DesktopError::Rejected);
        }
        Some(*target)
    } else {
        None
    };
    RecordingTransferStore::open_default()
        .map_err(|_| DesktopError::Unavailable)?
        .choose_set(id, action)
        .map_err(|_| DesktopError::Rejected)?;
    if let Some(target) = selected {
        settings
            .activate_browser_delivery(target)
            .map_err(|_| DesktopError::Unavailable)?;
    }
    Ok(())
}
