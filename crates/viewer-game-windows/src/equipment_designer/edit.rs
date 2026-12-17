use content_reader_key_names::equipment::{CountKey, Database, DesignParts, Equipment, MissionGroup, MissionTerm, ModularPlane, ModuleDesign, ModuleProblem, ModuleSlot, ModuleXpRules, ResourcePool, StatComponents, StatGroup, UpgradeCurrency, UpgradeXpRules, module_save_xp};
use content_reader_localisation::localisation::{Argument, Localisation};
use content_reader_parser::parser::{Item, Operator};
use content_reader_script::equipment_stats::{category_mask, category_names, stat_metadata};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Edit {
    #[serde(default, rename = "f", skip_serializing_if = "BTreeMap::is_empty")]
    pub fit: BTreeMap<String, Option<String>>,
    #[serde(default, rename = "p", skip_serializing_if = "Option::is_none")]
    pub pick: Option<Pick>,
    #[serde(default, rename = "l", skip_serializing_if = "BTreeMap::is_empty")]
    pub levels: BTreeMap<String, u8>,
    #[serde(default, rename = "r", skip_serializing_if = "Option::is_none")]
    pub role: Option<u64>,
    #[serde(default, rename = "o", skip_serializing_if = "std::ops::Not::not")]
    pub roles_open: bool,
    #[serde(default, rename = "h", skip_serializing_if = "Option::is_none")]
    pub hover: Option<Hover>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Pick {
    #[serde(rename = "s")]
    pub slot: String,
    #[serde(default, rename = "c", skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Hover {
    #[serde(rename = "s")]
    pub slot: String,
    #[serde(default, rename = "m", skip_serializing_if = "Option::is_none")]
    pub module: Option<String>,
}

impl Edit {
    pub fn read(view: Option<&str>) -> Result<Self, String> {
        match view.filter(|view| !view.is_empty()) {
            None => Ok(Self::default()),
            Some(view) => serde_json::from_str(view).map_err(|error| format!("The designer's edit '{view}' cannot be read: {error}")),
        }
    }

    pub fn view(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn edited(&self) -> bool {
        !self.fit.is_empty() || !self.levels.is_empty() || self.role.is_some()
    }

    pub fn toggling_roles(&self) -> Self {
        Self { roles_open: !self.roles_open, pick: None, ..self.clone() }
    }

    pub fn choosing_role(&self, mask: u64, recorded: u64) -> Self {
        Self { role: (mask != recorded).then_some(mask), roles_open: false, pick: None, ..self.clone() }
    }

    pub fn leveled(&self, upgrade: &str, level: u8, recorded: Option<u8>) -> Self {
        let mut levels = self.levels.clone();
        if Some(level) == recorded {
            levels.remove(upgrade);
        } else {
            levels.insert(upgrade.to_owned(), level);
        }
        Self { levels, pick: None, ..self.clone() }
    }

    pub fn module<'a>(&'a self, slot: &str, recorded: Option<&'a str>) -> Option<&'a str> {
        match self.fit.get(slot) {
            Some(fitted) => fitted.as_deref(),
            None => recorded,
        }
    }

    pub fn opening(&self, slot: &str) -> Self {
        Self { pick: Some(Pick { slot: slot.to_owned(), category: None }), roles_open: false, ..self.clone() }
    }

    pub fn browsing(&self, category: Option<&str>) -> Self {
        let pick = self.pick.as_ref().map(|pick| Pick { slot: pick.slot.clone(), category: category.map(str::to_owned) });
        Self { pick, ..self.clone() }
    }

    pub fn closed(&self) -> Self {
        Self { pick: None, ..self.clone() }
    }

    pub fn fitting(&self, slot: &str, module: Option<&str>, recorded: Option<&str>) -> Self {
        let mut fit = self.fit.clone();
        if module == recorded {
            fit.remove(slot);
        } else {
            fit.insert(slot.to_owned(), module.map(str::to_owned));
        }
        Self { fit, pick: None, roles_open: false, ..self.clone() }
    }

    pub fn hovering(&self, slot: &str, module: Option<&str>) -> Self {
        Self { hover: Some(Hover { slot: slot.to_owned(), module: module.map(str::to_owned) }), ..self.clone() }
    }

    pub fn without_hover(mut self) -> (Self, Option<Hover>) {
        let hover = self.hover.take();
        (self, hover)
    }

    pub fn previewed(&self, hover: &Hover, recorded: Option<&str>) -> Self {
        self.fitting(&hover.slot, hover.module.as_deref(), recorded)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    Remove,
    Category(String),
    Module(String),
}

pub fn allowed(rule: &ModuleSlot, module_category: &[u8]) -> bool {
    rule.categories.iter().any(|category| category.eq_ignore_ascii_case(module_category))
}

fn chain_root<'a>(database: &'a Database, module: &'a str) -> &'a str {
    let mut at = module;
    let mut seen = BTreeSet::new();
    while seen.insert(at) {
        match database.module_design(at).map(|design| design.parent.as_slice()).filter(|parent| !parent.is_empty()).and_then(|parent| std::str::from_utf8(parent).ok()) {
            Some(parent) if database.module_design(parent).is_some() => at = parent,
            _ => break,
        }
    }
    at
}

pub struct Listing {
    pub entries: Vec<Entry>,
    pub groups: Vec<(String, Vec<String>)>,
}

pub fn listing(database: &Database, rule: &ModuleSlot, unlocked: &[String], current: Option<&str>, category: Option<&str>) -> Listing {
    let mut groups: Vec<(String, Vec<&str>)> = Vec::new();
    let mut seen = BTreeSet::new();
    for module in unlocked {
        let Some(design) = database.module_design(module) else { continue };
        if !allowed(rule, &design.category) || !seen.insert(module.as_str()) {
            continue;
        }
        let name = String::from_utf8_lossy(&design.category).into_owned();
        match groups.iter_mut().find(|(held, _)| *held == name) {
            Some((_, members)) => members.push(module),
            None => groups.push((name, vec![module])),
        }
    }
    for (_, members) in &mut groups {
        members.sort_by(|a, b| {
            let (ra, rb) = (chain_root(database, a), chain_root(database, b));
            if ra == rb { a.cmp(b) } else { ra.cmp(rb) }
        });
    }
    let mut entries = Vec::new();
    if !rule.required && current.is_some() {
        entries.push(Entry::Remove);
    }
    let chosen = match (groups.len(), category) {
        (1, _) => Some(0),
        (_, Some(category)) => groups.iter().position(|(name, _)| name == category),
        _ => None,
    };
    match chosen {
        Some(at) => entries.extend(groups[at].1.iter().map(|module| Entry::Module((*module).to_owned()))),
        None => entries.extend(groups.iter().map(|(name, _)| Entry::Category(name.clone()))),
    }
    let groups = groups.into_iter().map(|(name, members)| (name, members.into_iter().map(str::to_owned).collect())).collect();
    Listing { entries, groups }
}

pub fn every_module(database: &Database, rule: &ModuleSlot) -> Vec<String> {
    rule.categories
        .iter()
        .flat_map(|category| database.all_module_designs().filter(move |(_, design, _)| design.category.eq_ignore_ascii_case(category)).map(|(name, _, _)| String::from_utf8_lossy(name).to_ascii_lowercase()))
        .collect()
}

pub fn reachable(design: Option<&content_reader_key_names::equipment::UpgradeDesign>, level: u8, researched: Option<&Result<BTreeSet<String>, String>>) -> Result<(), String> {
    let design = design.ok_or("The upgrade is not in the recorded content")?;
    if design.max_level.is_some_and(|max| level > max) || design.max_level.is_none() {
        return Err(format!("The upgrade goes no higher than level {}", design.max_level.unwrap_or(0)));
    }
    let Some(researched) = researched else { return Ok(()) };
    for (needed_from, techs) in &design.level_requirements {
        if *needed_from > level {
            continue;
        }
        let techs = techs.as_ref().map_err(Clone::clone)?;
        let researched = researched.as_ref().map_err(Clone::clone)?;
        if let Some(missing) = techs.iter().map(|tech| String::from_utf8_lossy(tech).into_owned()).find(|tech| !researched.contains(tech)) {
            return Err(format!("Level {needed_from} needs the technology {missing}"));
        }
    }
    Ok(())
}

pub fn can_raise(design: Option<&content_reader_key_names::equipment::UpgradeDesign>, level: u8, researched: &Result<BTreeSet<String>, String>) -> Result<bool, String> {
    let design = design.ok_or("The upgrade is not in the recorded content")?;
    let Some(next) = design.max_level.filter(|&max| level < max).map(|_| level + 1) else { return Ok(false) };
    for (needed_from, techs) in &design.level_requirements {
        if *needed_from > next {
            continue;
        }
        let techs = techs.as_ref().map_err(Clone::clone)?;
        let researched = researched.as_ref().map_err(Clone::clone)?;
        if techs.iter().any(|tech| !researched.contains(String::from_utf8_lossy(tech).as_ref())) {
            return Ok(false);
        }
    }
    Ok(true)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UpgradeSave {
    Rename,
    Save,
}

pub fn upgrade_save(raisable: &Result<bool, String>, company: &Result<bool, String>, arms_against_tyranny: &Result<bool, String>, cost: &Result<i64, String>) -> Result<UpgradeSave, String> {
    let named = match (raisable, company) {
        (Ok(true), _) | (_, Ok(true)) => Ok(true),
        (Ok(false), Ok(false)) => Ok(false),
        (Err(why), _) | (_, Err(why)) => Err(why.clone()),
    };
    let priced = match &named {
        Ok(true) => true,
        Ok(false) => arms_against_tyranny.clone()?,
        Err(why) => {
            if !arms_against_tyranny.clone()? {
                return Err(why.clone());
            }
            true
        }
    };
    if !priced {
        return Ok(UpgradeSave::Rename);
    }
    match (cost, &named) {
        (Ok(cost), _) if *cost > 0 => Ok(UpgradeSave::Save),
        (_, Ok(true)) => Ok(UpgradeSave::Save),
        (Ok(_), Ok(false)) => Ok(UpgradeSave::Rename),
        (Err(why), _) | (_, Err(why)) => Err(why.clone()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Validity {
    Breaks,
    Fixes,
}

impl Validity {
    pub fn frame(self) -> i32 {
        match self {
            Self::Breaks => 1,
            Self::Fixes => 2,
        }
    }
}

pub struct Fitting<'a> {
    pub database: &'a Database,
    pub equipment: &'a Equipment,
    pub slots: Vec<(&'a str, Option<&'a str>)>,
}

impl Fitting<'_> {
    fn valid(&self, change: Option<(&str, Option<&str>)>) -> Option<bool> {
        self.problems(change).map(|problems| problems.is_empty())
    }

    pub fn problems(&self, change: Option<(&str, Option<&str>)>) -> Option<Vec<ModuleProblem>> {
        let defaults = self.database.default_modules(self.equipment).ok()?;
        let assignments: Vec<content_reader_key_names::equipment::Assignment<'_>> = self
            .slots
            .iter()
            .filter_map(|&(slot, module)| {
                let module = match change {
                    Some((changed, to)) if changed == slot => to,
                    _ => module,
                };
                match module {
                    Some(module) => Some(content_reader_key_names::equipment::Assignment { slot: slot.as_bytes(), module: module.as_bytes(), active: true }),
                    None => defaults.iter().any(|(held, _)| held.eq_ignore_ascii_case(slot.as_bytes())).then_some(content_reader_key_names::equipment::Assignment { slot: slot.as_bytes(), module: b"", active: false }),
                }
            })
            .collect();
        self.database.validate_modules(self.equipment, &assignments).ok().map(|validity| validity.problems)
    }

    pub fn validity(&self, slot: &str, module: Option<&str>) -> Option<Validity> {
        match (self.valid(None)?, self.valid(Some((slot, module)))?) {
            (true, false) => Some(Validity::Breaks),
            (false, true) => Some(Validity::Fixes),
            _ => None,
        }
    }

    pub fn fixed_by_any<'m>(&self, slot: &str, mut modules: impl Iterator<Item = &'m str>) -> bool {
        self.valid(None) == Some(false) && modules.any(|module| self.valid(Some((slot, Some(module)))) == Some(true))
    }
}

pub struct RoleIcons {
    pub weapons: u64,
    pub base: Option<String>,
    pub show_base_forbids: bool,
    pub show_specialised_forbids: bool,
}

impl RoleIcons {
    fn icon(&self, mask: u64) -> Option<String> {
        let name = if mask & self.weapons != 0 {
            let names = content_reader_script::equipment_stats::category_names(mask).ok()?;
            names.iter().copied().find(|name| content_reader_script::equipment_stats::category_mask(name) == Some(mask)).or_else(|| names.first().copied())?
        } else {
            self.base.as_deref()?
        };
        Some(format!("{}{name}_texticon ", viewer_native_gui::native_text::ICON))
    }

    fn each(&self, mask: u64) -> String {
        (0..u64::BITS).map(|bit| 1u64 << bit).filter(|bit| mask & bit != 0 && bit & self.weapons != 0).filter_map(|bit| self.icon(bit)).collect()
    }

    pub fn allowed(&self, module: &content_reader_key_names::equipment::ModuleDesign) -> String {
        self.each(module.allow_types)
    }

    pub fn forbidden<'a>(&self, module: &content_reader_key_names::equipment::ModuleDesign, fitted: impl Iterator<Item = &'a content_reader_key_names::equipment::ModuleDesign>) -> String {
        let mut text = String::new();
        if self.show_base_forbids {
            let exact = (module.forbid_exact_types != 0).then_some(module.forbid_exact_types);
            let by_category = fitted.map(|held| held.forbid_exact_for_category.iter().find(|(category, _)| category.eq_ignore_ascii_case(&module.category)).map_or(0, |(_, mask)| *mask));
            text.extend(exact.into_iter().chain(by_category).filter(|mask| *mask != 0).filter_map(|mask| self.icon(mask)));
        }
        if self.show_specialised_forbids {
            text.push_str(&self.each(module.forbid_types));
        }
        text
    }
}

pub fn family_archetype<'a>(database: &'a Database, equipment: &Equipment) -> Option<&'a str> {
    database.equipment.get(equipment.family).and_then(|family| family.archetype).and_then(|at| database.equipment.get(at)).and_then(|archetype| archetype.name_str().ok())
}

pub fn role_equipment<'a>(database: &'a Database, equipment: &'a Equipment, mask: u64, added: u64) -> Option<&'a Equipment> {
    let copies: Vec<&Equipment> = database.equipment.iter().filter(|candidate| !candidate.is_archetype && candidate.family == equipment.family).collect();
    let known = copies.iter().fold(0, |all, copy| all | database.category(copy));
    if added & !known != 0 {
        return None;
    }
    let wanted = mask & known;
    copies.into_iter().find(|copy| database.category(copy) == wanted)
}

fn module_named<'a>(database: &'a Database, name: &'a str) -> Result<(&'a [u8], &'a ModuleDesign), String> {
    database.module_design(name).map(|design| (name.as_bytes(), design)).ok_or_else(|| format!("Module {name} is not in the recorded content"))
}

