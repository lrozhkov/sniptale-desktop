use super::*;

const STEREO: PcmFormat = PcmFormat {
    sample_rate_hz: 48_000,
    channels: 2,
};

#[derive(Debug)]
struct FakeVideoSource {
    samples: Vec<OwnedBgraVideoSample>,
    cursor: usize,
    fail: bool,
}

impl RecordingVideoSource for FakeVideoSource {
    fn active_origin_100ns(&self) -> Option<i64> {
        Some(0)
    }

    fn next_video_sample(
        &mut self,
        time: &PauseTimeline,
    ) -> Result<RecordingVideoPoll, RecordingWorkerError> {
        if self.fail {
            return Err(RecordingWorkerError::VideoSource);
        }
        let sample = self.samples.get(self.cursor).cloned();
        if sample.is_some() {
            self.cursor = self.cursor.saturating_add(1);
        }
        Ok(match sample {
            Some(mut sample) => {
                let Some(stamp) = time.active_at(sample.timestamp_100ns)? else {
                    return Ok(RecordingVideoPoll::Pending);
                };
                sample.timestamp_100ns = stamp;
                RecordingVideoPoll::Sample(sample)
            }
            None => RecordingVideoPoll::Pending,
        })
    }
}

#[derive(Debug)]
struct FakeAudioSource {
    polls_to_return: Vec<RecordingAudioPoll>,
    cursor: usize,
    polls: u32,
}

impl RecordingAudioSource for FakeAudioSource {
    fn next_audio_sample(&mut self) -> Result<RecordingAudioPoll, RecordingWorkerError> {
        self.polls = self.polls.saturating_add(1);
        let poll = self
            .polls_to_return
            .get(self.cursor)
            .cloned()
            .unwrap_or(RecordingAudioPoll::Drained);
        if self.cursor < self.polls_to_return.len() {
            self.cursor = self.cursor.saturating_add(1);
        }
        Ok(poll)
    }
}

#[derive(Debug, Default)]
struct FakeSink {
    events: Vec<&'static str>,
    video_timestamps: Vec<i64>,
    audio_timestamps: Vec<i64>,
    fail_audio: bool,
}

impl RecordingMediaSink for FakeSink {
    fn write_video_sample(
        &mut self,
        sample: BgraVideoSample<'_>,
    ) -> Result<(), RecordingWorkerError> {
        if sample.timestamp_100ns == 0 {
            self.events.push("video-0");
        } else {
            self.events.push("video-1");
        }
        self.video_timestamps.push(sample.timestamp_100ns);
        Ok(())
    }

    fn write_audio_sample(
        &mut self,
        sample: PcmAudioSample<'_>,
    ) -> Result<(), RecordingWorkerError> {
        if self.fail_audio {
            return Err(RecordingWorkerError::SinkFailed);
        }
        self.events.push("audio");
        self.audio_timestamps.push(sample.timestamp_100ns);
        Ok(())
    }
}

#[test]
fn media_pump_writes_available_video_and_audio_samples() {
    let video = FakeVideoSource {
        samples: vec![video_sample(0), video_sample(333_333)],
        cursor: 0,
        fail: false,
    };
    let audio = FakeAudioSource {
        polls_to_return: vec![
            RecordingAudioPoll::Sample(audio_sample()),
            RecordingAudioPoll::Drained,
        ],
        cursor: 0,
        polls: 0,
    };
    let mut pump = RecordingMediaPump::new(video, audio, FakeSink::default(), Some(STEREO));

    assert_eq!(
        pump.pump_once(),
        Ok(RecordingPumpProgress {
            video_samples: 1,
            audio_samples: 1,
        })
    );
    assert_eq!(
        pump.pump_once(),
        Ok(RecordingPumpProgress {
            video_samples: 1,
            audio_samples: 0,
        })
    );
    assert_eq!(
        pump.pump_once(),
        Ok(RecordingPumpProgress {
            video_samples: 0,
            audio_samples: 0,
        })
    );

    let (_video, audio, sink) = pump.into_parts();
    assert_eq!(audio.polls, 2);
    assert_eq!(sink.events, ["video-0", "audio", "video-1"]);
}

