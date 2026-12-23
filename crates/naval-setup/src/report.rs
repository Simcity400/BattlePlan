use crate::catalogue::Role;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Cause {
    HeavyGuns,
    LightGuns,
    Torpedoes,
    DepthCharges,
    Aircraft,
    Damage,
}

impl Cause {
    pub const ALL: [Self; 6] =
        [Self::HeavyGuns, Self::LightGuns, Self::Torpedoes, Self::DepthCharges, Self::Aircraft, Self::Damage];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Origin {
    Research,
    GrandDoctrine,
    Subdoctrine,
    Spirit,
    AdmiralSkill,
    AdmiralTrait,
    Headquarters,
    Medal,
    Terrain,
    Weather,
    Mines,
    Experience,
    Pride,
    Edited,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Term {
    pub key: String,
    pub value: i64,
    pub sources: Vec<(Origin, String, i64)>,
    #[serde(default)]
    pub edited: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatLine {
    pub key: String,
    pub value: i64,
    pub designed: i64,
    #[serde(default)]
    pub edited: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClassReport {
    pub nation: usize,
    pub design: usize,
    pub name: String,
    pub sprite: String,
    #[serde(skip)]
    pub rank: [i32; 2],
    pub role: Role,
    pub count: u32,
    pub cost: f64,
    pub mean_sunk: f64,
    pub dealt: [f64; 6],
    pub received: [f64; 6],
    pub stats: Vec<StatLine>,
    pub terms: Vec<Term>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SideReport {
    pub cost: f64,
    pub mean_lost: f64,
    pub lost_range: [f64; 2],
    pub mean_planes_lost: f64,
    pub mean_sunk: f64,
    pub mean_convoys_sunk: f64,
    pub classes: Vec<ClassReport>,
    pub dealt: [f64; 6],
    pub command: Vec<Term>,
    pub positioning: Vec<(String, f64)>,
    pub least_screening: f64,
    pub first_positioning: f64,
    pub wings: Vec<WingReport>,
    pub convoy: String,
    #[serde(skip)]
    pub roll: Roll,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Roll {
    pub ships: Vec<Vessel>,
    pub squadrons: Vec<Kite>,
    pub flights: Vec<Vec<usize>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Vessel {
    pub name: String,
    pub hull: String,
    pub unit: String,
    pub nation: usize,
    pub force: Option<usize>,
    pub class: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kite {
    pub line: usize,
    pub name: String,
    pub unit: String,
    pub nation: usize,
    pub category: u64,
    pub from: Option<usize>,
    pub carried: bool,
    pub fighter: bool,
    pub planes: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Watch {
    pub commander: Option<usize>,
    pub level: i32,
    pub command: Vec<(&'static str, i64)>,
    pub leads: Vec<Vec<(&'static str, i64)>>,
    pub ships: Vec<Sighting>,
    pub wings: Vec<Aloft>,
    pub history: [[i64; 6]; 6],
    pub by_unit: Vec<(String, i64)>,
    pub enemy_health: i64,
    pub census: [u32; 5],
    pub cover: [i64; 2],
    pub position: [i64; 9],
    pub room: [i64; 2],
    pub darkness: i64,
    pub settled: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sighting {
    pub standing: Option<Standing>,
    pub hidden: bool,
    pub strength: i64,
    pub organisation: i64,
    pub arrives: i32,
    pub escape: i64,
    pub escapes: [i64; 5],
    pub criticals: u32,
    pub received: [i64; 5],
    pub sunk_by: Option<usize>,
    pub shot_down: Vec<(usize, i32)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Aloft {
    pub aloft: bool,
    pub joined: Option<i32>,
    pub now: i32,
    pub lost: i32,
    pub kills: Vec<(usize, i32)>,
    pub hits: Vec<(usize, i64, bool)>,
    pub sortie: [i64; 8],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WingReport {
    pub name: String,
    pub nation: usize,
    pub icons: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Standing {
    Arriving,
    Waiting,
    Engaged,
    Escaping,
    Escaped,
    Sunk,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Token {
    pub class: Option<usize>,
    pub count: u32,
    pub standing: Standing,
    pub hidden: bool,
    pub damaged: bool,
    pub pride: bool,
    pub strength: f64,
    pub organisation: f64,
    pub escape: f64,
    #[serde(skip)]
    pub ships: Vec<usize>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Flying {
    pub now: u32,
    pub full: u32,
    pub grounded: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SideHour {
    pub positioning: f64,
    pub screening: f64,
    pub rear_screening: f64,
    pub firepower: Firepower,
    pub planes: Vec<Flying>,
    pub crowded: bool,
    pub skills: [i32; 4],
    #[serde(skip)]
    pub watch: std::sync::Arc<Watch>,
    pub tokens: Vec<Token>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Firepower {
    pub light_guns: f64,
    pub heavy_guns: f64,
    pub torpedoes: f64,
    pub depth_charges: f64,
    pub anti_air: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hour {
    pub hour: i32,
    pub clock: u8,
    pub night: bool,
    pub balance: f64,
    pub sides: [SideHour; 2],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sinking {
    pub hour: i32,
    pub side: u8,
    pub ship: String,
    pub class: Option<usize>,
    pub cause: Cause,
    pub by: Option<String>,
    #[serde(default)]
    pub rescued: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Reason {
    MainWeapon { side: u8, cause: Cause, share: i64 },
    ThinScreens { side: u8, least: i64 },
    Positioning { better: u8, share: [i64; 2], part: String },
    CannotPierce { side: u8, piercing: i64, armour: i64 },
    HeaviestLoss { side: u8, class: usize, sunk: i64, of: u32 },
    PlanesLost { side: u8, planes: i64 },
    GotAway { side: u8, share: i64 },
    Declined { side: u8, share: i64 },
}

impl Reason {
    pub const fn side(&self) -> u8 {
        match self {
            Self::MainWeapon { side, .. } | Self::ThinScreens { side, .. } | Self::CannotPierce { side, .. } | Self::HeaviestLoss { side, .. } | Self::PlanesLost { side, .. } | Self::GotAway { side, .. } | Self::Declined { side, .. } => *side,
            Self::Positioning { better, .. } => *better,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Meeting {
    pub met: f64,
    pub mean_hours: f64,
    pub attacked: [f64; 2],
    pub declined: [f64; 2],
    pub spotting: [Vec<(String, f64)>; 2],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Setting {
    pub section: String,
    pub key: String,
    pub values: Vec<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub battles: u32,
    pub wins: [f64; 2],
    pub draws: f64,
    pub margin: f64,
    pub mean_hours: f64,
    pub meeting: Option<Meeting>,
    pub losses: Vec<[f32; 2]>,
    pub sides: [SideReport; 2],
    pub hours: Vec<Hour>,
    pub sinkings: Vec<Sinking>,
    pub reasons: Vec<Reason>,
    pub settings: Vec<Setting>,
    pub problems: Vec<String>,
    pub finished: bool,
}

impl Report {
    pub fn trade(&self, side: usize) -> Option<f64> {
        let (own, enemy) = (self.sides[side].mean_lost, self.sides[1 - side].mean_lost);
        (own > 0.0).then(|| enemy / own)
    }
}
