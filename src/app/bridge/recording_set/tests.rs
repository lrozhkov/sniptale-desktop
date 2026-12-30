use super::forward_checked;
use crate::{
    protocol::{
        WireMessage,
        recording_set::{BlockRequest, Envelope, ReadGrant},
    },
    recording::{SetChoice, completed_set_store},
};
use std::{cell::Cell, error::Error};

#[test]
fn a_new_profile_or_a_withdrawal_prevents_the_final_write() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let store = completed_set_store(temp.path())?;
    let target = "cd".repeat(32);
    let row = store.set_reviews().map_err(|_| "reviews")?.remove(0);
    store
        .choose_set(
            &row.id,
            SetChoice::Send {
                target: &target,
                open_editor: false,
            },
        )
        .map_err(|_| "choice")?;
    let offer = store
        .set_offer(&target, false, false)
        .map_err(|_| "offer")?
        .ok_or("missing")?;
    let mut id = offer.identity;
    id.accept_id = Some("ab".repeat(16));
    let primary = offer.token.primary().text();
    let request = BlockRequest {
        key: primary.clone(),
        chunk_index: 1,
        request_id: "ed".repeat(16),
    };
    let set = store.open_set(offer.token).map_err(|_| "set")?;
    set.authorize_chunk(&target, &id, &request)
        .map_err(|_| "authorize")?;
    drop(set);
    let query =
        WireMessage::ExtensionSetRequest(Box::new(Envelope::new("lease:test", &id, request)));
    let mut grant = ReadGrant {
        query,
        target,
        primary,
        generation: offer.token.generation(),
    };
    let writes = Cell::new(0);
    let mut write = |message: &WireMessage| {
        let WireMessage::AppSetChunk(chunk) = message else {
            return Err(super::AttachmentRead);
        };
        assert_eq!(chunk.body.chunk_byte_offset, 524_288);
        assert_eq!(chunk.body.base64, "AwMDAwM=");
        assert_eq!(chunk.identity(), id);
        writes.set(writes.get() + 1);
        Ok(())
    };
    let selected = Cell::new(true);
    assert!(forward_checked(&store, &grant, &mut write, || selected.replace(false)).is_err());
    assert!(forward_checked(&store, &grant, &mut write, || false).is_err());
    let generation = std::mem::replace(&mut grant.generation, "aa".repeat(16));
    assert!(forward_checked(&store, &grant, &mut write, || true).is_err());
    grant.generation = generation;
    assert_eq!(writes.get(), 0);
    forward_checked(&store, &grant, &mut write, || true).map_err(|_| "write")?;
    assert_eq!(writes.get(), 1);
    let row = store.set_reviews().map_err(|_| "reviews")?.remove(0);
    store
        .choose_set(&row.id, SetChoice::Withdraw)
        .map_err(|_| "withdraw")?;
    assert!(forward_checked(&store, &grant, &mut write, || true).is_err());
    assert_eq!(writes.get(), 1);
    Ok(())
}

// The real duplex framing must resolve a permit only at the browser endpoint.
struct Reader(crate::recording::RecordingTransferStore);

impl crate::ipc::AgentAttachmentReader for Reader {
    fn forward_set(
        &self,
        grant: &ReadGrant,
        write: &mut dyn FnMut(&WireMessage) -> Result<(), crate::ipc::BridgeForwardError>,
    ) -> Result<(), crate::ipc::BridgeForwardError> {
        forward_checked(&self.0, grant, write, || true)
    }

    fn read(
        &mut self,
        _: &crate::protocol::trajectory::CursorTrajectoryReadGrant,
    ) -> Result<WireMessage, crate::ipc::BridgeForwardError> {
        Err(super::AttachmentRead)
    }
}

struct Shutdown;
impl crate::ipc::AgentPipeReadShutdown for Shutdown {
    fn shutdown_agent_read(&self) {}
}