#[test]
fn finalized_duration_uses_written_media_and_excludes_paused_or_pending_time() {
    let video = FakeVideoSource {
        samples: vec![
            video_sample(0),
            video_sample(333_333),
            video_sample(666_666),
        ],
        cursor: 0,
        fail: false,
    };
    let audio = FakeAudioSource {
        polls_to_return: Vec::new(),
        cursor: 0,
        polls: 0,
    };
    let mut pump = RecordingMediaPump::new(video, audio, FakeSink::default(), Some(STEREO));
    assert_eq!(pump.finalized_duration_ms(6000), 0);
    assert!(pump.pump_once().is_ok());
    assert_eq!(pump.finalized_duration_ms(6000), 33);
    let time = PauseTimeline::default();
    assert_eq!(time.pause(333_333), Ok(()));
    assert!(pump.pump_once_with_timeline(&time).is_ok());
    assert_eq!(pump.finalized_duration_ms(6000), 33);
    assert_eq!(time.resume(666_666), Ok(()));
    assert!(pump.pump_once_with_timeline(&time).is_ok());
    assert_eq!(pump.finalized_duration_ms(6000), 66);
    assert!(pump.pump_once_with_timeline(&time).is_ok());
    assert_eq!(pump.finalized_duration_ms(6000), 66);
    assert_eq!(pump.finalized_duration_ms(50), 50);
}

#[test]
fn media_pump_does_not_poll_audio_after_video_source_failure() {
    let video = FakeVideoSource {
        samples: Vec::new(),
        cursor: 0,
        fail: true,
    };
    let audio = FakeAudioSource {
        polls_to_return: vec![RecordingAudioPoll::Sample(audio_sample())],
        cursor: 0,
        polls: 0,
    };
    let mut pump = RecordingMediaPump::new(video, audio, FakeSink::default(), Some(STEREO));

    assert_eq!(pump.pump_once(), Err(RecordingWorkerError::VideoSource));

    let (_video, audio, sink) = pump.into_parts();
    assert_eq!(audio.polls, 0);
    assert_eq!(sink.events.len(), 0);
}

#[test]
fn media_pump_propagates_sink_failure() {
    let video = FakeVideoSource {
        samples: vec![video_sample(0)],
        cursor: 0,
        fail: false,
    };
    let audio = FakeAudioSource {
        polls_to_return: vec![RecordingAudioPoll::Sample(audio_sample())],
        cursor: 0,
        polls: 0,
    };
    let mut pump = RecordingMediaPump::new(
        video,
        audio,
        FakeSink {
            events: Vec::new(),
            video_timestamps: Vec::new(),
            audio_timestamps: Vec::new(),
            fail_audio: true,
        },
        Some(STEREO),
    );

    assert_eq!(pump.pump_once(), Err(RecordingWorkerError::SinkFailed));

    let (_video, audio, sink) = pump.into_parts();
    assert_eq!(audio.polls, 1);
    assert_eq!(sink.events, ["video-0"]);
}

#[test]
fn media_pump_keeps_polling_audio_after_pending_tick() {
    let video = FakeVideoSource {
        samples: vec![video_sample(0)],
        cursor: 0,
        fail: false,
    };
    let audio = FakeAudioSource {
        polls_to_return: vec![
            RecordingAudioPoll::Pending,
            RecordingAudioPoll::Sample(audio_sample()),
            RecordingAudioPoll::Drained,
        ],
        cursor: 0,
        polls: 0,
    };
    let mut pump = RecordingMediaPump::new(video, audio, FakeSink::default(), Some(STEREO));

    assert_eq!(
        pump.pump_once(),
        Ok(RecordingPumpProgress {
            video_samples: 1,
            audio_samples: 0,
        })
    );
    assert_eq!(
        pump.pump_once(),
        Ok(RecordingPumpProgress {
            video_samples: 0,
            audio_samples: 1,
        })
    );
    assert_eq!(
        pump.pump_once(),
        Ok(RecordingPumpProgress {
            video_samples: 0,
            audio_samples: 0,
        })
    );

    let (_video, audio, sink) = pump.into_parts();
    assert_eq!(audio.polls, 3);
    assert_eq!(sink.events, ["video-0", "audio"]);
}

#[test]
fn media_pump_drains_ready_audio_while_video_frame_is_pending() {
    let video = FakeVideoSource {
        samples: vec![video_sample(0)],
        cursor: 0,
        fail: false,
    };
    let audio = FakeAudioSource {
        polls_to_return: vec![
            RecordingAudioPoll::Pending,
            RecordingAudioPoll::Sample(audio_sample()),
            RecordingAudioPoll::Pending,
        ],
        cursor: 0,
        polls: 0,
    };
    let mut pump = RecordingMediaPump::new(video, audio, FakeSink::default(), Some(STEREO));

    assert_eq!(
        pump.pump_once(),
        Ok(RecordingPumpProgress {
            video_samples: 1,
            audio_samples: 0,
        })
    );

    assert_eq!(
        pump.pump_once(),
        Ok(RecordingPumpProgress {
            video_samples: 0,
            audio_samples: 1,
        })
    );

    let (_video, audio, sink) = pump.into_parts();
    assert_eq!(audio.polls, 3);
    assert_eq!(sink.events, ["video-0", "audio"]);
}

