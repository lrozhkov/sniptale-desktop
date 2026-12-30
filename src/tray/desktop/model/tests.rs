use super::*;
use serde_json::json;

#[test]
fn selected_window_accepts_only_an_opaque_key_and_a_bounded_preset() -> Result<(), serde_json::Error>
{
    let key = [7_u8; 32];
    for size in [
        json!("current"),
        json!("maximized"),
        json!({"width":1920,"height":1080}),
    ] {
        let value = json!({"window":{"key":key,"size":size}});
        let session: VideoSession = serde_json::from_value(value.clone())?;
        assert_eq!(serde_json::to_value(session)?, value);
    }
    for size in [
        json!(null),
        json!("auto"),
        json!({"width":0,"height":1080}),
        json!({"width":1920,"height":1081}),
        json!({"width":9000,"height":1080}),
        json!({"width":1920,"height":1080,"x":1}),
    ] {
        assert!(serde_json::from_value::<SessionWindow>(json!({"key":key,"size":size})).is_err());
    }
    for value in [
        json!({"window":null}),
        json!({"window":{"key":[1],"size":"current"}}),
        json!({"window":{"key":key,"size":"current","handle":1}}),
    ] {
        assert!(serde_json::from_value::<VideoSession>(value).is_err());
    }
    assert!(
        serde_json::from_value::<CaptureRequest>(json!({"command":"windows","path":"x"})).is_err()
    );
    Ok(())
}

#[test]
fn capture_request_rejects_foreign_fields_and_incompatible_options() {
    for mut value in [
        json!({"command":"start","expectedSession":0,"options":{"kind":"screenshot","target":"display","quality":"high"}}),
        json!({"command":"start","expectedSession":0,"options":{"kind":"video","target":"region"}}),
        json!({"command":"start","expectedSession":0,"options":{"kind":"video","target":"region","quality":"medium"}}),
        json!({"command":"start","expectedSession":0,"options":{"kind":"video","target":"region","quality":"high","path":"private"}}),
        json!({"command":"pause","options":{}}),
        json!({"command":"stop","operationId":"foreign"}),
        json!({"command":"start","expectedSession":0,"options":{"kind":"screenshot","target":"all-screens"}}),
        json!({"command":"execute","args":[]}),
        json!({"command":"start","expectedSession":0,"options":null}),
        json!({"command":"start","expectedSession":0,"options":{"kind":"screenshot","target":null}}),
    ] {
        value["expectedEpoch"] = json!(0);
        assert!(
            serde_json::from_value::<CaptureRequest>(value.clone()).is_err(),
            "{value}"
        );
    }
}

#[test]
fn session_options_are_typed_and_never_name_a_device_or_target() -> Result<(), serde_json::Error> {
    let valid = json!({"command":"start","expectedSession":0,"expectedEpoch":2,"options":{
        "kind":"video","target":"region","quality":"balanced",
        "session":{"fps":"fps60","audio":"mixed","cursor":true,"collectPointerEvents":false,"maxDurationSeconds":43200,"delivery":"local"}
    }});
    let request: CaptureRequest = serde_json::from_value(valid.clone())?;
    assert_eq!(serde_json::to_value(request)?, valid);
    for invalid in [
        json!({"cursor":"no"}),
        json!({"fps":60}),
        json!({"fps":"fps90"}),
        json!({"audio":"default"}),
        json!({"microphone":null}),
        json!({"microphone":{"device":[0,1]}}),
        json!({"microphone":"external"}),
        json!({"microphoneLevel":0}),
        json!({"systemLevel":101}),
        json!({"systemLevel":0.5}),
        json!({"collectPointerEvents":null}),
        json!({"maxDurationSeconds":0}),
        json!({"maxDurationSeconds":43201}),
        json!({"maxDurationSeconds":1.5}),
        json!({"maxDurationSeconds":null}),
        json!({"microphoneDeviceId":"foreign"}),
        json!({"delivery":"browser"}),
        json!({"targetId":"foreign"}),
        json!({"path":"foreign"}),
        json!(null),
    ] {
        let mut bad = valid.clone();
        bad["options"]["session"] = invalid;
        assert!(serde_json::from_value::<CaptureRequest>(bad).is_err());
    }
    let mut screenshot = valid;
    screenshot["options"] =
        json!({"kind":"screenshot","target":"region","session":{"audio":"mixed"}});
    assert!(serde_json::from_value::<CaptureRequest>(screenshot).is_err());
    Ok(())
}

#[test]
fn capture_request_accepts_only_the_internal_typed_actions() -> Result<(), serde_json::Error> {
    for command in ["pause", "resume", "stop", "discard"] {
        let value = json!({"command":command,"expectedEpoch":0});
        let request: CaptureRequest = serde_json::from_value(value.clone())?;
        assert_eq!(serde_json::to_value(request)?, value);
    }
    for target in ["region", "display", "window"] {
        for options in [
            json!({"kind":"screenshot","target":target}),
            json!({"kind":"video","target":target,"quality":"balanced"}),
        ] {
            let value =
                json!({"command":"start","expectedSession":0,"options":options,"expectedEpoch":0});
            let request: CaptureRequest = serde_json::from_value(value.clone())?;
            assert_eq!(serde_json::to_value(request)?, value);
        }
    }
    Ok(())
}

#[test]
fn preference_updates_reject_nulls_unknown_locales_and_extra_fields()
-> Result<(), serde_json::Error> {
    for value in [
        json!({"theme":null}),
        json!({"locale":null}),
        json!({"theme":"dark","locale":"xx"}),
        json!({"theme":"dark","destination":"foreign"}),
    ] {
        assert!(
            serde_json::from_value::<PreferencesPatch>(value.clone()).is_err(),
            "{value}"
        );
    }
    let patch: PreferencesPatch = serde_json::from_value(json!({"locale":"ru"}))?;
    assert_eq!(patch.theme, None);
    assert_eq!(patch.locale, Some(UiLocale::Russian));
    Ok(())
}

