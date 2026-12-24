use content_reader_key_names::unit_leader::{SubUnit, SubUnits, sub_unit_files, sub_units};
use content_reader_layers::ResolvedLayers;
use content_reader_parser::parser::{self, Item};
use content_reader_script::equipment_stats::{stat_metadata, unit_bonus_stat_index};
use content_reader_script::modifiers::{Modifiers, read_fixed5};
use game_base::fixed5::SCALE;
use game_naval::targeting::Role;
use std::collections::{BTreeMap, BTreeSet};
use std::io;

pub type StatList = BTreeMap<usize, i64>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnitType {
    pub key: String,
    pub sprite: String,
    pub rank: [i32; 2],
    pub role: Role,
    pub categories: BTreeSet<String>,
    pub needs: Vec<String>,
    pub needs_modules: BTreeSet<String>,
    pub stats: StatList,
    pub profile_factor: i64,
    pub part_vulnerability: i64,
    pub parts: Vec<String>,
    pub priority: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartType {
    pub key: String,
    pub penalties: StatList,
    pub modifiers: Modifiers,
    pub strength_loss: i64,
    pub organisation_loss: i64,
    pub strength_factor: i64,
    pub organisation_factor: i64,
    pub weight: i64,
    pub base_instances: i64,
    pub instances_per_module: i64,
    pub most_instances: i64,
}

fn word(item: &Item) -> Option<String> {
    item.keyword().map(|key| String::from_utf8_lossy(&key.folded()).into_owned())
}

pub fn words(items: &[Item]) -> impl Iterator<Item = String> + '_ {
    items.iter().filter_map(|item| item.value.scalar()).map(|bytes| String::from_utf8_lossy(bytes).to_ascii_lowercase())
}

fn block(item: &Item) -> &[Item] {
    item.value.items().unwrap_or_default()
}

pub fn stats_in(items: &[Item]) -> io::Result<StatList> {
    let mut stats = StatList::new();
    for item in items {
        if let Some(key) = word(item)
            && let Some(index) = unit_bonus_stat_index(key.as_bytes()).map_err(io::Error::other)?
            && let Some(value) = read_fixed5(item)
        {
            stats.insert(index, value);
        }
    }
    Ok(stats)
}

pub fn flat(index: usize) -> bool {
    matches!(index, 0 | 6..=16 | 35..=43 | 56..=61 | 65..=67 | 69 | 70 | 74 | 75)
}

pub fn improved(index: usize, held: i64, unit: &StatList) -> i64 {
    let bonus = unit.get(&index).copied().unwrap_or(0);
    let scaled = (bonus + SCALE).wrapping_mul(held) / SCALE;
    if flat(index) { scaled + bonus } else { scaled }
}

pub fn before_improving(index: usize, held: i64, unit: &StatList) -> i64 {
    let bonus = unit.get(&index).copied().unwrap_or(0);
    let (scaled, share) = (if flat(index) { held - bonus } else { held }, (bonus + SCALE).max(1));
    (scaled * SCALE + share - 1) / share
}

pub fn combined(equipment: &[i64], unit: &StatList) -> Result<Vec<i64>, String> {
    let mut held: Vec<i64> = equipment.iter().enumerate().map(|(index, &held)| improved(index, held, unit)).collect();
    let factor = unit_bonus_stat_index(b"max_strength_factor")?.and_then(|index| unit.get(&index));
    if let Some((factor, strength)) = factor.zip(unit_bonus_stat_index(b"max_strength")?.and_then(|index| held.get_mut(index))) {
        *strength = (factor + SCALE).wrapping_mul(*strength) / SCALE;
    }
    Ok(held)
}

fn role(types: &BTreeSet<String>) -> Option<Role> {
    let is = |name: &str| types.contains(name);
    if is("submarine") {
        Some(Role::Submarine)
    } else if is("screen_ship") {
        Some(Role::Screen)
    } else if is("carrier") || is("mothership") {
        Some(Role::Carrier)
    } else if is("capital_ship") {
        Some(Role::Capital)
    } else if is("support_ship") {
        Some(Role::Support)
    } else {
        None
    }
}

