use super::Playhead;
use std::{
    fmt,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Mode {
    Nominal(f64),
    Wall(f64),
}
impl Mode {
    pub(super) fn parse(text: &str) -> Option<Self> {
        if let Some(speed) = text.strip_prefix("playwall:") {
            let speed = speed.parse::<f64>().ok()?;
            return (speed.is_finite() && speed > 0.0).then_some(Self::Wall(speed));
        }
        text.strip_prefix("play:")?.parse().ok().map(Self::Nominal)
    }
    pub(super) fn speed(self) -> f64 {
        match self {
            Self::Nominal(speed) | Self::Wall(speed) => speed,
        }
    }
    fn wall(self) -> bool {
        matches!(self, Self::Wall(_))
    }
}

#[derive(Default)]
pub(super) struct Clock {
    mode: Option<Mode>,
    start: Option<Instant>,
    last: Option<Instant>,
    elapsed: Duration,
}

pub(super) struct Sample {
    pub(super) now: Instant,
    pub(super) seconds: f64,
}
impl Clock {
    pub(super) fn configure(&mut self, mode: Option<Mode>, active: bool) {
        let mode = mode.filter(|_| active);
        if mode != self.mode {
            *self = Self {
                mode,
                ..Self::default()
            };
        }
    }
    pub(super) fn wall_active(&self) -> bool {
        self.mode.is_some_and(Mode::wall)
    }
    pub(super) fn sample(&mut self, now: impl FnOnce() -> Instant) -> Option<Sample> {
        self.mode?;
        let now = now();
        let start = *self.start.get_or_insert(now);
        let seconds = self
            .last
            .map_or(0.0, |last| now.duration_since(last).as_secs_f64());
        self.last = Some(now);
        self.elapsed = now.duration_since(start);
        Some(Sample { now, seconds })
    }
    pub(super) fn stamp(&self, head: Option<Playhead>, active: bool) -> Stamp {
        Stamp(
            self.mode
                .zip(head)
                .filter(|_| self.last.is_some())
                .map(|(mode, head)| (mode, head, self.elapsed, active)),
        )
    }
}

pub(super) struct Stamp(Option<(Mode, Playhead, Duration, bool)>);
impl fmt::Display for Stamp {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some((mode, head, elapsed, active)) = self.0 {
            write!(
                out,
                "playback_mode={} playhead_branch={} playhead_hour={} playhead_fraction={:.17} playback_ns={} playback_speed={} playback_active={}",
                if mode.wall() { "wall" } else { "nominal" },
                head.branch,
                head.hour,
                head.fraction,
                elapsed.as_nanos(),
                mode.speed(),
                u8::from(active)
            )?;
        }
        Ok(())
    }
}
