use crate::research::Tree;
use crate::wording::{Wording, lower};
use content_reader_key_names::equipment::{
    Assignment, DesignParts, Equipment, MissionTerm, ModularPlane, ModuleProblem, StatComponents, StatGroup, mission_mask,
};
use content_reader_layers::ResolvedLayers;
use content_reader_script::equipment_stats::{STAT_COUNT, category_mask, stat_index};
use naval_loadout::content::Content;
use naval_setup::catalogue::{Named, Plane};
use naval_setup::setup::AirGroup;
use std::collections::BTreeMap;
use std::io;
use std::sync::Arc;

pub(crate) type Modules = BTreeMap<String, String>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Task {
    Fighter,
    NavalBomber,
    DiveBomber,
    Patrol,
}

impl Task {
    const ALL: [Self; 4] = [Self::Patrol, Self::Fighter, Self::NavalBomber, Self::DiveBomber];

    fn mask(self) -> Result<u64, String> {
        let name = match self {
            Self::Fighter => "fighter",
            Self::NavalBomber => "naval_bomber",
            Self::DiveBomber => "cas",
            Self::Patrol => "maritime_patrol_plane",
        };
        category_mask(name)?.ok_or_else(|| format!("the game has no {name} equipment type"))
    }
}

fn flies_from_carriers(content: &Content, equipment: &Equipment) -> bool {
    let family = equipment.archetype.and_then(|at| content.equipment.equipment.get(at));
    equipment.carrier_capable || family.is_some_and(|family| family.carrier_capable)
}

pub(crate) fn default_modules(content: &Content, equipment: &Equipment) -> Result<Modules, String> {
    let standard = content.equipment.default_modules(equipment)?;
    Ok(standard.into_iter().map(|(slot, module)| (String::from_utf8_lossy(slot).into_owned(), lower(module))).collect())
}

pub(crate) fn allowed_modules(content: &Content, equipment: &Equipment, slot: usize) -> Vec<String> {
    let mut categories: Vec<&[u8]> = equipment.module_slot_rules.get(slot).into_iter().flat_map(|rule| rule.categories.iter().map(Vec::as_slice)).collect();
    let direct = categories.len();
    for (_, design, _) in content.equipment.all_module_designs() {
        let elsewhere = || {
            equipment.module_slot_rules.iter().enumerate().any(|(at, rule)| {
                at != slot && rule.categories.iter().any(|category| category.eq_ignore_ascii_case(&design.category))
            })
        };
        for (target, category) in &design.allowed_module_categories {
            if target.eq_ignore_ascii_case(&equipment.module_slots[slot]) && !categories[direct..].contains(&category.as_slice()) && elsewhere() {
                categories.push(category);
            }
        }
    }
    let mut modules: Vec<String> = Vec::new();
    for category in categories {
        for (name, design, _) in content.equipment.all_module_designs() {
            let name = lower(name);
            if design.category.eq_ignore_ascii_case(category) && !modules.contains(&name) {
                modules.push(name);
            }
        }
    }
    modules
}