pub fn experience(rules: &ModuleXpRules, database: &Database, target: Option<&str>, parent: Option<&str>, factor: &dyn Fn(&str) -> Result<i64, String>) -> Result<i64, String> {
    let Some(paying) = target.or(parent) else { return Ok(0) };
    let factor = factor(paying)?;
    let target = target.map(|name| module_named(database, name)).transpose()?;
    let source = parent.map(|name| module_named(database, name)).transpose()?;
    rules.slot(target, source, true, factor)
}

const COMMON_DESIGN_COST: &str = "equipment_upgrade_xp_cost";

fn branch_design_cost(currency: UpgradeCurrency) -> &'static str {
    match currency {
        UpgradeCurrency::Land => "land_equipment_upgrade_xp_cost",
        UpgradeCurrency::Naval => "naval_equipment_upgrade_xp_cost",
        UpgradeCurrency::Air => "air_equipment_upgrade_xp_cost",
    }
}

pub trait SaveFacts {
    fn rules(&self) -> Result<(ModuleXpRules, UpgradeXpRules), String>;
    fn modifier(&self, name: &str) -> Result<i64, String>;
    fn module_factor(&self, module: &str) -> Result<i64, String>;
    fn archetype_factor(&self, archetype: &str) -> Result<i64, String>;
    fn discount(&self) -> Result<i64, String>;
}

#[derive(Clone, Copy)]
pub struct Saving<'a> {
    pub database: &'a Database,
    pub slots: &'a [String],
    pub recorded: &'a BTreeMap<String, String>,
    pub unresolved: &'a BTreeMap<String, String>,
    pub edit: &'a Edit,
    pub upgrades: &'a [(String, Option<u8>, Option<u8>)],
    pub upgrades_missing: Option<&'a str>,
    pub licensed: bool,
    pub category: u64,
    pub archetype: &'a str,
}

pub fn save_cost(saving: &Saving<'_>, facts: &dyn SaveFacts) -> Result<i64, String> {
    use engine_executable::native_values::equipment_type::{PLANE_MASK, SHIP_MASK, TANK_MASK};
    let mut fits = Vec::new();
    for slot in saving.slots {
        let source = saving.recorded.get(slot).map(String::as_str);
        let target = saving.edit.module(slot, source);
        if target == source {
            continue;
        }
        if let Some(why) = saving.unresolved.get(slot) {
            return Err(why.clone());
        }
        fits.push((target, source));
    }
    let levels = changed_levels(saving)?;
    if fits.is_empty() && levels.is_empty() {
        return Ok(0);
    }
    let (module_rules, upgrade_rules) = facts.rules()?;
    let mut modules = 0_i64;
    for (target, source) in fits {
        let paying = target.or(source).unwrap_or_default();
        let factor = facts.module_factor(paying)?;
        let target = target.map(|name| module_named(saving.database, name)).transpose()?;
        let source = source.map(|name| module_named(saving.database, name)).transpose()?;
        modules = modules.wrapping_add(module_rules.slot(target, source, true, factor)?);
    }
    let upgrades = upgrade_xp(saving, facts, &upgrade_rules, &levels)?;
    let slots = if saving.licensed { modules.wrapping_mul(upgrade_rules.licensed_factor) / 100_000 } else { modules }.max(0);
    if upgrades.wrapping_add(slots) == 0 {
        return Ok(0);
    }
    let family = if saving.category & SHIP_MASK != 0 {
        Some(UpgradeCurrency::Naval)
    } else if saving.category & TANK_MASK != 0 {
        Some(UpgradeCurrency::Land)
    } else if saving.category & PLANE_MASK != 0 {
        Some(UpgradeCurrency::Air)
    } else {
        None
    };
    let family = family.map(|family| facts.modifier(branch_design_cost(family))).transpose()?.unwrap_or(0);
    Ok(module_save_xp(upgrades, modules, saving.licensed, upgrade_rules.licensed_factor, facts.modifier(COMMON_DESIGN_COST)?, family, facts.archetype_factor(saving.archetype)?, facts.discount()?))
}

fn changed_levels<'a>(saving: &Saving<'a>) -> Result<Vec<(&'a str, u8, u8)>, String> {
    if let Some(why) = saving.upgrades_missing.filter(|_| !saving.edit.levels.is_empty()) {
        return Err(why.to_owned());
    }
    let mut levels = Vec::new();
    for (key, recorded, edited) in saving.upgrades {
        match (recorded, edited) {
            _ if recorded == edited => {}
            (Some(from), Some(to)) => levels.push((key.as_str(), *from, *to)),
            _ => return Err(format!("the level of the upgrade {key}, which the recording does not hold")),
        }
    }
    Ok(levels)
}

fn upgrade_xp(saving: &Saving<'_>, facts: &dyn SaveFacts, rules: &UpgradeXpRules, levels: &[(&str, u8, u8)]) -> Result<i64, String> {
    let mut raw = 0_i64;
    for &(key, from, to) in levels {
        let design = saving.database.upgrade_design(key).ok_or_else(|| format!("Upgrade {key} is not in the recorded content"))?;
        raw = raw.wrapping_add(rules.change(design, from, to, saving.licensed)?);
    }
    if raw == 0 {
        return Ok(0);
    }
    let currency = match saving.upgrades.first() {
        None => UpgradeCurrency::Land,
        Some((key, _, _)) => saving.database.upgrade_design(key).ok_or_else(|| format!("Upgrade {key} is not in the recorded content"))?.currency,
    };
    Ok(rules.finish(raw, facts.modifier(COMMON_DESIGN_COST)?, facts.modifier(branch_design_cost(currency))?, facts.archetype_factor(saving.archetype)?, saving.licensed))
}

pub fn upgrade_save_cost(saving: &Saving<'_>, facts: &dyn SaveFacts, dlc_mask: Result<u32, String>) -> Result<i64, String> {
    use engine_executable::native_values::{
        dlc_feature::{BY_BLOOD_ALONE, MAN_THE_GUNS, NO_STEP_BACK},
        equipment_type::{PLANE_MASK, SHIP_MASK, TANK_MASK},
    };
    let levels = changed_levels(saving)?;
    if levels.is_empty() {
        return Ok(0);
    }
    let (_, rules) = facts.rules()?;
    let cost = upgrade_xp(saving, facts, &rules, &levels)?;
    let family = [(TANK_MASK, NO_STEP_BACK), (PLANE_MASK, BY_BLOOD_ALONE), (SHIP_MASK, MAN_THE_GUNS)];
    let held = family.iter().filter(|(mask, _)| saving.category & mask != 0).map(|&(_, dlc)| dlc).collect::<Vec<_>>();
    if held.is_empty() {
        return Ok(cost);
    }
    let mask = dlc_mask.map_err(|why| format!("the recording's DLC, which decides whether the design's templates discount it ({why})"))?;
    if held.iter().all(|&dlc| mask & dlc != 0) {
        return Ok(cost);
    }
    Ok(cost.wrapping_mul(100_000 - facts.discount()?.clamp(0, 100_000)) / 100_000)
}

pub struct Composed {
    pub stats: Vec<i64>,
    pub missions: Vec<MissionGroup>,
    pub excluded: Vec<(String, u32)>,
    pub resources: Vec<(String, i64)>,
}

pub struct Plane {
    pub thrust_agility: i64,
    pub single_naval_armament: bool,
}

