use std::error::Error;

use serde_json::{Value, json};

use super::{
    super::{MESSAGE_TARGET_MAX_JSON_UTF8_BYTES, WireMessage, parse_wire_message},
    MAX_BYTES, MAX_CHUNK_BYTES, MAX_RESOURCES, MAX_SAFE_INTEGER, RenderErrorCode,
};

pub(crate) fn native_examples() -> Result<Value, Box<dyn Error>> {
    Ok(serde_json::from_str(include_str!(
        "../../../contracts/native/fixtures/positive/contract-fixtures.json"
    ))?)
}

pub(crate) fn examples() -> Result<Value, Box<dyn Error>> {
    Ok(serde_json::from_str(include_str!(
        "../../../contracts/native/fixtures/render-jobs-v1.json"
    ))?)
}

fn message(kind: &str, op: &str) -> Result<Value, Box<dyn Error>> {
    examples()?["pairs"]
        .as_array()
        .ok_or("missing pairs")?
        .iter()
        .find(|pair| pair[kind][kind]["op"] == op)
        .map(|pair| pair[kind].clone())
        .ok_or_else(|| "missing operation".into())
}

fn roundtrip(raw: &Value) -> Result<WireMessage, Box<dyn Error>> {
    let message = parse_wire_message(&serde_json::to_vec(raw)?)?;
    assert_eq!(&serde_json::to_value(&message)?, raw);
    Ok(message)
}

fn reject_changes(raw: &Value, changes: &[(&str, Value)]) -> Result<(), Box<dyn Error>> {
    for (path, replacement) in changes {
        let mut candidate = raw.clone();
        let (parent, name) = path.rsplit_once('/').ok_or("invalid path")?;
        let target = candidate.pointer_mut(parent).ok_or("missing parent")?;
        target[name] = replacement.clone();
        assert!(
            parse_wire_message(&serde_json::to_vec(&candidate)?).is_err(),
            "accepted {path}"
        );
    }
    Ok(())
}

#[test]
fn shared_pairs_roundtrip_and_negative_examples_fail() -> Result<(), Box<dyn Error>> {
    let fixtures = examples()?;
    let pairs = fixtures["pairs"].as_array().ok_or("missing pairs")?;
    let invalid = fixtures["invalid"]
        .as_array()
        .ok_or("missing negative examples")?;
    assert!(!pairs.is_empty() && !invalid.is_empty());
    for pair in pairs {
        let WireMessage::ExtensionRenderRequest(request) = roundtrip(&pair["request"])? else {
            return Err("wrong request type".into());
        };
        let WireMessage::AppRenderReply(reply) = roundtrip(&pair["reply"])? else {
            return Err("wrong reply type".into());
        };
        assert_eq!(request.connection_id, reply.connection_id);
        assert_eq!(request.request_id, reply.request_id);
    }
    for (index, raw) in invalid.iter().enumerate() {
        assert!(
            parse_wire_message(&serde_json::to_vec(raw)?).is_err(),
            "accepted example {index}"
        );
    }
    Ok(())
}

#[test]
fn app_hello_and_capabilities_require_a_closed_offer() -> Result<(), Box<dyn Error>> {
    let positive = native_examples()?;
    let mut hello = positive["AppHelloMessage"].clone();
    roundtrip(&hello)?;
    let offer = examples()?["offer"].clone();
    hello["capabilities"]["renderJobs"] = offer.clone();
    roundtrip(&hello)?;
    reject_changes(
        &hello,
        &[
            ("/capabilities/renderJobs", Value::Null),
            ("/capabilities/renderJobs/protocol", json!("render-jobs-v2")),
            ("/capabilities/renderJobs/profiles/0/maxFps", json!(121)),
            (
                "/capabilities/renderJobs/profiles/0/video",
                json!({"avc":null}),
            ),
            ("/capabilities/renderJobs/endpoint", json!(true)),
        ],
    )?;

    let reply = message("reply", "capabilities")?;
    let profile = &offer["profiles"][0];
    let mut other = profile.clone();
    other["encoder"] = json!("other");
    reject_changes(
        &reply,
        &[
            ("/reply/offer/recipeVersion", json!(2)),
            ("/reply/offer/engine", json!("a.b")),
            ("/reply/offer/features", json!(["x", "x"])),
            ("/reply/offer/maxBytes", json!(MAX_BYTES + 1)),
            ("/reply/offer/maxChunkBytes", json!(MAX_CHUNK_BYTES + 1)),
            ("/reply/offer/profiles", json!([])),
            ("/reply/offer/profiles", json!([profile, other])),
            ("/reply/offer/profiles/0/maxHeight", json!(0)),
            ("/reply/offer/profiles/0/encoder", json!("")),
            ("/reply/offer/profiles/0/control", json!("unknown")),
        ],
    )
}