#[test]
fn media_pump_holds_audio_ahead_of_video_until_the_video_timeline_advances() {
    let video = FakeVideoSource {
        samples: vec![video_sample(0), video_sample(333_333)],
        cursor: 0,
        fail: false,
    };
    let audio = FakeAudioSource {
        polls_to_return: vec![
            RecordingAudioPoll::Sample(audio_sample_at(400_000, 100_000)),
            RecordingAudioPoll::Drained,
        ],
        cursor: 0,
        polls: 0,
    };
    let mut pump = RecordingMediaPump::new(video, audio, FakeSink::default(), Some(STEREO));

    assert_eq!(
        pump.pump_once(),
        Ok(RecordingPumpProgress {
            video_samples: 1,
            audio_samples: 0,
        })
    );
    assert_eq!(
        pump.pump_once(),
        Ok(RecordingPumpProgress {
            video_samples: 1,
            audio_samples: 1,
        })
    );

    let (_video, audio, sink) = pump.into_parts();
    assert_eq!(audio.polls, 2);
    assert_eq!(sink.events, ["video-0", "video-1", "audio"]);
}

#[test]
fn media_pump_drains_all_ready_audio_before_waiting_for_another_video_frame() {
    let video = FakeVideoSource {
        samples: vec![video_sample(0)],
        cursor: 0,
        fail: false,
    };
    let audio = FakeAudioSource {
        polls_to_return: vec![
            RecordingAudioPoll::Sample(audio_sample_at(0, 100_000)),
            RecordingAudioPoll::Sample(audio_sample_at(100_000, 100_000)),
            RecordingAudioPoll::Sample(audio_sample_at(200_000, 100_000)),
            RecordingAudioPoll::Pending,
        ],
        cursor: 0,
        polls: 0,
    };
    let mut pump = RecordingMediaPump::new(video, audio, FakeSink::default(), Some(STEREO));

    assert_eq!(
        pump.pump_once(),
        Ok(RecordingPumpProgress {
            video_samples: 1,
            audio_samples: 3,
        })
    );

    let (_video, audio, sink) = pump.into_parts();
    assert_eq!(audio.polls, 4);
    assert_eq!(sink.events, ["video-0", "audio", "audio", "audio"]);
    assert_eq!(sink.audio_timestamps, [0, 100_000, 200_000]);
}

#[test]
fn media_pump_discards_samples_while_paused_and_compacts_timestamps() {
    let video = FakeVideoSource {
        samples: vec![video_sample(0), video_sample(333_333)],
        cursor: 0,
        fail: false,
    };
    let audio = FakeAudioSource {
        polls_to_return: vec![
            RecordingAudioPoll::Sample(audio_sample_at(0, 100_000)),
            RecordingAudioPoll::Pending,
            RecordingAudioPoll::Sample(audio_sample_at(100_000, 100_000)),
            RecordingAudioPoll::Sample(audio_sample_at(333_333, 100_000)),
            RecordingAudioPoll::Pending,
        ],
        cursor: 0,
        polls: 0,
    };
    let mut pump = RecordingMediaPump::new(video, audio, FakeSink::default(), Some(STEREO));

    let time = PauseTimeline::default();
    assert_eq!(time.pause(0), Ok(()));
    assert_eq!(
        pump.pump_once_with_timeline(&time),
        Ok(RecordingPumpProgress {
            video_samples: 0,
            audio_samples: 0,
        })
    );
    assert_eq!(time.resume(333_333), Ok(()));
    assert_eq!(
        pump.pump_once_with_timeline(&time),
        Ok(RecordingPumpProgress {
            video_samples: 1,
            audio_samples: 1,
        })
    );

    let (_video, audio, sink) = pump.into_parts();
    assert_eq!(audio.polls, 5);
    assert_eq!(sink.events, ["video-0", "audio"]);
    assert_eq!(sink.video_timestamps, [0]);
    assert_eq!(sink.audio_timestamps, [0]);
}

fn video_sample(timestamp_100ns: i64) -> OwnedBgraVideoSample {
    OwnedBgraVideoSample {
        width: 1,
        height: 1,
        stride: 4,
        bgra_bytes: vec![0, 0, 0, 0].into(),
        timestamp_100ns,
        duration_100ns: 333_333,
    }
}

fn audio_sample() -> OwnedPcmAudioSample {
    audio_sample_at(0, 100_000)
}

fn audio_sample_at(timestamp_100ns: i64, duration_100ns: i64) -> OwnedPcmAudioSample {
    OwnedPcmAudioSample {
        bytes: vec![0, 0, 0, 0],
        timestamp_100ns,
        duration_100ns,
    }
}

