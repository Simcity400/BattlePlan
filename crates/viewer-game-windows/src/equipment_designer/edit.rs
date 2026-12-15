use content_reader_key_names::equipment::{Database, DesignParts, Equipment, MissionGroup, MissionTerm, ModularPlane, ModuleSlot, ModuleXpRules, ResourcePool, StatComponents, StatGroup};
use content_reader_localisation::localisation::{Argument, Localisation};
use content_reader_script::equipment_stats::{STAT_COUNT, stat_metadata};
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
        self.database.validate_modules(self.equipment, &assignments).ok().map(|validity| validity.failures.is_empty())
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
    pub base: Option<&'static str>,
    pub show_base_forbids: bool,
    pub show_specialised_forbids: bool,
}

impl RoleIcons {
    fn icon(&self, mask: u64) -> Option<String> {
        let name = if mask & self.weapons != 0 {
            let names = content_reader_script::equipment_stats::category_names(mask).ok()?;
            names.iter().copied().find(|name| content_reader_script::equipment_stats::category_mask(name) == Some(mask)).or_else(|| names.first().copied())?
        } else {
            self.base?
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

pub fn role_equipment<'a>(database: &'a Database, equipment: &'a Equipment, mask: u64, added: u64) -> Option<&'a Equipment> {
    let copies: Vec<&Equipment> = database.equipment.iter().filter(|candidate| !candidate.is_archetype && candidate.family == equipment.family).collect();
    let known = copies.iter().fold(0, |all, copy| all | database.category(copy));
    if added & !known != 0 {
        return None;
    }
    let wanted = mask & known;
    copies.into_iter().find(|copy| database.category(copy) == wanted)
}

pub fn experience(rules: &ModuleXpRules, database: &Database, target: Option<&str>, parent: Option<&str>) -> Result<i64, String> {
    fn design<'a>(database: &'a Database, name: &'a str) -> Result<(&'a [u8], &'a content_reader_key_names::equipment::ModuleDesign), String> {
        database.module_design(name).map(|design| (name.as_bytes(), design)).ok_or_else(|| format!("Module {name} is not in the recorded content"))
    }
    let target = target.map(|name| design(database, name)).transpose()?;
    let source = parent.map(|name| design(database, name)).transpose()?;
    rules.slot(target, source, true, 0)
}

pub struct Composed {
    pub stats: [i64; STAT_COUNT],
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
    pub bonuses: &'a [(usize, i64)],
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
    localisation.get(key)?;
    let (text, _) = localisation.localise_with_fallbacks(key.as_bytes(), args);
    text.ok().map(|text| super::super::strip_markup(&text)).filter(|text| !text.is_empty())
}

pub fn short_name(localisation: &Localisation, tag: &str, module: &str) -> String {
    let keys = [format!("{}_{module}_short", tag.to_ascii_uppercase()), format!("{module}_short"), module.to_owned()];
    keys.iter().find_map(|key| text(localisation, key, &[])).unwrap_or_else(|| module.to_owned())
}

pub fn full_name(localisation: &Localisation, tag: &str, module: &str) -> String {
    let keys = [format!("{}_{module}", tag.to_ascii_uppercase()), module.to_owned()];
    keys.iter().find_map(|key| text(localisation, key, &[])).unwrap_or_else(|| module.to_owned())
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

pub fn module_tip(localisation: &Localisation, database: &Database, tag: &str, module: &str, experience: Option<i64>, resources: &[(String, String)]) -> Tip {
    let mut body = Vec::new();
    if let Some(description) = text(localisation, &format!("{module}_desc"), &[]) {
        body.push(description);
    }
    if let Some(group) = database.module_stats(module) {
        body.extend(stat_lines(localisation, group));
    }
    if let Some(design) = database.module_design(module) {
        for (missions, group) in &design.mission_terms {
            let names: Vec<String> = missions.iter().map(|mission| text(localisation, &String::from_utf8_lossy(mission), &[]).unwrap_or_else(|| String::from_utf8_lossy(mission).into_owned())).collect();
            if let Some(header) = text(localisation, "MODULE_MISSION_RESTRICTED_STATS_HEADER", &[("MISSIONS", Argument::Text(&names.join(", ")))]) {
                body.push(header);
            }
            body.extend(stat_lines(localisation, group).into_iter().map(|line| format!("  {line}")));
        }
        if let Some(Ok(manpower)) = &design.manpower {
            body.push(format!("{}{}", text(localisation, "DESIGNER_MANPOWER", &[]).unwrap_or_default(), super::format_fixed5(*manpower, 0)));
        }
    }
    if !resources.is_empty() {
        if let Some(header) = text(localisation, "PRODUCTION_RESOURCES_PER_FACTORY", &[]) {
            body.push(header);
        }
        body.extend(resources.iter().map(|(name, amount)| format!("{name}: {amount}")));
    }
    if let Some(cost) = experience.filter(|cost| *cost != 0)
        && let Some(line) = text(localisation, "EQUIPMENT_DESIGNER_ARMY_XP_COST", &[("COST", Argument::Fixed5(cost))])
    {
        body.push(line);
    }
    Tip { title: full_name(localisation, tag, module), body }
}

pub fn cost_text(localisation: &Localisation, removing: bool, experience: i64) -> Option<String> {
    let value = [("VALUE", Argument::Fixed5(experience.abs())), ("EXPERIENCE_TYPE", Argument::Text(""))];
    match (removing, experience.signum()) {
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
        assert_eq!(experience(&rules, &database, Some("tank_small_cannon"), None), Ok(100_000), "a module with its own cost costs that in an empty slot");
        assert_eq!(experience(&rules, &database, Some("tank_heavy_machine_gun"), None), Ok(500_000), "one without costs the define for adding");
        assert_eq!(experience(&rules, &database, Some("tank_heavy_machine_gun"), Some("tank_flamethrower")), Ok(600_000), "and for replacing an unrelated module");
        assert_eq!(experience(&rules, &database, Some("tank_flamethrower"), Some("tank_flamethrower")), Ok(0), "the same module costs nothing");
        assert_eq!(experience(&rules, &database, None, Some("tank_flamethrower")), Ok(100_000), "removing costs the define for removing");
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
        let (database, _) = content_reader_key_names::equipment::fixture::load(&[(
            "common/units/equipment/modules/m.txt",
            "equipment_modules = {
                cannon = { category = tank_small_main_armament allow_equipment_type = { anti_tank } forbid_equipment_type = { artillery } }
                flame = { category = tank_flamethrower forbid_equipment_type_exact_match = { armor } }
                radio = { category = tank_special forbid_equipment_type_exact_match_for_category = { tank_small_main_armament = { anti_tank } } }
            }",
        )]);
        let module = |name: &str| database.module_design(name).unwrap();
        let icons = RoleIcons { weapons: crate::equipment_designer::roles::special_mask(), base: Some("armor"), show_base_forbids: true, show_specialised_forbids: true };
        let icon = |name: &str| format!("{}{name}_texticon ", viewer_native_gui::native_text::ICON);
        assert_eq!(icons.allowed(module("cannon")), icon("anti_tank"));
        assert_eq!(icons.forbidden(module("cannon"), [module("radio")].into_iter()), format!("{}{}", icon("anti_tank"), icon("artillery")), "a fitted module's exact forbid for the category, then the module's own forbids");
        assert_eq!(icons.forbidden(module("flame"), std::iter::empty()), icon("armor"), "an exact forbid of the base role shows the base role's icon");
        let quiet = RoleIcons { show_base_forbids: false, show_specialised_forbids: false, ..icons };
        assert_eq!(quiet.forbidden(module("cannon"), [module("radio")].into_iter()), "", "the interface defines switch the forbid icons off");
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
            compose(&Parts { database: &database, equipment, bonuses: &[], organisation: &[], upgrades: &[], modules: &modules, plane: false, modular_plane: None, max_resources: 3 }).unwrap()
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