fn needed_modules(items: &[Item], into: &mut BTreeSet<String>) {
    for item in items {
        if item.value.items().is_some() {
            needed_modules(block(item), into);
        } else if let Some(key) = word(item) {
            into.insert(key);
        }
    }
}

fn rank(listed: &SubUnits, key: &str) -> [i32; 2] {
    let at = match listed.get(key) {
        SubUnit::Index(at) => i32::try_from(at).unwrap_or(i32::MAX),
        SubUnit::Unknown | SubUnit::Uncertain(_) => -1,
    };
    [listed.category(key.as_bytes()).unwrap_or_default() as i32, at]
}

fn unit(item: &Item, key: String, listed: &SubUnits) -> io::Result<Option<UnitType>> {
    let fields = block(item);
    let mut categories = BTreeSet::new();
    let (mut needs, mut modules, mut parts) = (Vec::new(), BTreeSet::new(), Vec::new());
    let (mut sprite, mut profile, mut vulnerability, mut priority) = (key.clone(), SCALE, SCALE, 0);
    for field in fields {
        match word(field).as_deref() {
            Some("type" | "categories") => categories.extend(words(block(field))),
            Some("need" | "need_equipment") => needs.extend(block(field).iter().filter_map(word)),
            Some("need_equipment_modules") => needed_modules(block(field), &mut modules),
            Some("critical_parts") => parts.extend(words(block(field))),
            Some("sprite") => {
                if let Some(value) = field.value.scalar_str() {
                    value.clone_into(&mut sprite);
                }
            }
            Some("hit_profile_mult") => profile = read_fixed5(field).unwrap_or(SCALE),
            Some("critical_part_damage_chance_mult") => vulnerability = read_fixed5(field).unwrap_or(SCALE),
            Some("priority") => priority = read_fixed5(field).unwrap_or(0),
            _ => {}
        }
    }
    Ok(role(&categories).map(|role| UnitType {
        sprite,
        rank: rank(listed, &key),
        role,
        categories,
        needs,
        needs_modules: modules,
        stats: stats_in(fields).unwrap_or_default(),
        profile_factor: profile,
        part_vulnerability: vulnerability,
        parts,
        priority,
        key,
    }))
}

