use crate::SCALE;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Design {
    pub name: String,
    pub hull: String,
    #[serde(default)]
    pub modules: BTreeMap<String, String>,
    #[serde(default)]
    pub upgrades: BTreeMap<String, u8>,
    #[serde(default)]
    pub maker: Option<Maker>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub built_as: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub apart: BTreeMap<String, i64>,
    #[serde(skip)]
    pub drawn: Vec<(u32, i64)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Maker {
    pub organisation: String,
    #[serde(default)]
    pub traits: BTreeSet<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mission {
    #[default]
    Patrol,
    StrikeForce,
    ConvoyRaiding,
    ConvoyEscort,
    NoMission,
}

impl Mission {
    pub const ALL: [Self; 5] = [Self::Patrol, Self::StrikeForce, Self::ConvoyRaiding, Self::ConvoyEscort, Self::NoMission];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Patrol => "Patrol",
            Self::StrikeForce => "Strike Force",
            Self::ConvoyRaiding => "Convoy Raiding",
            Self::ConvoyEscort => "Convoy Escort",
            Self::NoMission => "No Mission",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Boldness {
    DoNotEngage,
    Low,
    #[default]
    Medium,
    High,
    AlwaysEngage,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RepairPriority {
    Never,
    #[default]
    Low,
    Medium,
    High,
}

impl RepairPriority {
    pub const ALL: [Self; 4] = [Self::Never, Self::Low, Self::Medium, Self::High];
}

impl Boldness {
    pub const ALL: [Self; 5] = [Self::DoNotEngage, Self::Low, Self::Medium, Self::High, Self::AlwaysEngage];

    pub const fn name(self) -> &'static str {
        match self {
            Self::DoNotEngage => "Do Not Engage",
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
            Self::AlwaysEngage => "Always Engage",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub design: usize,
    pub count: u32,
    #[serde(default = "whole")]
    pub strength: i64,
    #[serde(default = "whole")]
    pub organisation: i64,
    #[serde(default = "whole", skip_serializing_if = "all")]
    pub crew: i64,
    #[serde(default = "trained")]
    pub experience: i64,
    #[serde(default)]
    pub names: Vec<String>,
    #[serde(default)]
    pub damage: BTreeMap<String, u32>,
    #[serde(default)]
    pub pride: bool,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub medals: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub medal_bonuses: BTreeMap<String, i64>,
    #[serde(skip)]
    pub harm: Option<Harm>,
}

impl Group {
    pub fn fresh(design: usize, count: u32, experience: i64) -> Self {
        Self {
            design,
            count,
            strength: SCALE,
            organisation: SCALE,
            crew: SCALE,
            experience,
            names: Vec::new(),
            damage: BTreeMap::new(),
            pride: false,
            medals: BTreeSet::new(),
            medal_bonuses: BTreeMap::new(),
            harm: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Harm {
    pub attack: [i64; 5],
    pub parts: Vec<(u32, BTreeMap<String, i64>)>,
}

const fn whole() -> i64 {
    SCALE
}

const fn all(share: &i64) -> bool {
    *share == SCALE
}

pub const TRAINED: i64 = 20_000;
pub const OWN_BONUSES: &str = "own_bonuses";
const UNNAMED_ADMIRAL: &str = "Unnamed Admiral";

const fn trained() -> i64 {
    TRAINED
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskForce {
    pub name: String,
    #[serde(default)]
    pub mission: Mission,
    #[serde(default)]
    pub risk: Boldness,
    #[serde(default = "balanced")]
    pub stance: u8,
    #[serde(default = "whole")]
    pub fuel: i64,
    #[serde(default = "whole")]
    pub supply: i64,
    #[serde(default)]
    pub arrives: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines_up: Option<u32>,
    #[serde(default)]
    pub repair: RepairPriority,
    #[serde(default = "whole")]
    pub efficiency: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admiral: Option<Commander>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub leaving: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ordered_out: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<u64>,
    pub ships: Vec<Group>,
}

const fn nothing(count: &u32) -> bool {
    *count == 0
}

const fn balanced() -> u8 {
    2
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Commander {
    #[serde(default)]
    pub token: Option<String>,
    pub name: String,
    #[serde(default)]
    pub portrait: Option<String>,
    #[serde(default)]
    pub level: i32,
    #[serde(default)]
    pub experience: i64,
    #[serde(default, skip_serializing_if = "nothing")]
    pub fleet_ships: u32,
    #[serde(default, skip_serializing_if = "nothing")]
    pub fleet_task_forces: u32,
    #[serde(default, skip_serializing_if = "nothing")]
    pub rests: u32,
    pub attack: i32,
    pub defence: i32,
    pub maneuvering: i32,
    pub coordination: i32,
    #[serde(default)]
    pub traits: Vec<String>,
}

impl Commander {
    pub fn title(&self) -> Option<&str> {
        let unnamed = || (self != &Self::default()).then_some(UNNAMED_ADMIRAL);
        Some(self.name.as_str()).filter(|name| !name.is_empty()).or_else(unnamed)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Doctrine {
    #[serde(default)]
    pub grand: Option<String>,
    #[serde(default)]
    pub tracks: BTreeMap<String, Track>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    pub subdoctrine: String,
    pub rewards: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AirGroup {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<u64>,
    pub planes: i32,
    pub fighter: bool,
    pub carrier: bool,
    #[serde(default)]
    pub patrol: bool,
    #[serde(default)]
    pub surface_detection: i64,
    #[serde(default)]
    pub submarine_detection: i64,
    #[serde(default)]
    pub equipment: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aboard: Option<String>,
    pub strike_attack: i64,
    pub strike_targeting: i64,
    pub air_attack: i64,
    pub air_defence: i64,
    pub agility: i64,
    pub speed: i64,
    #[serde(default)]
    pub night_penalty: i64,
    #[serde(default = "whole", skip_serializing_if = "all")]
    pub getting_through: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub intercepted: Vec<Interception>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub away: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub let_in: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joins: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leaves: Option<i32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub idle: Vec<[i32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ace: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub unhelped: BTreeMap<String, i64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub helped: BTreeMap<String, i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flight: Option<u32>,
    #[serde(skip)]
    pub flown: Option<[i64; 3]>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Interception {
    pub hour: i32,
    pub disruption: i64,
    pub attack: i64,
    pub defence: i64,
    pub night: i64,
    pub weather: i64,
    pub places: i32,
    pub free: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Headquarters {
    pub attack: i32,
    pub defence: i32,
    pub maneuvering: i32,
    pub coordination: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Nation {
    pub tag: String,
    #[serde(default)]
    pub technologies: BTreeSet<String>,
    #[serde(default)]
    pub doctrine: Doctrine,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other_doctrines: Vec<Doctrine>,
    #[serde(default)]
    pub ideas: BTreeSet<String>,
    #[serde(default)]
    pub bonuses: BTreeMap<String, BTreeMap<String, i64>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub targets: BTreeMap<String, String>,
    #[serde(default)]
    pub designs: Vec<Design>,
    #[serde(default)]
    pub forces: Vec<TaskForce>,
    #[serde(default)]
    pub planes: Vec<AirGroup>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headquarters: Vec<Headquarters>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub convoys: Vec<Convoys>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Convoys {
    pub count: u32,
    #[serde(default)]
    pub arrives: u32,
    #[serde(default, skip_serializing_if = "Cargo::is_trade")]
    pub cargo: Cargo,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cargo {
    #[default]
    Trade,
    Troops,
    Invasion,
}

impl Cargo {
    pub const ALL: [Self; 3] = [Self::Trade, Self::Troops, Self::Invasion];

    fn is_trade(&self) -> bool {
        *self == Self::Trade
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Trade => "Trade Goods",
            Self::Troops => "Troops",
            Self::Invasion => "A Naval Invasion",
        }
    }
}

impl Nation {
    pub fn merchants(&self) -> impl Iterator<Item = &Convoys> {
        self.convoys.iter().filter(|group| group.count > 0)
    }

    pub fn ship_names(&self, force: usize, group: usize) -> Vec<String> {
        let Some(held) = self.forces.get(force).and_then(|force| force.ships.get(group)) else { return Vec::new() };
        let design = self.designs.get(held.design).map_or("", |design| design.name.as_str());
        let before = self.forces[..force].iter().flat_map(|force| &force.ships).chain(&self.forces[force].ships[..group]);
        let first = before.filter(|group| group.design == held.design).map(|group| group.count).sum::<u32>() + 1;
        let own = |at: u32| usize::try_from(at).ok().and_then(|at| held.names.get(at)).filter(|name| !name.trim().is_empty()).cloned();
        (0..held.count).map(|at| own(at).unwrap_or_else(|| format!("{design} {}", first + at))).collect()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Side {
    pub nations: Vec<Nation>,
    #[serde(default)]
    pub commander: Commander,
    #[serde(default)]
    pub radar: i64,
    #[serde(default)]
    pub mines: i64,
    #[serde(default)]
    pub air_superiority: i64,
    #[serde(default)]
    pub admirals: Vec<Commander>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub disengages: Vec<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gaps: Vec<String>,
}

impl Side {
    pub fn convoys(&self) -> u32 {
        self.nations.iter().flat_map(Nation::merchants).map(|group| group.count).sum()
    }

    pub fn commands<'a>(&'a self, force: &'a TaskForce) -> Option<&'a Commander> {
        Some(force.admiral.as_ref().unwrap_or(&self.commander)).filter(|admiral| admiral.title().is_some())
    }

    pub fn commanders(&self) -> Vec<&Commander> {
        let led = self.nations.iter().flat_map(|nation| &nation.forces).filter_map(|force| self.commands(force));
        let mut found: Vec<&Commander> = Vec::new();
        for admiral in Some(&self.commander).filter(|admiral| admiral.title().is_some()).into_iter().chain(led) {
            if !found.contains(&admiral) {
                found.push(admiral);
            }
        }
        found
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Weather {
    #[default]
    Clear,
    LightRain,
    HeavyRain,
    Snow,
    Blizzard,
    Sandstorm,
}

impl Weather {
    pub const ALL: [Self; 6] =
        [Self::Clear, Self::LightRain, Self::HeavyRain, Self::Snow, Self::Blizzard, Self::Sandstorm];

    pub const fn modifier(self) -> Option<&'static str> {
        match self {
            Self::Clear => None,
            Self::LightRain => Some("weather_rain_light"),
            Self::HeavyRain => Some("weather_rain_heavy"),
            Self::Snow => Some("weather_snow"),
            Self::Blizzard => Some("weather_blizzard"),
            Self::Sandstorm => Some("weather_sandstorm"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Opening {
    #[default]
    InBattle,
    Hunting,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Attacker {
    #[default]
    Either,
    Own,
    Enemy,
}

impl Attacker {
    pub const ALL: [Self; 3] = [Self::Either, Self::Own, Self::Enemy];
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conditions {
    pub terrain: String,
    #[serde(default)]
    pub region: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_hour: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<[i64; 2]>,
    #[serde(default)]
    pub weather: Weather,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub weather_changes: Vec<(i32, Weather)>,
    #[serde(default)]
    pub arctic_water: bool,
    #[serde(default = "opening_year")]
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub start_hour: u8,
    pub sunrise: u8,
    pub sunset: u8,
    #[serde(default)]
    pub decryption: i64,
    #[serde(default = "even")]
    pub dominance: i64,
    #[serde(default = "month")]
    pub search_days: u16,
    #[serde(default)]
    pub opening: Opening,
    #[serde(default)]
    pub attacker: Attacker,
}

const fn even() -> i64 {
    SCALE / 2
}

const fn month() -> u16 {
    30
}

const fn opening_year() -> i32 {
    1936
}

impl Conditions {
    pub fn weather_at(&self, hours: i32) -> Weather {
        let changed = self.weather_changes.iter().filter(|(after, _)| *after <= hours).max_by_key(|(after, _)| *after);
        changed.map_or(self.weather, |(_, weather)| *weather)
    }
}

impl Default for Conditions {
    fn default() -> Self {
        Self {
            terrain: "ocean".into(),
            region: None,
            game_hour: None,
            place: None,
            weather: Weather::Clear,
            weather_changes: Vec::new(),
            arctic_water: false,
            year: opening_year(),
            month: 5,
            day: 24,
            start_hour: 5,
            sunrise: 5,
            sunset: 21,
            decryption: 0,
            dominance: even(),
            search_days: month(),
            opening: Opening::InBattle,
            attacker: Attacker::Either,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Reach {
    Everyone,
    Side(u8),
    Design(u8, String, String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Edit {
    Setting { section: String, key: String, values: Vec<i64> },
    Factor { reach: Reach, name: String, value: i64 },
    Stat { reach: Reach, name: String, value: i64 },
}

impl Nation {
    pub fn holds(&self, spirit: &str) -> bool {
        self.ideas.contains(spirit) || self.bonuses.contains_key(spirit)
    }

    pub fn unused_name(&self, wanted: &str) -> String {
        let taken = |name: &str| self.designs.iter().any(|design| design.name == name);
        std::iter::once(wanted.to_owned()).chain((2..).map(|number| format!("{wanted} {number}"))).find(|name| !taken(name)).unwrap_or_default()
    }

    fn remove_design(&mut self, at: usize) {
        if at >= self.designs.len() {
            return;
        }
        self.designs.remove(at);
        for force in &mut self.forces {
            force.ships.retain(|group| group.design != at);
            for group in &mut force.ships {
                if group.design > at {
                    group.design -= 1;
                }
            }
        }
    }
}

impl Edit {
    pub fn reach(&self) -> Option<&Reach> {
        match self {
            Self::Setting { .. } => None,
            Self::Factor { reach, .. } | Self::Stat { reach, .. } => Some(reach),
        }
    }

    pub fn reach_mut(&mut self) -> Option<&mut Reach> {
        match self {
            Self::Setting { .. } => None,
            Self::Factor { reach, .. } | Self::Stat { reach, .. } => Some(reach),
        }
    }

    fn place(&self) -> (u8, Option<&Reach>, &str, &str) {
        match self {
            Self::Setting { section, key, .. } => (0, None, section, key),
            Self::Factor { reach, name, .. } => (1, Some(reach), "", name),
            Self::Stat { reach, name, .. } => (2, Some(reach), "", name),
        }
    }

    pub fn same_place(&self, other: &Self) -> bool {
        self.place() == other.place()
    }
}

impl Setup {
    pub fn remove_design(&mut self, side: usize, nation: usize, at: usize) {
        let Some(held) = self.sides.get_mut(side).and_then(|side| side.nations.get_mut(nation)) else { return };
        let Some(design) = held.designs.get(at) else { return };
        let gone = Reach::Design(u8::from(side == 1), held.tag.clone(), design.name.clone());
        held.remove_design(at);
        self.edits.retain(|edit| edit.reach() != Some(&gone));
    }

    pub fn edit(&mut self, edit: Edit) {
        self.edits.retain(|held| !held.same_place(&edit));
        self.edits.push(edit);
    }

    pub fn unedit(&mut self, edit: &Edit) {
        self.edits.retain(|held| !held.same_place(edit));
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Setup {
    pub name: String,
    pub sides: [Side; 2],
    pub conditions: Conditions,
    #[serde(default)]
    pub edits: Vec<Edit>,
}