fn compose(content: &Content, equipment: &Equipment, modules: &Modules, upgrades: &BTreeMap<String, u8>, mission: Option<&[u8]>) -> Result<Vec<i64>, String> {
    let database = &content.equipment;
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
            thrust_agility: content.defines.fixed5("NAir", "THRUST_WEIGHT_AGILITY_FACTOR").map_err(|why| why.to_string())?,
            single_naval_armament: content.defines.boolean("NAir", "USE_SINGLE_NAVAL_ARMAMENT_CATEGORY").map_err(|why| why.to_string())?,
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

pub(crate) fn group(content: &Content, name: &str, key: &str, modules: &Modules, upgrades: &BTreeMap<String, u8>) -> Result<AirGroup, String> {
    let equipment = content.equipment.named(key).ok_or_else(|| format!("{key} is not in these files"))?;
    let fitted: Vec<Assignment<'_>> = modules
        .iter()
        .map(|(slot, module)| Assignment { slot: slot.as_bytes(), module: module.as_bytes(), active: true })
        .collect();
    let role = content.equipment.permitted_role_mask(equipment, &fitted)?;
    let patrol = role & Task::Patrol.mask()? != 0;
    let strikes = role & (Task::NavalBomber.mask()? | Task::DiveBomber.mask()?) != 0;
    let fighter = !patrol && !strikes && role & Task::Fighter.mask()? != 0;
    let mission: Option<&[u8]> = if patrol { Some(b"naval_patrol") } else { (!fighter).then_some(b"naval_bomber") };
    let stats = compose(content, equipment, modules, upgrades, mission)?;
    let stat = |name: &str| -> Result<i64, String> {
        let index = stat_index(name.as_bytes())?.ok_or_else(|| format!("the game has no {name} stat"))?;
        Ok(stats.get(index).copied().unwrap_or(0))
    };
    Ok(AirGroup {
        name: name.to_owned(),
        planes: 0,
        fighter,
        carrier: flies_from_carriers(content, equipment),
        patrol,
        surface_detection: stat("surface_detection")?,
        submarine_detection: stat("sub_detection")?,
        equipment: Some(key.to_owned()),
        strike_attack: stat("naval_strike_attack")?,
        strike_targeting: stat("naval_strike_targetting")?,
        air_attack: stat("air_attack")?,
        air_defence: stat("air_defence")?,
        agility: stat("air_agility")?,
        speed: stat("maximum_speed")?,
    })
}

fn armed(content: &Content, tree: &Tree, key: &str, equipment: &Equipment, task: Task, year: Option<i32>) -> Result<(Modules, AirGroup), String> {
    let modules = default_modules(content, equipment)?;
    let none = BTreeMap::new();
    let deciding = content.equipment.lineage(equipment)?.into_iter().map(|held| &held.type_override).find(|slot| !slot.is_empty());
    let weapon = deciding.and_then(|deciding| equipment.module_slots.iter().position(|slot| slot.eq_ignore_ascii_case(deciding)));
    let Some(weapon) = weapon.filter(|&at| !modules.contains_key(String::from_utf8_lossy(&equipment.module_slots[at]).as_ref())) else {
        let made = group(content, "", key, &modules, &none)?;
        return Ok((modules, made));
    };
    let wanted = task.mask()?;
    let slot = String::from_utf8_lossy(&equipment.module_slots[weapon]).into_owned();
    let mut choices: Vec<(i32, String)> = allowed_modules(content, equipment, weapon)
        .into_iter()
        .filter(|module| tree.open(module) && content.equipment.module_category(module).unwrap_or(0) & wanted != 0)
        .filter_map(|module| Some((tree.source(&module).1?, module)))
        .collect();
    let first = choices.iter().map(|(held, _)| *held).min().unwrap_or(i32::MAX);
    let limit = year.unwrap_or(first).max(first);
    choices.retain(|(held, _)| *held <= limit);
    let mut best: Option<(i64, Modules, AirGroup)> = None;
    for (_, module) in choices {
        let mut fitted = modules.clone();
        fitted.insert(slot.clone(), module);
        let made = group(content, "", key, &fitted, &none)?;
        let score = if task == Task::Fighter { made.air_attack } else { made.strike_attack / 100 * (made.strike_targeting / 100) };
        if best.as_ref().is_none_or(|(held, ..)| score > *held) {
            best = Some((score, fitted, made));
        }
    }
    best.map(|(_, modules, made)| (modules, made)).ok_or_else(|| format!("{key} has no weapon for its role"))
}

fn sighted(content: &Content, tree: &Tree, key: &str, equipment: &Equipment, year: Option<i32>) -> Result<AirGroup, String> {
    let none = BTreeMap::new();
    let (mut modules, mut best) = armed(content, tree, key, equipment, Task::Patrol, year)?;
    let seen = |held: &AirGroup| held.surface_detection + held.submarine_detection;
    for (at, slot) in equipment.module_slots.iter().enumerate() {
        let slot = String::from_utf8_lossy(slot).into_owned();
        if modules.contains_key(&slot) {
            continue;
        }
        let mut chosen = None;
        for module in allowed_modules(content, equipment, at) {
            if !tree.open(&module) || tree.source(&module).1.is_none_or(|held| year.is_none_or(|year| held > year)) {
                continue;
            }
            let mut fitted = modules.clone();
            fitted.insert(slot.clone(), module);
            let assigned: Vec<Assignment<'_>> = fitted
                .iter()
                .map(|(slot, module)| Assignment { slot: slot.as_bytes(), module: module.as_bytes(), active: true })
                .collect();
            let problems = content.equipment.validate_modules(equipment, &assigned)?.problems;
            if problems.iter().any(|problem| !matches!(problem, ModuleProblem::RequiredEmpty { .. })) {
                continue;
            }
            let made = group(content, "", key, &fitted, &none)?;
            if seen(&made) > seen(&best) {
                best = made;
                chosen = Some(fitted);
            }
        }
        modules = chosen.unwrap_or(modules);
    }
    Ok(best)
}

#[derive(Default)]
pub(crate) struct Ready {
    pub planes: Vec<(Task, Option<String>, Plane)>,
    pub notes: Vec<String>,
}

impl Ready {
    pub fn shared(layers: &ResolvedLayers, content: &Content) -> io::Result<Arc<Self>> {
        layers.retained_product("naval lab planes", 1, b"", |layers| {
            Self::read(content, &*Tree::shared(layers, content)?, &*Wording::shared(layers)?).map_err(io::Error::other)
        })
    }

    fn read(content: &Content, tree: &Tree, wording: &Wording) -> Result<Self, String> {
        let mut ready = Self::default();
        for equipment in content.equipment.equipment.iter().filter(|held| !held.is_archetype) {
            let key = lower(&equipment.name);
            if !tree.open(&key) {
                continue;
            }
            let (technology, year) = tree.source(&key);
            let (kind, carrier) = (content.equipment.primary_category(equipment), flies_from_carriers(content, equipment));
            for task in Task::ALL {
                if kind & task.mask()? == 0 {
                    continue;
                }
                if task == Task::DiveBomber && !carrier {
                    break;
                }
                let derived = String::from_utf8_lossy(&equipment.derived_variant_name).into_owned();
                let names = if task == Task::Fighter { [derived.as_str(), key.as_str()] } else { [key.as_str(), derived.as_str()] };
                let spoken = |name: &String| ready.planes.iter().any(|(_, _, plane)| plane.item.name == *name);
                let name = names.into_iter().filter_map(|name| wording.text(name)).find(|name| !spoken(name)).unwrap_or_else(|| wording.name(&key));
                let made = match task {
                    Task::Patrol => sighted(content, tree, &key, equipment, year),
                    Task::Fighter | Task::NavalBomber | Task::DiveBomber => armed(content, tree, &key, equipment, task, year).map(|(_, made)| made),
                };
                match made {
                    Ok(made) => ready.planes.push((task, technology.clone(), Plane {
                        item: Named { key: key.clone(), name: name.clone(), detail: Vec::new(), icon: Some(dataset::art::hull(&key, technology.as_deref(), None, false, "").handle.to_string()) },
                        year,
                        group: AirGroup { name, ..made },
                    })),
                    Err(why) => ready.notes.push(format!("{name}: {why}")),
                }
                break;
            }
        }
        ready.planes.sort_by_key(|(task, _, plane)| (!plane.group.carrier, *task as u8, plane.year, plane.item.key.clone()));
        Ok(ready)
    }
}
