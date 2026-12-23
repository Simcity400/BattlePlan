
use std::time::{Duration, Instant};

pub(crate) const PUBLICATIONS: f64 = 30.0;

pub fn rate() -> f64 {
    held(super::display_refresh::fastest())
}

pub fn interval() -> Duration {
    Duration::from_secs_f64(1.0 / rate())
}

fn held(refresh: f64) -> f64 {
    PUBLICATIONS.min(refresh)
}

#[derive(Clone, Copy, Debug)]
pub struct Pace {
    due: Instant,
}

impl Pace {
    pub fn new(now: Instant) -> Self {
        Self { due: now }
    }

    pub fn late(&self, now: Instant) -> Option<Duration> {
        (now >= self.due).then(|| now.duration_since(self.due))
    }

    pub fn take(&mut self, now: Instant, interval: Duration) {
        self.due = if now.saturating_duration_since(self.due) < interval { self.due + interval } else { now };
    }

    pub fn until(&self, now: Instant) -> Duration {
        self.due.saturating_duration_since(now)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Reach {
    held: Duration,
}

impl Reach {
    pub fn took(&mut self, took: Duration, interval: Duration) {
        self.held = ((self.held * 7 + took) / 8).min(interval);
    }

    pub fn ahead(self, interval: Duration) -> Duration {
        self.held + interval
    }
}
