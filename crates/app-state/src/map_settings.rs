use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::layout::PlacementId;
use crate::machine::Refusal;
use crate::session::RecordingId;

macro_rules! switches {
    ($($name:ident),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub enum Switch {
            $($name),*
        }

        impl Switch {
            pub const ALL: &'static [Switch] = &[$(Switch::$name),*];
        }
    };
}

switches!(
    FullResolution, HighGfxShaders, WaterReflections, Shadows, DayNight,
    Water, Borders, LandBorders, SeaBorders, DemilitarizedZones, StraitCrossings, Rivers, Trees, Railways, Rails, RailwayBridges, SupplyTrains,
    CitySprawl, Buildings, MapTable, NuclearStrikes, BombardmentExplosions, MissileExplosions, Weather, Sky,
    CountryNames, CityNames, MapText, TextFakeDivisions, TextRailwayGuns, TextBombardments, TextGenerals, TextParadrops, TextResistance, TextBuildings, Tooltips,
    Units, UnitFigures, Aircraft, Counters, LandCounters, RailwayGunCounters, NavalCounters, PortCounters, BaseIcons, TheatrePins, LandCombatMarkers, NavalMarkers, RaidIcons,
    NatoCounters, MovementArrows,
    BattlePlans, FrontLines, OffensiveLines, PlannedMovement, NavalInvasions, Paradrops, RaidPaths, PlanLabels, ShowAlliedPlans,
    AirPatrols, AirReconnaissance, AirSupport, AirBombing, AirCombat, AirKamikaze, AirSupply, AirMissiles,
);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Sound {
    Master,
    Ambient,
    Units,
    Combat,
    Interface,
    Voice,
    Music,
}

impl Sound {
    pub const ALL: &'static [Sound] = &[Sound::Master, Sound::Ambient, Sound::Units, Sound::Combat, Sound::Interface, Sound::Voice, Sound::Music];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Texture {
    High,
    Medium,
    Low,
}

pub const SAMPLE_COUNTS: [u8; 4] = [1, 2, 4, 8];
pub const LOUDEST: u8 = 100;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Counters {
    All,
    Players,
    Countries(Vec<String>),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct VisualMod {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MapChoices {
    pub switches: BTreeMap<Switch, bool>,
    pub samples: Option<u8>,
    pub texture: Option<Texture>,
    pub volumes: BTreeMap<Sound, u8>,
    pub counters: Option<Counters>,
    pub visual_mods: Option<Vec<VisualMod>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Choice {
    Switch(Switch),
    Samples,
    Texture,
    Volume(Sound),
    Counters,
    VisualMods,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MapChange {
    Switch(Switch, Option<bool>),
    Samples(Option<u8>),
    Texture(Option<Texture>),
    Volume(Sound, Option<u8>),
    Counters(Option<Counters>),
    VisualMods(Option<Vec<VisualMod>>),
    Fog(Option<bool>),
    Inherit,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum MapScope {
    Global,
    Campaign(RecordingId),
    Tile(PlacementId),
}

pub const BAD_SAMPLES: &str = "Anti-aliasing is off, 2×, 4× or 8×.";
pub const BAD_VOLUME: &str = "A volume runs from 0 to 100.";
pub const BAD_COUNTRY: &str = "A chosen country is named by its tag.";
pub const TWICE_CHOSEN: &str = "A country is chosen twice for counters.";
pub const BAD_VISUAL_MODS: &str = "A visual mod is chosen twice or has no id.";

impl MapChoices {
    pub fn changed(&self, change: &MapChange) -> MapChoices {
        fn set<K: Ord, V>(map: &mut BTreeMap<K, V>, key: K, value: Option<V>) {
            match value {
                Some(value) => map.insert(key, value),
                None => map.remove(&key),
            };
        }
        let mut next = self.clone();
        match change {
            MapChange::Switch(switch, value) => {
                set(&mut next.switches, *switch, *value);
            }
            MapChange::Samples(samples) => next.samples = *samples,
            MapChange::Texture(texture) => next.texture = *texture,
            MapChange::Volume(sound, value) => {
                set(&mut next.volumes, *sound, *value);
            }
            MapChange::Counters(counters) => next.counters = counters.clone(),
            MapChange::VisualMods(mods) => next.visual_mods = mods.clone(),
            MapChange::Fog(_) => {}
            MapChange::Inherit => {
                next = MapChoices { visual_mods: next.visual_mods, ..MapChoices::default() };
            }
        }
        next
    }

    pub fn overrides(&self) -> bool {
        !self.switches.is_empty() || self.samples.is_some() || self.texture.is_some() || !self.volumes.is_empty() || self.counters.is_some()
    }

    pub fn holds(&self, choice: Choice) -> bool {
        match choice {
            Choice::Switch(switch) => self.switches.contains_key(&switch),
            Choice::Samples => self.samples.is_some(),
            Choice::Texture => self.texture.is_some(),
            Choice::Volume(sound) => self.volumes.contains_key(&sound),
            Choice::Counters => self.counters.is_some(),
            Choice::VisualMods => self.visual_mods.is_some(),
        }
    }

    pub fn differing(&self, other: &MapChoices) -> Vec<Choice> {
        let switches = Switch::ALL.iter().filter(|switch| self.switches.get(switch) != other.switches.get(switch)).map(|switch| Choice::Switch(*switch));
        let volumes = Sound::ALL.iter().filter(|sound| self.volumes.get(sound) != other.volumes.get(sound)).map(|sound| Choice::Volume(*sound));
        let single = [
            (self.samples != other.samples, Choice::Samples),
            (self.texture != other.texture, Choice::Texture),
            (self.counters != other.counters, Choice::Counters),
            (self.visual_mods != other.visual_mods, Choice::VisualMods),
        ];
        let mut out: Vec<Choice> = switches.chain(volumes).collect();
        out.extend(single.into_iter().filter(|(differs, _)| *differs).map(|(_, choice)| choice));
        out
    }

    pub fn check(&self) -> Result<(), Refusal> {
        if self.samples.is_some_and(|samples| !SAMPLE_COUNTS.contains(&samples)) {
            return Err(Refusal::new(BAD_SAMPLES));
        }
        if self.volumes.values().any(|volume| *volume > LOUDEST) {
            return Err(Refusal::new(BAD_VOLUME));
        }
        if let Some(Counters::Countries(tags)) = &self.counters {
            if tags.iter().any(|tag| tag.is_empty() || tag.len() > 8 || !tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')) {
                return Err(Refusal::new(BAD_COUNTRY));
            }
            if tags.iter().collect::<BTreeSet<_>>().len() != tags.len() {
                return Err(Refusal::new(TWICE_CHOSEN));
            }
        }
        if let Some(mods) = &self.visual_mods
            && (mods.iter().any(|choice| choice.id.is_empty()) || mods.iter().map(|choice| &choice.id).collect::<BTreeSet<_>>().len() != mods.len())
        {
            return Err(Refusal::new(BAD_VISUAL_MODS));
        }
        Ok(())
    }
}

pub fn counter_scope(scope: &MapScope) -> Option<String> {
    match scope {
        MapScope::Global => None,
        MapScope::Campaign(_) => Some("campaign".to_owned()),
        MapScope::Tile(id) => Some(format!("widget:{}", id.0)),
    }
}
