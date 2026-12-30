//! Commit a completed source independently. Other members can fail after this point.
use crate::{
    protocol::{NativeRecordingTelemetrySnapshot, RECORDING_MAX_TOTAL_BYTES},
    recording::{
        runtime::FinishedSource,
        set_clock::{self, FileClock},
        source_set::Member,
        temp_media::{RecordingMediaMetadata, TempMediaRecord, TempMediaState},
    },
    transfer::{
        identity::{TransferMediaFileKind, media_filename},
        protected_file::open_media_input,
        protected_read::ProtectedMediaReader,
    },
};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

use super::{
    Error, LocalSet, SetToken, invalid,
    recovery::{fingerprint, journal},
};

pub(super) const MAX_META: usize = 1_048_576;
const MAX_OFFSET: u64 = 12 * 60 * 60 * 10_000_000;

#[derive(Clone, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct LocalTrack {
    set: SetToken,
    pub(super) member: Member,
    interrupted: bool,
    pub(super) offset_100ns: Option<u64>,
    pub(super) clock: Option<FileClock>,
    pub(super) record: TempMediaRecord,
}

impl LocalTrack {
    pub(crate) const fn interrupted(&self) -> bool {
        self.interrupted
    }

    pub(crate) fn facts(&self) -> Result<(u64, &str), Error> {
        let bytes = self
            .record
            .total_bytes
            .filter(|bytes| (1..=RECORDING_MAX_TOTAL_BYTES).contains(bytes))
            .ok_or_else(invalid)?;
        Ok((bytes, self.record.sha256.as_deref().ok_or_else(invalid)?))
    }

    pub(super) fn validate(
        &self,
        set: &LocalSet,
        member: Member,
        protected: bool,
    ) -> Result<(), Error> {
        let r = &self.record;
        r.validate_for_persistence().map_err(Error::InvalidState)?;
        self.facts()?;
        let primary = member.key == set.token().primary;
        let meta = r.recording.as_ref().ok_or_else(invalid)?;
        if self.set != set.token()
            || self.member != member
            || r.media_id != member.key.recording()
            || r.authority != Some(set.plan.authority())
            || r.delivery_route != Some(member.local_route())
            || r.created_at_ms != set.plan.created_ms
            || r.state != TempMediaState::Finalized
            || r.media_protection.is_some() != protected
            || r.next_missing_chunk_index != 0
            || meta.open_editor
            || meta.filename
                != media_filename(&r.media_id, TransferMediaFileKind::Mp4).map_err(|_| invalid())?
            || (!primary
                && (r.telemetry.is_some()
                    || meta.recording_events.is_some()
                    || meta.cursor_trajectory.is_some()))
            || self.offset_100ns.is_some_and(|offset| offset > MAX_OFFSET)
            || self.clock.as_ref().is_some_and(|clock| {
                !clock.valid(primary && set.plan.sound)
                    || meta.duration_ms != clock.duration_us.div_ceil(1000)
            })
        {
            return Err(invalid());
        }
        Ok(())
    }
}

pub(super) fn descriptor(member: Member) -> String {
    format!("{}.track", member.key.text())
}

impl LocalSet {
    pub(super) fn path(&self, member: Member) -> PathBuf {
        self.dir
            .root()
            .join(format!("{}.mp4", member.key.recording()))
    }

    pub(in crate::recording) fn inspect_clock(&self, member: Member) -> Option<FileClock> {
        self.check(member).ok()?;
        let mut input = open_media_input(&self.dir.raw(member.key)).ok()?;
        set_clock::read(
            &mut input,
            member.key == self.token().primary && self.plan.sound,
        )
    }

    pub(in crate::recording) fn stage_member(
        &self,
        member: Member,
        source: FinishedSource,
        clock: Option<FileClock>,
        mut metadata: RecordingMediaMetadata,
        telemetry: Option<NativeRecordingTelemetrySnapshot>,
        now: u64,
    ) -> Result<(), Error> {
        self.check(member)?;
        if self.dir.exists(&descriptor(member))?
            || self.dir.exists(&journal(member))?
            || self.path(member).try_exists().map_err(|_| invalid())?
        {
            return Err(invalid());
        }
        let mut record = TempMediaRecord::start_writing_with_route(
            &member.key.recording(),
            self.plan.authority(),
            member.local_route(),
            self.plan.created_ms,
        )
        .map_err(Error::InvalidState)?;
        let mut file = open_media_input(&self.dir.raw(member.key)).map_err(|_| invalid())?;
        let (bytes, sha256) = fingerprint(&mut file)?;
        if let Some(time) = &clock {
            metadata.duration_ms = time.duration_us.div_ceil(1000);
        }
        record
            .finalize_recording_with_protection(bytes, &sha256, metadata, None, now)
            .map_err(Error::InvalidState)?;
        record.telemetry = telemetry;
        let track = LocalTrack {
            member,
            set: self.token(),
            record,
            interrupted: source.interrupted,
            offset_100ns: source.offset_100ns,
            clock,
        };
        track.validate(self, member, false)?;
        self.dir.write(&journal(member), &track, MAX_META)
    }

    pub(crate) fn track(&self, member: Member) -> Result<LocalTrack, Error> {
        self.check(member)?;
        let track: LocalTrack = self.dir.read(&descriptor(member), MAX_META as u64)?;
        track.validate(self, member, true)?;
        Ok(track)
    }

    pub(crate) fn reader(&self, expected: &LocalTrack) -> Result<ProtectedMediaReader, Error> {
        let member = expected.member;
        if self.track(member)? != *expected {
            return Err(invalid());
        }
        let (bytes, sha256) = expected.facts()?;
        let path = self.path(member);
        let _input = open_media_input(&path).map_err(|_| invalid())?;
        ProtectedMediaReader::open(
            path,
            expected
                .record
                .media_protection
                .as_ref()
                .ok_or_else(invalid)?,
            bytes,
            sha256.to_owned(),
        )
        .map_err(Error::Transfer)
    }

    /// The publisher has checked the exact frozen job and rehashed its destination.
    pub(crate) fn release(
        &self,
        expected: &LocalTrack,
        job: &str,
        bytes: u64,
        sha256: &str,
    ) -> Result<(), Error> {
        let member = expected.member;
        if job != member.key.job()
            || self.track(member)? != *expected
            || expected.facts()? != (bytes, sha256)
        {
            return Err(invalid());
        }
        if self.plan.ask {
            self.clear_staging(expected)?;
            return self.save_receipt(expected);
        }
        self.remove_protected(expected)
    }

    pub(super) fn remove_protected(&self, expected: &LocalTrack) -> Result<(), Error> {
        let member = expected.member;
        if self.track(member)? != *expected {
            return Err(invalid());
        }
        self.clear_staging(expected)?;
        let path = self.path(member);
        if let Err(error) = fs::remove_file(path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            return Err(invalid());
        }
        fs::remove_file(self.dir.root().join(descriptor(member))).map_err(|_| invalid())
    }
}
