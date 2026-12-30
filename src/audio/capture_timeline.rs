//! Preserve device-frame gaps without allocating an unbounded silence packet.

use std::time::Duration;

use super::pcm_source::{OwnedPcmInputChunk, PcmSourcePoll};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum CaptureTimelineError {
    InvalidRate,
    InvalidPacket,
    PacketPending,
    Overflow,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct CaptureEmission {
    pub(super) frames: u32,
    pub(super) timestamp_100ns: i64,
    pub(super) duration_100ns: i64,
    pub(super) silence: bool,
}

#[derive(Debug)]
pub(super) struct CaptureTimeline {
    rate: u32,
    device_rate: u32,
    next_device_frame: u64,
    emitted_frames: u64,
    gap_frames: u64,
    packet_frames: Option<u32>,
    origin: Option<(u64, i64)>,
}

impl CaptureTimeline {
    pub(super) fn new(rate: u32, device_rate: u32) -> Result<Self, CaptureTimelineError> {
        if rate == 0 || device_rate == 0 {
            return Err(CaptureTimelineError::InvalidRate);
        }
        Ok(Self {
            rate,
            device_rate,
            next_device_frame: 0,
            emitted_frames: 0,
            gap_frames: 0,
            packet_frames: None,
            origin: None,
        })
    }

    /// Endpoints start sequentially. Align them before mixing, on the same clock as video.
    pub(super) fn align_start(
        &mut self,
        elapsed: Duration,
        qpc_100ns: i64,
    ) -> Result<(), CaptureTimelineError> {
        if self.origin.is_some() || self.emitted_frames != 0 || qpc_100ns < 0 {
            return Err(CaptureTimelineError::InvalidPacket);
        }
        // Round up so that a frame starting before the common boundary stays out.
        let skip = (elapsed.as_nanos() * u128::from(self.rate)).div_ceil(1_000_000_000);
        self.origin = Some((
            u64::try_from(skip).map_err(|_| CaptureTimelineError::Overflow)?,
            qpc_100ns,
        ));
        Ok(())
    }

    pub(super) fn aligned_chunk(
        &self,
        mut chunk: OwnedPcmInputChunk,
    ) -> Result<PcmSourcePoll, CaptureTimelineError> {
        let (skip, origin) = self.origin.ok_or(CaptureTimelineError::InvalidPacket)?;
        let width = usize::from(chunk.format.channels) * 2;
        if width == 0 || chunk.bytes.is_empty() || !chunk.bytes.len().is_multiple_of(width) {
            return Err(CaptureTimelineError::InvalidPacket);
        }
        let frames =
            u64::try_from(chunk.bytes.len() / width).map_err(|_| CaptureTimelineError::Overflow)?;
        let end = self.emitted_frames.saturating_sub(skip);
        if end == 0 {
            return Ok(PcmSourcePoll::Pending);
        }
        if frames > end {
            let trim = usize::try_from(frames - end).map_err(|_| CaptureTimelineError::Overflow)?;
            chunk.bytes.drain(..trim * width);
        }
        let start = frame_time(end.saturating_sub(frames), self.rate)?;
        chunk.timestamp_100ns = origin
            .checked_add(start)
            .ok_or(CaptureTimelineError::Overflow)?;
        chunk.duration_100ns = frame_time(end, self.rate)? - start;
        Ok(PcmSourcePoll::Chunk(chunk))
    }

    pub(super) fn queue_packet(
        &mut self,
        device_frame: Option<u64>,
        frames: u32,
    ) -> Result<u64, CaptureTimelineError> {
        if self.packet_frames.is_some() {
            return Err(CaptureTimelineError::PacketPending);
        }
        if frames == 0 {
            return Err(CaptureTimelineError::InvalidPacket);
        }
        // Driver positions are advisory. A reset or overlapping position must not discard an
        // otherwise valid PCM packet. An uncertain timestamp continues from accepted frames.
        let device_frame = match device_frame {
            Some(position) => u64::try_from(
                u128::from(position) * u128::from(self.rate) / u128::from(self.device_rate),
            )
            .map_err(|_| CaptureTimelineError::Overflow)?,
            None => self.next_device_frame,
        };
        let gap = device_frame.saturating_sub(self.next_device_frame);
        let end = device_frame
            .checked_add(u64::from(frames))
            .ok_or(CaptureTimelineError::Overflow)?;
        frame_time(end, self.rate)?;
        self.next_device_frame = end;
        self.gap_frames = gap;
        self.packet_frames = Some(frames);
        Ok(gap)
    }

    // An idle render endpoint can supply no loopback packets at all. Advance only after
    // checking the native queue, leaving one period for capture and one for delivery.
    // Both the device cursor and the emitted timeline must include the same silence.
    pub(super) fn idle_loopback(
        &mut self,
        elapsed: Duration,
        idle: Duration,
        period: Duration,
    ) -> Result<Option<CaptureEmission>, CaptureTimelineError> {
        if self.packet_frames.is_some() {
            return Err(CaptureTimelineError::PacketPending);
        }
        let guard = period.saturating_mul(2);
        if idle < guard {
            return Ok(None);
        }
        let settled = elapsed.saturating_sub(guard);
        let through = u64::try_from(settled.as_nanos() * u128::from(self.rate) / 1_000_000_000)
            .map_err(|_| CaptureTimelineError::Overflow)?;
        let frames = self.silence_step();
        if through.saturating_sub(self.emitted_frames) < u64::from(frames) {
            return Ok(None);
        }
        let next = self
            .next_device_frame
            .checked_add(u64::from(frames))
            .ok_or(CaptureTimelineError::Overflow)?;
        let emission = self.emit(frames, true)?;
        self.next_device_frame = next;
        Ok(Some(emission))
    }

    fn silence_step(&self) -> u32 {
        // Ten milliseconds per poll bounds both allocation and the media-pump batch.
        (self.rate / 100).max(1)
    }

    pub(super) fn next_emission(
        &mut self,
    ) -> Result<Option<CaptureEmission>, CaptureTimelineError> {
        let Some(packet_frames) = self.packet_frames else {
            return Ok(None);
        };
        let silence = self.gap_frames > 0;
        let frames = if silence {
            u32::try_from(self.gap_frames.min(u64::from(self.silence_step())))
                .map_err(|_| CaptureTimelineError::Overflow)?
        } else {
            packet_frames
        };
        let emission = self.emit(frames, silence)?;
        if silence {
            self.gap_frames -= u64::from(frames);
        } else {
            self.packet_frames = None;
        }
        Ok(Some(emission))
    }

    fn emit(
        &mut self,
        frames: u32,
        silence: bool,
    ) -> Result<CaptureEmission, CaptureTimelineError> {
        let end = self
            .emitted_frames
            .checked_add(u64::from(frames))
            .ok_or(CaptureTimelineError::Overflow)?;
        let timestamp_100ns = frame_time(self.emitted_frames, self.rate)?;
        let duration_100ns = frame_time(end, self.rate)?
            .checked_sub(timestamp_100ns)
            .filter(|duration| *duration > 0)
            .ok_or(CaptureTimelineError::Overflow)?;
        self.emitted_frames = end;
        Ok(CaptureEmission {
            frames,
            timestamp_100ns,
            duration_100ns,
            silence,
        })
    }
}

fn frame_time(frames: u64, rate: u32) -> Result<i64, CaptureTimelineError> {
    i64::try_from(u128::from(frames) * 10_000_000 / u128::from(rate))
        .map_err(|_| CaptureTimelineError::Overflow)
}

#[cfg(test)]
mod tests;
