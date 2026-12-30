//! Iris B2 transitions use wall time. The badge always uses confirmed active recording time.

use std::time::Duration;

use super::state::TrayIconVariant;

const START: [u64; 9] = [0, 66, 132, 198, 273, 337, 411, 474, 540];
const START_BADGE_MS: u64 = 670;
const SPLIT_MS: u64 = 58;
const STOP_MS: u64 = 55;
const STOP_PAUSED: [usize; 9] = [13, 14, 15, 16, 4, 3, 2, 1, 0];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Badge {
    Clock(u64),
    Minutes(u64),
    Hours(u64),
}

type Glyphs = [Option<(usize, u64)>; 3];

impl Badge {
    const fn new(seconds: u64) -> Self {
        match seconds {
            0..600 => Self::Clock(seconds),
            600..3600 => Self::Minutes(seconds / 60),
            3600..360_000 => Self::Hours(seconds / 3600),
            _ => Self::Hours(99),
        }
    }

    pub(super) const fn tiles(self) -> (usize, Glyphs) {
        match self {
            Self::Clock(s) => (
                0,
                [
                    Some((0, s / 60)),
                    Some((1, (s % 60) / 10)),
                    Some((2, s % 10)),
                ],
            ),
            Self::Minutes(m) => (1, [Some((3, m / 10)), Some((4, m % 10)), None]),
            Self::Hours(h) => (2, [Some((5, h / 10)), Some((6, h % 10)), None]),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Frame {
    pub(super) tile: usize,
    pub(super) badge: Option<Badge>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Transition {
    Start,
    Pause,
    Resume,
    Stop(usize),
    StopPaused,
}

#[derive(Debug, Default)]
pub(crate) struct Motion {
    transition: Option<(Transition, Duration)>,
    last_tile: usize,
}

impl Motion {
    pub(crate) fn change(
        &mut self,
        from: TrayIconVariant,
        to: TrayIconVariant,
        now: Duration,
        animate: bool,
    ) {
        use TrayIconVariant::{Normal, Paused, Recording};
        let transition = match (from, to) {
            (Normal | Recording, Recording) => Transition::Start,
            (_, Paused) => Transition::Pause,
            (Paused, Recording) => Transition::Resume,
            (Paused, Normal) => Transition::StopPaused,
            (_, Normal) => Transition::Stop(self.last_tile.min(9)),
        };
        self.transition = animate.then_some((transition, now));
    }

    pub(crate) fn sample(
        &mut self,
        now: Duration,
        variant: TrayIconVariant,
        seconds: u64,
    ) -> Frame {
        let steady = match variant {
            TrayIconVariant::Normal => Frame::default(),
            TrayIconVariant::Recording => Frame {
                tile: 9,
                badge: Some(Badge::new(seconds)),
            },
            TrayIconVariant::Paused => Frame {
                tile: 13,
                badge: Some(Badge::new(seconds)),
            },
        };
        let current = self.transition.and_then(|(kind, since)| {
            let ms = u64::try_from(now.saturating_sub(since).as_millis()).ok()?;
            kind.frame(ms, steady.badge)
        });
        if current.is_none() {
            self.transition = None;
        }
        let result = current.unwrap_or(steady);
        self.last_tile = result.tile;
        result
    }
}

impl Transition {
    fn frame(self, ms: u64, badge: Option<Badge>) -> Option<Frame> {
        let tile = match self {
            Self::Start if ms < START_BADGE_MS => {
                let tile = START.partition_point(|at| *at <= ms);
                return Some(Frame { tile, badge: None });
            }
            Self::Start => return None,
            Self::Pause | Self::Resume if ms >= 3 * SPLIT_MS => return None,
            Self::Pause => 10 + usize::try_from(ms / SPLIT_MS).ok()?,
            Self::Resume => 12 - usize::try_from(ms / SPLIT_MS).ok()?,
            Self::Stop(first) => first.checked_sub(usize::try_from(ms / STOP_MS).ok()?)?,
            Self::StopPaused => *STOP_PAUSED.get(usize::try_from(ms / STOP_MS).ok()?)?,
        };
        Some(Frame { tile, badge })
    }
}

pub(crate) fn timed_tooltip(base: &str, seconds: Option<u64>) -> String {
    match seconds {
        Some(s) => format!("{base} · {}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60),
        None => base.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use TrayIconVariant::{Normal, Paused, Recording};

    #[test]
    fn confirmed_start_runs_once_and_a_short_recording_reverses_the_current_tile() {
        let mut motion = Motion::default();
        motion.change(Normal, Recording, Duration::ZERO, true);
        for (ms, tile) in [
            (0, 1),
            (65, 1),
            (66, 2),
            (132, 3),
            (198, 4),
            (273, 5),
            (337, 6),
            (411, 7),
            (474, 8),
            (540, 9),
            (669, 9),
        ] {
            assert_eq!(
                motion.sample(Duration::from_millis(ms), Recording, 0),
                Frame { tile, badge: None }
            );
        }
        assert_eq!(
            motion
                .sample(Duration::from_millis(670), Recording, 0)
                .badge,
            Some(Badge::Clock(0))
        );
        motion.change(Recording, Normal, Duration::from_secs(1), true);
        for step in 0_usize..=9 {
            let at = Duration::from_millis(1000 + u64::try_from(step).unwrap_or_default() * 55);
            assert_eq!(
                motion.sample(at, Normal, 0),
                Frame {
                    tile: 9 - step,
                    badge: None
                }
            );
        }
        motion.change(Normal, Recording, Duration::from_secs(2), true);
        assert_eq!(
            motion
                .sample(Duration::from_millis(2140), Recording, 0)
                .tile,
            3
        );
        motion.change(Recording, Normal, Duration::from_millis(2240), true);
        for (ms, tile) in [(2240, 3), (2295, 2), (2350, 1), (2405, 0)] {
            assert_eq!(
                motion.sample(Duration::from_millis(ms), Normal, 0),
                Frame { tile, badge: None }
            );
        }
    }

    #[test]
    fn pause_resume_and_stop_keep_the_timer_and_avoid_a_red_flash() {
        let mut motion = Motion::default();
        for (start, from, to, tiles) in [
            (0, Recording, Paused, [10, 11, 12, 13]),
            (500, Paused, Recording, [12, 11, 10, 9]),
        ] {
            motion.change(from, to, Duration::from_millis(start), true);
            for (at, tile) in [0, 58, 116, 174].into_iter().zip(tiles) {
                let frame = motion.sample(Duration::from_millis(start + at), to, 83);
                assert_eq!(
                    frame,
                    Frame {
                        tile,
                        badge: Some(Badge::Clock(83))
                    }
                );
            }
        }
        motion.change(Recording, Paused, Duration::from_secs(1), true);
        assert_eq!(motion.sample(Duration::from_secs(2), Paused, 84).tile, 13);
        motion.change(Paused, Normal, Duration::from_secs(3), true);
        for (step, tile) in (0..=8).zip([13, 14, 15, 16, 4, 3, 2, 1, 0]) {
            assert_eq!(
                motion.sample(Duration::from_millis(3000 + step * 55), Normal, 84),
                Frame { tile, badge: None }
            );
        }
    }

    #[test]
    fn reduced_motion_and_clock_boundaries_use_the_confirmed_time_only() {
        let mut motion = Motion::default();
        motion.change(Normal, Recording, Duration::ZERO, false);
        for (s, badge) in [
            (599, Badge::Clock(599)),
            (600, Badge::Minutes(10)),
            (3599, Badge::Minutes(59)),
            (3600, Badge::Hours(1)),
            (359_999, Badge::Hours(99)),
            (360_001, Badge::Hours(99)),
        ] {
            assert_eq!(
                motion.sample(Duration::ZERO, Recording, s),
                Frame {
                    tile: 9,
                    badge: Some(badge)
                }
            );
        }
        assert_eq!(
            timed_tooltip("Sniptale", Some(360_001)),
            "Sniptale · 100:00:01"
        );
        assert_eq!(timed_tooltip("Sniptale", None), "Sniptale");
        motion.change(Recording, Paused, Duration::ZERO, false);
        assert_eq!(
            motion.sample(Duration::from_secs(5), Paused, 83),
            motion.sample(Duration::from_mins(15), Paused, 83)
        );
        motion.change(Paused, Normal, Duration::from_secs(901), false);
        assert_eq!(
            motion.sample(Duration::from_secs(901), Normal, 0),
            Frame::default()
        );
    }
}
