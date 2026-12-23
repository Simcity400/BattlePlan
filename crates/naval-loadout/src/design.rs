use crate::content::Content;
use naval_setup::setup::Design;
use crate::units::{StatList, UnitType};
use content_reader_key_names::equipment::{DesignParts, Equipment, StatComponents, StatGroup};
use content_reader_script::equipment_stats::{STAT_COUNT, category_mask, stat_index, stat_metadata};
use content_reader_script::modifiers::EquipmentBonus;
use game_base::fixed5::SCALE;
use game_naval::rules::Rules;
use game_naval::ship::{Stat, Stats};
use game_naval::targeting::Role;
use std::collections::{BTreeMap, BTreeSet};

const CONVOY: &str = "convoy";

fn placed(content: &Content, design: &Design) -> Result<usize, String> {
    content.equipment.get(&design.hull).ok_or_else(|| format!("{} is not in these files", design.hull))
}

pub fn hull<'a>(content: &'a Content, design: &Design) -> Result<&'a Equipment, String> {
    Ok(&content.equipment.equipment[placed(content, design)?])
}

fn archetype<'a>(content: &'a Content, hull: &'a Equipment) -> &'a Equipment {
    hull.archetype.and_then(|at| content.equipment.equipment.get(at)).unwrap_or(hull)
}

pub fn is_convoy(content: &Content, hull: &Equipment) -> Result<bool, String> {
    let convoy = category_mask(CONVOY)?.unwrap_or(0);
    Ok(!hull.is_archetype && content.equipment.category(hull) & convoy != 0)
}

pub fn convoy(content: &Content) -> Result<Option<&Equipment>, String> {
    for hull in &content.equipment.equipment {
        if is_convoy(content, hull)? {
            return Ok(Some(hull));
        }
    }
    Ok(None)
}

pub fn classes<'a>(content: &'a Content, hull: &Equipment) -> Vec<&'a UnitType> {
    let names = [hull, archetype(content, hull)].map(|held| String::from_utf8_lossy(&held.name).to_ascii_lowercase());
    content.units.types.values().filter(|unit| unit.needs.iter().any(|need| names.contains(need))).collect()
}

pub fn unit<'a>(content: &'a Content, design: &Design) -> Result<&'a UnitType, String> {
    let classes = classes(content, hull(content, design)?);
    if let Some(built) = design.built_as.as_ref().and_then(|key| classes.iter().find(|unit| unit.key.eq_ignore_ascii_case(key))) {
        return Ok(built);
    }
    let fitted: BTreeSet<&str> = design.modules.values().map(String::as_str).collect();
    let added = |kind: &str| fitted.iter().any(|&module| content.units.module_types.get(module).is_some_and(|held| held == kind));
    let candidates: Vec<&UnitType> = classes
        .into_iter()
        .filter(|unit| unit.needs_modules.is_empty() || unit.needs_modules.iter().any(|module| fitted.contains(module.as_str())))
        .collect();
    let screens = candidates.iter().any(|unit| unit.role == Role::Screen);
    let wanted = if screens && !added("capital_ship") { Some(Role::Screen) } else { None };
    candidates
        .into_iter()
        .filter(|unit| wanted.is_none_or(|role| unit.role == role))
        .max_by_key(|unit| (!unit.needs_modules.is_empty(), unit.role == Role::Capital, unit.priority))
        .ok_or_else(|| format!("no ship type sails {}", design.hull))
}

pub struct Composed {
    pub stats: Vec<i64>,
}

fn maker_bonuses(content: &Content, design: &Design) -> Result<Vec<(usize, i64)>, String> {
    let Some(maker) = &design.maker else { return Ok(Vec::new()) };
    let Some(tree) = content.organisations.tree(&maker.organisation)? else { return Ok(Vec::new()) };
    let at = placed(content, design)?;
    let mut bonuses = Vec::new();
    for held in tree.initial.into_iter().chain(tree.traits.iter().filter(|held| maker.traits.contains(&held.token))) {
        if !content.equipment.limited_to(&content.groups, &held.equipment_types, at)? {
            continue;
        }
        for bonus in &held.bonuses {
            if let Some(index) = stat_index(bonus.name.as_bytes())? {
                bonuses.push((index, bonus.value));
            }
        }
    }
    Ok(bonuses)
}

pub fn helped(content: &Content, design: &Design, bonuses: &[&EquipmentBonus]) -> Result<Vec<Vec<(usize, i64)>>, String> {
    let at = placed(content, design)?;
    let mut out = Vec::new();
    for bonus in bonuses {
        if content.equipment.selected(&content.groups, bonus.equipment.as_bytes(), at)? {
            let stats = bonus.values.iter().map(|value| Ok(stat_index(value.name.as_bytes())?.map(|index| (index, value.value))));
            out.push(stats.collect::<Result<Vec<_>, String>>()?.into_iter().flatten().collect());
        }
    }
    Ok(out)
}

