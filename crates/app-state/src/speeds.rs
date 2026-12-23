use serde::{Deserialize, Serialize};

use crate::playback::{Speed, FASTEST, SLOWEST};

pub const LEVELS: usize = 5;
pub(crate) const PAGE_LEVELS: [f64; LEVELS] = [24.0, 60.0, 168.0, 720.0, 1440.0];
pub const GAME_SPEEDS: (&str, &str) = ("NGame", "GAME_SPEED_SECONDS");
pub const NO_LEVELS: &str = "This recording doesn’t carry the game’s speed levels, so the map plays at page speeds.";
pub(crate) const NOT_FIVE: &str = "NDefines.NGame.GAME_SPEED_SECONDS must hold exactly five non-negative numbers";
pub const NOT_READ: &str = "The recording's speed levels are not read yet";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Surface {
    Map,
    Pages,
}

impl Surface {
    pub const fn speed_name(self) -> &'static str {
        match self {
            Surface::Map => "Map Speed",
            Surface::Pages => "Page Speed",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    Exact,
    Unbound,
    TooFast,
    TooSlow,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level {
    pub speed: Speed,
    pub fit: Fit,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum MapLevels {
    #[default]
    Unread,
    Read([f64; LEVELS]),
    Missing(String),
}

impl Eq for MapLevels {}

impl MapLevels {
    pub fn from_define(read: Result<Vec<f64>, String>) -> MapLevels {
        match read {
            Err(why) => MapLevels::Missing(why),
            Ok(seconds) => match <[f64; LEVELS]>::try_from(seconds.as_slice()) {
                Ok(five) if five.iter().all(|&value| value.is_finite() && value >= 0.0) => MapLevels::Read(five),
                _ => MapLevels::Missing(NOT_FIVE.to_owned()),
            },
        }
    }

    pub fn missing(&self) -> Option<&str> {
        match self {
            MapLevels::Read(_) => None,
            MapLevels::Unread => Some(NOT_READ),
            MapLevels::Missing(why) => Some(why),
        }
    }
}

pub(crate) fn map_level(seconds: f64) -> Level {
    let at = |hours: f64, fit| Level { speed: Speed::custom(hours).unwrap_or(Speed::DEFAULT), fit };
    if seconds <= 0.0 {
        return at(FASTEST, Fit::Unbound);
    }
    match 1.0 / seconds {
        rate if rate > FASTEST => at(FASTEST, Fit::TooFast),
        rate if rate < SLOWEST => at(SLOWEST, Fit::TooSlow),
        rate => at(rate, Fit::Exact),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Scale {
    Pages,
    Map([Level; LEVELS]),
    MapWithoutLevels(String),
}

impl Scale {
    pub fn of(surface: Surface, levels: &MapLevels) -> Scale {
        match (surface, levels) {
            (Surface::Pages, _) => Scale::Pages,
            (Surface::Map, MapLevels::Read(seconds)) => Scale::Map(seconds.map(map_level)),
            (Surface::Map, other) => Scale::MapWithoutLevels(other.missing().unwrap_or(NOT_READ).to_owned()),
        }
    }

    pub fn levels(&self) -> [Level; LEVELS] {
        match self {
            Scale::Map(levels) => *levels,
            Scale::Pages | Scale::MapWithoutLevels(_) => PAGE_LEVELS.map(|hours| Level { speed: Speed::custom(hours).unwrap_or(Speed::DEFAULT), fit: Fit::Exact }),
        }
    }

    pub fn surface(&self) -> Surface {
        match self {
            Scale::Pages => Surface::Pages,
            Scale::Map(_) | Scale::MapWithoutLevels(_) => Surface::Map,
        }
    }

    pub fn missing(&self) -> Option<&str> {
        match self {
            Scale::MapWithoutLevels(why) => Some(why),
            _ => None,
        }
    }

    pub fn speed(&self, chosen: Chosen) -> Speed {
        match chosen {
            Chosen::Level(n) => self.levels()[usize::from(n.clamp(1, LEVELS as u8) - 1)].speed,
            Chosen::Speed(speed) => speed,
        }
    }

    pub fn level_of(&self, chosen: Chosen) -> Option<u8> {
        match chosen {
            Chosen::Level(n) => Some(n),
            Chosen::Speed(_) => None,
        }
    }

    pub fn choose(&self, speed: Speed) -> Chosen {
        match self.levels().iter().position(|level| level.speed == speed) {
            Some(at) => Chosen::Level(at as u8 + 1),
            None => Chosen::Speed(speed),
        }
    }

    pub fn stepped(&self, chosen: Chosen, up: bool) -> Option<Chosen> {
        let levels = self.levels();
        let next = match chosen {
            Chosen::Level(n) if up => (usize::from(n) < LEVELS).then_some(n + 1),
            Chosen::Level(n) => (n > 1).then(|| n - 1),
            Chosen::Speed(speed) if up => levels.iter().position(|level| level.speed.hours_per_second() > speed.hours_per_second()).map(|at| at as u8 + 1),
            Chosen::Speed(speed) => levels.iter().rposition(|level| level.speed.hours_per_second() < speed.hours_per_second()).map(|at| at as u8 + 1),
        };
        next.map(Chosen::Level)
    }

    pub fn hover(&self, n: u8) -> String {
        let level = self.levels()[usize::from(n.clamp(1, LEVELS as u8) - 1)];
        match (self, level.fit) {
            (Scale::MapWithoutLevels(_), _) => NO_LEVELS.to_owned(),
            (Scale::Pages, _) | (Scale::Map(_), Fit::Exact) => format!("{} {n} · {}", self.surface().speed_name(), level.speed.label()),
            (Scale::Map(_), Fit::Unbound | Fit::TooFast) => format!("{} {n} · Capped At {}", self.surface().speed_name(), level.speed.label()),
            (Scale::Map(_), Fit::TooSlow) => format!("{} {n} · Raised To {}", self.surface().speed_name(), level.speed.label()),
        }
    }

    pub fn spoken(&self, chosen: Chosen) -> String {
        let speed = self.speed(chosen).label();
        match self.level_of(chosen) {
            Some(n) => format!("{} {n}, {speed}", self.surface().speed_name()),
            None => speed,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Chosen {
    Level(u8),
    Speed(Speed),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SurfaceSpeeds {
    pub map: Chosen,
    pub pages: Chosen,
}

impl Default for SurfaceSpeeds {
    fn default() -> Self {
        SurfaceSpeeds { map: Chosen::Level(3), pages: Chosen::Level(1) }
    }
}

impl SurfaceSpeeds {
    pub fn of(&self, surface: Surface) -> Chosen {
        match surface {
            Surface::Map => self.map,
            Surface::Pages => self.pages,
        }
    }

    pub fn set(&mut self, surface: Surface, chosen: Chosen) {
        match surface {
            Surface::Map => self.map = chosen,
            Surface::Pages => self.pages = chosen,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpeedEvent {
    Level(u8),
    Up,
    Down,
}