fn part(item: &Item, key: String) -> io::Result<PartType> {
    let mut part = PartType {
        key,
        penalties: StatList::new(),
        modifiers: Modifiers::default(),
        strength_loss: 0,
        organisation_loss: 0,
        strength_factor: SCALE,
        organisation_factor: SCALE,
        weight: SCALE,
        base_instances: 1,
        instances_per_module: 1,
        most_instances: -1,
    };
    for field in block(item) {
        let whole = || read_fixed5(field).map(|value| value / SCALE);
        match word(field).as_deref() {
            Some("stat_penalties") => part.penalties = stats_in(block(field))?,
            Some("modifier") => part.modifiers.read_all(block(field)),
            Some("str_damage") => part.strength_loss = read_fixed5(field).unwrap_or(0),
            Some("org_damage") => part.organisation_loss = read_fixed5(field).unwrap_or(0),
            Some("str_damage_multiplier") => part.strength_factor = read_fixed5(field).unwrap_or(SCALE),
            Some("org_damage_multiplier") => part.organisation_factor = read_fixed5(field).unwrap_or(SCALE),
            Some("chance") => part.weight = read_fixed5(field).unwrap_or(SCALE),
            Some("base_damage_instance") => part.base_instances = whole().unwrap_or(1),
            Some("damage_instance_per_added_module") => part.instances_per_module = whole().unwrap_or(1),
            Some("max_damage_instance") => part.most_instances = whole().unwrap_or(-1),
            _ => {}
        }
    }
    Ok(part)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flyer {
    pub key: String,
    pub names: BTreeSet<String>,
    pub needs: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Units {
    pub types: BTreeMap<String, UnitType>,
    pub flyers: Vec<Flyer>,
    pub parts: BTreeMap<String, PartType>,
    pub module_parts: BTreeMap<String, Vec<String>>,
    pub module_types: BTreeMap<String, String>,
    pub supports: BTreeMap<String, Vec<(String, i64)>>,
}

pub fn read(layers: &ResolvedLayers) -> io::Result<Units> {
    stat_metadata().map_err(io::Error::other)?;
    let mut units = Units::default();
    let listed = sub_units(layers)?;
    let mut categories: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for path in sub_unit_files(layers)? {
        let document = parser::parse(&path.read(layers)?).map_err(|error| io::Error::other(format!("{path}: {error}")))?;
        for root in &document.items {
            for item in block(root) {
                let Some(key) = word(item) else { continue };
                if root.keyword_is("sub_units") {
                    if let Some(unit) = unit(item, key.clone(), &listed)? {
                        units.types.insert(key, unit);
                    } else {
                        let held = block(item).iter().filter(|field| field.keyword_is("categories"));
                        categories.insert(key, held.flat_map(|field| words(block(field))).collect());
                    }
                } else if root.keyword_is("critical_parts") {
                    units.parts.insert(key.clone(), part(item, key)?);
                }
            }
        }
    }
    for unit in listed.in_content_order() {
        let Some(needs) = listed.air_wing(unit).ok().and_then(|wing| wing.first_requirement.clone()) else { continue };
        let key = String::from_utf8_lossy(unit).into_owned();
        let folded = key.to_ascii_lowercase();
        let mut names = categories.remove(&folded).unwrap_or_default();
        names.insert(folded);
        units.flyers.push(Flyer { key, names, needs });
    }
    for path in layers.directory_files("common/units/equipment/modules", ".txt")? {
        let document = parser::parse(&path.read(layers)?).map_err(|error| io::Error::other(format!("{path}: {error}")))?;
        for root in document.items.iter().filter(|root| root.keyword_is("equipment_modules")) {
            for item in block(root) {
                let Some(key) = word(item) else { continue };
                for field in block(item) {
                    match word(field).as_deref() {
                        Some("critical_parts") => {
                            units.module_parts.insert(key.clone(), words(block(field)).collect());
                        }
                        Some("add_equipment_type") => {
                            if let Some(added) = field.value.scalar_str() {
                                units.module_types.insert(key.clone(), added.to_ascii_lowercase());
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    units.supports = supports(layers)?;
    Ok(units)
}

struct Hull {
    parents: Vec<String>,
    supports: Vec<(String, i64)>,
}

fn supports(layers: &ResolvedLayers) -> io::Result<BTreeMap<String, Vec<(String, i64)>>> {
    let mut hulls: BTreeMap<String, Hull> = BTreeMap::new();
    for path in layers.directory_files("common/units/equipment", ".txt")? {
        let document = parser::parse(&path.read(layers)?).map_err(|error| io::Error::other(format!("{path}: {error}")))?;
        for item in document.items.iter().filter(|root| root.keyword_is("equipments")).flat_map(block) {
            let Some(key) = word(item) else { continue };
            let mut hull = Hull { parents: Vec::new(), supports: Vec::new() };
            for field in block(item) {
                match word(field).as_deref() {
                    Some("parent") => hull.parents.splice(0..0, field.value.scalar_str().map(str::to_ascii_lowercase)).for_each(drop),
                    Some("archetype") => hull.parents.extend(field.value.scalar_str().map(str::to_ascii_lowercase)),
                    Some("modifier_stat") => hull.supports.extend(support(block(field))),
                    _ => {}
                }
            }
            hulls.insert(key, hull);
        }
    }
    let given = |key: &str| {
        let mut key = key;
        for _ in 0..=hulls.len() {
            let hull = hulls.get(key)?;
            if !hull.supports.is_empty() {
                return Some(hull.supports.clone());
            }
            key = hull.parents.iter().find(|parent| hulls.contains_key(*parent))?;
        }
        None
    };
    Ok(hulls.keys().filter_map(|key| Some((key.clone(), given(key)?))).collect())
}

fn support(fields: &[Item]) -> Option<(String, i64)> {
    let field = |name: &str| fields.iter().find(|field| field.keyword_is(name));
    let kind = field("type")?.value.scalar_str()?;
    let modifier = field("modifier")?.value.scalar_str()?.to_ascii_lowercase();
    kind.eq_ignore_ascii_case("naval_support").then_some((modifier, read_fixed5(field("value")?)? / SCALE))
}