#[test]
fn capture_commands_require_a_nonnegative_integer_operation_epoch() {
    for epoch in [json!(null), json!(-1), json!(1.5), json!("1")] {
        assert!(
            serde_json::from_value::<CaptureRequest>(
                json!({"command":"discard","expectedEpoch":epoch})
            )
            .is_err()
        );
    }
    assert!(serde_json::from_value::<CaptureRequest>(json!({"command":"discard"})).is_err());
}

#[test]
fn configure_requires_a_typed_versioned_toolbar_draft() -> Result<(), serde_json::Error> {
    let valid = json!({"command":"configure","expectedSession":7,"overrides":{
        "video":{"fps":"fps24","maxDurationSeconds":1,"delivery":"ask"},
        "screenshotCursor":false,"quality":"high"
    }});
    let request: CaptureRequest = serde_json::from_value(valid.clone())?;
    assert_eq!(serde_json::to_value(request)?, valid);
    for overrides in [
        json!({}),
        json!({"video":null}),
        json!({"video":{},"quality":null}),
        json!({"video":{},"screenshotCursor":null}),
        json!({"video":{"maxDurationSeconds":43201}}),
        json!({"video":{"delivery":"browser"}}),
        json!({"video":{"targetId":"foreign"}}),
        json!({"video":{},"path":"foreign"}),
    ] {
        let mut bad = valid.clone();
        bad["overrides"] = overrides;
        assert!(serde_json::from_value::<CaptureRequest>(bad).is_err());
    }
    for value in [
        json!({"command":"configure","overrides":{"video":{}}}),
        json!({"command":"start","expectedEpoch":0,"options":{"kind":"screenshot","target":"region"}}),
    ] {
        assert!(serde_json::from_value::<CaptureRequest>(value).is_err());
    }
    Ok(())
}

#[test]
fn sets_only_accept_distinct_ordered_cameras_and_windows() -> Result<(), serde_json::Error> {
    let key = [3u8; 32];
    let choice = json!({"kind":"window","selection":{"key":key,"size":"current"}});
    let camera = json!({"kind":"camera","key":key,"preview":false});
    let other = json!({"kind":"camera","key":vec![5u8;32],"preview":true,"mode":{"width":1280,"height":720,"fps":30}});
    let ordered = json!([choice, camera, other]);
    let input = serde_json::from_value::<SessionSources>(ordered.clone())?;
    assert_eq!(serde_json::to_value(input)?, ordered);
    for invalid in [
        json!([]),
        json!([choice, choice]),
        json!([camera, camera]),
        json!([camera, choice]),
        json!([choice, camera, other, choice]),
        json!([{"kind":"camera","key":key,"preview":false,"mode":null}]),
        json!([{"kind":"camera","key":key,"preview":false,"device":"usb"}]),
        json!([{"kind":"camera","key":key,"preview":true},other]),
        json!([{"kind":"camera","key":key,"preview":false,"mode":{"width":1921,"height":1080,"fps":30}}]),
    ] {
        assert!(serde_json::from_value::<SessionSources>(invalid).is_err());
    }
    for invalid in [
        json!({"command":"cameras","activate":true}),
        json!({"command":"formats","key":[2]}),
        json!({"command":"formats","key":key,"index":0}),
    ] {
        assert!(serde_json::from_value::<CaptureRequest>(invalid).is_err());
    }
    Ok(())
}

#[test]
fn receipt_and_screenshot_delivery_reject_injected_or_ambiguous_values()
-> Result<(), serde_json::Error> {
    let open = json!({"command":"open-folder","expectedEpoch":17});
    assert_eq!(
        serde_json::from_value::<CaptureRequest>(open)?,
        CaptureRequest::OpenFolder { expected_epoch: 17 }
    );
    for invalid in [
        json!({"command":"open-folder","expectedEpoch":17,"path":"x"}),
        json!({"command":"open-folder","expectedEpoch":17,"id":"x"}),
        json!({"command":"open-folder","expectedEpoch":-1}),
        json!({"command":"open-folder"}),
    ] {
        assert!(serde_json::from_value::<CaptureRequest>(invalid).is_err());
    }
    let input = json!({"video":{"delivery":"local"},"screenshotDelivery":"ask"});
    let options = serde_json::from_value::<ToolbarOverrides>(input)?;
    assert_eq!(options.screenshot_delivery, Some(SessionDelivery::Ask));
    assert_eq!(options.video.delivery, Some(SessionDelivery::Local));
    for delivery in [
        json!("profile"),
        json!(null),
        json!(false),
        json!("arbitrary-target"),
    ] {
        assert!(
            serde_json::from_value::<ToolbarOverrides>(
                json!({"video":{},"screenshotDelivery":delivery})
            )
            .is_err()
        );
    }
    Ok(())
}

#[test]
fn send_all_only_accepts_a_target_without_editor_or_override_fields()
-> Result<(), serde_json::Error> {
    use crate::tray::desktop::result::ResultAction;
    let target = "a".repeat(64);
    let value = json!({"action":"send-all","targetId":target});
    assert_eq!(
        serde_json::from_value::<ResultAction>(value)?,
        ResultAction::SendAll {
            target_id: target.clone()
        }
    );
    for invalid in [
        json!({"action":"send-all"}),
        json!({"action":"send-all","targetId":null}),
        json!({"action":"send-all","targetId":target,"openEditor":true}),
        json!({"action":"send-all","targetId":target,"ids":["x"]}),
    ] {
        assert!(serde_json::from_value::<ResultAction>(invalid).is_err());
    }
    Ok(())
}
