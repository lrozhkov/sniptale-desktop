use super::super::resident::{
    AgentComponent, AgentStartupInputs, AgentStartupStatus, plan_agent_start,
};
use crate::settings::{ActiveSettings, OperatingMode};

#[test]
fn manual_mode_starts_a_gated_pipe_worker_for_later_reentry() {
    let inputs = AgentStartupInputs {
        install_repair_required: false,
        cache_schema_supported: true,
        active_settings: ActiveSettings::for_test_mode(OperatingMode::Manual),
    };
    let plan = plan_agent_start(&inputs);

    assert_eq!(plan.status, AgentStartupStatus::Operational);
    assert!(plan.components.contains(&AgentComponent::PipeServer));
    assert!(plan.components.contains(&AgentComponent::CaptureWorker));
    assert!(plan.components.contains(&AgentComponent::EncoderWorker));
}

mod initial_browser_handshake_tests {
    use crate::app::bridge::{
        InitialBrowserHandshake, InitialBrowserHandshakeError, read_initial_browser_handshake,
    };
    fn read(
        value: &serde_json::Value,
        origin: &str,
    ) -> Result<InitialBrowserHandshake, InitialBrowserHandshakeError> {
        let bytes = serde_json::to_vec(value).map_err(|_| InitialBrowserHandshakeError::Frame)?;
        let mut frame = u32::try_from(bytes.len())
            .map_err(|_| InitialBrowserHandshakeError::Frame)?
            .to_le_bytes()
            .to_vec();
        frame.extend(bytes);
        read_initial_browser_handshake(&mut std::io::Cursor::new(frame), origin)
    }
    #[test]
    fn handshake_compatibility_precedes_resident_startup() -> Result<(), Box<dyn std::error::Error>>
    {
        let fixtures = crate::protocol::native_handshake_fixture()?;
        let mut hello = fixtures["extensionHello"].clone();
        hello["settingsSchemaVersion"] = 2.into();
        hello["supportedSettingsSchemaVersions"] = serde_json::json!([1, 2]);
        let origin = "chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/";
        assert!(matches!(
            read(&hello, origin),
            Err(InitialBrowserHandshakeError::Incompatible(
                crate::protocol::OperationalErrorKind::HandshakeIncompatibleSettings
            ))
        ));
        assert!(matches!(
            read(
                &hello,
                "chrome-extension://bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb/"
            ),
            Err(InitialBrowserHandshakeError::Origin)
        ));
        Ok(())
    }

