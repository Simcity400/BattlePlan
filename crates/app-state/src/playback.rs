use playback_clock::{Clock, Extent, Sample};
use serde::{Deserialize, Serialize};

use crate::machine::{table, Event, Ignored, Kind, Machine, Nothing, Outcome, Token, Transition};

pub const SPEEDS: [f64; 8] = [0.25, 1.0, 4.0, 24.0, 60.0, 168.0, 720.0, 1440.0];
pub const SLOWEST: f64 = SPEEDS[0];
pub const FASTEST: f64 = SPEEDS[SPEEDS.len() - 1];
pub const DWELL_SECONDS: f64 = 0.15;
pub const OUTSIDE_BRANCH: &str = "This date is outside the selected history. Choose a date within its recording.";

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "SpeedForm", into = "SpeedForm")]
pub struct Speed(f64);

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(untagged)]
enum SpeedForm {
    Preset(u8),
    Custom {
        #[serde(deserialize_with = "read_rate")]
        hours_per_second: f64,
    },
}

fn read_rate<'de, D: serde::Deserializer<'de>>(input: D) -> Result<f64, D::Error> {
    serde_json::Number::deserialize(input)?.as_f64().ok_or_else(|| serde::de::Error::custom("Expected a finite playback speed"))
}

impl TryFrom<SpeedForm> for Speed {
    type Error = String;

    fn try_from(form: SpeedForm) -> Result<Self, String> {
        match form {
            SpeedForm::Preset(index) => Speed::try_from(index),
            SpeedForm::Custom { hours_per_second } => Speed::custom(hours_per_second),
        }
    }
}

impl From<Speed> for SpeedForm {
    fn from(speed: Speed) -> Self {
        match SPEEDS.iter().position(|&preset| preset == speed.0) {
            Some(index) => SpeedForm::Preset(index as u8),
            None => SpeedForm::Custom { hours_per_second: speed.0 },
        }
    }
}

impl TryFrom<u8> for Speed {
    type Error = String;

    fn try_from(index: u8) -> Result<Self, String> {
        Speed::at(usize::from(index)).ok_or_else(|| format!("There is no speed {index}; the speeds are 0 to {}.", SPEEDS.len() - 1))
    }
}

impl Speed {
    pub const DEFAULT: Speed = Speed(SPEEDS[1]);

    pub fn all() -> impl Iterator<Item = Speed> {
        SPEEDS.into_iter().map(Speed)
    }

    pub fn at(index: usize) -> Option<Speed> {
        SPEEDS.get(index).copied().map(Speed)
    }

    pub fn custom(hours_per_second: f64) -> Result<Speed, String> {
        if hours_per_second.is_finite() && (SLOWEST..=FASTEST).contains(&hours_per_second) {
            Ok(Speed(hours_per_second))
        } else {
            Err(format!("Choose a speed between {SLOWEST} and {FASTEST} game hours per second."))
        }
    }

    pub fn is_preset(self) -> bool {
        SPEEDS.contains(&self.0)
    }

    pub fn hours_per_second(self) -> f64 {
        self.0
    }

    pub fn label(self) -> String {
        let hours = self.0;
        let unit = |count: f64, name: &str| format!("{count} {name}{}/s", if count == 1.0 { "" } else { "s" });
        if hours >= 168.0 && hours % 168.0 == 0.0 {
            unit(hours / 168.0, "week")
        } else if hours >= 24.0 && hours % 24.0 == 0.0 {
            unit(hours / 24.0, "day")
        } else {
            format!("{} h/s", self.hours_figure())
        }
    }

    pub fn hours_figure(self) -> String {
        ((self.0 * 100.0).round() / 100.0).to_string()
    }

