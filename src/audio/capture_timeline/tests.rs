use super::*;

#[test]
fn capture_timeline_preserves_a_device_gap_instead_of_shortening_audio()
-> Result<(), CaptureTimelineError> {
    let mut clock = CaptureTimeline::new(48_000, 48_000)?;
    clock.queue_packet(Some(0), 480)?;
    assert!(clock.next_emission()?.is_some_and(|packet| !packet.silence));
    // A loaded-guest MP4 lost approximately 4.555 seconds from its audio track.
    assert_eq!(clock.queue_packet(Some(219_120), 480)?, 218_640);
    let mut padding = 0;
    let mut end = 100_000;
    while let Some(packet) = clock.next_emission()? {
        assert_eq!(packet.timestamp_100ns, end);
        end += packet.duration_100ns;
        if packet.silence {
            assert!(packet.frames <= 480);
            padding += packet.frames;
        }
    }
    assert_eq!(padding, 218_640);
    assert_eq!(end, 45_750_000);
    clock.queue_packet(Some(219_600), 480)?;
    assert_eq!(
        clock.next_emission()?.map(|packet| packet.timestamp_100ns),
        Some(end)
    );
    Ok(())
}

#[test]
fn capture_timeline_emits_a_long_gap_lazily_in_bounded_steps() -> Result<(), CaptureTimelineError> {
    let mut clock = CaptureTimeline::new(48_000, 48_000)?;
    clock.queue_packet(Some(48_000 * 86_400), 480)?;
    for expected_start in [0, 100_000] {
        let packet = clock
            .next_emission()?
            .ok_or(CaptureTimelineError::InvalidPacket)?;
        assert!(packet.silence);
        assert_eq!(packet.frames, 480);
        assert_eq!(packet.timestamp_100ns, expected_start);
        assert_eq!(packet.duration_100ns, 100_000);
    }
    assert_eq!(
        clock.queue_packet(Some(0), 480),
        Err(CaptureTimelineError::PacketPending)
    );
    Ok(())
}

#[test]
fn capture_timeline_retains_initial_silence_and_fractional_frame_rounding()
-> Result<(), CaptureTimelineError> {
    let mut clock = CaptureTimeline::new(44_100, 44_100)?;
    clock.queue_packet(Some(44_100), 1)?;
    let mut end = 0;
    while let Some(packet) = clock.next_emission()? {
        assert_eq!(packet.timestamp_100ns, end);
        end += packet.duration_100ns;
    }
    for position in 44_101..44_200 {
        clock.queue_packet(Some(position), 1)?;
        let packet = clock
            .next_emission()?
            .ok_or(CaptureTimelineError::InvalidPacket)?;
        assert_eq!(packet.timestamp_100ns, end);
        assert!(!packet.silence);
        end += packet.duration_100ns;
    }
    assert_eq!(end, frame_time(44_200, 44_100)?);
    Ok(())
}

#[test]
fn capture_timeline_rejects_invalid_pending_and_overflow_packets()
-> Result<(), CaptureTimelineError> {
    assert!(matches!(
        CaptureTimeline::new(0, 48_000),
        Err(CaptureTimelineError::InvalidRate)
    ));
    let mut clock = CaptureTimeline::new(48_000, 48_000)?;
    assert_eq!(
        clock.queue_packet(Some(0), 0),
        Err(CaptureTimelineError::InvalidPacket)
    );
    assert_eq!(
        clock.queue_packet(Some(u64::MAX), 1),
        Err(CaptureTimelineError::Overflow)
    );
    assert_eq!(
        clock.queue_packet(Some(i64::MAX.unsigned_abs()), 1),
        Err(CaptureTimelineError::Overflow)
    );
    let mut converted = CaptureTimeline::new(192_000, 8_000)?;
    assert_eq!(
        converted.queue_packet(Some(u64::MAX), 1),
        Err(CaptureTimelineError::Overflow)
    );
    clock.queue_packet(Some(0), 480)?;
    assert_eq!(
        clock.queue_packet(Some(480), 1),
        Err(CaptureTimelineError::PacketPending)
    );
    clock.next_emission()?;
    assert_eq!(clock.queue_packet(Some(480), 480)?, 0);
    assert!(clock.next_emission()?.is_some_and(|packet| !packet.silence));
    assert_eq!(clock.next_emission()?, None);
    Ok(())
}

