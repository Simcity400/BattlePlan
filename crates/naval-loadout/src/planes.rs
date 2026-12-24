use crate::assemble::Bonuses;
use crate::content::Content;
use crate::design;
use crate::units::{StatList, before_improving, improved};
use content_reader_defines::defines::Defines;
use content_reader_key_names::equipment::{
    Assignment, Database, DesignParts, Equipment, MissionTerm, ModularPlane, StatComponents, StatGroup, mission_mask,
};
pub use content_reader_script::equipment_stats::stat_index;
use content_reader_script::equipment_stats::{STAT_COUNT, category_mask};
use content_reader_script::modifiers::EquipmentBonus;
use naval_setup::SCALE;
use naval_setup::setup::AirGroup;
use std::collections::BTreeMap;

pub type Modules = BTreeMap<String, String>;

type Held = fn(&mut AirGroup) -> &mut i64;

const STATS: [(&str, Held); 9] = [
    ("surface_detection", |group| &mut group.surface_detection),
    ("sub_detection", |group| &mut group.submarine_detection),
    ("naval_strike_attack", |group| &mut group.strike_attack),
    ("naval_strike_targetting", |group| &mut group.strike_targeting),
    ("air_attack", |group| &mut group.air_attack),
    ("air_defence", |group| &mut group.air_defence),
    ("air_agility", |group| &mut group.agility),
    ("maximum_speed", |group| &mut group.speed),
    ("night_penalty", |group| &mut group.night_penalty),
];

#[derive(Clone, Copy)]
pub struct Drawing<'a> {
    pub key: &'a str,
    pub modules: &'a Modules,
    pub upgrades: &'a BTreeMap<String, u8>,
    pub bonuses: &'a [(usize, i64)],
    pub designer: &'a [(usize, i64)],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    Fighter,
    NavalBomber,
    DiveBomber,
    Patrol,
}

impl Task {
    pub const ALL: [Self; 4] = [Self::Patrol, Self::Fighter, Self::NavalBomber, Self::DiveBomber];

    pub fn mask(self) -> Result<u64, String> {
        let name = match self {
            Self::Fighter => "fighter",
            Self::NavalBomber => "naval_bomber",
            Self::DiveBomber => "cas",
            Self::Patrol => "maritime_patrol_plane",
        };
        category_mask(name)?.ok_or_else(|| format!("the game has no {name} equipment type"))
    }
}

pub fn flies_from_carriers(database: &Database, equipment: &Equipment) -> bool {
    let family = equipment.archetype.and_then(|at| database.equipment.get(at));
    equipment.carrier_capable || family.is_some_and(|family| family.carrier_capable)
}

fn compose(database: &Database, defines: &Defines, equipment: &Equipment, drawing: &Drawing<'_>, more: &[(usize, i64)], mission: Option<&[u8]>) -> Result<Vec<i64>, String> {
    let missing = |name: &String| format!("{name} is not in these files");
    let mut groups: Vec<&StatGroup> = Vec::new();
    let mut terms: Vec<MissionTerm<'_>> = Vec::new();
    for name in drawing.modules.values() {
        groups.push(database.module_stats(name).ok_or_else(|| missing(name))?);
        let design = database.module_design(name).ok_or_else(|| missing(name))?;
        for (limits, group) in &design.mission_terms {
            let mut mask = 0;
            for limit in limits {
                mask |= mission_mask(limit)?;
            }
            terms.push(MissionTerm { module: name.as_bytes(), category: &design.category, mask, group });
        }
    }
    let mut raised: Vec<(&StatGroup, u8)> = Vec::new();
    for (name, &level) in drawing.upgrades.iter().filter(|(_, level)| **level > 0) {
        raised.push((database.upgrade_stats(name).ok_or_else(|| missing(name))?, level));
    }
    let modular_plane = if equipment.module_slots.is_empty() {
        None
    } else {
        Some(ModularPlane {
            thrust_agility: defines.fixed5("NAir", "THRUST_WEIGHT_AGILITY_FACTOR").map_err(|why| why.to_string())?,
            single_naval_armament: defines.boolean("NAir", "USE_SINGLE_NAVAL_ARMAMENT_CATEGORY").map_err(|why| why.to_string())?,
            missions: &terms,
        })
    };
    let composed = StatComponents::compose(&DesignParts {
        equipment,
        stat_count: STAT_COUNT,
        bonuses: &[drawing.bonuses.to_vec(), more.to_vec()],
        organisation: drawing.designer,
        upgrades: &raised,
        modules: &groups,
        plane: true,
        modular_plane,
        committed: true,
    })
    .map_err(str::to_owned)?;
    let mut stats = composed.stats;
    let flown = mission.map(mission_mask).transpose()?.unwrap_or(0);
    for group in composed.missions.iter().filter(|group| group.mask & flown != 0) {
        for &(index, value) in &group.stats {
            if let Some(held) = stats.get_mut(index) {
                *held = value;
            }
        }
    }
    Ok(stats)
}