pub fn compose(content: &Content, design: &Design, equipment_bonuses: &[Vec<(usize, i64)>]) -> Result<Composed, String> {
    let hull = hull(content, design)?;
    let mut modules: Vec<&StatGroup> = Vec::with_capacity(design.modules.len());
    for module in design.modules.values() {
        modules.push(content.equipment.module_stats(module).ok_or_else(|| format!("{module} is not in these files"))?);
    }
    let mut upgrades: Vec<(&StatGroup, u8)> = Vec::with_capacity(design.upgrades.len());
    for (upgrade, &level) in &design.upgrades {
        if level > 0 {
            upgrades.push((content.equipment.upgrade_stats(upgrade).ok_or_else(|| format!("{upgrade} is not in these files"))?, level));
        }
    }
    let organisation = maker_bonuses(content, design)?;
    let composed = StatComponents::compose(&DesignParts {
        equipment: hull,
        stat_count: STAT_COUNT,
        bonuses: equipment_bonuses,
        organisation: &organisation,
        upgrades: &upgrades,
        modules: &modules,
        plane: false,
        modular_plane: None,
        committed: true,
    })
    .map_err(str::to_owned)?;
    Ok(Composed { stats: composed.stats })
}

pub fn apart(content: &Content, design: &Design, bonuses: &[Vec<(usize, i64)>], drawn: &[(u32, i64)]) -> Result<BTreeMap<String, i64>, String> {
    let with = |more: Vec<(usize, i64)>| Ok::<_, String>(compose(content, design, &[bonuses, &[more]].concat())?.stats);
    let (now, doubled) = (with(Vec::new())?, with((0..STAT_COUNT).map(|at| (at, SCALE)).collect())?);
    let mut left: Vec<(usize, i64, i64)> = Vec::new();
    for &(at, value) in drawn {
        let at = usize::try_from(at).map_err(|error| error.to_string())?;
        if let (Some(&held), Some(&more)) = (now.get(at), doubled.get(at))
            && held != value
            && held != more
        {
            let share = i128::from(value - held) * i128::from(SCALE) / i128::from(more - held);
            left.push((at, value, i64::try_from(share).unwrap_or(0)));
        }
    }
    let mut found = Vec::new();
    for tidy in [SCALE / 100, SCALE / 1_000, 1] {
        let near = |share: i64| (share + share.signum() * tidy / 2) / tidy * tidy;
        let stats = with(left.iter().map(|&(at, _, share)| (at, near(share))).collect())?;
        left.retain(|&(at, value, share)| {
            let met = tidy == 1 || stats[at] == value;
            if met {
                found.push((at, near(share)));
            }
            !met
        });
    }
    let names = stat_metadata()?;
    Ok(found.into_iter().filter_map(|(at, share)| Some((names.get(at)?.0.to_owned(), share))).collect())
}

pub fn support_need(content: &Content, rules: &Rules, design: &Design, kind: &UnitType) -> Result<i64, String> {
    let held = hull(content, design)?;
    let weight = held.naval_dominance_factor.clone().or_else(|| archetype(content, held).naval_dominance_factor.clone()).transpose()?.unwrap_or(0);
    let stats = compose(content, design, &[])?.stats;
    let stat = |name: &str, after: usize| Ok::<_, String>(stat_index(name.as_bytes())?.and_then(|index| stats.get(index + after)).copied().unwrap_or(0));
    let hangar = stat("carrier_size", usize::from(kind.role == Role::Submarine))?;
    let power = rules.support.power.of([weight, stat("naval_range", 0)?, stat("naval_speed", 0)?, hangar, stat("hg_attack", 0)?]);
    Ok((rules.support.share.wrapping_mul(power) / SCALE).div_euclid(SCALE))
}

pub fn crew(content: &Content, design: &Design) -> i32 {
    let amount = hull(content, design).ok().and_then(|hull| {
        hull.manpower.clone().or_else(|| archetype(content, hull).manpower.clone())
    });
    amount.and_then(Result::ok).and_then(|amount| i32::try_from(amount).ok()).unwrap_or(0)
}

pub fn offensive(content: &Content, design: &Design) -> bool {
    let held = hull(content, design).ok().and_then(|hull| hull.offensive_weapons.or(archetype(content, hull).offensive_weapons));
    held.unwrap_or(true)
}

pub(crate) fn ship_stats(equipment: &[i64], unit: &UnitType, bonuses: &StatList, minimum_speed: i64) -> Result<Stats, String> {
    let mut own = unit.stats.clone();
    for (&index, &value) in bonuses {
        *own.entry(index).or_default() += value;
    }
    let stats = variant_stats(&crate::units::combined(equipment, &own), minimum_speed)?;
    Ok(Stats { profile_factor: unit.profile_factor, ..stats })
}

pub fn variant_stats(held: &[i64], minimum_speed: i64) -> Result<Stats, String> {
    let mut stats = Stats::default();
    for (stat, name) in Stat::ALL {
        let index = stat_index(name.as_bytes())?.ok_or_else(|| format!("the game has no {name} stat"))?;
        *stats.held(stat) = held.get(index).copied().unwrap_or(0);
    }
    stats.speed = stats.speed.max(minimum_speed);
    Ok(stats)
}
