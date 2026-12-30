use super::*;
use serde_json::{Value, json};
use std::error::Error;

pub(crate) fn recording_set_cases() -> Result<Value, serde_json::Error> {
    serde_json::from_str(include_str!(
        "../../../contracts/native/fixtures/positive/contract-fixtures.json"
    ))
}

fn parses(value: &Value) -> bool {
    serde_json::to_vec(value).is_ok_and(|bytes| crate::protocol::parse_wire_message(&bytes).is_ok())
}

#[test]
fn manifest_is_exact_and_receipt_covers_each_key_in_original_order() -> Result<(), Box<dyn Error>> {
    let cases = recording_set_cases()?;
    let raw = &cases["AppRecordingSetOfferMessage"];
    let text = raw["manifestJson"].as_str().ok_or("text")?;
    assert_eq!(text.len(), 1511);
    let manifest = Manifest::parse(text).ok_or("manifest")?;
    assert!(Manifest::parse(&format!(" {text}")).is_none());
    assert!(
        Manifest::parse(&text.replacen("\"version\":1", "\"version\":1,\"version\":1", 1))
            .is_none()
    );
    let ack = &cases["ExtensionRecordingSetAckMessage"];
    let WireMessage::ExtensionSetAck(ack) =
        crate::protocol::parse_wire_message(&serde_json::to_vec(ack)?)?
    else {
        return Err("ack".into());
    };
    assert!(ack.body.receipt.matches(&manifest));
    for index in 0..manifest.members.len() {
        let mut changed = manifest.clone();
        changed.members[index].total_bytes += 1;
        assert!(!ack.body.receipt.matches(&changed));
    }
    let mut swapped = manifest.clone();
    swapped.members.swap(2, 3);
    assert!(!ack.body.receipt.matches(&swapped));
    let mut invalid = manifest.clone();
    invalid.members[1].key = invalid.primary_key.clone();
    assert!(invalid.encode().is_none());
    invalid = manifest.clone();
    invalid.members[0].audio_runs[0][3] += 1;
    assert!(invalid.encode().is_none());
    invalid = manifest.clone();
    invalid.members[1].runs = vec![[1, 2, 1, 2]; 257];
    assert!(invalid.encode().is_none());
    invalid = manifest.clone();
    invalid.members[2].runs[1][0] = invalid.members[2].runs[0][1] - 1;
    assert!(invalid.encode().is_none());
    invalid = manifest.clone();
    invalid.chunk_bytes = 0;
    assert!(invalid.encode().is_none());
    invalid = manifest.clone();
    invalid.members[0].fps_den = 0;
    assert!(invalid.encode().is_none());
    invalid = manifest;
    invalid.members[1].total_bytes = MAX_BYTES;
    invalid.members[1].chunk_count = MAX_BYTES.div_ceil(invalid.chunk_bytes);
    assert!(invalid.encode().is_none());
    Ok(())
}

#[test]
fn reject_non_alphabet_bytes_before_decoding_set_chunks() -> Result<(), Box<dyn Error>> {
    let mut chunk = recording_set_cases()?["AppRecordingSetChunkMessage"].clone();
    assert!(parses(&chunk));
    for (size, payload) in [
        (3, "Y!Jj"),
        (3, "!!!!"),
        (3, "\n\n\n\n"),
        (3, "\u{e9}AA"),
        (2, "A=A="),
        (1, "?Q=="),
    ] {
        chunk["chunkRawBytes"] = json!(size);
        chunk["base64"] = json!(payload);
        let error = crate::protocol::parse_wire_message(&serde_json::to_vec(&chunk)?)
            .err()
            .ok_or("accepted malformed set payload")?;
        assert_eq!(error.kind(), &ParseErrorKind::InvalidBase64);
    }
    Ok(())
}

#[test]
fn reject_ambiguous_leases_and_nested_messages() -> Result<(), Box<dyn Error>> {
    let cases = recording_set_cases()?;
    for (name, original) in cases.as_object().ok_or("object")? {
        if !name.contains("RecordingSet") {
            continue;
        }
        assert!(parses(original), "{name}");
        for field in original.as_object().ok_or("object")?.keys() {
            let mut missing = original.clone();
            missing.as_object_mut().ok_or("object")?.remove(field);
            assert!(!parses(&missing), "{name} accepted missing {field}");
        }
        for (field, val) in [
            ("revision", json!(2)),
            ("controllerLeaseId", json!("")),
            ("deliveryId", json!("A".repeat(32))),
            ("unknown", json!(false)),
            ("acceptId", json!(0)),
        ] {
            let mut copy = original.clone();
            copy[field] = val;
            assert!(!parses(&copy), "{name} accepted {field}");
        }
        let mut copy = original.clone();
        copy.as_object_mut().ok_or("object")?.remove("acceptId");
        assert!(!parses(&copy));
    }
    let mut history = cases["ExtensionRecordingSetHistoryMessage"].clone();
    history["message"] = history.clone();
    assert!(!parses(&history));
    let mut chunk = cases["AppRecordingSetChunkMessage"].clone();
    chunk["base64"] = json!("YQ==");
    assert!(!parses(&chunk));
    chunk["chunkRawBytes"] = json!(1);
    chunk["base64"] = json!("YR==");
    assert!(!parses(&chunk));
    chunk["chunkRawBytes"] = json!(2);
    chunk["base64"] = json!("YWJ=");
    assert!(!parses(&chunk));
    Ok(())
}