#[test]
fn envelopes_bind_uuid_v4_and_session_and_limit_raw_bytes() -> Result<(), Box<dyn Error>> {
    for (kind, op) in [("request", "capabilities"), ("reply", "error")] {
        let mut raw = message(kind, op)?;
        raw["requestId"] = json!("a00000ff-0011-4000-bfff-000000000001");
        raw["connectionId"] = json!("A_9-".repeat(24));
        roundtrip(&raw)?;
        reject_changes(
            &raw,
            &[
                ("/protocol", json!("render-jobs-v2")),
                ("/requestId", json!("a00000ff-0011-5000-bfff-000000000001")),
                ("/requestId", json!("a00000ff-0011-4000-cfff-000000000001")),
                ("/requestId", json!("A00000ff-0011-4000-bfff-000000000001")),
                ("/requestId", json!("a00000ff00011-4000-bfff-000000000001")),
                ("/requestId", json!("a00000ff-0011-4000-bfff-00000000001")),
                ("/connectionId", json!("a.b")),
                ("/connectionId", json!("a".repeat(97))),
                ("/path", json!("forbidden")),
            ],
        )?;
        let mut bytes = serde_json::to_vec(&raw)?;
        bytes.resize(MESSAGE_TARGET_MAX_JSON_UTF8_BYTES, b' ');
        parse_wire_message(&bytes)?;
        bytes.push(b' ');
        assert!(parse_wire_message(&bytes).is_err());
    }
    Ok(())
}