#[test]
fn capture_timeline_keeps_pcm_when_driver_positions_overlap_or_reset()
-> Result<(), CaptureTimelineError> {
    let mut clock = CaptureTimeline::new(48_000, 48_000)?;
    // Headers observed from shared 48 kHz stereo PCM with AUTOCONVERTPCM in Windows 11.
    // The first packet has 453 frames; subsequent silent packets repeat device position 0.
    let mut end = 0;
    let mut accepted_frames = 0;
    for (position, frames) in [(0, 453), (0, 488), (0, 488), (0, 488)] {
        assert_eq!(clock.queue_packet(Some(position), frames)?, 0);
        let emission = clock
            .next_emission()?
            .ok_or(CaptureTimelineError::InvalidPacket)?;
        assert!(!emission.silence);
        assert_eq!(emission.frames, frames);
        assert_eq!(emission.timestamp_100ns, end);
        accepted_frames += u64::from(frames);
        end += emission.duration_100ns;
        assert_eq!(end, frame_time(accepted_frames, 48_000)?);
        assert_eq!(clock.next_emission()?, None);
    }
    // After the rebase, an actual forward gap is still retained.
    assert_eq!(clock.queue_packet(Some(968), 480)?, 480);
    assert!(
        clock
            .next_emission()?
            .is_some_and(|emission| emission.silence)
    );
    assert!(
        clock
            .next_emission()?
            .is_some_and(|emission| !emission.silence)
    );
    Ok(())
}

#[test]
fn capture_timeline_uses_accepted_frames_for_uncertain_timestamps()
-> Result<(), CaptureTimelineError> {
    let mut clock = CaptureTimeline::new(48_000, 48_000)?;
    for expected_start in [0, 100_000, 200_000] {
        assert_eq!(clock.queue_packet(None, 480)?, 0);
        let emission = clock
            .next_emission()?
            .ok_or(CaptureTimelineError::InvalidPacket)?;
        assert!(!emission.silence);
        assert_eq!(emission.timestamp_100ns, expected_start);
        assert_eq!(emission.duration_100ns, 100_000);
    }
    assert_eq!(clock.queue_packet(Some(1_920), 480)?, 480);
    assert!(
        clock
            .next_emission()?
            .is_some_and(|emission| emission.silence)
    );
    Ok(())
}

#[test]
fn capture_timeline_converts_native_positions_before_detecting_gaps()
-> Result<(), CaptureTimelineError> {
    let mut clock = CaptureTimeline::new(48_000, 44_100)?;
    let mut end = 0;
    // The device advances 448 native frames while the converted stream returns 488 frames.
    for (position, frames) in [(0, 453), (448, 488), (896, 488)] {
        clock.queue_packet(Some(position), frames)?;
        while let Some(emission) = clock.next_emission()? {
            assert_eq!(emission.timestamp_100ns, end);
            end += emission.duration_100ns;
        }
    }
    assert_eq!(end, frame_time(1_463, 48_000)?);
    let mut invalid_rate = CaptureTimeline::new(48_000, 0);
    assert!(matches!(
        invalid_rate,
        Err(CaptureTimelineError::InvalidRate)
    ));
    invalid_rate = CaptureTimeline::new(0, 44_100);
    assert!(matches!(
        invalid_rate,
        Err(CaptureTimelineError::InvalidRate)
    ));
    Ok(())
}

#[test]
fn capture_timeline_handles_native_rates_above_the_owned_pcm_limit()
-> Result<(), CaptureTimelineError> {
    let mut clock = CaptureTimeline::new(48_000, 384_000)?;
    for (position, expected_time) in [(0, 0), (3_840, 100_000)] {
        assert_eq!(clock.queue_packet(Some(position), 480)?, 0);
        let emission = clock
            .next_emission()?
            .ok_or(CaptureTimelineError::InvalidPacket)?;
        assert!(!emission.silence);
        assert_eq!(emission.timestamp_100ns, expected_time);
        assert_eq!(emission.duration_100ns, 100_000);
    }
    Ok(())
}

