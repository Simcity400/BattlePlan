
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

static LIMIT: AtomicU64 = AtomicU64::new(0);

pub fn limit_to(hz: Option<f64>) {
    LIMIT.store(held(hz).map_or(0, f64::to_bits), Ordering::Release);
}

pub fn limit() -> Option<f64> {
    let held = LIMIT.load(Ordering::Acquire);
    (held != 0).then(|| f64::from_bits(held))
}

fn held(hz: Option<f64>) -> Option<f64> {
    hz.filter(|hz| dashboard_core::protocol::MAP_FRAME_LIMIT_RANGE.contains(hz))
}

fn interval() -> Option<Duration> {
    limit().map(|hz| Duration::from_secs_f64(1.0 / hz))
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Grid {
    due: Option<Instant>,
}

impl Grid {
    pub fn until(&self, now: Instant) -> Duration {
        match (limit(), self.due) {
            (Some(_), Some(due)) => due.saturating_duration_since(now),
            _ => Duration::ZERO,
        }
    }

    pub fn take(&mut self, now: Instant) {
        self.due = interval().map(|interval| stepped(self.due, now, interval));
    }
}

fn stepped(due: Option<Instant>, now: Instant, interval: Duration) -> Instant {
    match due {
        Some(due) if now.saturating_duration_since(due) < interval => due + interval,
        _ => now + interval,
    }
}
