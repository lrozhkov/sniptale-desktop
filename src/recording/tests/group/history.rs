//! Video acknowledgement neither grants a different assignment nor consumes history.
use super::{
    Member, RecordingMediaMetadata,
    delivery::{TARGET, accept, block, complete_with, missing, receipt, review},
    failure, request,
};
use crate::{
    protocol::{
        WireMessage,
        recording_events::{EventReceipt, recording_events_fixture},
        recording_set::{History, Manifest},
        trajectory::{CursorTrajectoryReceipt, trajectory_fixture},
    },
    recording::{RecordingTransferStore, SetChoice, SetOffer},
    transfer::{events_store::EventsWriter, trajectory_store::TrajectoryWriter},
};
use std::{io, path::Path};

fn history(root: &Path, member: Member, meta: &mut RecordingMediaMetadata) -> io::Result<()> {
    let recording = member.key.recording();
    let data = trajectory_fixture().map_err(failure)?;
    let v = &data["canonicalVectors"][0];
    let bytes = v["utf8"].as_str().ok_or_else(missing)?.replace(
        v["value"]["recordingId"].as_str().ok_or_else(missing)?,
        &recording,
    );
    let stream = v["value"]["trajectoryId"].as_str().ok_or_else(missing)?;
    let mut writer = TrajectoryWriter::create(
        &root.join("cursor-trajectories"),
        &recording,
        stream,
        member.local_route(),
    )
    .map_err(failure)?;
    writer.append(bytes.as_bytes()).map_err(failure)?;
    meta.cursor_trajectory = Some(writer.finalize(false).map_err(failure)?);
    let data = recording_events_fixture().map_err(failure)?;
    let v = &data["blocks"][0];
    let bytes = v["utf8"].as_str().ok_or_else(missing)?.replace(
        v["value"]["recordingId"].as_str().ok_or_else(missing)?,
        &recording,
    );
    let stream = v["value"]["eventStreamId"].as_str().ok_or_else(missing)?;
    let mut events = EventsWriter::create(
        &root.join("recording-events"),
        &recording,
        stream,
        member.local_route(),
    )
    .map_err(failure)?;
    events.append(bytes.as_bytes()).map_err(failure)?;
    meta.recording_events = Some(events.finalize(false).map_err(failure)?);
    Ok(())
}

fn assigned(root: &Path) -> io::Result<(RecordingTransferStore, SetOffer, Manifest)> {
    let mut req = request()?;
    req.set.as_mut().ok_or_else(missing)?.ask = true;
    let store = complete_with(root, &req, |member, meta| history(root, member, meta))?;
    store
        .choose_set(
            &review(&store)?.id,
            SetChoice::Send {
                target: TARGET,
                open_editor: true,
            },
        )
        .map_err(failure)?;
    for (cursor, events) in [(false, true), (true, false)] {
        assert!(
            store
                .set_offer(TARGET, cursor, events)
                .map_err(failure)?
                .is_none()
        );
    }
    let offer = store
        .set_offer(TARGET, true, true)
        .map_err(failure)?
        .ok_or_else(missing)?;
    let id = accept(&offer);
    let data = Manifest::parse(&offer.manifest_json).ok_or_else(missing)?;
    let set = store.open_set(offer.token).map_err(failure)?;
    set.authorize_chunk(TARGET, &id, &block(&offer))
        .map_err(failure)?;
    Ok((
        store,
        SetOffer {
            identity: id,
            ..offer
        },
        data,
    ))
}

fn prepared(root: &Path) -> io::Result<(RecordingTransferStore, SetOffer, Manifest)> {
    let (store, offer, data) = assigned(root)?;
    let id = offer.identity.clone();
    let set = store.open_set(offer.token).map_err(failure)?;
    set.acknowledge_set(TARGET, &id, &receipt(&data)?)
        .map_err(failure)?;
    for &m in set.members() {
        assert!(set.track(m).is_err());
    }
    drop(set);
    let again = store
        .set_offer(TARGET, true, true)
        .map_err(failure)?
        .ok_or_else(missing)?;
    assert_eq!(again.identity, id);
    assert_eq!(again.manifest_json, offer.manifest_json);
    Ok((store, again, data))
}

