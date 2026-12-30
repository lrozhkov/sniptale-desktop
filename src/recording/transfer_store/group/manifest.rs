//! Freeze presentation intervals from the finalized MP4 and the shared admission clock.
use super::{Error, LocalSet, SourceKey, SourceRole, invalid, track::LocalTrack};
use crate::{
    protocol::{
        CHUNK_RAW_BYTES,
        recording_set::{Audio, Manifest, Member, Role, Run},
    },
    recording::set_clock::Span,
    transfer::chunks::chunk_count,
};

fn project(spans: &[Span], offset_us: u64) -> Result<Vec<Run>, Error> {
    spans
        .iter()
        .map(|span| {
            Ok([
                span.start.checked_add(offset_us).ok_or_else(invalid)?,
                span.end.checked_add(offset_us).ok_or_else(invalid)?,
                span.start,
                span.end,
            ])
        })
        .collect()
}

fn describe(track: &LocalTrack) -> Result<Member, Error> {
    let meta = track.record.recording.as_ref().ok_or_else(invalid)?;
    let clock = track.clock.as_ref().ok_or_else(invalid)?;
    // Each encoder records the same pause-adjusted time from its own file zero.
    // Quantize that origin once. AVC and early AAC must retain the same shift.
    let offset = track.offset_100ns.ok_or_else(invalid)? / 10;
    let (total_bytes, sha256) = track.facts()?;
    let role = match track.member.role {
        SourceRole::Region => Role::Region,
        SourceRole::Window => Role::Window,
        SourceRole::Screen => Role::Screen,
        SourceRole::Camera => Role::Camera,
    };
    Ok(Member {
        key: track.member.key.text(),
        role,
        width: meta.width,
        height: meta.height,
        fps_num: u32::from(meta.fps),
        fps_den: 1,
        file_duration_us: clock.duration_us,
        audio: if clock.audio.is_empty() {
            Audio::None
        } else {
            Audio::Aac
        },
        total_bytes,
        chunk_count: chunk_count(total_bytes).map_err(Error::Transfer)?,
        sha256: sha256.to_owned(),
        runs: project(&clock.video, offset)?,
        audio_runs: project(&clock.audio, offset)?,
    })
}

impl LocalSet {
    pub(super) fn manifest(&self, id: SourceKey, open_editor: bool) -> Result<Manifest, Error> {
        let mut members = Vec::with_capacity(self.members().len());
        let mut duration_us = 0;
        let mut cursor = None;
        let mut events = None;
        for &member in self.members() {
            let track = self.track(member)?;
            if track.interrupted() || !self.published(&track)? {
                return Err(invalid());
            }
            if member.key == self.token().primary() {
                let meta = track.record.recording.as_ref().ok_or_else(invalid)?;
                cursor.clone_from(&meta.cursor_trajectory);
                events.clone_from(&meta.recording_events);
            }
            let description = describe(&track)?;
            for run in description.runs.iter().chain(&description.audio_runs) {
                duration_us = duration_us.max(run[1]);
            }
            members.push(description);
        }
        let manifest = Manifest {
            version: 1,
            delivery_id: id.text(),
            revision: 1,
            primary_key: self.token().primary().text(),
            duration_us,
            chunk_bytes: CHUNK_RAW_BYTES,
            open_editor,
            members,
            cursor,
            events,
        };
        manifest.encode().ok_or_else(invalid)?;
        Ok(manifest)
    }
}