pub struct Parts<'a> {
    pub database: &'a Database,
    pub equipment: &'a Equipment,
    pub stat_count: usize,
    pub bonuses: &'a [Vec<(usize, i64)>],
    pub organisation: &'a [(usize, i64)],
    pub upgrades: &'a [(String, u8)],
    pub modules: &'a [String],
    pub plane: bool,
    pub modular_plane: Option<Plane>,
    pub max_resources: usize,
}

fn mission_terms<'a>(database: &'a Database, modules: &'a [String]) -> Result<Vec<MissionTerm<'a>>, String> {
    let mut terms = Vec::new();
    for name in modules {
        let Some(design) = database.module_design(name) else { continue };
        for (limits, group) in &design.mission_terms {
            if let Some((_, why)) = group.unread.first() {
                return Err(format!("Module {name}: {why}"));
            }
            let mut mask = 0;
            for limit in limits {
                mask |= content_reader_key_names::equipment::mission_mask(limit).map_err(|why| format!("Module {name}: {why}"))?;
            }
            terms.push(MissionTerm { module: name.as_bytes(), category: &design.category, mask, group });
        }
    }
    Ok(terms)
}

pub fn compose(parts: &Parts<'_>) -> Result<Composed, String> {
    let database = parts.database;
    let mut upgrades: Vec<(&StatGroup, u8)> = Vec::with_capacity(parts.upgrades.len());
    let mut pool: Vec<(String, i64)> = Vec::new();
    let add = |pool: &mut Vec<(String, i64)>, resources: &ResourcePool| -> Result<(), String> {
        for (name, amount) in resources {
            let amount = amount.clone()?;
            let name = String::from_utf8_lossy(name).into_owned();
            match pool.iter_mut().find(|(held, _)| *held == name) {
                Some(entry) => entry.1 = entry.1.wrapping_add(amount),
                None => pool.push((name, amount)),
            }
        }
        Ok(())
    };
    if let Some(archetype) = parts.equipment.archetype.and_then(|at| database.equipment.get(at)).filter(|archetype| !std::ptr::eq(*archetype, parts.equipment)) {
        add(&mut pool, &archetype.resources)?;
    }
    for (name, amount) in &parts.equipment.resources {
        let (name, amount) = (String::from_utf8_lossy(name).into_owned(), amount.clone()?);
        match pool.iter_mut().find(|(held, _)| *held == name) {
            Some(entry) => entry.1 = amount,
            None => pool.push((name, amount)),
        }
    }
    for (name, level) in parts.upgrades {
        let group = database.upgrade_stats(name).ok_or_else(|| format!("Upgrade {name} is not in the recorded content"))?;
        upgrades.push((group, *level));
        if let Some(design) = database.upgrade_design(name)
            && let Some((_, resources)) = design.resource_thresholds.iter().filter(|(threshold, _)| *threshold <= *level).max_by_key(|(threshold, _)| *threshold)
        {
            add(&mut pool, resources)?;
        }
    }
    let mut modules = Vec::with_capacity(parts.modules.len());
    for name in parts.modules {
        let group = database.module_stats(name).ok_or_else(|| format!("Module {name} is not in the recorded content"))?;
        if let Some((_, why)) = group.unread.first() {
            return Err(format!("Module {name}: {why}"));
        }
        modules.push(group);
        if let Some(design) = database.module_design(name) {
            add(&mut pool, &design.build_resources)?;
        }
    }
    let terms = match parts.modular_plane {
        Some(_) => mission_terms(database, parts.modules)?,
        None => Vec::new(),
    };
    let composed = StatComponents::compose(&DesignParts {
        equipment: parts.equipment,
        stat_count: parts.stat_count,
        bonuses: parts.bonuses,
        organisation: parts.organisation,
        upgrades: &upgrades,
        modules: &modules,
        plane: parts.plane,
        modular_plane: parts.modular_plane.as_ref().map(|plane| ModularPlane { thrust_agility: plane.thrust_agility, single_naval_armament: plane.single_naval_armament, missions: &terms }),
        committed: false,
    })
    .map_err(str::to_owned)?;
    pool.retain(|(_, amount)| *amount > 0);
    while pool.len() > parts.max_resources {
        let smallest = pool.iter().enumerate().min_by_key(|(_, (_, amount))| *amount).map_or(0, |(at, _)| at);
        pool.remove(smallest);
    }
    for (_, amount) in &mut pool {
        *amount = *amount / 100_000 * 100_000;
    }
    pool.retain(|(_, amount)| *amount > 0);
    let excluded = composed.excluded.into_iter().map(|(module, mask)| (String::from_utf8_lossy(&module).into_owned(), mask)).collect();
    Ok(Composed { stats: composed.stats, missions: composed.missions, excluded, resources: pool })
}