#[test]
fn idle_loopback_advances_once_and_resumes_at_the_native_position()
-> Result<(), CaptureTimelineError> {
    let mut clock = CaptureTimeline::new(48_000, 44_100)?;
    let period = Duration::from_millis(10);
    let elapsed = Duration::from_millis(1_020);
    assert_eq!(clock.idle_loopback(elapsed, period, period)?, None);
    assert_eq!(clock.idle_loopback(period, period, period)?, None);
    for index in 0..100 {
        let silence = clock
            .idle_loopback(elapsed, elapsed, period)?
            .ok_or(CaptureTimelineError::InvalidPacket)?;
        assert!(silence.silence);
        assert_eq!(silence.frames, 480);
        assert_eq!(silence.timestamp_100ns, index * 100_000);
    }
    assert_eq!(clock.idle_loopback(elapsed, elapsed, period)?, None);
    assert_eq!(clock.queue_packet(Some(44_100), 480)?, 0);
    assert_eq!(
        clock.idle_loopback(elapsed, elapsed, period),
        Err(CaptureTimelineError::PacketPending)
    );
    let signal = clock
        .next_emission()?
        .ok_or(CaptureTimelineError::InvalidPacket)?;
    assert!(!signal.silence);
    assert_eq!(signal.timestamp_100ns, 10_000_000);
    let later = Duration::from_millis(1_040);
    let silence = clock
        .idle_loopback(later, period * 2, period)?
        .ok_or(CaptureTimelineError::InvalidPacket)?;
    assert_eq!(silence.timestamp_100ns, 10_100_000);
    assert_eq!(clock.queue_packet(Some(45_423), 480)?, 480);
    assert!(clock.next_emission()?.is_some_and(|chunk| chunk.silence));
    assert!(clock.next_emission()?.is_some_and(|chunk| !chunk.silence));
    Ok(())
}

#[test]
fn long_idle_loopback_bounds_work_and_retains_late_pcm() -> Result<(), CaptureTimelineError> {
    let mut clock = CaptureTimeline::new(44_100, 44_100)?;
    let elapsed = Duration::from_hours(24);
    let period = Duration::from_millis(5);
    for position in [Some(0), None] {
        let chunk = clock
            .idle_loopback(elapsed, elapsed, period)?
            .ok_or(CaptureTimelineError::InvalidPacket)?;
        assert!(chunk.silence);
        assert_eq!(chunk.frames, 441);
        assert_eq!(clock.queue_packet(position, 441)?, 0);
        let packet = clock
            .next_emission()?
            .ok_or(CaptureTimelineError::InvalidPacket)?;
        assert!(!packet.silence);
        assert_eq!(packet.timestamp_100ns, chunk.timestamp_100ns + 100_000);
    }
    assert_eq!(
        clock.idle_loopback(Duration::MAX, elapsed, period),
        Err(CaptureTimelineError::Overflow)
    );
    Ok(())
}

#[test]
fn staggered_inputs_share_an_epoch_and_trim_only_complete_pcm_frames()
-> Result<(), CaptureTimelineError> {
    use crate::audio::{AudioInputKind, PcmFormat};
    let mut system = CaptureTimeline::new(48_000, 48_000)?;
    let mut mic = CaptureTimeline::new(48_000, 48_000)?;
    let packet = |kind, bytes: Vec<u8>| OwnedPcmInputChunk {
        kind,
        format: PcmFormat {
            sample_rate_hz: 48_000,
            channels: 2,
        },
        bytes,
        timestamp_100ns: 0,
        duration_100ns: 0,
    };
    let input = |bytes| packet(AudioInputKind::Microphone, bytes);
    assert!(mic.aligned_chunk(input(vec![1; 4])).is_err());
    assert!(mic.align_start(Duration::ZERO, -1).is_err());
    // 1 ms plus a fraction of a frame excludes exactly 49 interleaved frames.
    mic.align_start(Duration::from_nanos(1_000_001), 67_000_000)?;
    system.align_start(Duration::ZERO, 67_000_000)?;
    assert!(mic.align_start(Duration::ZERO, 0).is_err());
    mic.emit(48, false)?;
    assert_eq!(
        mic.aligned_chunk(input(vec![7; 192]))?,
        PcmSourcePoll::Pending
    );
    mic.emit(4, false)?;
    system.emit(3, false)?;
    let PcmSourcePoll::Chunk(a) = mic.aligned_chunk(input([vec![7; 4], vec![8; 12]].concat()))?
    else {
        return Err(CaptureTimelineError::InvalidPacket);
    };
    let PcmSourcePoll::Chunk(b) =
        system.aligned_chunk(packet(AudioInputKind::SystemLoopback, vec![1; 12]))?
    else {
        return Err(CaptureTimelineError::InvalidPacket);
    };
    assert_eq!(a.bytes, [8; 12]);
    assert_eq!(a.timestamp_100ns, 67_000_000);
    assert_eq!(a.timestamp_100ns, b.timestamp_100ns);
    assert_eq!(a.duration_100ns, 625);
    assert_eq!(a.duration_100ns, b.duration_100ns);
    mic.emit(1, false)?;
    let PcmSourcePoll::Chunk(next) = mic.aligned_chunk(input(vec![5; 4]))? else {
        return Err(CaptureTimelineError::InvalidPacket);
    };
    assert_eq!(next.timestamp_100ns, a.timestamp_100ns + a.duration_100ns);
    assert!(mic.aligned_chunk(input(vec![5; 3])).is_err());
    Ok(())
}
