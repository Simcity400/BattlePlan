use content_reader_key_names::equipment::{CountKey, Database, DesignParts, Equipment, MissionGroup, MissionTerm, ModularPlane, ModuleDesign, ModuleProblem, ModuleSlot, ModuleXpRules, ResourcePool, StatComponents, StatGroup, UpgradeCurrency, UpgradeXpRules, module_save_xp};
use content_reader_localisation::localisation::{Argument, Localisation};
use content_reader_parser::parser::{Item, Operator};
use super::{category_mask, category_names, stat_metadata};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Menu {
    Models,
    Pictures,
    Niches,
    Teams { sort: Option<bool> },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Picture {
    Automatic,
    Artwork(content_art::equipment_icon::Icon),
}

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub menu: Option<Menu>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<Picture>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub niche: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub automatic: Option<bool>,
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
        !self.fit.is_empty() || !self.levels.is_empty() || self.role.is_some() || self.team.is_some()
    }

    pub fn changed(&self) -> bool {
        self.edited() || self.model.is_some() || self.picture.is_some() || self.niche.is_some() || self.version.is_some() || self.automatic.is_some()
    }

    pub fn toggling_roles(&self) -> Self {
        Self { roles_open: !self.roles_open, pick: None, menu: None, ..self.clone() }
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
        Self { pick: Some(Pick { slot: slot.to_owned(), category: None }), roles_open: false, menu: None, ..self.clone() }
    }

    pub fn browsing(&self, category: Option<&str>) -> Self {
        let pick = self.pick.as_ref().map(|pick| Pick { slot: pick.slot.clone(), category: category.map(str::to_owned) });
        Self { pick, ..self.clone() }
    }

    pub fn closed(&self) -> Self {
        Self { pick: None, ..self.clone() }
    }

    pub(super) fn design_view(&self) -> String {
        Self { menu: None, pick: None, roles_open: false, hover: None, ..self.clone() }.view()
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

fn ancestors<'a>(database: &'a Database, module: &'a str) -> impl Iterator<Item = &'a str> {
    let mut seen = BTreeSet::from([module]);
    std::iter::successors(Some(module), move |at| {
        let parent = std::str::from_utf8(&database.module_design(at)?.parent).ok()?;
        (!parent.is_empty() && seen.insert(parent) && database.module_design(parent).is_some()).then_some(parent)
    }).skip(1)
}

fn chain_root<'a>(database: &'a Database, module: &'a str) -> &'a str {
    ancestors(database, module).last().unwrap_or(module)
}

pub(super) fn upgrade_modules(data: &super::EquipmentDesignData, inputs: &super::EditInputs<'_>) -> Result<Option<String>, String> {
    let links = super::country_links(inputs.frame, inputs.definition.creator_link)?;
    let Some(row) = super::recorded_modules(inputs.frame, &links)? else {
        return Err("The country's latest modules were not recorded at this hour".to_owned());
    };
    // RefreshModulesAndDerivedState takes the first descendant in the country's
    // ordered newest list. Siblings in the same equipment line are not upgrades.
    let mut upgrades = BTreeMap::new();
    for &token in &row.newest {
        let name = super::spell(inputs.lexical, token).ok_or_else(|| format!("Unknown module token {token}"))?.to_ascii_lowercase();
        let module = inputs.equipment_db.module_design(&name).ok_or_else(|| format!("Unknown module {name}"))?;
        for parent in ancestors(inputs.equipment_db, &name) {
            upgrades.entry(parent.to_ascii_lowercase()).or_insert_with(|| (name.clone(), &module.category));
        }
    }
    let mut edit = data.editing.edit.clone();
    for (slot, current) in super::recorded_fit(&data.fitted_modules) {
        let Some((name, category)) = upgrades.get(&current.to_ascii_lowercase()) else { continue };
        let Some(rule) = super::picker::slot_rule(Some(inputs.equipment), &slot) else { continue };
        if allowed(rule, category) {
            edit = edit.fitting(&slot, Some(name), data.editing.recorded.get(&slot).map(String::as_str));
        }
    }
    Ok((edit != data.editing.edit).then(|| edit.view()))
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
            let names = category_names(mask).ok()?;
            names.iter().copied().find(|name| category_mask(name) == Some(mask)).or_else(|| names.first().copied())?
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

pub fn save_cost(saving: &Saving<'_>, facts: &dyn SaveFacts, change_xp: i64) -> Result<i64, String> {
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
    if fits.is_empty() && levels.is_empty() && change_xp == 0 {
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
    let upgrades = upgrade_xp(saving, facts, &upgrade_rules, &levels)?.wrapping_add(change_xp);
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

pub(super) fn mission_name(localisation: &Localisation, mission: &[u8]) -> String {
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
