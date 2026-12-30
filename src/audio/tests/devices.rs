use super::{available_microphone, available_system};
use crate::audio::{
    AudioUnavailableReason,
    devices::{
        AudioEndpoint, AudioEndpointState, AudioPlanError, AudioSourceMode, AudioSourceRequest,
        select_sources, summarize_capabilities,
    },
};

#[test]
fn selected_microphone_key_never_falls_back_to_other_devices() {
    use crate::audio::{microphone_key, resolve_microphone};
    let other = AudioEndpoint::microphone("other", "USB", true, AudioEndpointState::Available);
    let selected = AudioEndpoint::microphone("wanted", "USB", false, AudioEndpointState::Available);
    let key = microphone_key("wanted");
    let summary = summarize_capabilities(&[other.clone(), selected]);
    assert_eq!(
        resolve_microphone(Some(&key), &summary).as_deref(),
        Some("wanted")
    );
    let missing = summarize_capabilities(&[other]);
    assert_eq!(resolve_microphone(Some(&key), &missing), None);
    assert_eq!(resolve_microphone(None, &missing).as_deref(), Some("other"));
}

#[test]
fn default_microphone_must_be_unambiguous_and_available() {
    use crate::audio::resolve_microphone;
    let mut summary = summarize_capabilities(&[available_microphone("primary", true)]);
    summary.microphone_devices[0].is_default = false;
    assert_eq!(resolve_microphone(None, &summary), None);
    summary.microphone_devices[0].is_default = true;
    summary.microphone_devices[0].available = false;
    assert_eq!(resolve_microphone(None, &summary), None);
    summary.microphone_devices[0].available = true;
    let mut second = summary.microphone_devices[0].clone();
    second.id = "second".into();
    summary.microphone_devices.push(second);
    assert_eq!(resolve_microphone(None, &summary), None);
}

#[test]
fn audio_capabilities_fail_closed_without_available_endpoints() {
    let summary = summarize_capabilities(&[]);

    assert!(!summary.supports_microphone);
    assert!(!summary.supports_system_audio);
    assert!(!summary.supports_mixed_audio);
    assert_eq!(
        summary.unavailable_reasons,
        vec![AudioUnavailableReason::UnsupportedCapability]
    );
}

#[test]
fn capabilities_require_available_sources_for_mixed_audio() {
    let endpoints = [
        AudioEndpoint::microphone(
            "mic-default",
            "Default Mic",
            true,
            AudioEndpointState::PermissionDenied,
        ),
        AudioEndpoint::microphone(
            "policy-denied",
            "Policy Denied Mic",
            false,
            AudioEndpointState::PolicyDenied,
        ),
        available_system(),
    ];

    let summary = summarize_capabilities(&endpoints);

    assert!(!summary.supports_microphone);
    assert!(summary.supports_system_audio);
    assert!(!summary.supports_mixed_audio);
    assert_eq!(
        summary.unavailable_reasons,
        vec![
            AudioUnavailableReason::PermissionDenied,
            AudioUnavailableReason::PolicyDenied
        ]
    );
    assert!(!summary.microphone_devices[0].available);
}

#[test]
fn requested_microphone_id_does_not_fallback_to_another_device() {
    let endpoints = [
        AudioEndpoint::microphone(
            "requested",
            "Requested Mic",
            true,
            AudioEndpointState::Unplugged,
        ),
        available_microphone("alternate", false),
        available_system(),
    ];
    let request = AudioSourceRequest {
        mode: AudioSourceMode::Mixed,
        microphone_id: Some("requested"),
    };

    assert!(matches!(
        select_sources(request, &endpoints),
        Err(AudioPlanError::SourceUnavailable(
            AudioUnavailableReason::AudioSourceLost
        ))
    ));
}