#[test]
fn common_pause_excludes_elapsed_time_instead_of_poll_count() -> Result<(), RecordingWorkerError> {
    let time = PauseTimeline::default();
    let mut pumps = [26, 25, 0].map(|discarded| {
        let mut samples = vec![video_sample(0)];
        for index in 1..=discarded {
            samples.push(video_sample(index * 333_333));
        }
        samples.push(video_sample(9_000_000));
        let video = FakeVideoSource {
            samples,
            cursor: 0,
            fail: false,
        };
        let audio = FakeAudioSource {
            polls_to_return: Vec::new(),
            cursor: 0,
            polls: 0,
        };
        (
            discarded,
            RecordingMediaPump::new(video, audio, FakeSink::default(), Some(STEREO)),
        )
    });
    for (_, pump) in &mut pumps {
        pump.pump_once_with_timeline(&time)?;
    }
    time.pause(333_333)?;
    for (count, pump) in &mut pumps {
        for _ in 0..*count {
            pump.pump_once_with_timeline(&time)?;
        }
    }
    // A real 835,309 us pause on the Windows fixture spans 25 or 26 frames at 30 fps.
    time.resume(333_333 + 8_353_090)?;
    for (_, mut pump) in pumps {
        pump.pump_once_with_timeline(&time)?;
        assert_eq!(pump.into_parts().2.video_timestamps, [0, 646_910]);
    }
    Ok(())
}

#[test]
fn queued_audio_uses_measured_pause_and_rejects_late_paused_packets()
-> Result<(), RecordingWorkerError> {
    let time = PauseTimeline::default();
    let video = FakeVideoSource {
        samples: vec![
            video_sample(0),
            video_sample(29_636_310),
            video_sample(30_761_750),
        ],
        cursor: 0,
        fail: false,
    };
    let audio = FakeAudioSource {
        polls_to_return: vec![
            RecordingAudioPoll::Sample(audio_sample_at(21_617_500, 200_000)),
            RecordingAudioPoll::Pending,
            RecordingAudioPoll::Sample(audio_sample_at(29_500_000, 100_000)),
            RecordingAudioPoll::Sample(audio_sample_at(30_617_500, 100_000)),
            RecordingAudioPoll::Drained,
        ],
        cursor: 0,
        polls: 0,
    };
    let mut pump = RecordingMediaPump::new(video, audio, FakeSink::default(), Some(STEREO));
    pump.pump_once_with_timeline(&time)?;
    time.pause(21_647_000)?;
    pump.pump_once_with_timeline(&time)?;
    time.resume(30_000_100)?;
    pump.pump_once_with_timeline(&time)?;
    let (_, _, sink) = pump.into_parts();
    assert_eq!(sink.audio_timestamps, [22_264_400]);
    Ok(())
}

#[test]
fn short_gap_after_resume_is_filled_without_replaying_paused_audio()
-> Result<(), RecordingWorkerError> {
    let time = PauseTimeline::default();
    let video = FakeVideoSource {
        samples: vec![
            video_sample(0),
            video_sample(1_000_000),
            video_sample(6_050_000),
        ],
        cursor: 0,
        fail: false,
    };
    let audio = FakeAudioSource {
        polls_to_return: vec![
            RecordingAudioPoll::Sample(audio_sample_at(0, 100_000)),
            RecordingAudioPoll::Pending,
            RecordingAudioPoll::Sample(audio_sample_at(1_000_000, 100_000)),
            RecordingAudioPoll::Pending,
            RecordingAudioPoll::Sample(audio_sample_at(5_845_625, 100_000)),
            RecordingAudioPoll::Drained,
        ],
        cursor: 0,
        polls: 0,
    };
    let mut pump = RecordingMediaPump::new(video, audio, FakeSink::default(), Some(STEREO));
    pump.pump_once_with_timeline(&time)?;
    time.pause(150_000)?;
    pump.pump_once_with_timeline(&time)?;
    time.resume(5_650_000)?;
    pump.pump_once_with_timeline(&time)?;
    let (_, _, sink) = pump.into_parts();
    assert_eq!(
        sink.audio_timestamps,
        [0, 100_000, 200_000, 300_000, 345_625]
    );
    Ok(())
}

#[test]
fn gap_padding_is_bounded_and_rounds_the_final_sample() -> Result<(), RecordingWorkerError> {
    let mono = PcmFormat {
        sample_rate_hz: 44_100,
        channels: 1,
    };
    let chunk = pcm_gap(3, i64::MAX, Some(mono))?.ok_or(RecordingWorkerError::AudioSource)?;
    assert_eq!(chunk.duration_100ns, 100_000);
    assert_eq!(chunk.bytes, vec![0; 441 * 2]);
    let tail = pcm_gap(300_000, 345_625, Some(STEREO))?.ok_or(RecordingWorkerError::AudioSource)?;
    assert_eq!(tail.bytes, vec![0; 219 * 4]);
    assert_eq!(tail.duration_100ns, 45_625);
    assert_eq!(pcm_gap(0, 100, Some(STEREO))?, None);
    assert!(pcm_gap(0, 1000, None).is_err());
    Ok(())
}
