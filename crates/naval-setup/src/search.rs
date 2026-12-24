use crate::setup::{Setup, Side};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Goal {
    #[default]
    Trade,
    WinChance,
    FewestLosses,
    CapitalsSunk,
    ConvoysSunk,
    CheapestWin,
}

impl Goal {
    pub const ALL: [Self; 6] =
        [Self::Trade, Self::WinChance, Self::FewestLosses, Self::CapitalsSunk, Self::ConvoysSunk, Self::CheapestWin];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Free {
    pub numbers: bool,
    pub designs: bool,
    pub orders: bool,
    pub doctrine: bool,
    pub research: bool,
    pub admiral: bool,
    pub spirits: bool,
}

impl Default for Free {
    fn default() -> Self {
        Self { numbers: true, designs: true, orders: true, doctrine: false, research: false, admiral: false, spirits: false }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    pub production: i64,
    pub year: i32,
    pub navy_experience: i64,
    pub rewards: u8,
    pub admiral_level: i32,
}

pub(crate) const USUAL_EXPERIENCE: i64 = 100 * crate::SCALE;

impl Limits {
    pub fn usual(setup: &Setup, side: u8, production: i64) -> Self {
        let held = &setup.sides[usize::from(side.min(1))];
        let tracks = held.nations.iter().flat_map(|nation| nation.doctrine.tracks.values());
        Self {
            production,
            year: setup.conditions.year,
            navy_experience: USUAL_EXPERIENCE,
            rewards: tracks.map(|track| track.rewards).max().unwrap_or(0),
            admiral_level: held.commanders().into_iter().map(|admiral| admiral.level).max().unwrap_or(0).max(1),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub setup: Setup,
    pub side: u8,
    pub goal: Goal,
    pub free: Free,
    pub limits: Limits,
    #[serde(default)]
    pub enemies: Vec<(String, Side)>,
    #[serde(default)]
    pub admirals: Vec<crate::setup::Commander>,
    pub fleets: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Score {
    pub cost: f64,
    pub lost: f64,
    pub enemy_lost: f64,
    pub win: f64,
    pub capitals_sunk: f64,
    pub convoys_sunk: f64,
}

impl Score {
    pub fn trade(&self) -> Option<f64> {
        (self.lost > 0.0).then(|| self.enemy_lost / self.lost)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub what: String,
    pub before: String,
    pub after: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub side: Side,
    pub score: Score,
    pub against: Vec<(String, Score)>,
    pub changes: Vec<Change>,
    pub experience: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Point {
    pub lost: f64,
    pub enemy_lost: f64,
    pub win: f64,
    pub best: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub tried: u32,
    pub planned: u32,
    pub battles: u64,
    pub yours: Option<Score>,
    pub points: Vec<Point>,
    pub best: Vec<Found>,
    pub done: bool,
    pub problems: Vec<String>,
}