    fn of(clock: &Clock) -> Speed {
        Speed(clock.hours_per_second())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Still {
    Moving { seconds: f64 },
    Committed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Playback {
    Ready(Clock),
    Scrubbing { clock: Clock, at: f64, still: Still },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Step {
    HourBack,
    HourOn,
    DayBack,
    DayOn,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum PlaybackEvent {
    #[serde(skip)]
    Open { branch: u64, extent: Extent, at: i32 },
    #[serde(skip)]
    Follow { branch: u64, extent: Extent },
    #[serde(skip)]
    Extend { branch: u64, extent: Extent },
    #[serde(skip)]
    Close,
    Play,
    Pause,
    Toggle,
    Seek(i32),
    Step(Step),
    Speed(Speed),
    ScrubBegin(f64),
    ScrubMove(f64),
    ScrubEnd,
    Tick(f64),
}

impl Kind for PlaybackEvent {
    fn kind(&self) -> &'static str {
        match self {
            PlaybackEvent::Open { .. } => "open",
            PlaybackEvent::Follow { .. } => "follow",
            PlaybackEvent::Extend { .. } => "extend",
            PlaybackEvent::Close => "close",
            PlaybackEvent::Play => "play",
            PlaybackEvent::Pause => "pause",
            PlaybackEvent::Toggle => "toggle",
            PlaybackEvent::Seek(_) => "seek",
            PlaybackEvent::Step(_) => "step",
            PlaybackEvent::Speed(_) => "speed",
            PlaybackEvent::ScrubBegin(_) => "scrub-begin",
            PlaybackEvent::ScrubMove(_) => "scrub-move",
            PlaybackEvent::ScrubEnd => "scrub-end",
            PlaybackEvent::Tick(_) => "tick",
        }
    }
}

impl Event for PlaybackEvent {}

impl Default for Playback {
    fn default() -> Self {
        Playback::Ready(Clock::new(Speed::DEFAULT.hours_per_second()).expect("every listed speed plays"))
    }
}

impl Playback {
    pub fn sample(&self) -> Option<Sample> {
        match self {
            Playback::Ready(clock) => clock.sample(),
            Playback::Scrubbing { clock, at, .. } => clock.sample().map(|sample| Sample { position: *at, playing: false, ..sample }),
        }
    }

    pub fn extent(&self) -> Option<Extent> {
        self.clock().extent()
    }

    pub fn speed(&self) -> Speed {
        Speed::of(self.clock())
    }

    fn clock(&self) -> &Clock {
        match self {
            Playback::Ready(clock) | Playback::Scrubbing { clock, .. } => clock,
        }
    }

    fn clamp(&self, position: f64) -> Option<f64> {
        let extent = self.extent()?;
        position.is_finite().then(|| position.clamp(f64::from(extent.first), f64::from(extent.last)))
    }

    fn settle(&mut self, mut clock: Clock, hour: i32) -> Outcome<Nothing> {
        clock.pause();
        if clock.seek(f64::from(hour)).is_err() {
            return Outcome::refuse(OUTSIDE_BRANCH);
        }
        *self = Playback::Ready(clock);
        Outcome::none()
    }
}

impl Machine for Playback {
    type Event = PlaybackEvent;
    type Effect = Nothing;

    const TABLE: &'static [Transition] = table! {
        "closed", "open" => "paused";
        "paused", "open" => "paused";
        "playing", "open" => "paused";
        "scrubbing", "open" => "paused";
        "paused", "close" => "closed";
        "playing", "close" => "closed";
        "scrubbing", "close" => "closed";
        "paused", "play" => "playing";
        "playing", "pause" => "paused";
        "paused", "toggle" => "playing";
        "playing", "toggle" => "paused";
        "paused", "seek" => "paused";
        "playing", "seek" => "paused";
        "scrubbing", "seek" => "paused";
        "paused", "step" => "paused";
        "playing", "step" => "paused";
        "closed", "speed" => "closed";
        "paused", "speed" => "paused";
        "playing", "speed" => "playing";
        "scrubbing", "speed" => "scrubbing";
        "paused", "scrub-begin" => "scrubbing";
        "playing", "scrub-begin" => "scrubbing";
        "scrubbing", "scrub-move" => "scrubbing";
        "scrubbing", "scrub-end" => "paused";
        "playing", "tick" => "playing";
        "playing", "tick" => "paused";
        "scrubbing", "tick" => "scrubbing";
        "paused", "follow" => "paused";
        "playing", "follow" => "playing";
        "scrubbing", "follow" => "scrubbing";
        "paused", "extend" => "paused";
        "playing", "extend" => "playing";
        "scrubbing", "extend" => "scrubbing";
    };
    const RESTING: &'static [&'static str] = &["closed", "paused", "playing"];

    fn step(&mut self, event: PlaybackEvent) -> Outcome<Nothing> {
        let clock = *self.clock();
        let opened = clock.sample().is_some();
        let playing = clock.sample().is_some_and(|sample| sample.playing);
        match (*self, event) {
            (_, PlaybackEvent::Open { branch, extent, at }) => {
                let mut next = Clock::new(clock.hours_per_second()).expect("the clock's own speed plays");
                if let Err(refused) = next.open(branch, extent, f64::from(at)) {
                    return Outcome::Refused(crate::Refusal(refused.0));
                }
                *self = Playback::Ready(next);
                Outcome::none()
            }
            (_, PlaybackEvent::Follow { branch, extent }) if clock.sample().is_some_and(|sample| sample.branch == branch) => {
                let mut next = clock;
                let position = clock.sample().map_or(f64::from(extent.first), |sample| sample.position);
                if let Err(refused) = next.open(branch, extent, position) {
                    return Outcome::Refused(crate::Refusal(refused.0));
                }
                match self {
                    Playback::Ready(held) | Playback::Scrubbing { clock: held, .. } => *held = next,
                }
                Outcome::none()
            }
            (_, PlaybackEvent::Extend { branch, extent }) if clock.sample().is_some_and(|sample| sample.branch == branch) => {
                let mut next = clock;
                if let Err(refused) = next.extend(branch, extent) {
                    return Outcome::Refused(crate::Refusal(refused.0));
                }
                match self {
                    Playback::Ready(held) | Playback::Scrubbing { clock: held, .. } => *held = next,
                }
                Outcome::none()
            }
            (_, PlaybackEvent::Close) if opened => {
                *self = Playback::Ready(Clock::new(clock.hours_per_second()).expect("the clock's own speed plays"));
                Outcome::none()
            }
            (_, PlaybackEvent::Speed(speed)) => {
                if speed == self.speed() {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                let mut clock = clock;
                clock.set_speed(speed.hours_per_second()).expect("every listed speed plays");
                match self {
                    Playback::Ready(held) | Playback::Scrubbing { clock: held, .. } => *held = clock,
                }
                Outcome::none()
            }
            (Playback::Ready(mut clock), PlaybackEvent::Play | PlaybackEvent::Toggle) if opened && !playing => {
                clock.play();
                if !clock.sample().is_some_and(|sample| sample.playing) {
                    return Outcome::Ignored(Ignored::NotNow);
                }
                *self = Playback::Ready(clock);
                Outcome::none()
            }
            (Playback::Ready(mut clock), PlaybackEvent::Pause | PlaybackEvent::Toggle) if playing => {
                clock.pause();
                *self = Playback::Ready(clock);
                Outcome::none()
            }
            (_, PlaybackEvent::Seek(hour)) if opened => self.settle(clock, hour),
            (Playback::Ready(clock), PlaybackEvent::Step(step)) if opened => {
                let extent = clock.extent().expect("an opened clock has an extent");
                let hour = clock.sample().expect("an opened clock samples").hour();
                let by = match step {
                    Step::HourBack => -1,
                    Step::HourOn => 1,
                    Step::DayBack => -24,
                    Step::DayOn => 24,
                };
                self.settle(clock, hour.saturating_add(by).clamp(extent.first, extent.last))
            }
            (Playback::Ready(mut clock), PlaybackEvent::ScrubBegin(position)) if opened => {
                let Some(at) = self.clamp(position) else { return Outcome::Ignored(Ignored::NotNow) };
                clock.pause();
                *self = Playback::Scrubbing { clock, at, still: Still::Moving { seconds: 0.0 } };
                Outcome::none()
            }
            (Playback::Scrubbing { clock, at, .. }, PlaybackEvent::ScrubMove(position)) => {
                let Some(next) = self.clamp(position) else { return Outcome::Ignored(Ignored::NotNow) };
                if next == at {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                *self = Playback::Scrubbing { clock, at: next, still: Still::Moving { seconds: 0.0 } };
                Outcome::none()
            }
            (Playback::Scrubbing { clock, at, .. }, PlaybackEvent::ScrubEnd) => self.settle(clock, at.floor() as i32),
            (_, PlaybackEvent::Tick(seconds)) if !(seconds.is_finite() && seconds > 0.0) => Outcome::Ignored(Ignored::NotNow),
            (Playback::Ready(mut clock), PlaybackEvent::Tick(seconds)) if playing => {
                clock.advance(seconds);
                *self = Playback::Ready(clock);
                Outcome::none()
            }
            (Playback::Scrubbing { mut clock, at, still: Still::Moving { seconds: still } }, PlaybackEvent::Tick(seconds)) => {
                let still = still + seconds;
                let next = if still < DWELL_SECONDS {
                    Still::Moving { seconds: still }
                } else {
                    clock.seek(at.floor()).expect("a scrub stays inside its branch");
                    Still::Committed
                };
                *self = Playback::Scrubbing { clock, at, still: next };
                Outcome::none()
            }
            (Playback::Scrubbing { still: Still::Committed, .. } | Playback::Ready(_), PlaybackEvent::Tick(_)) => Outcome::Ignored(Ignored::Unchanged),
            (Playback::Ready(_), PlaybackEvent::Pause) => Outcome::Ignored(Ignored::Unchanged),
            _ => Outcome::Ignored(Ignored::NotNow),
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            Playback::Scrubbing { .. } => "scrubbing",
            Playback::Ready(clock) => match clock.sample() {
                None => "closed",
                Some(sample) if sample.playing => "playing",
                Some(_) => "paused",
            },
        }
    }

    fn awaiting(&self) -> Vec<Token> {
        Vec::new()
    }
}