fn text(localisation: &Localisation, key: &str, args: &[(&str, Argument<'_>)]) -> Option<String> {
    if localisation.withheld(key).is_some() {
        return Some(content_reader_localisation::localisation::WITHHELD_TEXT.to_owned());
    }
    localisation.get(key)?;
    match localisation.localise_with_fallbacks(key.as_bytes(), args).0 {
        Ok(text) => Some(text).filter(|text| !text.is_empty()),
        Err(content_reader_localisation::localisation::Unlocalised { cause: content_reader_localisation::localisation::Cause::Withheld(_), .. }) => {
            Some(content_reader_localisation::localisation::WITHHELD_TEXT.to_owned())
        }
        Err(_) => None,
    }
}

pub(super) fn variant(localisation: &Localisation, key: &str) -> Option<String> {
    localisation.defines(key).then(|| text(localisation, key, &[])).flatten()
}

pub fn short_name(localisation: &Localisation, tag: &str, module: &str) -> String {
    variant(localisation, &format!("{}_{module}_short", tag.to_ascii_uppercase()))
        .or_else(|| [format!("{module}_short"), module.to_owned()].iter().find_map(|key| text(localisation, key, &[])))
        .unwrap_or_else(|| module.to_owned())
}

pub fn full_name(localisation: &Localisation, tag: &str, module: &str) -> String {
    variant(localisation, &format!("{}_{module}", tag.to_ascii_uppercase()))
        .or_else(|| text(localisation, module, &[]))
        .unwrap_or_else(|| module.to_owned())
}

pub fn slot_name(localisation: &Localisation, slot: &str) -> String {
    text(localisation, &format!("EQ_MOD_SLOT_{slot}_TITLE"), &[]).unwrap_or_else(|| slot.to_owned())
}

pub fn category_name(localisation: &Localisation, category: &str) -> String {
    text(localisation, &format!("EQ_MOD_CAT_{category}_TITLE"), &[]).unwrap_or_else(|| category.to_owned())
}

pub fn stat_lines(localisation: &Localisation, group: &StatGroup) -> Vec<String> {
    let metadata = stat_metadata();
    let indices: BTreeSet<usize> = group.add.iter().chain(&group.average).chain(&group.multiply).map(|term| term.index).collect();
    let term = |terms: &[content_reader_key_names::equipment::StatValue], index: usize| terms.iter().find(|term| term.index == index).map(|term| term.value);
    let mut lines = Vec::new();
    for index in indices {
        let Some(&(_, label, positive)) = metadata.get(index) else { continue };
        let mut parts = Vec::new();
        let value = |value: i64| text(localisation, &format!("{label}_VALUE"), &[("VALUE", Argument::Fixed5(value))]).unwrap_or_else(|| super::format_fixed5(value, 2));
        if let Some(add) = term(&group.add, index) {
            parts.push(value(add));
        }
        if let Some(average) = term(&group.average, index) {
            parts.push(format!("{}{}", value(average), text(localisation, "EQUIPMENT_MODULE_STAT_AVERAGED", &[]).map(|text| format!(" {text}")).unwrap_or_default()));
        }
        if let Some(multiply) = term(&group.multiply, index) {
            let fallback = if positive { "STAT_VALUE_CHANGE_PERC" } else { "STAT_VALUE_CHANGE_PERC_NEG" };
            let shown = [format!("{label}_MOD_VALUE"), fallback.to_owned()].iter().find_map(|key| text(localisation, key, &[("VALUE", Argument::Fixed5(multiply))])).unwrap_or_else(|| super::format_percent_fixed5(multiply, 1));
            parts.push(shown);
        }
        let label = text(localisation, label, &[]).unwrap_or_else(|| label.to_owned());
        lines.push(format!("{} {}", label.trim_end(), parts.join(", ")));
    }
    lines
}

pub struct Tip {
    pub title: String,
    pub body: Vec<String>,
}

pub struct TipContext<'a> {
    pub fitting: &'a Fitting<'a>,
    pub slot: &'a str,
    pub category: u64,
    pub archetype: &'a str,
    pub weapons: u64,
    pub ship: bool,
    pub blocked: Option<String>,
}

const MISSION_STAT_INDENT: &str = "   ";

pub fn coloured(colour: char, text: &str) -> String {
    use viewer_native_gui::native_text::COLOR;
    format!("{COLOR}{colour}{text}{COLOR}!")
}

fn said(localisation: &Localisation, key: &str, args: &[(&str, Argument<'_>)]) -> String {
    text(localisation, key, args).unwrap_or_else(|| key.to_owned())
}

fn ensure_newlines(out: &mut String, count: usize) {
    if out.is_empty() {
        return;
    }
    let held = out.chars().rev().take_while(|character| *character == '\n').count();
    out.extend(std::iter::repeat_n('\n', count.saturating_sub(held)));
}

fn bits(mask: u64) -> impl Iterator<Item = u64> {
    (0..u64::BITS).map(|bit| 1u64 << bit).filter(move |bit| mask & bit != 0)
}

pub fn role_key(category: u64, archetype: &str, defined: impl Fn(&str) -> bool) -> String {
    let names = category_names(category).unwrap_or_default();
    let ships = ["convoy", "capital_ship", "submarine", "screen_ship", "carrier", "support_ship"];
    let mut ship: Vec<&str> = names.iter().copied().filter(|name| ships.contains(name)).collect();
    ship.sort_unstable();
    let family = match ship.as_slice() {
        ["capital_ship"] => Some("ship_designer_capital_ship"),
        ["submarine"] => Some("ship_designer_submarine"),
        ["screen_ship"] => Some("ship_designer_screen"),
        ["carrier"] | ["capital_ship", "carrier"] => Some("ship_designer_carrier"),
        _ => None,
    };
    if let Some(family) = family {
        let specific = format!("{family}_{archetype}");
        return if defined(&specific) { specific } else { family.to_owned() };
    }
    let planes = ["fighter", "interceptor", "tactical_bomber", "strategic_bomber", "cas", "naval_bomber", "suicide", "scout_plane", "maritime_patrol_plane", "heavy_fighter"];
    let tank_roles = ["flame", "amphibious", "anti_air", "artillery", "anti_tank", "rocket"];
    match names.as_slice() {
        ["armor"] => format!("tank_designer_{archetype}"),
        [one] if planes.contains(one) => format!("plane_designer_{one}"),
        [first, second] if (*first == "armor" && tank_roles.contains(second)) || (*second == "armor" && tank_roles.contains(first)) => {
            format!("tank_designer_{}", if *first == "armor" { second } else { first })
        }
        _ => "unknown".to_owned(),
    }
}

pub fn role_name(localisation: &Localisation, category: u64, archetype: &str) -> String {
    let key = role_key(category, archetype, |key| localisation.get(key).is_some());
    said(localisation, &key, &[])
}

const MISSION_KEYS: [(&str, &str); 4] = [
    ("naval_mines_planting", "AIRWING_MISSION_TYPE_NAVAL_MINE_PLANTING"),
    ("naval_mines_sweeping", "AIRWING_MISSION_TYPE_NAVAL_MINE_SWEEPING"),
    ("barrage_mission", "AIRWING_MISSION_TYPE_BARRAGE"),
    ("sam_mission", "AIRWING_MISSION_TYPE_SAM"),
];

fn mission_key(mission: &str) -> String {
    MISSION_KEYS
        .iter()
        .find(|(script, _)| script.eq_ignore_ascii_case(mission))
        .map_or_else(|| format!("AIRWING_MISSION_TYPE_{}", mission.to_ascii_uppercase()), |(_, key)| (*key).to_owned())
}

fn mission_name(localisation: &Localisation, mission: &[u8]) -> String {
    let name = String::from_utf8_lossy(mission);
    text(localisation, &mission_key(&name), &[]).unwrap_or_else(|| name.into_owned())
}

fn push_line(out: &mut String, localisation: &Localisation, key: &str, args: &[(&str, Argument<'_>)]) {
    out.push('\n');
    out.push_str(&said(localisation, key, args));
}

fn role_lines(out: &mut String, localisation: &Localisation, database: &Database, tag: &str, design: &ModuleDesign, context: &TipContext<'_>) {
    let base = context.category & !context.weapons;
    let fitted: Vec<(&str, &ModuleDesign)> = context.fitting.slots.iter().filter_map(|&(_, held)| held.and_then(|name| database.module_design(name).map(|found| (name, found)))).collect();
    let role = |mask: u64| role_name(localisation, mask, context.archetype);
    if category_mask("armor").is_some_and(|armor| context.category & armor != 0) {
        for bit in bits(design.allow_types) {
            let name = role(bit | base);
            match fitted.iter().find(|(_, held)| held.forbid_types & bit != 0) {
                None => push_line(out, localisation, "MODULE_ALLOW_ROLE", &[("ROLE", Argument::Text(&name))]),
                Some((forbidding, _)) => {
                    let by = full_name(localisation, tag, forbidding);
                    push_line(out, localisation, "MODULE_ALLOW_ROLE_BUT_OTHER_FORBID", &[("ROLE", Argument::Text(&name)), ("FORBIDDING_MODULE", Argument::Text(&by))]);
                }
            }
        }
    }
    let for_category = fitted.iter().map(|(_, held)| held.forbid_exact_for_category.iter().find(|(category, _)| category.eq_ignore_ascii_case(&design.category)).map_or(0, |(_, mask)| *mask));
    for mask in std::iter::once(design.forbid_exact_types).chain(for_category).filter(|mask| *mask != 0) {
        push_line(out, localisation, "MODULE_FORBID_ROLE", &[("ROLE", Argument::Text(&role(mask)))]);
    }
    for bit in bits(design.forbid_types) {
        push_line(out, localisation, "MODULE_FORBID_ROLE", &[("ROLE", Argument::Text(&role(bit | base)))]);
    }
    let mut missions: Vec<(u32, &[u8])> = design.allow_missions.iter().filter_map(|mission| content_reader_key_names::equipment::mission_mask(mission).ok().map(|mask| (mask, mission.as_slice()))).collect();
    missions.sort_unstable();
    missions.dedup_by_key(|(mask, _)| *mask);
    for (_, mission) in missions {
        push_line(out, localisation, "MODULE_ALLOW_MISSION", &[("MISSION", Argument::Text(&mission_name(localisation, mission)))]);
    }
}

fn names(localisation: &Localisation, tag: &str, slot: &[u8], module: &[u8]) -> (String, String) {
    (slot_name(localisation, &String::from_utf8_lossy(slot)), short_name(localisation, tag, &String::from_utf8_lossy(module)))
}

fn forbidden_text(localisation: &Localisation, tag: &str, module: &[u8], category: &[u8]) -> String {
    let module = short_name(localisation, tag, &String::from_utf8_lossy(module));
    let category = category_name(localisation, &String::from_utf8_lossy(category));
    said(localisation, "EQUIPMENT_MODULE_CATEGORY_NOT_ALLOWED_BY_MODULE", &[("MODULE", Argument::Text(&module)), ("CATEGORY", Argument::Text(&category))])
}

fn slot_problem(out: &mut String, localisation: &Localisation, tag: &str, problem: &ModuleProblem) {
    match problem {
        ModuleProblem::ForbiddenBy { category, module, .. } => out.push_str(&forbidden_text(localisation, tag, module, category)),
        ModuleProblem::NotAllowedInSlot { slot, category } => {
            ensure_newlines(out, 2);
            let category = category_name(localisation, &String::from_utf8_lossy(category));
            let slot = slot_name(localisation, &String::from_utf8_lossy(slot));
            out.push_str(&said(localisation, "EQUIPMENT_MODULE_CATEGORY_NOT_ALLOWED", &[("CATEGORY", Argument::Text(&category)), ("SLOT", Argument::Text(&slot))]));
        }
        ModuleProblem::MissingDependency { category, providers, .. } => {
            ensure_newlines(out, 2);
            *out = if providers.is_empty() {
                said(localisation, "EQUIPMENT_MODULE_MISSING_INDIRECT_REQUIREMENT", &[])
            } else {
                let category = category_name(localisation, &String::from_utf8_lossy(category));
                let mut replaced = said(localisation, "EQUIPMENT_MODULE_MISSING_DIRECT_REQUIREMENT_HEADER", &[("CATEGORY", Argument::Text(&category))]);
                for (slot, module) in providers {
                    let (slot, module) = names(localisation, tag, slot, module);
                    replaced.push('\n');
                    replaced.push_str(&said(localisation, "EQUIPMENT_MODULE_MISSING_DIRECT_REQUIREMENT_ENTRY", &[("MODULE", Argument::Text(&module)), ("SLOT", Argument::Text(&slot))]));
                }
                replaced
            };
        }
        ModuleProblem::RequiredEmpty { .. } | ModuleProblem::Count { .. } => {}
    }
}

fn count_text(localisation: &Localisation, tag: &str, limit: &content_reader_key_names::equipment::ModuleCountLimit) -> String {
    let title = match &limit.key {
        CountKey::Category(name) if name == b"any" => said(localisation, "EQUIPMENT_MODULE_LIMIT_TITLE_ANY", &[]),
        CountKey::Category(name) if name == b"empty" => said(localisation, "EQUIPMENT_MODULE_LIMIT_TITLE_EMPTY", &[]),
        CountKey::Category(name) => said(localisation, "EQUIPMENT_MODULE_LIMIT_TITLE_NAME", &[("NAME", Argument::Text(&category_name(localisation, &String::from_utf8_lossy(name))))]),
        CountKey::Module(name) => said(localisation, "EQUIPMENT_MODULE_LIMIT_TITLE_NAME", &[("NAME", Argument::Text(&short_name(localisation, tag, &String::from_utf8_lossy(name))))]),
    };
    let (key, count) = match limit.operator {
        Operator::Equals => ("EQUIPMENT_MODULE_LIMIT_NOT_EQUAL", "REQ_COUNT"),
        Operator::Less => ("EQUIPMENT_MODULE_LIMIT_MAX_EXCEEDED", "MAX"),
        Operator::Greater => ("EQUIPMENT_MODULE_LIMIT_MIN_EXCEEDED", "MIN"),
    };
    said(localisation, key, &[(count, Argument::Int32(limit.count)), ("TITLE", Argument::Text(&title))])
}

pub fn problems_text(out: &mut String, localisation: &Localisation, tag: &str, problems: &[ModuleProblem]) {
    let mut empty = Vec::new();
    for problem in problems {
        match problem {
            ModuleProblem::RequiredEmpty { slot } => empty.push(slot),
            ModuleProblem::Count { .. } => {}
            _ => slot_problem(out, localisation, tag, problem),
        }
    }
    if !empty.is_empty() {
        ensure_newlines(out, 2);
        out.push_str(&said(localisation, "REQUIRED_MODULE_EMPTY", &[]));
        if !out.ends_with('\n') {
            out.push('\n');
        }
        for slot in empty {
            out.push_str("   ");
            out.push_str(&slot_name(localisation, &String::from_utf8_lossy(slot)));
            out.push('\n');
        }
    }
    if let Some(limit) = problems.iter().find_map(|problem| match problem {
        ModuleProblem::Count { limit, .. } => Some(limit),
        _ => None,
    }) {
        ensure_newlines(out, 2);
        *out = count_text(localisation, tag, limit);
    }
}

fn validation_lines(out: &mut String, localisation: &Localisation, database: &Database, tag: &str, module: &str, design: &ModuleDesign, context: &TipContext<'_>) {
    let fitting = context.fitting;
    let forbidding = fitting.slots.iter().filter_map(|&(_, held)| held).find(|held| database.module_design(held).is_some_and(|found| found.forbidden_categories.iter().any(|category| category.eq_ignore_ascii_case(&design.category))));
    let placement = match forbidding {
        Some(by) => forbidden_text(localisation, tag, by.as_bytes(), &design.category),
        None => {
            let mut placed = String::new();
            let fitted = fitting.problems(Some((context.slot, Some(module)))).unwrap_or_default();
            for problem in fitted.iter().filter(|problem| match problem {
                ModuleProblem::NotAllowedInSlot { slot, .. } | ModuleProblem::MissingDependency { slot, .. } => slot.eq_ignore_ascii_case(context.slot.as_bytes()),
                _ => false,
            }) {
                slot_problem(&mut placed, localisation, tag, problem);
            }
            placed
        }
    };
    if !placement.is_empty() {
        out.push_str(&placement);
    } else if fitting.problems(None).is_some_and(|problems| problems.is_empty())
        && let Some(problems) = fitting.problems(Some((context.slot, Some(module))))
    {
        problems_text(out, localisation, tag, &problems);
    }
}

pub fn description(localisation: &Localisation, tag: &str, module: &str) -> Option<String> {
    [format!("{}_{module}_desc", tag.to_ascii_uppercase()), format!("{module}_desc")].iter().find_map(|key| text(localisation, key, &[]))
}

pub fn module_tip(localisation: &Localisation, database: &Database, tag: &str, module: &str, experience: Option<(i64, Experience)>, resources: &[(String, String)], context: Option<&TipContext<'_>>) -> Tip {
    let mut game = coloured('H', &full_name(localisation, tag, module));
    let design = database.module_design(module);
    match (context, design) {
        (Some(context), Some(design)) => {
            role_lines(&mut game, localisation, database, tag, design, context);
            ensure_newlines(&mut game, 2);
            validation_lines(&mut game, localisation, database, tag, module, design, context);
            ensure_newlines(&mut game, 2);
        }
        _ => game.push('\n'),
    }
    if let Some(description) = description(localisation, tag, module) {
        game.push_str(&description);
    }
    if let Some(context) = context {
        let capital = category_mask("capital_ship").unwrap_or(0);
        if context.ship && context.category & capital == 0 && database.module_category(module).is_some_and(|added| added & capital != 0) {
            ensure_newlines(&mut game, 2);
            game.push_str(&said(localisation, "EQUIPMENT_MODULE_ADD_CAPITAL_SHIP_CATEGORY", &[]));
        }
        if let Some(blocked) = &context.blocked {
            ensure_newlines(&mut game, 2);
            game.push_str(&said(localisation, "TRIGGER_AND_STARTS", &[]));
            game.push_str(":\n");
            game.push_str(blocked);
        }
    }
    let (title, opening) = match game.split_once('\n') {
        Some((title, rest)) => (title.to_owned(), rest.trim_end_matches('\n').to_owned()),
        None => (game, String::new()),
    };
    let mut body = Vec::new();
    if !opening.is_empty() {
        body.push(opening);
    }
    if let Some(group) = database.module_stats(module) {
        body.extend(stat_lines(localisation, group));
    }
    if let Some(design) = design {
        let blank = |body: &mut Vec<String>| {
            if body.last().is_some_and(|line| !line.is_empty()) {
                body.push(String::new());
            }
        };
        if let Some(Ok(manpower)) = design.manpower.as_ref().filter(|manpower| manpower.as_ref().is_ok_and(|manpower| *manpower != 0)) {
            blank(&mut body);
            body.push(format!("{}{}", text(localisation, "DESIGNER_MANPOWER", &[]).unwrap_or_default(), coloured('H', &super::format_fixed5(*manpower, 0))));
        }
        for (missions, group) in &design.mission_terms {
            blank(&mut body);
            let names: Vec<String> = missions.iter().map(|mission| coloured('Y', &mission_name(localisation, mission))).collect();
            if let Some(header) = text(localisation, "MODULE_MISSION_RESTRICTED_STATS_HEADER", &[("MISSIONS", Argument::Text(&names.join(", ")))]) {
                body.push(header);
            }
            body.extend(stat_lines(localisation, group).into_iter().map(|line| format!("{MISSION_STAT_INDENT}{line}")));
        }
    }
    if !resources.is_empty() {
        if let Some(header) = text(localisation, "PRODUCTION_RESOURCES_PER_FACTORY", &[]) {
            body.push(header);
        }
        body.extend(resources.iter().map(|(name, amount)| format!("{name}: {amount}")));
    }
    if let Some((cost, kind)) = experience.filter(|(cost, _)| *cost != 0)
        && let Some(line) = text(localisation, kind.cost_key(), &[("COST", Argument::Fixed5(cost))])
    {
        body.push(line);
    }
    Tip { title, body }
}

pub fn design_rule(items: &[Item]) -> bool {
    items.iter().all(|item| {
        if item.keyword_is("has_dlc") || item.keyword_is("always") {
            true
        } else if item.keyword_is("and") || item.keyword_is("or") || item.keyword_is("not") {
            item.value.items().is_some_and(design_rule)
        } else {
            false
        }
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Experience {
    Army,
    Navy,
    Air,
}

impl Experience {
    pub fn of(category: u64) -> Self {
        use engine_executable::native_values::equipment_type::{PLANE_MASK, SHIP_MASK, TANK_MASK};
        if category & TANK_MASK != 0 {
            Self::Army
        } else if category & SHIP_MASK != 0 {
            Self::Navy
        } else if category & PLANE_MASK != 0 {
            Self::Air
        } else {
            Self::Army
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Army => "army_experience",
            Self::Navy => "navy_experience",
            Self::Air => "air_experience",
        }
    }

    fn cost_key(self) -> &'static str {
        match self {
            Self::Army => "EQUIPMENT_DESIGNER_ARMY_XP_COST",
            Self::Navy => "EQUIPMENT_DESIGNER_NAVY_XP_COST",
            Self::Air => "EQUIPMENT_DESIGNER_AIR_XP_COST",
        }
    }
}

pub fn cost_text(localisation: &Localisation, removing: bool, experience: i64, kind: Experience) -> Option<String> {
    let whole = i32::try_from(experience / 100_000).unwrap_or(if experience < 0 { i32::MIN } else { i32::MAX });
    let value = [("VALUE", Argument::Int32(whole.wrapping_abs())), ("EXPERIENCE_TYPE", Argument::Text(kind.icon()))];
    match (removing, whole.signum()) {
        (false, 0) => text(localisation, "DESIGNER_NO_COST", &[]),
        (true, 0) => text(localisation, "DESIGNER_REMOVE_NO_COST", &[]),
        (false, 1) => text(localisation, "EQUIPMENT_DESIGNER_REPLACE_DESC", &value),
        (false, _) => text(localisation, "EQUIPMENT_DESIGNER_REPLACE_NEGATIVE_DESC", &value),
        (true, 1) => text(localisation, "EQUIPMENT_DESIGNER_REMOVE_DESC", &value),
        (true, _) => text(localisation, "EQUIPMENT_DESIGNER_REMOVE_NEGATIVE_DESC", &value),
    }
}

pub fn unlocked_from_technologies<'a>(researched: impl IntoIterator<Item = &'a [u8]>, catalog: &content_reader_military::technology::Catalog) -> Result<Vec<String>, String> {
    let mut modules = Vec::new();
    let mut seen = BTreeSet::new();
    for id in researched {
        let Some(definition) = catalog.get(id)? else { continue };
        for item in &definition.modules {
            if item.key.is_some() {
                continue;
            }
            if let Some(name) = item.value.scalar_str() {
                let name = name.to_ascii_lowercase();
                if seen.insert(name.clone()) {
                    modules.push(name);
                }
            }
        }
    }
    Ok(modules)
}

pub fn joined(first: Vec<String>, then: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen: BTreeSet<String> = first.iter().cloned().collect();
    let mut all = first;
    all.extend(then.into_iter().filter(|name| seen.insert(name.clone())));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_module_name_variant_falls_back_when_dropped_and_is_never_passed_over_when_withheld() {
        let held: Localisation = [("tank_small_cannon", "Small Cannon"), ("tank_small_cannon_short", "Cannon")].iter().map(|(key, text)| (key.to_string(), text.to_string())).collect();
        let dropped = held.clone().withholding("", "the text is not recorded: Utility replaced localisation/english/units_l_english.yml, and what it dropped is not recorded");
        assert_eq!(full_name(&dropped, "GER", "tank_small_cannon"), "Small Cannon", "a dropped country variant falls back to the generic name");
        assert_eq!(short_name(&dropped, "GER", "tank_small_cannon"), "Cannon");
        assert_eq!(full_name(&dropped, "GER", "tank_radio_1"), content_reader_localisation::localisation::WITHHELD_TEXT, "a module with no text at all is withheld, never its raw token");
        let defined = held.withholding("GER_tank_small_cannon", "the text GER_tank_small_cannon is withheld: Utility defines it");
        assert_eq!(full_name(&defined, "GER", "tank_small_cannon"), content_reader_localisation::localisation::WITHHELD_TEXT, "a variant the unproven mod defines is never passed over for the generic name");
    }

    #[test]
    fn an_edit_reads_back_from_its_view_and_a_fit_of_the_recorded_module_is_no_edit() {
        assert_eq!(Edit::read(None).unwrap(), Edit::default());
        let opened = Edit::default().opening("main_armament_slot");
        assert_eq!(Edit::read(Some(&opened.view())).unwrap(), opened);
        let fitted = opened.fitting("main_armament_slot", Some("tank_small_cannon"), None);
        assert!(fitted.pick.is_none() && fitted.edited(), "a pick closes the picker and edits the slot");
        assert_eq!(fitted.module("main_armament_slot", None), Some("tank_small_cannon"));
        let removed = fitted.fitting("turret_type_slot", None, Some("tank_light_one_man_tank_turret"));
        assert_eq!(removed.module("turret_type_slot", Some("tank_light_one_man_tank_turret")), None, "a removal shows the slot empty");
        let back = removed.fitting("main_armament_slot", None, None);
        assert_eq!(back.fit.len(), 1, "fitting the recorded module again leaves no edit for that slot");
        assert!(Edit::read(Some("not an edit")).is_err());
    }

    const MODULES: &str = "equipment_modules = {
        tank_small_cannon = { category = tank_small_main_armament xp_cost = 1 parent = tank_heavy_machine_gun add_stats = { soft_attack = 4 } }
        tank_heavy_machine_gun = { category = tank_small_main_armament add_stats = { soft_attack = 6 } }
        tank_flamethrower = { category = tank_flamethrower add_stats = { soft_attack = 2 } }
        tank_radio_1 = { category = tank_special_module }
    }";

    fn database() -> Database {
        content_reader_key_names::equipment::fixture::load(&[("common/units/equipment/modules/test.txt", MODULES)]).0
    }

    #[test]
    fn a_module_costs_its_own_experience_to_fit_and_the_game_defines_otherwise() {
        let database = database();
        let rules = ModuleXpRules { add: 500_000, replace: 600_000, convert: 300_000, remove: 100_000 };
        let none = |_: &str| -> Result<i64, String> { Ok(0) };
        assert_eq!(experience(&rules, &database, Some("tank_small_cannon"), None, &none), Ok(100_000), "a module with its own cost costs that in an empty slot");
        assert_eq!(experience(&rules, &database, Some("tank_heavy_machine_gun"), None, &none), Ok(500_000), "one without costs the define for adding");
        assert_eq!(experience(&rules, &database, Some("tank_heavy_machine_gun"), Some("tank_flamethrower"), &none), Ok(600_000), "and for replacing an unrelated module");
        assert_eq!(experience(&rules, &database, Some("tank_flamethrower"), Some("tank_flamethrower"), &none), Ok(0), "the same module costs nothing");
        assert_eq!(experience(&rules, &database, None, Some("tank_flamethrower"), &none), Ok(100_000), "removing costs the define for removing");
        let factors = |module: &str| -> Result<i64, String> { match module {
            "tank_heavy_machine_gun" => Ok(-50_000),
            "tank_flamethrower" => Ok(30_000),
            other => Err(format!("the country's module_{other}_design_cost_factor")),
        } };
        assert_eq!(experience(&rules, &database, Some("tank_heavy_machine_gun"), Some("tank_flamethrower"), &factors), Ok(300_000), "an entry's cost takes one plus the country's factor for the module it fits, not the one it replaces");
        assert_eq!(experience(&rules, &database, None, Some("tank_flamethrower"), &factors), Ok(130_000), "the Remove entry takes the factor of the module it removes");
        assert!(experience(&rules, &database, Some("tank_small_cannon"), None, &factors).is_err_and(|why| why.contains("tank_small_cannon")), "a factor the recording lacks is named");
        let localisation: Localisation = [("EQUIPMENT_DESIGNER_REPLACE_DESC", "Costs $VALUE$"), ("DESIGNER_NO_COST", "Free"), ("EQUIPMENT_DESIGNER_REPLACE_NEGATIVE_DESC", "Refunds $VALUE$")]
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect();
        assert_eq!(cost_text(&localisation, false, 290_000, Experience::Army).as_deref(), Some("Costs 2"), "the game shows the whole experience, cut toward zero");
        assert_eq!(cost_text(&localisation, false, 90_000, Experience::Army).as_deref(), Some("Free"), "under one whole point reads as no cost");
        assert_eq!(cost_text(&localisation, false, -150_000, Experience::Army).as_deref(), Some("Refunds 1"));
    }

    struct Facts {
        rules: bool,
        modifiers: BTreeMap<String, i64>,
        discount: i64,
    }

    impl SaveFacts for Facts {
        fn rules(&self) -> Result<(ModuleXpRules, UpgradeXpRules), String> {
            if !self.rules {
                return Err("no defines".to_owned());
            }
            Ok((ModuleXpRules { add: 500_000, replace: 600_000, convert: 300_000, remove: 100_000 }, UpgradeXpRules { base: [2, 3, 4], ramp: [1, 1, 1], licensed_factor: 50_000 }))
        }

        fn modifier(&self, name: &str) -> Result<i64, String> {
            self.modifiers.get(name).copied().ok_or_else(|| format!("the country's {name}, which this recording does not hold"))
        }

        fn module_factor(&self, module: &str) -> Result<i64, String> {
            self.modifier(&format!("module_{module}_design_cost_factor"))
        }

        fn archetype_factor(&self, archetype: &str) -> Result<i64, String> {
            self.modifier(&format!("{archetype}_design_cost_factor"))
        }

        fn discount(&self) -> Result<i64, String> {
            Ok(self.discount)
        }
    }

    #[test]
    fn the_upgrade_designer_saves_for_the_base_conversion_cost_discounted_only_where_the_modular_designer_is_missing() {
        use engine_executable::native_values::{dlc_feature::NO_STEP_BACK, equipment_type::TANK_MASK};
        let (database, _) = content_reader_key_names::equipment::fixture::load(&[("common/units/equipment/upgrades/test.txt", "upgrades = { tank_engine = { cost = land max_level = 5 soft_attack = 1 } }")]);
        let still = [("tank_engine".to_owned(), Some(1), Some(1))];
        let none = BTreeMap::new();
        let unedited = Edit::default();
        let base = Saving { database: &database, slots: &[], recorded: &none, unresolved: &none, edit: &unedited, upgrades: &still, upgrades_missing: None, licensed: false, category: TANK_MASK, archetype: "light_tank_chassis" };
        let bare = Facts { rules: false, modifiers: BTreeMap::new(), discount: 0 };
        assert_eq!(upgrade_save_cost(&base, &bare, Err("no features".to_owned())), Ok(0), "an unchanged design saves for nothing, whatever the recording holds");
        let edited = Edit::default().leveled("tank_engine", 3, Some(1));
        let raised = [("tank_engine".to_owned(), Some(1), Some(3))];
        let changed = Saving { edit: &edited, upgrades: &raised, ..base };
        let modifiers = [("equipment_upgrade_xp_cost", -10_000), ("land_equipment_upgrade_xp_cost", 0), ("light_tank_chassis_design_cost_factor", 0)];
        let facts = Facts { rules: true, modifiers: modifiers.iter().map(|&(name, value)| (name.to_owned(), value)).collect(), discount: 25_000 };
        assert_eq!(upgrade_save_cost(&changed, &facts, Ok(0)), Ok(472_500), "engine levels 3 and 4 under the upgrade modifiers (6.3), less the template discount a tank takes without its modular designer");
        assert_eq!(upgrade_save_cost(&changed, &facts, Ok(NO_STEP_BACK)), Ok(630_000), "with the tank designer the base conversion takes no discount, and no second scaling");
        assert_eq!(upgrade_save_cost(&Saving { category: 0, ..changed }, &facts, Err("no features".to_owned())), Ok(630_000), "other equipment never takes the discount");
        assert!(upgrade_save_cost(&changed, &facts, Err("no features".to_owned())).is_err(), "a tank's discount needs the recording's DLC");
    }

    #[test]
    fn a_save_costs_the_games_design_conversion_of_the_changed_modules_and_upgrades_after_the_countrys_modifiers() {
        use engine_executable::native_values::equipment_type::TANK_MASK;
        let (database, _) = content_reader_key_names::equipment::fixture::load(&[
            ("common/units/equipment/modules/test.txt", MODULES),
            ("common/units/equipment/upgrades/test.txt", "upgrades = { tank_engine = { cost = land max_level = 5 soft_attack = 1 } }"),
        ]);
        let slots = ["turret_slot".to_owned(), "special_slot".to_owned()];
        let recorded = BTreeMap::from([("turret_slot".to_owned(), "tank_heavy_machine_gun".to_owned())]);
        let unresolved = BTreeMap::new();
        let unedited = Edit::default();
        let still = [("tank_engine".to_owned(), Some(1), Some(1))];
        let base = Saving { database: &database, slots: &slots, recorded: &recorded, unresolved: &unresolved, edit: &unedited, upgrades: &still, upgrades_missing: None, licensed: false, category: TANK_MASK, archetype: "light_tank_chassis" };
        let none = Facts { rules: false, modifiers: BTreeMap::new(), discount: 0 };
        assert_eq!(save_cost(&base, &none), Ok(0), "an unchanged design converts for nothing, whatever the recording holds");

        let edited = Edit::default().fitting("special_slot", Some("tank_flamethrower"), None).leveled("tank_engine", 3, Some(1));
        let raised = [("tank_engine".to_owned(), Some(1), Some(3))];
        let changed = Saving { edit: &edited, upgrades: &raised, ..base };
        let modifiers = [("equipment_upgrade_xp_cost", -10_000), ("land_equipment_upgrade_xp_cost", 0), ("light_tank_chassis_design_cost_factor", 0), ("module_tank_flamethrower_design_cost_factor", 20_000)];
        let facts = Facts { rules: true, modifiers: modifiers.iter().map(|&(name, value)| (name.to_owned(), value)).collect(), discount: 25_000 };
        assert_eq!(
            save_cost(&changed, &facts),
            Ok(830_250),
            "adding the module costs the add define under its own modifier (6), the two engine levels 3 and 4 under the upgrade modifiers (6.3); the sum takes the country's modifiers (11.07) and the template discount of 25%"
        );
        let mut lacking = Facts { modifiers: facts.modifiers.clone(), ..facts };
        lacking.modifiers.remove("module_tank_flamethrower_design_cost_factor");
        assert!(save_cost(&changed, &lacking).is_err_and(|why| why.contains("module_tank_flamethrower_design_cost_factor")), "a modifier the recording lacks is named, never taken as zero");
        let unknown = BTreeMap::from([("special_slot".to_owned(), "the special slot's module is not recorded".to_owned())]);
        assert_eq!(save_cost(&Saving { unresolved: &unknown, ..changed }, &facts), Err("the special slot's module is not recorded".to_owned()), "a slot whose recorded module is unknown cannot be priced once changed");
        assert_eq!(save_cost(&Saving { unresolved: &unknown, ..base }, &none), Ok(0), "and costs nothing while it is left alone");
    }

    #[test]
    fn a_slot_lists_its_unlocked_modules_by_category_after_its_remove_entry() {
        let database = database();
        let rule = ModuleSlot { required: false, categories: vec![b"tank_small_main_armament".to_vec(), b"tank_flamethrower".to_vec()], gfx: Vec::new() };
        let unlocked: Vec<String> = ["tank_flamethrower", "tank_small_cannon", "tank_radio_1", "tank_heavy_machine_gun"].map(str::to_owned).to_vec();
        let shown = listing(&database, &rule, &unlocked, Some("tank_flamethrower"), None);
        assert_eq!(shown.entries, vec![Entry::Remove, Entry::Category("tank_flamethrower".into()), Entry::Category("tank_small_main_armament".into())], "categories in the order the country unlocked them, a module from another slot left out");
        let inside = listing(&database, &rule, &unlocked, None, Some("tank_small_main_armament"));
        assert_eq!(inside.entries, vec![Entry::Module("tank_heavy_machine_gun".into()), Entry::Module("tank_small_cannon".into())], "a chain sorts under its root, and an empty slot has no remove entry");
        let required = ModuleSlot { required: true, ..rule.clone() };
        assert!(!listing(&database, &required, &unlocked, Some("tank_flamethrower"), None).entries.contains(&Entry::Remove), "a required slot cannot be emptied");
        let every = every_module(&database, &rule);
        assert_eq!(every, ["tank_heavy_machine_gun", "tank_small_cannon", "tank_flamethrower"], "free choice offers every module the slot's categories admit, in the slot's category order, and none from another slot");
        let few: Vec<String> = ["tank_flamethrower", "tank_heavy_machine_gun"].map(str::to_owned).to_vec();
        let armament = |offered: &[String]| listing(&database, &rule, offered, None, Some("tank_small_main_armament")).entries;
        assert_eq!(armament(few.as_slice()), vec![Entry::Module("tank_heavy_machine_gun".into())], "limited to its unlocks, the country is offered only what it unlocked");
        assert_eq!(armament(every.as_slice()), vec![Entry::Module("tank_heavy_machine_gun".into()), Entry::Module("tank_small_cannon".into())], "free choice also offers what it has not unlocked, sorted as the game sorts");
        assert_eq!(listing(&database, &rule, &every, None, None).entries, vec![Entry::Category("tank_small_main_armament".into()), Entry::Category("tank_flamethrower".into())]);
    }

    #[test]
    fn an_upgrade_steps_to_its_highest_level_and_only_a_limited_designer_asks_for_its_technologies() {
        let design = content_reader_key_names::equipment::UpgradeDesign { max_level: Some(3), level_requirements: vec![(2, Ok(vec![b"tank_tech_2".to_vec()])), (3, Err("level 3 needs has_dlc".to_owned()))], ..Default::default() };
        let researched: Result<BTreeSet<String>, String> = Ok(BTreeSet::from(["tank_tech_1".to_owned()]));
        assert_eq!(reachable(Some(&design), 1, Some(&researched)), Ok(()));
        assert_eq!(reachable(Some(&design), 2, Some(&researched)), Err("Level 2 needs the technology tank_tech_2".to_owned()), "limited, a level needs its technology");
        assert_eq!(reachable(Some(&design), 3, None), Ok(()), "free choice reaches the highest level whatever it needs");
        assert!(reachable(Some(&design), 4, None).is_err(), "but never past it");
        assert_eq!(can_raise(Some(&design), 0, &researched), Ok(true), "the game's upgrade test asks the country for the next level only");
        assert_eq!(can_raise(Some(&design), 1, &researched), Ok(false), "a level whose technology the country lacks cannot be reached");
        assert_eq!(can_raise(Some(&design), 3, &researched), Ok(false), "nor one past the highest");
        let all: Result<BTreeSet<String>, String> = Ok(BTreeSet::from(["tank_tech_2".to_owned()]));
        assert!(can_raise(Some(&design), 2, &all).is_err(), "a requirement the window cannot decide is named");
    }

    #[test]
    fn the_upgrade_designers_save_label_is_rename_or_save_as_the_game_chooses() {
        use UpgradeSave::{Rename, Save};
        let (yes, no): (Result<bool, String>, Result<bool, String>) = (Ok(true), Ok(false));
        let unknown: Result<bool, String> = Err("the design company's bonuses".to_owned());
        assert_eq!(upgrade_save(&no, &no, &no, &Ok(500_000)), Ok(Rename), "a design no upgrade can raise and its company would not change, without Arms Against Tyranny, can only be renamed");
        assert_eq!(upgrade_save(&yes, &no, &no, &Ok(0)), Ok(Save), "one that can be raised saves, for nothing while unedited");
        assert_eq!(upgrade_save(&yes, &unknown, &no, &Ok(0)), Ok(Save), "the game asks the company only when no upgrade can be raised");
        assert_eq!(upgrade_save(&no, &yes, &no, &Ok(0)), Ok(Save), "a company that would give other bonuses saves, the name box holding the generated name");
        assert_eq!(upgrade_save(&unknown, &yes, &no, &Ok(0)), Ok(Save));
        assert_eq!(upgrade_save(&yes, &no, &no, &Err("cost".to_owned())), Ok(Save), "with its cost left blank when unknown");
        assert_eq!(upgrade_save(&no, &no, &yes, &Ok(500_000)), Ok(Save), "with Arms Against Tyranny a priced edit saves");
        assert_eq!(upgrade_save(&no, &no, &yes, &Ok(0)), Ok(Rename), "and a free one renames, the name box holding the design's own name");
        assert!(upgrade_save(&unknown, &no, &no, &Ok(0)).is_err(), "a fact the label turns on is named");
        assert!(upgrade_save(&no, &unknown, &no, &Ok(0)).is_err(), "the company's bonuses too");
        assert_eq!(upgrade_save(&unknown, &no, &yes, &Ok(100_000)), Ok(Save), "a priced edit saves whatever it turns on");
        assert!(upgrade_save(&no, &unknown, &yes, &Ok(0)).is_err());
        assert!(upgrade_save(&no, &no, &Err("features".to_owned()), &Ok(0)).is_err());
    }

    #[test]
    fn a_module_shows_whether_it_breaks_or_fixes_the_design_as_the_games_validation_does() {
        let (database, _) = content_reader_key_names::equipment::fixture::load(&[
            ("common/units/equipment/modules/m.txt", "equipment_modules = {
                basic = { category = turret }
                advanced = { category = turret allowed_module_categories = { gun_slot = { heavy } } }
                light = { category = light }
                heavy = { category = heavy }
            }"),
            ("common/units/equipment/h.txt", "equipments = {
                hull = { is_archetype = yes type = armor module_slots = { turret_slot = { required = yes allowed_module_categories = { turret } } gun_slot = { required = yes allowed_module_categories = { light } } } }
            }"),
        ]);
        let hull = database.named("hull").unwrap();
        let fitted = |gun: Option<&'static str>| Fitting { database: &database, equipment: hull, slots: vec![("turret_slot", Some("basic")), ("gun_slot", gun)] };
        let whole = fitted(Some("light"));
        assert_eq!(whole.validity("gun_slot", Some("heavy")), Some(Validity::Breaks), "a module whose category needs another module breaks a valid design");
        assert_eq!(whole.validity("gun_slot", None), Some(Validity::Breaks), "so does emptying a required slot");
        assert_eq!(whole.validity("gun_slot", Some("light")), None);
        let empty = fitted(None);
        assert_eq!(empty.validity("gun_slot", Some("light")), Some(Validity::Fixes), "filling the empty required slot fixes the design");
        assert_eq!(empty.validity("turret_slot", Some("advanced")), None, "a change that leaves it broken shows nothing");
        assert!(empty.fixed_by_any("gun_slot", ["heavy", "light"].into_iter()), "a category fixes the design when one of its modules does");
        assert!(!whole.fixed_by_any("gun_slot", ["light"].into_iter()), "and never on a design that is not broken");
        assert_eq!((Validity::Breaks.frame(), Validity::Fixes.frame()), (1, 2), "the game's frames");
    }

    #[test]
    fn a_module_shows_the_roles_it_allows_and_forbids_with_the_games_text_icons() {
        let (database, _) = content_reader_key_names::equipment::fixture::load(&[
            (
                "common/units/equipment/modules/m.txt",
                "equipment_modules = {
                    cannon = { category = tank_small_main_armament allow_equipment_type = { anti_tank } forbid_equipment_type = { artillery } }
                    flame = { category = tank_flamethrower forbid_equipment_type_exact_match = { armor } }
                    radio = { category = tank_special forbid_equipment_type_exact_match_for_category = { tank_small_main_armament = { anti_tank } } }
                }",
            ),
            ("common/units/equipment/t.txt", "equipments = {
                light_tank_chassis = { is_archetype = yes type = armor }
                light_tank_chassis_1 = { archetype = light_tank_chassis }
            }"),
            ("common/units/equipment/u.txt", "duplicate_archetypes = { light_tank_destroyer_chassis = { archetype = light_tank_chassis type = { armor anti_tank } } }"),
        ]);
        let module = |name: &str| database.module_design(name).unwrap();
        let chassis = database.named("light_tank_chassis_1").unwrap();
        let destroyer = database.named("light_tank_destroyer_chassis").unwrap();
        assert_eq!(family_archetype(&database, chassis), Some("light_tank_chassis"), "the game's role context is the archetype of the design's family");
        assert_eq!(family_archetype(&database, destroyer), Some("light_tank_chassis"), "and a role copy shares its family's, never its own");
        let icons = RoleIcons { weapons: crate::equipment_designer::roles::special_mask(), base: family_archetype(&database, chassis).map(str::to_owned), show_base_forbids: true, show_specialised_forbids: true };
        let icon = |name: &str| format!("{}{name}_texticon ", viewer_native_gui::native_text::ICON);
        assert_eq!(icons.allowed(module("cannon")), icon("anti_tank"));
        assert_eq!(icons.forbidden(module("cannon"), [module("radio")].into_iter()), format!("{}{}", icon("anti_tank"), icon("artillery")), "a fitted module's exact forbid for the category, then the module's own forbids");
        assert_eq!(icons.forbidden(module("flame"), std::iter::empty()), icon("light_tank_chassis"), "an exact forbid of the base role shows the family archetype's icon (GFX_light_tank_chassis_texticon), not the category's");
        let quiet = RoleIcons { show_base_forbids: false, show_specialised_forbids: false, ..icons };
        assert_eq!(quiet.forbidden(module("cannon"), [module("radio")].into_iter()), "", "the interface defines switch the forbid icons off");
    }

    #[test]
    fn a_role_is_named_by_the_games_role_key_for_its_categories() {
        content_reader_script::test_game::enter();
        let mask = |names: &[&str]| names.iter().map(|name| category_mask(name).unwrap()).fold(0, |all, bit| all | bit);
        let none = |_: &str| false;
        assert_eq!(role_key(mask(&["armor"]), "light_tank_chassis", none), "tank_designer_light_tank_chassis", "the plain tank role is its chassis");
        assert_eq!(role_key(mask(&["armor", "anti_tank"]), "light_tank_chassis", none), "tank_designer_anti_tank");
        assert_eq!(role_key(mask(&["cas"]), "small_plane_airframe", none), "plane_designer_cas");
        assert_eq!(role_key(mask(&["capital_ship"]), "ship_hull_heavy", none), "ship_designer_capital_ship");
        assert_eq!(role_key(mask(&["capital_ship"]), "ship_hull_heavy", |key| key == "ship_designer_capital_ship_ship_hull_heavy"), "ship_designer_capital_ship_ship_hull_heavy", "a ship family takes its hull's own key where the stack names one");
        assert_eq!(role_key(mask(&["carrier", "capital_ship"]), "ship_hull_carrier", none), "ship_designer_carrier");
        assert_eq!(role_key(mask(&["infantry"]), "x", none), "unknown", "the game names a category it has no role for 'unknown'");
    }

    fn tip_database() -> Database {
        content_reader_key_names::equipment::fixture::load(&[
            ("common/units/equipment/modules/m.txt", "equipment_modules = {
                cannon = { category = tank_small_main_armament allow_equipment_type = { anti_tank } }
                flame = { category = tank_flamethrower forbid_equipment_type = { anti_tank } }
                radio = { category = tank_special forbid_module_categories = { tank_flamethrower } }
            }"),
            ("common/units/equipment/t.txt", "equipments = {
                light_tank_chassis = { is_archetype = yes type = armor module_slots = {
                    main_armament_slot = { required = yes allowed_module_categories = { tank_small_main_armament } }
                    special_type_slot_1 = { required = no allowed_module_categories = { tank_flamethrower tank_special } }
                    special_type_slot_2 = { required = no allowed_module_categories = { tank_flamethrower tank_special } }
                } }
                light_tank_chassis_1 = { archetype = light_tank_chassis module_slots = inherit }
            }"),
        ])
        .0
    }

    fn tip_localisation() -> Localisation {
        [
            ("cannon", "Cannon"),
            ("flame", "Flamethrower"),
            ("radio", "Radio"),
            ("tank_designer_anti_tank", "Tank Destroyer"),
            ("MODULE_ALLOW_ROLE", "Allows the $ROLE$ role"),
            ("MODULE_ALLOW_ROLE_BUT_OTHER_FORBID", "Allows the $ROLE$ role, but $FORBIDDING_MODULE$ forbids it"),
            ("MODULE_FORBID_ROLE", "Forbids the $ROLE$ role"),
            ("EQUIPMENT_MODULE_CATEGORY_NOT_ALLOWED_BY_MODULE", "$MODULE$ disallow modules of category $CATEGORY$"),
            ("EQ_MOD_CAT_tank_flamethrower_TITLE", "Flamethrowers"),
            ("EQ_MOD_SLOT_main_armament_slot_TITLE", "Main Armament"),
            ("REQUIRED_MODULE_EMPTY", "Design lacks one or more required modules:"),
            ("EQUIPMENT_MODULE_LIMIT_MAX_EXCEEDED", "No more than $MAX$ $TITLE$"),
            ("EQUIPMENT_MODULE_LIMIT_TITLE_ANY", "modules"),
            ("radio_desc", "Talks."),
        ]
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
    }

    #[test]
    fn a_module_hover_lists_its_roles_and_the_errors_fitting_it_would_cause_as_the_game_writes_them() {
        content_reader_script::test_game::enter();
        let database = tip_database();
        let localisation = tip_localisation();
        let equipment = database.named("light_tank_chassis_1").unwrap();
        let fitting = Fitting { database: &database, equipment, slots: vec![("main_armament_slot", Some("cannon")), ("special_type_slot_1", Some("flame")), ("special_type_slot_2", None)] };
        let context = |slot: &'static str| TipContext { fitting: &fitting, slot, category: category_mask("armor").unwrap(), archetype: "light_tank_chassis", weapons: crate::equipment_designer::roles::special_mask(), ship: false, blocked: None };
        let cannon = module_tip(&localisation, &database, "AAA", "cannon", None, &[], Some(&context("main_armament_slot")));
        assert_eq!(cannon.title, "\u{11}HCannon\u{11}!", "the game wraps the module's name in its H colour");
        assert_eq!(cannon.body.first().map(String::as_str), Some("Allows the Tank Destroyer role, but Flamethrower forbids it"), "a fitted module that forbids the role the module allows is named");
        let flame = module_tip(&localisation, &database, "AAA", "flame", None, &[], Some(&context("special_type_slot_1")));
        assert_eq!(flame.body.first().map(String::as_str), Some("Forbids the Tank Destroyer role"), "a forbidden weapon role is named with the design's own role bits");
        let radio = module_tip(&localisation, &database, "AAA", "radio", None, &[], Some(&context("special_type_slot_2")));
        assert_eq!(radio.title, "\u{11}HRadio\u{11}!");
        assert_eq!(radio.body.first().map(String::as_str), Some("\nRadio disallow modules of category Flamethrowers\n\nTalks."), "the error fitting it would cause sits between the name and the description, a blank line apart, as the game writes it");
        let plain = module_tip(&localisation, &database, "AAA", "radio", None, &[], None);
        assert_eq!(plain.body.first().map(String::as_str), Some("Talks."), "a slot's hover of its fitted module has no role or error lines");
    }

    #[test]
    fn a_module_hover_shows_its_manpower_in_h_before_its_missions_named_in_y_with_their_stats_indented() {
        content_reader_script::test_game::enter();
        let database = content_reader_key_names::equipment::fixture::load(&[(
            "common/units/equipment/modules/m.txt",
            "equipment_modules = {
                gun_pod = { category = air_guns manpower = 50 mission_type_stats = { limit = { cas } add_stats = { air_attack = 1 } } }
                mod_mine_rack = { category = mod_air_mines mission_type_stats = { limit = { naval_mines_planting barrage_mission } add_stats = { air_attack = 1 } } }
            }",
        )])
        .0;
        let localisation: Localisation = [
            ("gun_pod", "Gun Pod"),
            ("cas", "Close air support planes"),
            ("AIRWING_MISSION_TYPE_CAS", "Close Air Support"),
            ("AIRWING_MISSION_TYPE_NAVAL_MINE_PLANTING", "Naval Mine Laying"),
            ("AIRWING_MISSION_TYPE_BARRAGE", "Barrage"),
            ("DESIGNER_MANPOWER", "Manpower:"),
            ("MODULE_MISSION_RESTRICTED_STATS_HEADER", "On $MISSIONS$:"),
        ]
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect();
        let tip = module_tip(&localisation, &database, "AAA", "gun_pod", None, &[], None);
        let manpower = tip.body.iter().position(|line| line == "Manpower:\u{11}H50\u{11}!").unwrap_or_else(|| panic!("the module's manpower in the game's H colour: {:?}", tip.body));
        let header = tip.body.iter().position(|line| line == "On \u{11}YClose Air Support\u{11}!:").unwrap_or_else(|| panic!("each mission named by its AIRWING_MISSION_TYPE_ key, as the game names missions, in the game's Y colour: {:?}", tip.body));
        assert!(manpower < header, "manpower comes before the missions, as the game writes them: {:?}", tip.body);
        assert_eq!(tip.body[header - 1], "", "a blank line sets the missions apart");
        let stat = &tip.body[header + 1];
        assert!(stat.starts_with(MISSION_STAT_INDENT) && !stat[MISSION_STAT_INDENT.len()..].starts_with(' '), "a mission's stats sit under it at the game's indent: {stat:?}");
        let modded = module_tip(&localisation, &database, "AAA", "mod_mine_rack", None, &[], None);
        assert!(
            modded.body.iter().any(|line| line == "On \u{11}YNaval Mine Laying\u{11}!, \u{11}YBarrage\u{11}!:"),
            "a mod's module limited to missions whose script names differ from their keys names them as the game does: {:?}",
            modded.body
        );
    }

    #[test]
    fn a_design_cost_is_paid_in_the_experience_of_the_designs_branch_as_the_game_picks_it() {
        use engine_executable::native_values::equipment_type::{PLANE_MASK, SHIP_MASK, TANK_MASK};
        assert_eq!([Experience::of(TANK_MASK), Experience::of(SHIP_MASK), Experience::of(PLANE_MASK), Experience::of(0)], [Experience::Army, Experience::Navy, Experience::Air, Experience::Army], "the game picks the experience by the design's category mask, army when none matches");
        let localisation: Localisation = [
            ("EQUIPMENT_DESIGNER_REPLACE_DESC", "Costs \u{a3}$EXPERIENCE_TYPE$ $VALUE|H0$ to replace"),
            ("EQUIPMENT_DESIGNER_ARMY_XP_COST", "army $COST|Y0$"),
            ("EQUIPMENT_DESIGNER_AIR_XP_COST", "air $COST|Y0$"),
        ]
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect();
        let cost = cost_text(&localisation, false, 200_000, Experience::Air).unwrap();
        assert!(cost.contains("air_experience") && !cost.contains("army_experience"), "the picker's cost shows the plane's air experience icon: {cost:?}");
        let (database, _) = content_reader_key_names::equipment::fixture::load(&[("common/units/equipment/modules/m.txt", "equipment_modules = { bomb_lock = { category = bomb_locks } }")]);
        let tip = module_tip(&localisation, &database, "AAA", "bomb_lock", Some((200_000, Experience::Air)), &[], None);
        assert!(tip.body.iter().any(|line| line.starts_with("air ")) && !tip.body.iter().any(|line| line.starts_with("army ")), "a plane module's design cost is the air one: {:?}", tip.body);
    }

    #[test]
    fn required_slots_are_listed_after_the_slot_errors_and_a_count_limit_replaces_the_text_as_the_game_does() {
        content_reader_script::test_game::enter();
        let localisation = tip_localisation();
        let mut out = "Radio".to_owned();
        problems_text(&mut out, &localisation, "AAA", &[ModuleProblem::RequiredEmpty { slot: b"main_armament_slot".to_vec() }]);
        assert_eq!(out, "Radio\n\nDesign lacks one or more required modules:\n   Main Armament\n");
        let limit = content_reader_key_names::equipment::ModuleCountLimit { key: CountKey::Category(b"any".to_vec()), operator: Operator::Less, count: 2 };
        problems_text(&mut out, &localisation, "AAA", &[ModuleProblem::Count { limit, actual: 3 }]);
        assert_eq!(out, "No more than 2 modules", "the game moves the count message over everything written before it");
    }

    #[test]
    fn a_module_limit_on_content_alone_is_a_design_rule_and_anything_about_the_country_is_an_unlock() {
        let items = |text: &str| content_reader_parser::parser::parse(text.as_bytes()).unwrap().items;
        assert!(design_rule(&items("has_dlc = \"By Blood Alone\"")), "a DLC the recording was made with limits every design");
        assert!(design_rule(&items("OR = { has_dlc = \"By Blood Alone\" always = no }")));
        assert!(!design_rule(&items("has_tech = jet_engines")), "a technology is the country's unlock");
        assert!(!design_rule(&items("NOT = { has_dlc = \"No Step Back\" has_country_flag = x }")));
    }

    #[test]
    fn a_designs_resources_take_the_archetypes_overridden_by_its_own_then_add_modules_and_keep_the_largest() {
        let (database, _) = content_reader_key_names::equipment::fixture::load(&[
            ("common/units/equipment/modules/m.txt", "equipment_modules = {
                bb_armor = { category = ship_armor build_cost_resources = { steel = 1 } add_stats = { armor_value = 10 } }
                fire_control = { category = ship_fire_control build_cost_resources = { chromium = 0.5 tungsten = 1 rubber = 2 } }
            }"),
            ("common/units/equipment/hull.txt", "equipments = {
                heavy_hull = { is_archetype = yes type = capital_ship resources = { steel = 3 } armor_value = 5 build_cost_ic = 100 }
                heavy_hull_1 = { archetype = heavy_hull resources = { chromium = 1 } }
                heavy_hull_2 = { archetype = heavy_hull resources = { steel = 3 chromium = 1 } }
            }"),
        ]);
        let compose_for = |name: &str, modules: &[&str]| {
            let equipment = database.named(name).unwrap();
            let modules: Vec<String> = modules.iter().map(|module| (*module).to_owned()).collect();
            compose(&Parts { database: &database, equipment, stat_count: content_reader_script::equipment_stats::STAT_COUNT, bonuses: &[], organisation: &[], upgrades: &[], modules: &modules, plane: false, modular_plane: None, max_resources: 3 }).unwrap()
        };
        let sorted = |mut resources: Vec<(String, i64)>| {
            resources.sort();
            resources
        };
        assert_eq!(sorted(compose_for("heavy_hull_1", &["bb_armor"]).resources), [("chromium".into(), 100_000), ("steel".into(), 400_000)], "the archetype's steel stays beside the design's own chromium, and the armour adds its steel");
        assert_eq!(sorted(compose_for("heavy_hull_2", &["bb_armor"]).resources), [("chromium".into(), 100_000), ("steel".into(), 400_000)], "the design's own steel replaces the archetype's rather than adding to it");
        let capped = compose_for("heavy_hull_1", &["bb_armor", "fire_control"]);
        assert_eq!(sorted(capped.resources), [("chromium".into(), 100_000), ("rubber".into(), 200_000), ("steel".into(), 400_000)], "the smallest (tungsten) is dropped to keep three, and chromium 1.5 is cut to a whole unit");
        let index = content_reader_script::equipment_stats::stat_index(b"armor_value").unwrap();
        assert_eq!(capped.stats[index], 15 * 100_000, "a module's stats add to the hull's");
        let equipment = database.named("heavy_hull_1").unwrap();
        let modules = vec!["bb_armor".to_owned()];
        let wide = compose(&Parts { database: &database, equipment, stat_count: content_reader_script::equipment_stats::MAX_STAT_COUNT, bonuses: &[], organisation: &[], upgrades: &[], modules: &modules, plane: false, modular_plane: None, max_resources: 3 }).unwrap();
        assert_eq!(wide.stats.len(), content_reader_script::equipment_stats::MAX_STAT_COUNT, "a 1.20.2 design composes all 79 of its build's stats, so an edit there leaves none undecided");
        assert_eq!(wide.stats[index], 15 * 100_000);
    }

    #[test]
    fn a_role_change_finds_the_roles_own_copy_of_the_same_level() {
        let (database, _) = content_reader_key_names::equipment::fixture::load(&[
            ("common/units/equipment/a.txt", "equipments = {
                kite = { is_archetype = yes type = armor }
                kite_mk1 = { archetype = kite }
                kite_mk2 = { archetype = kite parent = kite_mk1 }
            }"),
            ("common/units/equipment/b.txt", "duplicate_archetypes = { spotter = { archetype = kite type = { armor anti_tank } } }"),
        ]);
        let interceptor = content_reader_script::equipment_stats::category_mask("armor").unwrap();
        let scout = content_reader_script::equipment_stats::category_mask("anti_tank").unwrap();
        let name = |equipment: Option<&Equipment>| equipment.map(|equipment| String::from_utf8_lossy(&equipment.name).into_owned());
        let kite = database.named("kite_mk2").unwrap();
        assert_eq!(name(role_equipment(&database, kite, interceptor | scout, scout)), Some("spotter_mk2".to_owned()), "a role's copy of the same level");
        let spotter = database.named("spotter_mk2").unwrap();
        assert_eq!(name(role_equipment(&database, spotter, interceptor, 0)), Some("kite_mk2".to_owned()), "and back to the base role");
        let artillery = content_reader_script::equipment_stats::category_mask("artillery").unwrap();
        assert_eq!(name(role_equipment(&database, kite, interceptor | artillery, artillery)), None, "a role the chassis has no copy for is refused, never shown with the base chassis");
    }
}
