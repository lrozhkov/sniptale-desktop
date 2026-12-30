//! History is private to the primary file. Video and history have distinct receipts.
use super::{
    Error, LocalSet, invalid,
    state::{Decision, Grant},
};
use crate::{
    protocol::recording_set::{History, Identity},
    transfer::{
        events_catalog::EventsCatalog,
        events_store::EventsArchive,
        trajectory_catalog::TrajectoryCatalog,
        trajectory_store::{TrajectoryArchive, TrajectoryVideoBinding},
    },
};

fn binding(grant: &Grant) -> TrajectoryVideoBinding {
    let primary = &grant.manifest.members[0];
    TrajectoryVideoBinding {
        bytes: primary.total_bytes,
        sha256: primary.sha256.clone(),
        duration_ms: primary.file_duration_us.div_ceil(1000),
        width: primary.width,
        height: primary.height,
    }
}

// A history receipt changes only that archive. The archive owns an independent
// exclusive writer lock. The shared set guard prevents reassignment throughout.
impl super::SetReader {
    pub(crate) fn set_cursor(
        &self,
        target: &str,
        id: &Identity,
        body: &History,
        recording: &str,
        source: &str,
        mutate: bool,
    ) -> Result<TrajectoryArchive, Error> {
        self.0
            .set_cursor(target, id, body, recording, source, mutate)
    }

    pub(crate) fn set_events(
        &self,
        target: &str,
        id: &Identity,
        body: &History,
        recording: &str,
        source: &str,
        mutate: bool,
    ) -> Result<EventsArchive, Error> {
        self.0
            .set_events(target, id, body, recording, source, mutate)
    }
}

impl LocalSet {
    pub(super) fn pending_history(&self, grant: &Grant) -> bool {
        let recording = self.token().primary().recording();
        grant.manifest.cursor.as_ref().is_some_and(|c| {
            let catalog = TrajectoryCatalog::open(self.disk.cursor_trajectory_root());
            match catalog.lookup(&recording, &c.trajectory_id) {
                Ok(Some(v)) => {
                    v.descriptor != *c
                        || !v.attachment_receipt_accepted
                        || !v.video_receipt_accepted
                }
                Ok(None) => false,
                Err(_) => true,
            }
        }) || grant.manifest.events.as_ref().is_some_and(|e| {
            let catalog = EventsCatalog::open(self.disk.recording_events_root());
            match catalog.lookup(&recording, &e.event_stream_id) {
                Ok(Some(v)) => {
                    v.descriptor != *e || !v.event_receipt_accepted || !v.video_receipt_accepted
                }
                Ok(None) => false,
                Err(_) => true,
            }
        })
    }

    pub(super) fn bind_history(&self, grant: &Grant) -> Result<(), Error> {
        let recording = self.token().primary().recording();
        let route = self.members()[0].local_route();
        let video = binding(grant);
        if let Some(descriptor) = &grant.manifest.cursor {
            let root = self.disk.cursor_trajectory_root();
            let source = &descriptor.trajectory_id;
            let current = TrajectoryCatalog::open(root.clone())
                .lookup(&recording, source)
                .map_err(|_| invalid())?;
            if let Some(item) = current {
                if item.delivery_route != route || item.descriptor != *descriptor {
                    return Err(invalid());
                }
                if !item.video_receipt_accepted {
                    let mut archive = TrajectoryArchive::open(&root, &recording, source)
                        .map_err(|_| invalid())?;
                    if archive.descriptor() != descriptor {
                        return Err(invalid());
                    }
                    archive.bind_video(video.clone()).map_err(|_| invalid())?;
                    archive
                        .accept_video_receipt(video.bytes, &video.sha256)
                        .map_err(|_| invalid())?;
                } else if item.video.as_ref() != Some(&video) {
                    return Err(invalid());
                }
            }
        }
        if let Some(descriptor) = &grant.manifest.events {
            let root = self.disk.recording_events_root();
            let source = &descriptor.event_stream_id;
            let current = EventsCatalog::open(root.clone())
                .lookup(&recording, source)
                .map_err(|_| invalid())?;
            if let Some(item) = current {
                if item.delivery_route != route || item.descriptor != *descriptor {
                    return Err(invalid());
                }
                if !item.video_receipt_accepted {
                    let mut archive =
                        EventsArchive::open(&root, &recording, source).map_err(|_| invalid())?;
                    if archive.descriptor() != descriptor {
                        return Err(invalid());
                    }
                    archive.bind_video(video.clone()).map_err(|_| invalid())?;
                    archive
                        .accept_video_receipt(video.bytes, &video.sha256)
                        .map_err(|_| invalid())?;
                } else if item.video.as_ref() != Some(&video) {
                    return Err(invalid());
                }
            }
        }
        Ok(())
    }

