use content_reader_defines::defines::Defines;
use content_reader_key_names::equipment::{
    Assignment, Database, DesignParts, Equipment, MissionTerm, ModularPlane, StatComponents, StatGroup, mission_mask,
};
use content_reader_script::equipment_stats::{STAT_COUNT, category_mask, stat_index};
use naval_setup::SCALE;
use naval_setup::setup::AirGroup;
use std::collections::BTreeMap;

pub type Modules = BTreeMap<String, String>;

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

fn compose(database: &Database, defines: &Defines, equipment: &Equipment, modules: &Modules, upgrades: &BTreeMap<String, u8>, mission: Option<&[u8]>) -> Result<Vec<i64>, String> {
    let missing = |name: &String| format!("{name} is not in these files");
    let mut groups: Vec<&StatGroup> = Vec::new();
    let mut terms: Vec<MissionTerm<'_>> = Vec::new();
    for name in modules.values() {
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
    for (name, &level) in upgrades.iter().filter(|(_, level)| **level > 0) {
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
        bonuses: &[],
        organisation: &[],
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

pub fn group(database: &Database, defines: &Defines, name: &str, key: &str, modules: &Modules, upgrades: &BTreeMap<String, u8>, sent: bool) -> Result<AirGroup, String> {
    let equipment = database.named(key).ok_or_else(|| format!("{key} is not in these files"))?;
    let fitted: Vec<Assignment<'_>> = modules
        .iter()
        .map(|(slot, module)| Assignment { slot: slot.as_bytes(), module: module.as_bytes(), active: true })
        .collect();
    let role = database.permitted_role_mask(equipment, &fitted)?;
    let patrol = !sent && role & Task::Patrol.mask()? != 0;
    let strikes = sent || role & (Task::NavalBomber.mask()? | Task::DiveBomber.mask()?) != 0;
    let fighter = !patrol && !strikes && role & Task::Fighter.mask()? != 0;
    let mission: Option<&[u8]> = if patrol { Some(b"naval_patrol") } else { (!fighter).then_some(b"naval_bomber") };
    let stats = compose(database, defines, equipment, modules, upgrades, mission)?;
    let stat = |name: &str| -> Result<i64, String> {
        let index = stat_index(name.as_bytes())?.ok_or_else(|| format!("the game has no {name} stat"))?;
        Ok(stats.get(index).copied().unwrap_or(0))
    };
    Ok(AirGroup {
        name: name.to_owned(),
        identity: None,
        planes: 0,
        fighter,
        carrier: flies_from_carriers(database, equipment),
        patrol,
        surface_detection: stat("surface_detection")?,
        submarine_detection: stat("sub_detection")?,
        equipment: Some(key.to_owned()),
        aboard: None,
        strike_attack: stat("naval_strike_attack")?,
        strike_targeting: stat("naval_strike_targetting")?,
        air_attack: stat("air_attack")?,
        air_defence: stat("air_defence")?,
        agility: stat("air_agility")?,
        speed: stat("maximum_speed")?,
        night_penalty: stat("night_penalty")?,
        getting_through: SCALE,
        let_in: None,
        joins: None,
        leaves: None,
        idle: Vec::new(),
        ace: None,
    })
}
