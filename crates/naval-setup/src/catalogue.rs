use crate::setup::{AirGroup, Commander, Design, Setup, Side};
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
    #[serde(default)]
    pub classes: Vec<Named>,
    #[serde(skip)]
    pub kinds: Vec<Kind>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kind {
    pub key: String,
    pub role: Role,
    pub needs: BTreeSet<String>,
    pub priority: i64,
}

pub trait ShipClass {
    fn key(&self) -> &str;
    fn needs(&self) -> &BTreeSet<String>;
    fn screens(&self) -> bool;
    fn capital(&self) -> bool;
    fn priority(&self) -> i64;
}

impl ShipClass for Kind {
    fn key(&self) -> &str {
        &self.key
    }

    fn needs(&self) -> &BTreeSet<String> {
        &self.needs
    }

    fn screens(&self) -> bool {
        self.role == Role::Screen
    }

    fn capital(&self) -> bool {
        self.role == Role::Capital
    }

    fn priority(&self) -> i64 {
        self.priority
    }
}

pub fn sails_as<'a, C: ShipClass>(design: &Design, classes: &[&'a C], makes_capital: impl Fn(&str) -> bool) -> Option<&'a C> {
    if let Some(built) = design.built_as.as_ref().and_then(|key| classes.iter().find(|class| class.key().eq_ignore_ascii_case(key))) {
        return Some(built);
    }
    let fitted: BTreeSet<&str> = design.modules.values().map(String::as_str).collect();
    let able = |class: &&&C| class.needs().is_empty() || class.needs().iter().any(|module| fitted.contains(module.as_str()));
    let screens = classes.iter().filter(able).any(|class| class.screens()) && !fitted.iter().any(|module| makes_capital(module));
    let wanted = classes.iter().filter(able).filter(|class| !screens || class.screens());
    wanted.max_by_key(|class| (!class.needs().is_empty(), class.capital(), class.priority())).copied()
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
    #[serde(skip)]
    pub makes_capital: bool,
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

    pub fn role(&self, design: &Design) -> Option<Role> {
        let hull = self.hull(&design.hull)?;
        let makes_capital = |module: &str| self.modules.get(module).is_some_and(|held| held.makes_capital);
        Some(sails_as(design, &hull.kinds.iter().collect::<Vec<_>>(), makes_capital).map_or(hull.role, |kind| kind.role))
    }

    pub fn missing(&self, setup: &Setup) -> Vec<String> {
        let mut missing = Vec::new();
        let unknown = |key: &&String| !self.known.is_empty() && !self.known.contains(&key.to_ascii_lowercase());
        missing.extend(setup.sides.iter().flat_map(Side::commanders).flat_map(|admiral| &admiral.traits).filter(unknown).cloned());
        for nation in setup.sides.iter().flat_map(|side| &side.nations) {
            let doctrines = std::iter::once(&nation.doctrine).chain(&nation.other_doctrines);
            let doctrine = doctrines.flat_map(|held| held.grand.iter().chain(held.tracks.values().map(|track| &track.subdoctrine)));
            let medals = nation.forces.iter().flat_map(|force| &force.ships).flat_map(|group| &group.medals);
            let aces = nation.planes.iter().filter_map(|group| group.ace.as_ref());
            missing.extend(nation.technologies.iter().chain(&nation.ideas).chain(doctrine).chain(medals).chain(aces).filter(unknown).cloned());
            for design in &nation.designs {
                match self.hull(&design.hull) {
                    None => missing.push(design.hull.clone()),
                    Some(hull) => missing.extend(design.built_as.iter().filter(|key| !hull.classes.iter().any(|class| class.key.eq_ignore_ascii_case(key))).cloned()),
                }
                missing.extend(design.modules.values().filter(|module| !self.modules.contains_key(*module)).cloned());
            }
        }
        missing.sort();
        missing.dedup();
        missing
    }
}