    fn received(
        &self,
        target: &str,
        id: &Identity,
        body: &History,
        recording: &str,
    ) -> Result<Grant, Error> {
        let Some(Decision::Received { grant, .. }) = self.decision()? else {
            return Err(invalid());
        };
        if grant.identity != *id
            || grant.target != target
            || grant.manifest.primary_key != body.key
            || recording != self.token().primary().recording()
        {
            return Err(invalid());
        }
        Ok(grant)
    }

    pub(crate) fn set_cursor(
        &self,
        target: &str,
        id: &Identity,
        body: &History,
        recording: &str,
        source: &str,
        mutate: bool,
    ) -> Result<TrajectoryArchive, Error> {
        let grant = self.received(target, id, body, recording)?;
        let descriptor = grant
            .manifest
            .cursor
            .as_ref()
            .filter(|d| d.trajectory_id == source)
            .ok_or_else(invalid)?;
        let root = self.disk.cursor_trajectory_root();
        let item = TrajectoryCatalog::open(root.clone())
            .lookup(recording, source)
            .map_err(|_| invalid())?
            .ok_or_else(invalid)?;
        if !item.video_receipt_accepted
            || item.attachment_receipt_accepted
            || item.delivery_route != self.members()[0].local_route()
            || item.video.as_ref() != Some(&binding(&grant))
            || item.descriptor != *descriptor
        {
            return Err(invalid());
        }
        let archive = if mutate {
            TrajectoryArchive::open(&root, recording, source)
        } else {
            TrajectoryArchive::read(&root, recording, source)
        }
        .map_err(|_| invalid())?;
        if archive.descriptor() != descriptor || archive.both_receipts_accepted() {
            return Err(invalid());
        }
        Ok(archive)
    }

    pub(crate) fn set_events(
        &self,
        target: &str,
        id: &Identity,
        body: &History,
        recording: &str,
        source: &str,
        mutate: bool,
    ) -> Result<EventsArchive, Error> {
        let grant = self.received(target, id, body, recording)?;
        let descriptor = grant
            .manifest
            .events
            .as_ref()
            .filter(|d| d.event_stream_id == source)
            .ok_or_else(invalid)?;
        let root = self.disk.recording_events_root();
        let item = EventsCatalog::open(root.clone())
            .lookup(recording, source)
            .map_err(|_| invalid())?
            .ok_or_else(invalid)?;
        if !item.video_receipt_accepted
            || item.event_receipt_accepted
            || item.delivery_route != self.members()[0].local_route()
            || item.video.as_ref() != Some(&binding(&grant))
            || item.descriptor != *descriptor
        {
            return Err(invalid());
        }
        let archive = if mutate {
            EventsArchive::open(&root, recording, source)
        } else {
            EventsArchive::read(&root, recording, source)
        }
        .map_err(|_| invalid())?;
        if archive.descriptor() != descriptor || archive.both_receipts_accepted() {
            return Err(invalid());
        }
        Ok(archive)
    }
}