#[test]
fn retry_after_events_binding_failure_reuses_the_committed_video_receipt() -> io::Result<()> {
    use crate::transfer::events_store::EventsArchive;
    let temp = tempfile::tempdir()?;
    let (store, offer, data) = assigned(temp.path())?;
    let primary = offer.token.primary().recording();
    let events = &data.events.as_ref().ok_or_else(missing)?.event_stream_id;
    let cursor = &data.cursor.as_ref().ok_or_else(missing)?.trajectory_id;
    let writer = EventsArchive::open(&temp.path().join("recording-events"), &primary, events)
        .map_err(failure)?;
    let set = store.open_set(offer.token).map_err(failure)?;
    let ack = receipt(&data)?;
    assert!(set.acknowledge_set(TARGET, &offer.identity, &ack).is_err());
    assert_eq!(
        set.review().map_err(failure)?.ok_or_else(missing)?.stage,
        crate::recording::SetStage::History
    );
    assert!(
        set.authorize_chunk(TARGET, &offer.identity, &block(&offer))
            .is_err()
    );
    drop(writer);
    let retry = set.offer(TARGET, true, true).ok_or_else(missing)?;
    assert_eq!(retry.identity, offer.identity);
    assert_eq!(retry.manifest_json, offer.manifest_json);
    set.acknowledge_set(TARGET, &retry.identity, &ack)
        .map_err(failure)?;
    let first = store
        .cursor_trajectory_catalog()
        .lookup(&primary, cursor)
        .map_err(failure)?
        .ok_or_else(missing)?;
    let second = store
        .recording_events_catalog()
        .lookup(&primary, events)
        .map_err(failure)?
        .ok_or_else(missing)?;
    assert!(first.video_receipt_accepted && second.video_receipt_accepted);
    assert_eq!(first.delivery_route, set.members()[0].local_route());
    assert_eq!(second.delivery_route, first.delivery_route);
    let duration = data.members[0].file_duration_us.div_ceil(1000);
    assert_eq!(first.video.ok_or_else(missing)?.duration_ms, duration);
    assert_eq!(second.video.ok_or_else(missing)?.duration_ms, duration);
    Ok(())
}

fn command(manifest: &Manifest, recording: &str, event: bool) -> io::Result<History> {
    use crate::protocol::{
        recording_events::ExtensionRecordingEventsManifestRequestMessage as Events,
        trajectory::ExtensionRecordingAttachmentManifestRequestMessage as Cursor,
    };
    let prefix_sha256 = crate::transfer::hashing::sha256_hex(&[]);
    let controller_lease_id = "lease:fixture".to_owned();
    let request_id = "ab".repeat(16);
    let recording_id = recording.to_owned();
    let message = if event {
        WireMessage::ExtensionRecordingEventsManifestRequest(Box::new(Events {
            event_stream_id: manifest
                .events
                .as_ref()
                .ok_or_else(missing)?
                .event_stream_id
                .clone(),
            protocol_version: 2,
            controller_lease_id,
            request_id,
            recording_id,
            prefix_sha256,
            next_sequence: 0,
        }))
    } else {
        WireMessage::ExtensionRecordingAttachmentManifestRequest(Box::new(Cursor {
            trajectory_id: manifest
                .cursor
                .as_ref()
                .ok_or_else(missing)?
                .trajectory_id
                .clone(),
            protocol_version: 2,
            controller_lease_id,
            request_id,
            recording_id,
            prefix_sha256,
            next_sequence: 0,
        }))
    };
    Ok(History {
        key: manifest.primary_key.clone(),
        message: Box::new(message),
    })
}

#[test]
fn video_receipt_does_not_consume_history_and_a_later_withdrawal_stops_reads() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let (store, offer, data) = prepared(temp.path())?;
    let row = review(&store)?;
    assert_eq!(row.stage, crate::recording::SetStage::History);
    let recording = offer.token.primary().recording();
    let command = command(&data, &recording, false)?;
    let stream = &data.cursor.as_ref().ok_or_else(missing)?.trajectory_id;
    let set = store.open_set(offer.token).map_err(failure)?;
    assert!(
        set.set_cursor(TARGET, &offer.identity, &command, &recording, stream, false)
            .is_ok()
    );
    drop(set);
    store
        .choose_set(&row.id, SetChoice::Withdraw)
        .map_err(failure)?;
    let set = store.open_set(offer.token).map_err(failure)?;
    assert!(!set.authorizes(TARGET, &offer.identity));
    assert!(
        set.set_cursor(TARGET, &offer.identity, &command, &recording, stream, false)
            .is_err()
    );
    assert!(
        set.acknowledge_set(TARGET, &offer.identity, &receipt(&data)?)
            .is_err()
    );
    drop(set);
    assert!(
        store
            .set_offer(TARGET, true, true)
            .map_err(failure)?
            .is_none()
    );
    Ok(())
}

