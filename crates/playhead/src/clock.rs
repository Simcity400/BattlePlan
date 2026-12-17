
use replay_data::Hour;
use std::time::{Duration, Instant};

pub const FRAME_RATES: std::ops::RangeInclusive<f64> = 1.0..=1000.0;

pub fn frame_period(rate: f64) -> Option<Duration> {
    FRAME_RATES.contains(&rate).then_some(rate).and_then(|rate| Duration::try_from_secs_f64(1.0 / rate).ok())
}



#[derive(Clone, Copy, Debug)]
pub struct Clock {
    position: f64,
    page_anchored: bool,
    since: Option<Instant>,
    speed: f64,
    playing: bool,
    held: Option<(u64, Hour)>,
    asked: Option<Instant>,
    first: Hour,
    last: Hour,
}

impl Clock {
    pub fn new(first: Hour, last: Hour, speed: f64) -> Self {
        Self { position: f64::from(first), page_anchored: false, since: Some(Instant::now()), speed, playing: false, held: None, asked: None, first, last }
    }

    pub fn head(&self, now: Instant) -> Hour {
        let position = self.position(now);
        let hour = if self.page_anchored { position.floor() as Hour } else { position as Hour };
        hour.clamp(self.first, self.last)
    }

    pub fn position(&self, now: Instant) -> f64 {
        if let Some((_, hour)) = self.held { return f64::from(hour); }
        let position = match self.since {
            Some(since) if self.playing => self.position + now.saturating_duration_since(since).as_secs_f64() * self.speed,
            _ => self.position,
        };
        position.clamp(f64::from(self.first), f64::from(self.last))
    }

    pub fn speed(&self) -> f64 {
        self.speed
    }

    pub fn playing(&self) -> bool {
        self.playing
    }

    pub fn held(&self) -> Option<u64> {
        self.held.map(|(epoch, _)| epoch)
    }

    pub fn held_hour(&self) -> Option<Hour> {
        self.held.map(|(_, hour)| hour)
    }

    pub fn frame(&mut self, now: Instant) -> Hour {
        if self.held.is_some() {
            self.asked = Some(now);
        }
        self.head(now)
    }

    pub fn seek(&mut self, hour: Hour, epoch: u64) {
        let hour = hour.clamp(self.first, self.last);
        self.position = f64::from(hour);
        self.page_anchored = false;
        self.since = None;
        self.held = Some((epoch, hour));
        self.asked = None;
    }

    pub fn place(&mut self, hour: Hour, now: Instant) {
        self.position = f64::from(hour.clamp(self.first, self.last));
        self.page_anchored = false;
        if self.since.is_some() {
            self.since = Some(now);
        }
    }

    pub fn play(&mut self, speed: f64, now: Instant) {
        self.settle(now);
        self.speed = speed;
        self.playing = true;
    }

    pub fn pause(&mut self, now: Instant) {
        self.settle(now);
        self.playing = false;
    }

    pub fn anchor(&mut self, position: f64, playing: bool, speed: f64, at: Instant) {
        self.position = position;
        self.page_anchored = true;
        self.since = Some(at);
        self.playing = playing;
        self.speed = speed;
    }

    pub fn shown(&mut self, epoch: u64, now: Instant) {
        if self.held() == Some(epoch) {
            self.held = None;
            self.since.get_or_insert(self.asked.take().filter(|asked| *asked <= now).unwrap_or(now));
        }
    }

    fn settle(&mut self, now: Instant) {
        if self.since.is_some() {
            self.position = f64::from(self.head(now));
            self.since = Some(now);
        }
    }
}