    #[test]
    fn handshake_compatibility_matches_browser_fixtures_at_both_admission_points()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::app::responses::{NativeHostSession, handshake_refusal, responses_for_message};
        use crate::protocol::parse_browser_message;
        use serde_json::json;
        let data = crate::protocol::native_handshake_fixture()?;
        let origin = "chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/";
        // The extension tests the cases that vary the app's reply.
        let mut cases: Vec<_> = data["helloCases"]
            .as_array()
            .ok_or("hello cases")?
            .iter()
            .filter(|case| case.get("app").is_none())
            .cloned()
            .collect();
        cases.extend([
            json!({"extension":{"extensionVersion":"0.0.1"},"expect":"extension-upgrade-required"}),
            json!({"extension":{"protocolVersion":3,"supportedProtocolVersions":[2,3]},"expect":"incompatible-protocol"}),
            json!({"extension":{"minAppVersion":"01.0.0"},"expect":"reject-malformed"}),
            json!({"extension":{"supportedProtocolVersions":[2,0]},"expect":"reject-malformed"}),
            json!({"extension":{"supportedProtocolVersions":[2,2,2,2,2,2,2,2,2]},"expect":"reject-malformed"}),
        ]);
        for case in cases {
            let mut hello = data["extensionHello"].clone();
            if let Some(fields) = case["extension"].as_object() {
                hello.as_object_mut().ok_or("hello")?.extend(fields.clone());
            }
            if case["expect"] == "app-upgrade-required" {
                // This boundary must still be above the installed app after a release.
                hello["minAppVersion"] = "65535.65535.65535".into();
            }
            let initial = read(&hello, origin);
            let message = parse_browser_message(&serde_json::to_vec(&hello)?);
            if case["expect"] == "reject-malformed" {
                assert!(matches!(
                    initial,
                    Err(InitialBrowserHandshakeError::Protocol(_))
                ));
                assert!(message.is_err());
                continue;
            }
            let mut session = NativeHostSession::default();
            session.bind_authenticated_origin(origin);
            let responses = responses_for_message(&mut session, &message?, &hello);
            assert_eq!(responses.len(), 1);
            if case["expect"] == "accept" {
                assert!(initial.is_ok());
                assert_eq!(responses[0]["type"], "app.hello");
                assert_eq!(responses[0]["protocolVersion"], hello["protocolVersion"]);
                assert_eq!(
                    responses[0]["settingsSchemaVersion"],
                    hello["settingsSchemaVersion"]
                );
            } else {
                let Err(InitialBrowserHandshakeError::Incompatible(kind)) = initial else {
                    return Err(format!("invalid admission for {case}").into());
                };
                let expected = &data["failures"][case["expect"].as_str().ok_or("expected")?];
                assert_eq!(handshake_refusal(kind), *expected, "{case}");
                assert_eq!(responses[0], *expected, "{case}");
            }
        }
        Ok(())
    }

    #[test]
    fn admission_binds_the_first_valid_hello_before_any_resident_side_effect()
    -> Result<(), Box<dyn std::error::Error>> {
        let fixtures: serde_json::Value = serde_json::from_str(include_str!(
            "../../../contracts/native/fixtures/positive/contract-fixtures.json"
        ))?;
        let hello = fixtures["ExtensionHelloMessage"].clone();
        let origin = format!(
            "chrome-extension://{}/",
            hello["extensionId"].as_str().ok_or("fixture identity")?
        );
        let admitted = read(&hello, &origin).map_err(|error| format!("{error:?}"))?;
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&admitted.payload)?,
            hello
        );
        assert_eq!(
            admitted.intent,
            crate::protocol::ConnectionIntent::Automatic
        );
        assert!(matches!(
            read(&hello, "chrome-extension://different/"),
            Err(InitialBrowserHandshakeError::Origin)
        ));
        let mut malformed = hello.clone();
        malformed["protocolVersion"] = serde_json::json!(1);
        assert!(matches!(
            read(&malformed, &origin),
            Err(InitialBrowserHandshakeError::Incompatible(
                crate::protocol::OperationalErrorKind::HandshakeIncompatibleProtocol
            ))
        ));
        let mut missing = hello.clone();
        missing
            .as_object_mut()
            .ok_or("fixture object")?
            .remove("capabilities");
        assert!(matches!(
            read(&missing, &origin),
            Err(InitialBrowserHandshakeError::Protocol(_))
        ));
        assert!(matches!(
            read(&fixtures["ExtensionPingMessage"], &origin),
            Err(InitialBrowserHandshakeError::NotHello)
        ));
        for frame in [
            vec![],
            vec![1, 0],
            vec![255, 255, 255, 255],
            vec![5, 0, 0, 0, b'{'],
        ] {
            assert!(matches!(
                read_initial_browser_handshake(&mut std::io::Cursor::new(frame), &origin),
                Err(InitialBrowserHandshakeError::Frame)
            ));
        }
        assert_eq!(
            InitialBrowserHandshakeError::Frame.phase(),
            "hello-read-rejected"
        );
        assert_eq!(
            InitialBrowserHandshakeError::Origin.phase(),
            "hello-origin-rejected"
        );
        assert_eq!(
            InitialBrowserHandshakeError::NotHello.phase(),
            "hello-contract-rejected"
        );
        Ok(())
    }
}