#[test]
fn reconnect_repeats_video_ack_and_requires_both_history_receipts() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let (store, offer, data) = prepared(temp.path())?;
    let recording = offer.token.primary().recording();
    let id = &offer.identity;
    let set = store.open_set(offer.token).map_err(failure)?;
    set.acknowledge_set(TARGET, id, &receipt(&data)?)
        .map_err(failure)?;
    let c = data.cursor.as_ref().ok_or_else(missing)?;
    let e = data.events.as_ref().ok_or_else(missing)?;
    let cursor = command(&data, &recording, false)?;
    let events = command(&data, &recording, true)?;
    assert!(
        set.set_cursor(TARGET, id, &cursor, "different", &c.trajectory_id, false)
            .is_err()
    );
    let mut stream = set
        .set_cursor(TARGET, id, &cursor, &recording, &c.trajectory_id, true)
        .map_err(failure)?;
    assert!(stream.chunk(0, 0).is_ok());
    stream
        .accept_attachment_receipt(&CursorTrajectoryReceipt {
            version: 1,
            durable: true,
            format: c.format,
            state: c.state,
            total_blocks: c.total_blocks,
            total_records: c.total_records,
            total_samples: c.total_samples,
            total_bytes: c.total_bytes,
            stream_sha256: c.stream_sha256.clone(),
        })
        .map_err(failure)?;
    drop(stream);
    assert!(set.authorizes(TARGET, id));
    assert!(
        set.set_cursor(TARGET, id, &cursor, &recording, &c.trajectory_id, false)
            .is_err()
    );
    let mut stream = set
        .set_events(TARGET, id, &events, &recording, &e.event_stream_id, true)
        .map_err(failure)?;
    assert!(stream.chunk(0, 0).is_ok());
    stream
        .accept_event_receipt(&EventReceipt {
            version: 1,
            durable: true,
            format: e.format,
            state: e.state,
            total_blocks: e.total_blocks,
            total_records: e.total_records,
            total_bytes: e.total_bytes,
            stream_sha256: e.stream_sha256.clone(),
        })
        .map_err(failure)?;
    drop(stream);
    assert!(!set.authorizes(TARGET, id));
    drop(set);
    assert!(
        store
            .set_offer(TARGET, true, true)
            .map_err(failure)?
            .is_none()
    );
    Ok(())
}

#[test]
fn concurrent_history_requests_finish_both_streams_without_reconnecting() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let (store, offer, data) = prepared(temp.path())?;
    let recording = offer.token.primary().recording();
    let cursor = command(&data, &recording, false)?;
    let events = command(&data, &recording, true)?;
    let source = &data.cursor.as_ref().ok_or_else(missing)?.trajectory_id;
    let row = review(&store)?;
    let host = store.read_set(offer.token).map_err(failure)?;
    let mut reading = host
        .set_cursor(TARGET, &offer.identity, &cursor, &recording, source, false)
        .map_err(failure)?;

    let agent = store.read_set(offer.token).map_err(failure)?;
    let e = data.events.as_ref().ok_or_else(missing)?;
    let mut other = agent
        .set_events(
            TARGET,
            &offer.identity,
            &events,
            &recording,
            &e.event_stream_id,
            true,
        )
        .map_err(failure)?;
    assert!(
        agent
            .set_cursor(TARGET, &offer.identity, &cursor, &recording, source, true)
            .is_err()
    );
    assert!(store.choose_set(&row.id, SetChoice::Withdraw).is_err());
    assert!(other.chunk(0, 0).is_ok());
    other
        .accept_event_receipt(&EventReceipt {
            version: 1,
            durable: true,
            format: e.format,
            state: e.state,
            total_blocks: e.total_blocks,
            total_records: e.total_records,
            total_bytes: e.total_bytes,
            stream_sha256: e.stream_sha256.clone(),
        })
        .map_err(failure)?;
    drop(other);
    drop(agent);
    assert!(
        host.set_events(
            TARGET,
            &offer.identity,
            &events,
            &recording,
            &e.event_stream_id,
            false
        )
        .is_err()
    );
    assert!(reading.chunk(0, 0).is_ok());
    drop(reading);
    assert!(store.open_set(offer.token).is_err());
    drop(host);
    store
        .choose_set(&row.id, SetChoice::Withdraw)
        .map_err(failure)?;
    let after = store.read_set(offer.token).map_err(failure)?;
    assert!(!after.authorizes(TARGET, &offer.identity));
    assert!(
        after
            .set_cursor(TARGET, &offer.identity, &cursor, &recording, source, false)
            .is_err()
    );
    Ok(())
}