#[test]
fn resident_permits_never_carry_media_and_only_the_host_writes_a_full_block()
-> Result<(), Box<dyn Error>> {
    use crate::app::bridge::session::write_response_batch;
    use crate::ipc::{
        BridgeForwardRuntime, forward_native_host_stream_duplex_with_runtime, read_payload,
    };
    use crate::protocol::{HOST_TO_EXTENSION_MAX_MESSAGE_BYTES, parse_wire_message_with_limit};
    use std::io::Cursor;
    let temp = tempfile::tempdir()?;
    let store = completed_set_store(temp.path())?;
    let target = "dc".repeat(32);
    let row = store.set_reviews().map_err(|_| "reviews")?.remove(0);
    store
        .choose_set(
            &row.id,
            SetChoice::Send {
                target: &target,
                open_editor: true,
            },
        )
        .map_err(|_| "choice")?;
    let offer = store
        .set_offer(&target, false, false)
        .map_err(|_| "offer")?
        .ok_or("missing")?;
    let mut id = offer.identity;
    id.accept_id = Some("ed".repeat(16));
    let primary = offer.token.primary().text();
    let request = BlockRequest {
        key: primary.clone(),
        chunk_index: 0,
        request_id: "ea".repeat(16),
    };
    store
        .open_set(offer.token)
        .map_err(|_| "set")?
        .authorize_chunk(&target, &id, &request)
        .map_err(|_| "accept")?;
    let grant = ReadGrant {
        query: WireMessage::ExtensionSetRequest(Box::new(Envelope::new(
            "lease:test",
            &id,
            request,
        ))),
        primary,
        generation: offer.token.generation(),
        target,
    };
    let value = grant.value().ok_or("permit")?;
    let mut bad = value.clone();
    bad["query"]["key"] = "wrong".into();
    assert!(write_response_batch(&mut Vec::new(), vec![bad]).is_err());
    let mut pipe = Vec::new();
    write_response_batch(&mut pipe, vec![value])?;
    assert!(!pipe.windows(6).any(|s| s == b"base64"));
    assert!(pipe.len() < 1024);
    let mut browser = Vec::new();
    forward_native_host_stream_duplex_with_runtime(
        &mut Cursor::new(Vec::<u8>::new()),
        &mut browser,
        Cursor::new(pipe),
        Vec::<u8>::new(),
        Shutdown,
        BridgeForwardRuntime {
            log: None,
            attachment_reader: Box::new(Reader(store)),
        },
    )?;
    let mut stream = Cursor::new(browser);
    let payload =
        read_payload(&mut stream, HOST_TO_EXTENSION_MAX_MESSAGE_BYTES)?.ok_or("no frame")?;
    assert!(read_payload(&mut stream, HOST_TO_EXTENSION_MAX_MESSAGE_BYTES)?.is_none());
    let message = parse_wire_message_with_limit(&payload, HOST_TO_EXTENSION_MAX_MESSAGE_BYTES)?;
    assert!(grant.matches(&message));
    let WireMessage::AppSetChunk(chunk) = &message else {
        return Err("not a chunk".into());
    };
    assert_eq!(chunk.body.chunk_raw_bytes, 524_288);
    assert_eq!(chunk.body.base64.len(), 699_052);
    let injected = serde_json::to_value(&message)?;
    assert!(write_response_batch(&mut Vec::new(), vec![injected]).is_err());
    Ok(())
}
#[test]
fn same_length_change_and_bad_padding_are_not_a_verified_block() {
    use crate::transfer::chunks::EncodedChunk;
    let mut block = EncodedChunk {
        index: 0,
        byte_offset: 0,
        raw_bytes: 3,
        chunk_sha256: crate::transfer::hashing::sha256_hex(b"abc"),
        base64: "YWJj".into(),
    };
    assert!(block.matches_content());
    block.base64 = "YWJh".into();
    assert!(!block.matches_content());
    block.raw_bytes = 1;
    block.chunk_sha256 = crate::transfer::hashing::sha256_hex(b"a");
    block.base64 = "YR==".into();
    assert!(!block.matches_content());
}
