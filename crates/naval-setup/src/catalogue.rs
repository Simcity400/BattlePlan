use crate::setup::{AirGroup, Commander, Design, OWN_BONUSES, Setup, Side};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Role {
    Carrier,
    Capital,
    Screen,
    Submarine,
    Support,
    Convoy,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Named {
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub detail: Vec<Line>,
    #[serde(default)]
    pub icon: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub label: String,
    pub value: String,
    pub good: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Country {
    pub tag: String,
    pub name: String,
    pub flag: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Slot {
    pub key: String,
    pub name: String,
    pub required: bool,
    pub modules: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hull {
    pub item: Named,
    pub role: Role,
    pub year: Option<i32>,
    pub technology: Option<String>,
    pub slots: Vec<Slot>,
    pub upgrades: Vec<String>,
    pub default: Design,
    pub crew: i64,
    #[serde(default)]
    pub archetype: Option<String>,
    #[serde(default)]
    pub parts: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Module {
    pub item: Named,
    pub category: String,
    pub year: Option<i32>,
    pub technology: Option<String>,
    #[serde(default)]
    pub parts: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Upgrade {
    pub item: Named,
    pub most: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Designer {
    pub item: Named,
    pub countries: Vec<String>,
    pub hulls: Vec<String>,
    pub traits: Vec<Named>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plane {
    pub item: Named,
    pub year: Option<i32>,
    pub group: AirGroup,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Technology {
    pub item: Named,
    pub year: Option<i32>,
    pub folder: String,
    pub after: Vec<String>,
    #[serde(default)]
    pub every: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GrandDoctrine {
    pub item: Named,
    pub tracks: Vec<String>,
    pub cost: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Subdoctrine {
    pub item: Named,
    pub track: String,
    pub cost: i64,
    pub rewards: Vec<Named>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Spirit {
    pub item: Named,
    pub slot: String,
    pub cost: i64,
    pub countries: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ace {
    pub item: Named,
    pub fighter: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalogue {
    pub content: String,
    #[serde(default)]
    pub years: Vec<i32>,
    pub countries: Vec<Country>,
    pub hulls: Vec<Hull>,
    pub modules: BTreeMap<String, Module>,
    pub upgrades: BTreeMap<String, Upgrade>,
    pub designers: Vec<Designer>,
    pub planes: Vec<Plane>,
    pub technologies: Vec<Technology>,
    pub grand_doctrines: Vec<GrandDoctrine>,
    pub tracks: Vec<Named>,
    pub subdoctrines: Vec<Subdoctrine>,
    pub spirits: Vec<Spirit>,
    pub traits: Vec<Named>,
    #[serde(skip)]
    pub unseen_traits: BTreeSet<String>,
    pub terrains: Vec<Named>,
    #[serde(default)]
    pub parts: Vec<Named>,
    #[serde(default)]
    pub medals: Vec<Named>,
    #[serde(default)]
    pub aces: Vec<Ace>,
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
    pub enemies: Vec<(String, Side)>,
    pub notes: Vec<String>,
    #[serde(default)]
    pub bonuses: Vec<String>,
    #[serde(skip)]
    pub known: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Navy {
    pub tag: String,
    pub year: i32,
    pub side: Side,
    pub admirals: Vec<Commander>,
    pub notes: Vec<String>,
}

impl Catalogue {
    pub fn plane(&self, group: &AirGroup) -> Option<&Plane> {
        self.planes.iter().find(|plane| group.equipment.as_ref() == Some(&plane.item.key)).or_else(|| self.planes.iter().find(|plane| plane.item.name == group.name))
    }

    pub fn label<'a>(&'a self, key: &'a str) -> &'a str {
        self.labels.get(key).map_or(key, String::as_str)
    }

    pub fn named<'a>(&'a self, key: &'a str) -> &'a str {
        let items = self
            .technologies
            .iter()
            .map(|held| &held.item)
            .chain(self.grand_doctrines.iter().map(|held| &held.item))
            .chain(self.subdoctrines.iter().flat_map(|held| std::iter::once(&held.item).chain(&held.rewards)))
            .chain(self.spirits.iter().map(|held| &held.item))
            .chain(&self.traits)
            .chain(&self.medals)
            .chain(self.aces.iter().map(|held| &held.item))
            .chain(&self.terrains)
            .chain(self.modules.values().map(|held| &held.item))
            .chain(self.hulls.iter().map(|held| &held.item));
        items.into_iter().find(|item| item.key == key).map(|item| item.name.as_str()).or_else(|| self.labels.get(key).map(String::as_str)).unwrap_or_else(|| crate::wording::source(key))
    }

    pub fn hull(&self, key: &str) -> Option<&Hull> {
        self.hulls.iter().find(|hull| hull.item.key == key)
    }

    pub fn missing(&self, setup: &Setup) -> Vec<String> {
        let mut missing = Vec::new();
        let unknown = |key: &&String| !self.known.is_empty() && !self.known.contains(&key.to_ascii_lowercase());
        missing.extend(setup.sides.iter().flat_map(|side| &side.commander.traits).filter(unknown).cloned());
        for nation in setup.sides.iter().flat_map(|side| &side.nations) {
            let doctrine = nation.doctrine.grand.iter().chain(nation.doctrine.tracks.values().map(|track| &track.subdoctrine));
            let bonuses = nation.bonuses.keys().filter(|key| *key != OWN_BONUSES);
            let medals = nation.forces.iter().flat_map(|force| &force.ships).flat_map(|group| &group.medals);
            let aces = nation.planes.iter().filter_map(|group| group.ace.as_ref());
            missing.extend(nation.technologies.iter().chain(&nation.ideas).chain(bonuses).chain(doctrine).chain(medals).chain(aces).filter(unknown).cloned());
            for design in &nation.designs {
                if self.hull(&design.hull).is_none() {
                    missing.push(design.hull.clone());
                }
                missing.extend(design.modules.values().filter(|module| !self.modules.contains_key(*module)).cloned());
            }
        }
        missing.sort();
        missing.dedup();
        missing
    }
}