#[test]
fn duplicated_fields_and_unexpected_arguments_are_rejected() -> Result<(), Box<dyn Error>> {
    let request = message("request", "capabilities")?;
    let text = serde_json::to_string(&request)?;
    for (key, value) in [("connectionId", "other"), ("op", "capabilities")] {
        let field = format!(r#""{key}":"#);
        let duplicate = text.replacen(&field, &format!(r#"{field}"{value}",{field}"#), 1);
        assert!(parse_wire_message(duplicate.as_bytes()).is_err());
    }
    reject_changes(
        &request,
        &[
            ("/request/any", json!(42)),
            ("/request/op", json!("publish")),
            ("/request", json!(["capabilities"])),
        ],
    )
}

#[test]
fn refusal_preserves_the_request_and_connection_only() -> Result<(), Box<dyn Error>> {
    let raw = message("request", "prepare")?;
    let WireMessage::ExtensionRenderRequest(request) = roundtrip(&raw)? else {
        return Err("wrong request type".into());
    };
    assert!(!format!("{request:?}").contains(&request.request_id));
    for (code, label) in [
        (RenderErrorCode::Denied, "denied"),
        (RenderErrorCode::Unsupported, "unsupported"),
        (RenderErrorCode::Stale, "stale"),
    ] {
        let reply = serde_json::to_value(request.error_reply(code))?;
        assert_eq!(reply["requestId"], raw["requestId"]);
        assert_eq!(reply["connectionId"], raw["connectionId"]);
        assert_eq!(
            reply["reply"],
            json!({"op":"error", "code":label, "retryable":false})
        );
        roundtrip(&reply)?;
    }
    reject_changes(
        &message("reply", "error")?,
        &[
            ("/reply/code", json!("unexpected")),
            ("/reply/code", json!({"denied":null})),
            ("/reply/retryable", json!("true")),
        ],
    )
}

#[test]
fn snapshot_checks_digest_identity_across_recipe_and_resources() -> Result<(), Box<dyn Error>> {
    let mut raw = message("request", "prepare")?;
    let snapshot = &mut raw["request"]["snapshot"];
    snapshot["revision"] = json!(MAX_SAFE_INTEGER);
    snapshot["resources"] = json!([{"sha256":"0".repeat(64), "bytes":1}]);
    snapshot["recipe"]["bytes"] = json!(MAX_BYTES - 1);
    let recipe = snapshot["recipe"].clone();
    roundtrip(&raw)?;
    reject_changes(
        &raw,
        &[
            ("/request/key", json!("x")),
            ("/request/snapshot/generation", json!("x")),
            ("/request/snapshot/revision", json!(MAX_SAFE_INTEGER + 1)),
            ("/request/snapshot/engine", json!("/")),
            ("/request/snapshot/recipeVersion", json!(2)),
            ("/request/snapshot/features", json!(["x", "x"])),
            ("/request/snapshot/recipe/bytes", json!(MAX_BYTES)),
            ("/request/snapshot/recipe/sha256", json!("A".repeat(64))),
            ("/request/snapshot/resources/0/bytes", json!(0)),
            (
                "/request/snapshot/resources/0/sha256",
                recipe["sha256"].clone(),
            ),
            ("/request/snapshot/resources/0/path", json!("forbidden")),
            (
                "/request/snapshot/recipe",
                json!([recipe["sha256"], recipe["bytes"]]),
            ),
        ],
    )?;
    raw["request"]["snapshot"]["resources"] = json!([]);
    raw["request"]["snapshot"]["recipe"]["bytes"] = json!(MAX_BYTES);
    roundtrip(&raw)?;
    Ok(())
}

#[test]
fn collection_limits_admit_the_final_distinct_entry() -> Result<(), Box<dyn Error>> {
    let mut raw = message("request", "prepare")?;
    let mut resources: Vec<_> = (0..MAX_RESOURCES)
        .map(|index| json!({"sha256":format!("{index:064x}"), "bytes":1}))
        .collect();
    let mut features: Vec<_> = (0..64).map(|index| format!("f-{index}")).collect();
    raw["request"]["snapshot"]["resources"] = json!(resources);
    raw["request"]["snapshot"]["features"] = json!(features);
    roundtrip(&raw)?;
    resources.push(json!({"sha256":"f".repeat(64), "bytes":1}));
    features.push("last".to_owned());
    reject_changes(
        &raw,
        &[
            ("/request/snapshot/resources", json!(resources)),
            ("/request/snapshot/features", json!(features)),
        ],
    )?;

    let mut reply = message("reply", "capabilities")?;
    let profile = &reply["reply"]["offer"]["profiles"][0];
    let mut profiles = Vec::new();
    for index in 0..32 {
        let mut item = profile.clone();
        item["profileId"] = json!(format!("p-{index}"));
        profiles.push(item);
    }
    profiles.push(profile.clone());
    reply["reply"]["offer"]["profiles"] = json!(&profiles[..32]);
    roundtrip(&reply)?;
    reject_changes(&reply, &[("/reply/offer/profiles", json!(profiles))])
}

#[test]
fn plan_uses_an_exact_rate_and_a_target_only_for_size() -> Result<(), Box<dyn Error>> {
    let mut raw = message("request", "prepare")?;
    let plan = &mut raw["request"]["plan"];
    plan["quality"] = json!("HIGH");
    plan["preset"] = json!("size");
    plan["targetBytes"] = json!(MAX_BYTES);
    plan["width"] = json!(16_384);
    plan["durationUs"] = json!(MAX_SAFE_INTEGER);
    plan["fps"] = json!({"numerator":120_000, "denominator":1000});
    roundtrip(&raw)?;
    reject_changes(
        &raw,
        &[
            ("/request/plan/fps/numerator", json!(120_001)),
            ("/request/plan/fps/denominator", json!(MAX_SAFE_INTEGER + 1)),
            ("/request/plan/fps", json!([120_000, 1000])),
            ("/request/plan/fps", json!(30)),
            ("/request/plan/profileId", json!("")),
            ("/request/plan/width", json!(16_385)),
            ("/request/plan/height", json!(0)),
            ("/request/plan/videoMode", json!("encode")),
            ("/request/plan/audioMode", json!({"copy":null})),
            ("/request/plan/durationUs", json!(0)),
            ("/request/plan/quality", Value::Null),
            ("/request/plan/quality", json!("ultra")),
            ("/request/plan/presetVersion", json!(2)),
            ("/request/plan/preset", json!("quality")),
            ("/request/plan/targetBytes", json!(MAX_BYTES + 1)),
        ],
    )?;
    reject_changes(
        &message("request", "prepare")?,
        &[("/request/plan/targetBytes", Value::Null)],
    )
}

#[test]
fn prepared_reply_requires_distinct_incomplete_digests() -> Result<(), Box<dyn Error>> {
    let mut raw = message("reply", "prepared")?;
    let mut missing: Vec<_> = (0..=MAX_RESOURCES)
        .map(|index| json!({"sha256":format!("{index:064x}"), "offset":0}))
        .collect();
    raw["reply"]["missing"] = json!(missing);
    roundtrip(&raw)?;
    missing.push(json!({"sha256":"f".repeat(64), "offset":0}));
    reject_changes(
        &raw,
        &[
            ("/reply/key", json!("x")),
            ("/reply/jobId", json!("x")),
            ("/reply/missing/0/sha256", json!("a".repeat(63))),
            ("/reply/missing/0/offset", json!(MAX_BYTES)),
            ("/reply/missing", json!(missing)),
            (
                "/reply/missing",
                json!([
                    {"sha256":"d".repeat(64), "offset":0},
                    {"sha256":"d".repeat(64), "offset":1}
                ]),
            ),
        ],
    )
}

#[test]
fn block_limits_apply_in_both_directions_and_debug_hides_the_ticket() -> Result<(), Box<dyn Error>>
{
    for (kind, op) in [("request", "grant"), ("reply", "granted")] {
        let mut raw = message(kind, op)?;
        raw[kind]["offset"] = json!(MAX_BYTES - MAX_CHUNK_BYTES);
        raw[kind]["length"] = json!(MAX_CHUNK_BYTES);
        let parsed = roundtrip(&raw)?;
        for (field, value) in [
            ("length", json!(0)),
            ("length", json!(MAX_CHUNK_BYTES + 1)),
            ("offset", json!(MAX_BYTES - MAX_CHUNK_BYTES + 1)),
            ("offset", json!(u64::MAX)),
            ("jobId", json!("invalid")),
            ("direction", json!({"upload":null})),
            ("sha256", json!("A".repeat(64))),
        ] {
            reject_changes(&raw, &[(&format!("/{kind}/{field}"), value)])?;
        }
        if kind == "reply" {
            let ticket = raw["reply"]["ticket"].as_str().ok_or("missing ticket")?;
            assert!(!format!("{parsed:?}").contains(ticket));
            let mut malformed = raw.clone();
            malformed["reply"]["direction"] = json!(ticket);
            let error = parse_wire_message(&serde_json::to_vec(&malformed)?)
                .err()
                .ok_or("accepted malformed direction")?;
            assert!(!format!("{error:?}").contains(ticket));
            reject_changes(
                &raw,
                &[
                    ("/reply/port", json!(1023)),
                    ("/reply/port", json!(65536)),
                    ("/reply/ticket", json!("a".repeat(42))),
                    ("/reply/ticket", json!("X".repeat(43))),
                    ("/reply/ticket", json!("=".repeat(43))),
                    ("/reply/expiresAtEpochMs", json!(MAX_SAFE_INTEGER + 1)),
                    ("/reply/expiresAtEpochMs", json!(0)),
                ],
            )?;
        }
    }
    reject_changes(
        &message("request", "ack")?,
        &[
            ("/request/bytes", json!(0)),
            ("/request/bytes", json!(MAX_BYTES + 1)),
            ("/request/durable", json!(false)),
            ("/request/sha256", json!("g".repeat(64))),
        ],
    )
}

#[test]
fn only_ready_accepts_a_receipt_and_only_failed_accepts_a_code() -> Result<(), Box<dyn Error>> {
    let fixtures = examples()?;
    let ready = &fixtures["pairs"]
        .as_array()
        .ok_or("missing pairs")?
        .iter()
        .find(|pair| pair["reply"]["reply"]["state"]["phase"] == "ready")
        .ok_or("missing ready state")?["reply"];
    reject_changes(
        ready,
        &[
            ("/reply/state/sequence", json!(MAX_SAFE_INTEGER + 1)),
            ("/reply/state/phase", json!("cancelled")),
            ("/reply/state/progressPermille", json!(999)),
            ("/reply/state/code", json!("expired")),
            ("/reply/state/expiresAtEpochMs", json!(0)),
            ("/reply/state/result/bytes", json!(MAX_BYTES + 1)),
            ("/reply/state/result/width", json!(0)),
            (
                "/reply/state/result/durationUs",
                json!(MAX_SAFE_INTEGER + 1),
            ),
            ("/reply/state/result/sha256", json!("z".repeat(64))),
            ("/reply/state/result/path", json!("forbidden")),
        ],
    )?;
    let mut raw = message("reply", "state")?;
    raw["reply"]["state"]["phase"] = json!("running");
    reject_changes(
        &raw,
        &[
            ("/reply/state/phase", json!("failed")),
            ("/reply/state/progressPermille", json!(1001)),
            ("/reply/state/code", Value::Null),
            ("/reply/state/result", Value::Null),
            ("/reply/state/expiresAtEpochMs", json!(1)),
        ],
    )?;
    raw["reply"]["state"]["phase"] = json!("failed");
    raw["reply"]["state"]["code"] = json!("integrity");
    roundtrip(&raw)?;
    reject_changes(
        &raw,
        &[
            ("/reply/state/code", json!("unknown")),
            ("/reply/state/phase", json!("running")),
        ],
    )
}

impl super::Command {
    pub(crate) fn with_test_generation(&self, generation: &str) -> Result<Self, RenderErrorCode> {
        let mut copy = self.clone();
        let Self::Prepare { snapshot, .. } = &mut copy else {
            return Err(RenderErrorCode::Invalid);
        };
        snapshot.generation = generation.to_owned();
        Ok(copy)
    }
}

pub(crate) fn sample_job(source: &[u8]) -> Result<(super::Command, Vec<u8>), RenderErrorCode> {
    use sha2::{Digest, Sha256};
    let mut recipe: Value = serde_json::from_slice(include_bytes!(
        "../../../contracts/native/fixtures/render-recipe-v1.json"
    ))
    .map_err(|_| RenderErrorCode::Invalid)?;
    let digest = format!("{:x}", Sha256::digest(source));
    recipe["source"]["sha256"] = json!(digest);
    let mut bytes = serde_json::to_vec(&recipe).map_err(|_| RenderErrorCode::Invalid)?;
    bytes.push(b'\n');
    let mut request =
        message("request", "prepare").map_err(|_| RenderErrorCode::Invalid)?["request"].clone();
    request["snapshot"]["recipe"] =
        json!({"sha256":format!("{:x}",Sha256::digest(&bytes)),"bytes":bytes.len()});
    request["snapshot"]["resources"] = json!([{"sha256":digest,"bytes":source.len()}]);
    request["plan"]["width"] = json!(160);
    request["plan"]["height"] = json!(90);
    request["plan"]["durationUs"] = json!(12_000_000);
    request["plan"]["audioMode"] = json!("process");
    let typed = serde_json::from_value(request).map_err(|_| RenderErrorCode::Invalid)?;
    Ok((typed, bytes))
}

#[test]
fn admits_only_the_negotiated_projection_and_snapshot() -> Result<(), RenderErrorCode> {
    use super::{Command, RenderOffer};
    let (typed, bytes) = sample_job(b"verified source")?;
    typed.check_recipe(&bytes)?;
    assert!(RenderOffer::background().valid());
    let request = serde_json::to_value(&typed).map_err(|_| RenderErrorCode::Invalid)?;
    for (field, replacement) in [
        ("/snapshot/features", json!(["background", "cursor"])),
        ("/snapshot/engine", json!("different")),
        ("/snapshot/resources", json!([])),
        ("/plan/width", json!(1920)),
        ("/plan/profileId", json!("other")),
        ("/plan/audioMode", json!("copy")),
        ("/plan/fps/numerator", json!(25)),
        ("/plan/durationUs", json!(11_999_000)),
        ("/plan/preset", json!("fast")),
        ("/snapshot/recipe/bytes", json!(65537)),
    ] {
        let mut candidate = request.clone();
        *candidate
            .pointer_mut(field)
            .ok_or(RenderErrorCode::Invalid)? = replacement;
        let command: Command =
            serde_json::from_value(candidate).map_err(|_| RenderErrorCode::Invalid)?;
        assert!(command.inputs().is_err(), "{field}");
    }
    for (field, replacement) in [
        ("/generation", json!("11111111-1111-4111-8111-000000000099")),
        ("/revision", json!(2)),
        ("/source/sha256", json!("a".repeat(64))),
        ("/range/startUs", json!(1)),
        ("/range/endUs", json!(8999)),
        ("/source/video", json!("hevc")),
        ("/review/background/color", json!("#ABCDEF")),
        ("/review/background/enabled", json!(false)),
        ("/review/background/layout/padding", json!(4097)),
        ("/review/background/layout", json!([8, 4])),
        ("/review", json!({"camera":true})),
    ] {
        let mut recipe: Value =
            serde_json::from_slice(&bytes).map_err(|_| RenderErrorCode::Invalid)?;
        *recipe.pointer_mut(field).ok_or(RenderErrorCode::Invalid)? = replacement;
        let rejected = serde_json::to_vec(&recipe).map_err(|_| RenderErrorCode::Invalid)?;
        let mut candidate = typed.clone();
        if let Command::Prepare { snapshot, .. } = &mut candidate {
            snapshot.recipe.bytes = rejected.len() as u64;
        }
        assert!(candidate.check_recipe(&rejected).is_err(), "{field}");
    }
    Ok(())
}
