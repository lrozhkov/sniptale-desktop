//! Native wire versions, product minima and bounded message formats.

use super::{ExtensionHelloMessage, OperationalErrorKind, ParseError, errors::ParseErrorKind};

pub(crate) const PROTOCOL_VERSION: u16 = 2;
pub(crate) const SETTINGS_SCHEMA_VERSION: u16 = 1;
pub(crate) const CACHE_SCHEMA_VERSION: u16 = 1;

#[cfg(test)]
pub(crate) const MIN_SUPPORTED_APP_VERSION: &str = "0.1.0";
pub(crate) const MIN_SUPPORTED_EXTENSION_VERSION: &str = "0.1.0";
pub(super) const REQUIRED_CAPABILITIES: [&str; 2] = ["desktop-settings-v1", "durable-media-ack-v1"];

pub(crate) const HOST_TO_EXTENSION_MAX_MESSAGE_BYTES: usize = 1_048_576;
#[cfg(test)]
pub(crate) const EXTENSION_TO_HOST_CHROMIUM_MAX_MESSAGE_BYTES: usize = 64 * 1024 * 1024;
pub(crate) const EXTENSION_TO_HOST_CONTROL_MAX_MESSAGE_BYTES: usize = 1_048_576;
pub(crate) const EXTENSION_TO_HOST_MAX_MESSAGE_BYTES: usize =
    EXTENSION_TO_HOST_CONTROL_MAX_MESSAGE_BYTES;
pub(crate) const MESSAGE_TARGET_MAX_JSON_UTF8_BYTES: usize = 900 * 1024;
pub(crate) const CHUNK_RAW_BYTES: u64 = 512 * 1024;
pub(crate) const CHUNK_MAX_BASE64_CHARS: usize = 700_000;
pub(crate) const SCREENSHOT_MAX_TOTAL_BYTES: u64 = 256 * 1024 * 1024;
pub(crate) const RECORDING_MAX_TOTAL_BYTES: u64 = 8 * 1024 * 1024 * 1024;

pub(crate) const MAX_ID_BYTES: usize = 128;
pub(crate) const MAX_FILENAME_BYTES: usize = 180;
pub(crate) const MAX_MICROPHONE_DEVICES: usize = 32;
pub(crate) const MAX_TRAY_ACTIONS: usize = 64;
pub(crate) const MAX_TRAY_SHORTCUT_PRIORITY_LABELS: usize = 64;
pub(crate) const MAX_UNAVAILABLE_REASONS: usize = 32;
pub(crate) const MAX_SETTINGS_WARNINGS: usize = 32;
pub(crate) const MAX_WARNING_FIELD_CHARS: usize = 80;
pub(crate) const MAX_WARNING_MESSAGE_CHARS: usize = 240;

fn product_version(value: &str) -> Option<[u16; 3]> {
    let mut parts = value.split('.');
    let mut version = [0; 3];
    for number in &mut version {
        let part = parts.next()?;
        if (part.len() > 1 && part.starts_with('0')) || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *number = part.parse().ok()?;
    }
    parts.next().is_none().then_some(version)
}

type Pair = [u16; 2];
const NATIVE_PAIR: Pair = [PROTOCOL_VERSION, SETTINGS_SCHEMA_VERSION];

/// Independent support lists do not imply that every combination is implemented.
fn select_pair(
    extension: &[Pair],
    desktop: &[Pair],
    explicit: bool,
) -> Result<Pair, OperationalErrorKind> {
    let mut common = false;
    let mut selected = None;
    for &pair in extension {
        if !explicit && pair[0] != PROTOCOL_VERSION {
            continue;
        }
        if desktop.iter().any(|other| other[0] == pair[0]) {
            common = true;
            if (explicit || pair == NATIVE_PAIR) && desktop.contains(&pair) {
                selected = selected.max(Some(pair));
            }
        }
    }
    selected.ok_or(if common {
        OperationalErrorKind::HandshakeIncompatibleSettings
    } else {
        OperationalErrorKind::HandshakeIncompatibleProtocol
    })
}

impl ExtensionHelloMessage {
    pub(super) fn validate_offer(&self) -> Result<(), ParseError> {
        let valid_list = |items: &[u16]| items.len() <= 8 && !items.contains(&0);
        if self.protocol_version == 0
            || self.settings_schema_version == 0
            || !valid_list(&self.supported_protocol_versions)
            || !valid_list(&self.supported_settings_schema_versions)
            || self.capabilities.len() > 16
            || self.capabilities.iter().any(|token| token.len() > 64)
            || product_version(&self.extension_version).is_none()
            || product_version(&self.min_app_version).is_none()
        {
            return Err(ParseError::without_field(
                ParseErrorKind::MalformedJson,
                "invalid browser hello",
            ));
        }
        Ok(())
    }

    pub(crate) fn check_compatibility(&self) -> Result<(), OperationalErrorKind> {
        use OperationalErrorKind as Failure;
        if !REQUIRED_CAPABILITIES
            .iter()
            .all(|token| self.capabilities.iter().any(|cap| cap == token))
            || !self
                .supported_protocol_versions
                .contains(&self.protocol_version)
        {
            return Err(Failure::HandshakeIncompatibleProtocol);
        }
        if !self
            .supported_settings_schema_versions
            .contains(&self.settings_schema_version)
        {
            return Err(Failure::HandshakeIncompatibleSettings);
        }
        // The existing hello pins a single pair. It has no explicit negotiation field.
        select_pair(
            &[[self.protocol_version, self.settings_schema_version]],
            &[NATIVE_PAIR],
            false,
        )?;
        let version = |s: &str| product_version(s).ok_or(Failure::MalformedMessage);
        if version(env!("CARGO_PKG_VERSION"))? < version(&self.min_app_version)? {
            return Err(Failure::AppUpgradeRequired);
        }
        if version(&self.extension_version)? < version(MIN_SUPPORTED_EXTENSION_VERSION)? {
            return Err(Failure::ExtensionUpgradeRequired);
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) fn native_handshake_fixture() -> Result<serde_json::Value, serde_json::Error> {
    serde_json::from_str(include_str!(
        "../../contracts/native/fixtures/native-handshake-v1.json"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handshake_compatibility_selects_only_complete_pairs()
    -> Result<(), Box<dyn std::error::Error>> {
        let fixtures = crate::protocol::native_handshake_fixture()?;
        for case in fixtures["pairCases"].as_array().ok_or("pair cases")? {
            let extension: Vec<Pair> = serde_json::from_value(case["extension"].clone())?;
            let desktop: Vec<Pair> = serde_json::from_value(case["desktop"].clone())?;
            let explicit = case["explicit"].as_bool().ok_or("explicit negotiation")?;
            let result = match select_pair(&extension, &desktop, explicit) {
                Ok(pair) => serde_json::to_value(pair)?,
                Err(kind) => serde_json::to_value(kind.descriptor().public_code)?,
            };
            assert_eq!(result, case["expect"], "{}", case["id"]);
        }
        Ok(())
    }

    #[test]
    fn wire_versions_require_three_canonical_manifest_numbers() {
        assert_eq!(product_version("0.1.65535"), Some([0, 1, 65535]));
        assert!(product_version("1.10.0") > product_version("1.9.9"));
        for invalid in [
            "",
            "1",
            "1.2",
            "1.2.",
            "1.02.3",
            "+1.2.3",
            "1.2.3.4",
            "1.2.65536",
            "1.2.3-alpha.1",
            "1.2.3+build",
            "1.2.3 ",
        ] {
            assert_eq!(product_version(invalid), None, "{invalid}");
        }
    }
}