pub fn group(database: &Database, defines: &Defines, name: &str, drawing: &Drawing<'_>, sent: bool) -> Result<AirGroup, String> {
    let key = drawing.key;
    let equipment = database.named(key).ok_or_else(|| format!("{key} is not in these files"))?;
    let fitted: Vec<Assignment<'_>> = drawing
        .modules
        .iter()
        .map(|(slot, module)| Assignment { slot: slot.as_bytes(), module: module.as_bytes(), active: true })
        .collect();
    let role = database.permitted_role_mask(equipment, &fitted)?;
    let patrol = !sent && role & Task::Patrol.mask()? != 0;
    let strikes = sent || role & (Task::NavalBomber.mask()? | Task::DiveBomber.mask()?) != 0;
    let fighter = !patrol && !strikes && role & Task::Fighter.mask()? != 0;
    let mission: Option<&[u8]> = if patrol { Some(b"naval_patrol") } else { (!fighter).then_some(b"naval_bomber") };
    let mut places = [0; STATS.len()];
    for (place, (name, _)) in places.iter_mut().zip(STATS) {
        *place = stat_index(name.as_bytes())?.ok_or_else(|| format!("the game has no {name} stat"))?;
    }
    let stats = compose(database, defines, equipment, drawing, &[], mission)?;
    let doubled = compose(database, defines, equipment, drawing, &places.map(|at| (at, SCALE)), mission)?;
    let mut group = AirGroup {
        name: name.to_owned(),
        identity: None,
        planes: 0,
        fighter,
        carrier: flies_from_carriers(database, equipment),
        patrol,
        surface_detection: 0,
        submarine_detection: 0,
        equipment: Some(key.to_owned()),
        aboard: None,
        strike_attack: 0,
        strike_targeting: 0,
        air_attack: 0,
        air_defence: 0,
        agility: 0,
        speed: 0,
        night_penalty: 0,
        getting_through: SCALE,
        intercepted: Vec::new(),
        away: false,
        let_in: None,
        joins: None,
        leaves: None,
        idle: Vec::new(),
        ace: None,
        unhelped: BTreeMap::new(),
        helped: BTreeMap::new(),
        flight: None,
        flown: None,
    };
    for (at, (name, held)) in places.into_iter().zip(STATS) {
        let [now, twice] = [&stats, &doubled].map(|stats| stats.get(at).copied().unwrap_or(0));
        *held(&mut group) = now;
        if twice != now {
            group.unhelped.insert(name.to_owned(), twice - now);
        }
    }
    Ok(group)
}

pub fn helped(content: &Content, group: &AirGroup, bonuses: &[EquipmentBonus]) -> Result<BTreeMap<String, i64>, String> {
    let Some(key) = &group.equipment else { return Ok(BTreeMap::new()) };
    let mut sum = BTreeMap::new();
    for (index, value) in design::helped(content, key, bonuses)?.into_iter().flatten() {
        for (name, _) in STATS {
            if stat_index(name.as_bytes())? == Some(index) {
                *sum.entry(name.to_owned()).or_default() += value;
            }
        }
    }
    sum.retain(|_, value| *value != 0);
    Ok(sum)
}

pub fn raised(content: &Content, group: &AirGroup, bonuses: &Bonuses) -> AirGroup {
    let mut group = group.clone();
    let Ok(now) = helped(content, &group, &bonuses.equipment) else { return group };
    let trained = trained(content, &group, bonuses);
    for (name, held) in STATS {
        let [now, counted, unhelped] = [&now, &group.helped, &group.unhelped].map(|held| held.get(name).copied().unwrap_or(0));
        let own = *held(&mut group) + unhelped * (now - counted) / SCALE;
        *held(&mut group) = placed(name).map_or(own, |index| improved(index, own, &trained));
    }
    group.helped = now;
    group
}

pub fn measured(content: &Content, group: &mut AirGroup, bonuses: &Bonuses) {
    let Some(flown) = group.flown.take() else { return };
    let trained = trained(content, group, bonuses);
    for (name, value) in ["air_attack", "air_defence", "maximum_speed"].into_iter().zip(flown) {
        if let (Some(index), Some((_, held))) = (placed(name), STATS.iter().find(|(held, _)| *held == name)) {
            *held(group) = before_improving(index, value, &trained);
        }
    }
}

fn trained(content: &Content, group: &AirGroup, bonuses: &Bonuses) -> StatList {
    let flyer = group.equipment.as_deref().and_then(|plane| content.flyer(plane));
    flyer.map_or_else(StatList::new, |flyer| bonuses.of_units(|name| flyer.names.contains(name)))
}

fn placed(stat: &str) -> Option<usize> {
    stat_index(stat.as_bytes()).ok().flatten()
}
