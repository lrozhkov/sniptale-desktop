//! Bind the action to the complete set of undecided screenshots, including overflow.
use crate::tray::desktop::{
    model::DesktopError,
    result::{ResultScreenshot, ReviewBatch},
};

pub(super) fn require_target(
    settings: &crate::settings::ActiveSettings,
    target: &str,
) -> Result<(), DesktopError> {
    let registry = settings
        .browser_targets()
        .map_err(|_| DesktopError::Unavailable)?;
    if registry.targets().iter().any(|entry| entry.id == target) {
        Ok(())
    } else {
        Err(DesktopError::Rejected)
    }
}

fn eligible(item: &ResultScreenshot) -> bool {
    item.destination.is_none() && !item.saving && !item.rejected
}

pub(super) fn describe(rows: &[ResultScreenshot]) -> Option<ReviewBatch> {
    let mut ids: Vec<_> = rows
        .iter()
        .filter(|row| eligible(row))
        .map(|row| row.id.as_str())
        .collect();
    if ids.len() < 2 {
        return None;
    }
    ids.sort_unstable();
    if ids.windows(2).any(|pair| pair[0] == pair[1]) {
        return None;
    }
    // Capture IDs use the ASCII identifier alphabet. The separator cannot occur in an ID.
    let token = crate::transfer::hashing::sha256_hex(ids.join("\n").as_bytes());
    Some(ReviewBatch {
        count: ids.len(),
        token,
    })
}

/// Bind the recipient once for this decision. An interrupted assignment must
/// not undo other choices or prevent the remaining files from being sent.
pub(super) fn apply(
    rows: &[ResultScreenshot],
    token: &str,
    mut assign: impl FnMut(&str) -> bool,
    activate: impl FnOnce() -> bool,
) -> Result<(), DesktopError> {
    let batch = describe(rows)
        .filter(|proof| proof.token == token)
        .ok_or(DesktopError::Rejected)?;
    let assigned = rows
        .iter()
        .filter(|row| eligible(row) && assign(&row.id))
        .count();
    if assigned > 0 && activate() && assigned == batch.count {
        Ok(())
    } else {
        Err(DesktopError::Unavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tray::desktop::result::ResultDestination;

    #[test]
    fn only_a_registered_profile_can_receive_a_batch() -> Result<(), &'static str> {
        let settings = crate::settings::ActiveSettings::extension_managed_default();
        let receiver = crate::protocol::NativeControllerIdentity {
            extension_id: "a".repeat(32),
            browser_family: crate::protocol::BrowserFamily::Chromium,
            profile_key: "test-profile".to_owned(),
            document_id: None,
            connection_id: "test-connection".to_owned(),
        };
        let row = settings
            .register_browser_target(&receiver)
            .map_err(|_| "registry")?;
        assert_eq!(require_target(&settings, &row.id), Ok(()));
        assert_eq!(
            require_target(&settings, &"b".repeat(64)),
            Err(DesktopError::Rejected)
        );
        Ok(())
    }

    #[test]
    fn batch_binds_even_undisplayed_ids_but_never_an_existing_choice() -> Result<(), &'static str> {
        let mut rows: Vec<_> = (0..38)
            .map(|i| ResultScreenshot {
                id: format!("capture-{i}"),
                width: 1,
                height: 1,
                saving: i == 0,
                rejected: i == 1,
                destination: (i == 2).then(|| ResultDestination {
                    target_id: "chosen".to_owned(),
                    open_editor: false,
                }),
            })
            .collect();
        let initial = describe(&rows).ok_or("batch")?;
        assert_eq!(initial.count, 35);
        rows[0].id.push('a');
        rows.swap(1, 2);
        rows.swap(3, 4);
        assert_eq!(describe(&rows).ok_or("stable")?.token, initial.token);
        let mut sent = Vec::new();
        let mut activations = 0;
        assert!(
            apply(
                &rows,
                &initial.token,
                |id| {
                    sent.push(id.to_owned());
                    id != "capture-7"
                },
                || {
                    activations += 1;
                    true
                }
            )
            .is_err()
        );
        assert_eq!(sent.len(), 35);
        assert!(sent.contains(&"capture-37".to_owned()));
        assert_eq!(activations, 1);
        assert!(apply(&rows, &initial.token, |_| true, || true).is_ok());
        assert!(apply(&rows, &initial.token, |_| true, || false).is_err());
        rows[36].id.push('a');
        assert_ne!(describe(&rows).ok_or("new")?.token, initial.token);
        assert!(
            apply(
                &rows,
                &initial.token,
                |id| {
                    sent.push(id.to_owned());
                    true
                },
                || false
            )
            .is_err()
        );
        assert_eq!(sent.len(), 35);
        rows[36].id = rows[37].id.clone();
        assert!(describe(&rows).is_none());
        rows.truncate(4);
        assert!(describe(&rows).is_none());
        Ok(())
    }
}
