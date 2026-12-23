use super::{STAT_COUNT, stat_index};
use content_reader_script::equipment_stats::MAX_STAT_COUNT;
use content_reader_parser::{fixed5::script_fixed5, parser::Item};

use content_reader_script::equipment_stats::{RELIABILITY_STAT, CARRIER_SIZE_STAT};

pub type Amount = Result<i64, String>;
pub type ResourcePool = Vec<(Vec<u8>, Amount)>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum UpgradeCurrency {
    #[default]
    Land,
    Naval,
    Air,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct UpgradeDesign {
    pub currency: UpgradeCurrency,
    pub linear: Option<[Amount; 2]>,
    pub resource_thresholds: Vec<(u8, ResourcePool)>,
    pub max_level: Option<u8>,
    pub level_requirements: Vec<(u8, Result<Vec<Vec<u8>>, String>)>,
}
impl UpgradeDesign {
    pub(super) fn read(fields: &[Item]) -> Self {
        let mut result = Self::default();
        for field in fields {
            if field.keyword_is("cost") {
                match content_reader_parser::parser::c_string(field.value.scalar().unwrap_or_default()) {
                    value if value.eq_ignore_ascii_case(b"land") => {
                        result.currency = UpgradeCurrency::Land
                    }
                    value if value.eq_ignore_ascii_case(b"naval") => {
                        result.currency = UpgradeCurrency::Naval
                    }
                    value if value.eq_ignore_ascii_case(b"air") => {
                        result.currency = UpgradeCurrency::Air
                    }
                    _ => {}
                }
            } else if field.keyword_is("resource_cost_thresholds") {
                result.resource_thresholds.clear();
                for level in field.value.items().unwrap_or_default() {
                    let key = level.key.as_deref().unwrap_or_default();
                    let number = content_reader_parser::fixed5::decimal_i32(key);
                    if !content_reader_parser::parser::number_token(key, false) || !(1..=255).contains(&number) {
                        continue;
                    }
                    let mut pool = Vec::new();
                    read_resources(&mut pool, level.value.items().unwrap_or_default());
                    match result
                        .resource_thresholds
                        .binary_search_by_key(&(number as u8), |(level, _)| *level)
                    {
                        Ok(index) => result.resource_thresholds[index].1 = pool,
                        Err(index) => result
                            .resource_thresholds
                            .insert(index, (number as u8, pool)),
                    }
                }
            } else if field.keyword_is("max_level") {
                result.max_level = field.value.scalar().map(content_reader_parser::fixed5::decimal_i32).and_then(|level| u8::try_from(level).ok());
            } else if field.keyword_is("level_requirements") {
                result.level_requirements.clear();
                for level in field.value.items().unwrap_or_default() {
                    let number = content_reader_parser::fixed5::decimal_i32(level.key.as_deref().unwrap_or_default());
                    let Ok(number) = u8::try_from(number) else { continue };
                    let items = level.value.items().unwrap_or_default();
                    let techs = items
                        .iter()
                        .map(|item| {
                            if item.keyword_is("has_tech") {
                                Ok(token(item))
                            } else {
                                Err(format!("level {number} needs {}", String::from_utf8_lossy(item.key.as_deref().unwrap_or_default())))
                            }
                        })
                        .collect::<Result<Vec<_>, _>>();
                    result.level_requirements.push((number, techs));
                }
            } else if field.keyword_is("linear_cost") {
                let costs = result.linear.get_or_insert([Ok(0), Ok(0)]);
                for entry in field.value.items().unwrap_or_default() {
                    if entry.keyword_is("cost_by_level") {
                        costs[0] = number(entry);
                    }
                    if entry.keyword_is("cost_by_level_for_licensed_equipment") {
                        costs[1] = number(entry);
                    }
                }
            }
        }
        result
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct UpgradeXpRules {
    pub base: [i32; 3],
    pub ramp: [i32; 3],
    pub licensed_factor: i64,
}
impl UpgradeXpRules {
    pub fn load(defines: &content_reader_define_values::Defines) -> std::io::Result<Self> {
        Ok(Self {
            base: [
                defines.int32("NMilitary", "LAND_EQUIPMENT_BASE_COST")?,
                defines.int32("NMilitary", "NAVAL_EQUIPMENT_BASE_COST")?,
                defines.int32("NMilitary", "AIR_EQUIPMENT_BASE_COST")?,
            ],
            ramp: [
                defines.int32("NMilitary", "LAND_EQUIPMENT_RAMP_COST")?,
                defines.int32("NMilitary", "NAVAL_EQUIPMENT_RAMP_COST")?,
                defines.int32("NMilitary", "AIR_EQUIPMENT_RAMP_COST")?,
            ],
            licensed_factor: defines
                .fixed5("NProduction", "LICENSE_EQUIPMENT_UPGRADE_XP_FACTOR")?,
        })
    }
    pub fn change(
        &self,
        definition: &UpgradeDesign,
        source: u8,
        target: u8,
        licensed: bool,
    ) -> Amount {
        if let Some(linear) = &definition.linear {
            return linear[usize::from(licensed)].clone().map(|cost| i64::from(source.abs_diff(target)).wrapping_mul(cost));
        }
        let currency = match definition.currency {
            UpgradeCurrency::Land => 0,
            UpgradeCurrency::Naval => 1,
            UpgradeCurrency::Air => 2,
        };
        let mut level = i32::from(source);
        let target = i32::from(target);
        let step = if level < target { 1 } else { -1 };
        let mut cost = 0_i64;
        while level != target {
            let value = level
                .wrapping_mul(self.ramp[currency])
                .wrapping_add(self.base[currency]);
            cost = cost.wrapping_add(i64::from(value).wrapping_mul(100_000));
            level += step;
        }
        Ok(cost)
    }
    pub fn finish(
        &self,
        raw: i64,
        common: i64,
        family: i64,
        archetype: i64,
        licensed: bool,
    ) -> i64 {
        let mut factor = common
            .wrapping_add(100_000)
            .wrapping_add(family)
            .wrapping_add(archetype);
        if licensed {
            factor = factor.wrapping_mul(self.licensed_factor) / 100_000;
        }
        raw.wrapping_mul(factor.max(0)) / 100_000
    }
}

pub fn module_save_xp(
    upgrade_xp: i64,
    module_xp: i64,
    licensed: bool,
    licensed_factor: i64,
    common: i64,
    family: i64,
    archetype: i64,
    template_discount: i64,
) -> i64 {
    let slots = if licensed {
        module_xp.wrapping_mul(licensed_factor) / 100_000
    } else {
        module_xp
    }
    .max(0);
    let mut cost = upgrade_xp.wrapping_add(slots);
    let factor = common
        .wrapping_add(100_000)
        .wrapping_add(family)
        .wrapping_add(archetype);
    if factor != 100_000 && cost > 0 {
        cost = (cost.wrapping_mul(factor.max(0)) / 100_000).max(100_000);
    }
    cost.wrapping_mul(100_000 - template_discount.clamp(0, 100_000)) / 100_000
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ModuleDesign {
    pub category: Vec<u8>,
    pub parent: Vec<u8>,
    pub gui_category: Vec<u8>,
    pub gfx: Vec<u8>,
    pub xp_cost: Option<Amount>,
    pub dismantle_cost_ic: Option<Amount>,
    pub build_resources: ResourcePool,
    pub dismantle_resources: ResourcePool,
    pub conversions: Vec<ModuleConversion>,
    pub allow_types: u64,
    pub forbid_types: u64,
    pub forbid_exact_types: u64,
    pub forbid_exact_for_category: Vec<(Vec<u8>, u64)>,
    pub allowed_module_categories: Vec<(Vec<u8>, Vec<u8>)>,
    pub forbidden_categories: Vec<Vec<u8>>,
    pub mission_terms: Vec<(Vec<Vec<u8>>, StatGroup)>,
    #[serde(default)]
    pub allow_missions: Vec<Vec<u8>>,
    pub manpower: Option<Amount>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ModuleConversion {
    pub module: Vec<u8>,
    pub category: Vec<u8>,
    pub cost_ic: Amount,
    pub resources: ResourcePool,
}

fn token(field: &Item) -> Vec<u8> {
    content_reader_parser::parser::c_string(field.value.scalar().unwrap_or_default()).to_ascii_lowercase()
}
pub(super) fn number(field: &Item) -> Amount {
    let scalar = field.value.scalar();
    scalar.and_then(script_fixed5).ok_or_else(|| {
        let key = String::from_utf8_lossy(content_reader_parser::parser::c_string(field.key.as_deref().unwrap_or_default()));
        match scalar {
            Some(text) => format!("{key} = {} is not a number", String::from_utf8_lossy(content_reader_parser::parser::c_string(text))),
            None => format!("{key} is not a number"),
        }
    })
}

pub(super) fn read_resources(pool: &mut ResourcePool, fields: &[Item]) {
    for field in fields {
        let Some(name) = field.key.as_deref() else {
            continue;
        };
        let name = content_reader_parser::parser::c_string(name).to_ascii_lowercase();
        let value = number(field);
        if let Some(entry) = pool.iter_mut().find(|(held, _)| held == &name) {
            entry.1 = value;
        } else {
            pool.push((name, value));
        }
    }
}

impl ModuleDesign {
    pub(super) fn read(fields: &[Item]) -> Self {
        let mut result = Self::default();
        for field in fields {
            if field.keyword_is("allow_equipment_type") {
                result.allow_types = super::category_list(&field.value, field.quoted());
            } else if field.keyword_is("forbid_equipment_type") {
                result.forbid_types = super::category_list(&field.value, field.quoted());
            } else if field.keyword_is("forbid_equipment_type_exact_match") {
                result.forbid_exact_types = super::category_list(&field.value, field.quoted());
            } else if field.keyword_is("forbid_equipment_type_exact_match_for_category") {
                for entry in field.value.items().unwrap_or_default() {
                    let category =
                        content_reader_parser::parser::c_string(entry.key.as_deref().unwrap_or_default())
                            .to_ascii_lowercase();
                    let mask = super::category_list(&entry.value, entry.quoted());
                    if let Some(previous) = result
                        .forbid_exact_for_category
                        .iter_mut()
                        .find(|(key, _)| key == &category)
                    {
                        previous.1 = mask;
                    } else {
                        result.forbid_exact_for_category.push((category, mask));
                    }
                }
            } else if field.keyword_is("allowed_module_categories") {
                for slot in field.value.items().unwrap_or_default() {
                    let name = content_reader_parser::parser::c_string(slot.key.as_deref().unwrap_or_default())
                        .to_ascii_lowercase();
                    for category in slot.value.items().unwrap_or_default() {
                        let pair = (name.clone(), token(category));
                        if !result.allowed_module_categories.contains(&pair) {
                            result.allowed_module_categories.push(pair);
                        }
                    }
                }
            } else if field.keyword_is("forbid_module_categories") {
                result.forbidden_categories = field
                    .value
                    .items()
                    .unwrap_or_default()
                    .iter()
                    .map(token)
                    .collect();
            } else if field.keyword_is("mission_type_stats") {
                let fields = field.value.items().unwrap_or_default();
                let mut missions = Vec::new();
                for limit in fields.iter().filter(|field| field.keyword_is("limit")) {
                    match limit.value.items() {
                        Some(items) => missions.extend(items.iter().map(token)),
                        None => missions.push(token(limit)),
                    }
                }
                result
                    .mission_terms
                    .push((missions, StatGroup::read(fields, false)));
            } else if field.keyword_is("allow_mission_type") {
                result.allow_missions = match field.value.items() {
                    Some(items) => items.iter().map(token).collect(),
                    None => vec![token(field)],
                };
            } else if field.keyword_is("manpower") {
                result.manpower = Some(number(field));
            } else if field.keyword_is("category") {
                result.category = token(field);
            } else if field.keyword_is("gui_category") {
                result.gui_category = token(field);
            } else if field.keyword_is("parent") {
                result.parent = token(field);
            } else if field.keyword_is("gfx") {
                if let Some(value) = field.value.scalar() {
                    result.gfx = content_reader_parser::parser::c_string(value).to_vec();
                }
            } else if field.keyword_is("xp_cost") {
                result.xp_cost = Some(number(field));
            } else if field.keyword_is("dismantle_cost_ic") {
                result.dismantle_cost_ic = Some(number(field));
            } else if field.keyword_is("build_cost_resources") {
                read_resources(
                    &mut result.build_resources,
                    field.value.items().unwrap_or_default(),
                );
            } else if field.keyword_is("dismantle_cost_resources") {
                read_resources(
                    &mut result.dismantle_resources,
                    field.value.items().unwrap_or_default(),
                );
            } else if field.keyword_is("can_convert_from") {
                let mut conversion = ModuleConversion { module: Vec::new(), category: Vec::new(), cost_ic: Ok(0), resources: Vec::new() };
                for value in field.value.items().unwrap_or_default() {
                    if value.keyword_is("module") {
                        conversion.module = token(value);
                    } else if value.keyword_is("module_category") {
                        conversion.category = token(value);
                    } else if value.keyword_is("convert_cost_ic") {
                        conversion.cost_ic = number(value);
                    } else if value.keyword_is("convert_cost_resources") {
                        read_resources(
                            &mut conversion.resources,
                            value.value.items().unwrap_or_default(),
                        );
                    }
                }
                result.conversions.push(conversion);
            }
        }
        result
    }

    pub fn conversion_from(
        &self,
        source_name: &[u8],
        source: &ModuleDesign,
    ) -> Option<&ModuleConversion> {
        let mut category = None;
        for conversion in &self.conversions {
            if !conversion.module.is_empty() && conversion.module.eq_ignore_ascii_case(source_name)
            {
                return Some(conversion);
            }
            if conversion.category == source.category {
                category = Some(conversion);
            }
        }
        category
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ModuleXpRules {
    pub add: i64,
    pub replace: i64,
    pub convert: i64,
    pub remove: i64,
}
impl ModuleXpRules {
    pub fn load(defines: &content_reader_define_values::Defines) -> std::io::Result<Self> {
        let value = |key| defines.fixed5("NProduction", key);
        Ok(Self {
            add: value("EQUIPMENT_MODULE_ADD_XP_COST")?,
            replace: value("EQUIPMENT_MODULE_REPLACE_XP_COST")?,
            convert: value("EQUIPMENT_MODULE_CONVERT_XP_COST")?,
            remove: value("EQUIPMENT_MODULE_REMOVE_XP_COST")?,
        })
    }

    pub fn slot(
        &self,
        target: Option<(&[u8], &ModuleDesign)>,
        source: Option<(&[u8], &ModuleDesign)>,
        source_active: bool,
        module_modifier: i64,
    ) -> Amount {
        let (module, default) = match target {
            None => {
                let Some((_, module)) = source else {
                    return Ok(0);
                };
                (module, self.remove)
            }
            Some((target_name, module)) => {
                let default = if let Some((source_name, source)) = source.filter(|_| source_active)
                {
                    if target_name.eq_ignore_ascii_case(source_name) {
                        return Ok(0);
                    }
                    if module.conversion_from(source_name, source).is_some() {
                        self.convert
                    } else {
                        self.replace
                    }
                } else {
                    self.add
                };
                (module, default)
            }
        };
        let cost = module.xp_cost.clone().unwrap_or(Ok(default))?;
        Ok(module_modifier.wrapping_add(100_000).wrapping_mul(cost) / 100_000)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StatValue {
    pub index: usize,
    pub value: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StatGroup {
    pub add: Vec<StatValue>,
    pub average: Vec<StatValue>,
    pub multiply: Vec<StatValue>,
    pub unread: Vec<(usize, String)>,
}
impl StatGroup {
    pub(super) fn read(fields: &[Item], direct: bool) -> Self {
        let mut result = Self::default();
        for field in fields {
            let target = if field.keyword_is("add_stats") {
                Some(&mut result.add)
            } else if field.keyword_is("add_average_stats") {
                Some(&mut result.average)
            } else if field.keyword_is("multiply_stats") {
                Some(&mut result.multiply)
            } else {
                None
            };
            let unread = if let Some(target) = target {
                Self::read_entries(target, field.value.items().unwrap_or_default())
            } else if direct {
                Self::read_entries(&mut result.multiply, std::slice::from_ref(field))
            } else {
                Vec::new()
            };
            result.unread.extend(unread);
        }
        result
    }
    pub(super) fn read_entries(target: &mut Vec<StatValue>, fields: &[Item]) -> Vec<(usize, String)> {
        let mut unread = Vec::new();
        for field in fields {
            let Some(index) = field.keyword().and_then(|key| stat_index(&key.folded())) else {
                continue;
            };
            match number(field) {
                Ok(value) => match target.iter_mut().find(|held| held.index == index) {
                    Some(held) => held.value = held.value.wrapping_add(value),
                    None => target.push(StatValue { index, value }),
                },
                Err(why) => unread.push((index, why)),
            }
        }
        unread
    }
    fn touches(&self, index: usize) -> bool {
        [&self.add, &self.average, &self.multiply].into_iter().flatten().any(|term| term.index == index)
    }
    fn merged<'a>(groups: impl IntoIterator<Item = &'a StatGroup>) -> Self {
        fn sum(target: &mut Vec<StatValue>, terms: &[StatValue]) {
            for term in terms {
                match target.iter_mut().find(|held| held.index == term.index) {
                    Some(held) => held.value = held.value.wrapping_add(term.value),
                    None => target.push(term.clone()),
                }
            }
        }
        let mut result = Self::default();
        for group in groups {
            sum(&mut result.add, &group.add);
            sum(&mut result.average, &group.average);
            sum(&mut result.multiply, &group.multiply);
        }
        result
    }
}

fn stat_term(values: &[StatValue], index: usize) -> i64 {
    values
        .iter()
        .find(|entry| entry.index == index)
        .map_or(0, |entry| entry.value)
}

fn component(group: &StatGroup, index: usize, add: i64, multiply: i64) -> StatContribution {
    let mut part = StatContribution {
        additive: stat_term(&group.add, index).wrapping_mul(add) / 100_000,
        multiplier: stat_term(&group.multiply, index).wrapping_mul(multiply) / 100_000,
        ..Default::default()
    };
    if let Some(term) = group.average.iter().find(|term| term.index == index) {
        part.average_sum = add.wrapping_mul(term.value) / 100_000;
        part.average_count = 1;
    }
    part
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StatSource {
    Equipment,
    Bonus(usize),
    DesignTeam,
    Upgrade(usize),
    Module(usize),
    Reliability,
}


pub fn finished_stat(index: usize, parts: &[StatContribution]) -> i64 {
    let mut total = StatContribution::default();
    for part in parts {
        total.additive = total.additive.wrapping_add(part.additive);
        total.average_sum = total.average_sum.wrapping_add(part.average_sum);
        total.average_count = total.average_count.wrapping_add(part.average_count);
        total.multiplier = total.multiplier.wrapping_add(part.multiplier);
    }
    let base = total.additive.wrapping_add(average_component(&total));
    if index == CARRIER_SIZE_STAT {
        let value = base.wrapping_add(total.multiplier);
        value.wrapping_sub(value.rem_euclid(100_000))
    } else {
        total.multiplier.wrapping_add(100_000).wrapping_mul(base) / 100_000
    }
}

pub fn ranked_lines(index: usize, positive: bool, mut sources: Vec<(String, StatContribution)>, after: Vec<(String, i64)>) -> Vec<(String, i64)> {
    sources.sort_by(|(left, _), (right, _)| left.as_bytes().cmp(right.as_bytes()));
    let mut total = StatContribution::default();
    for (_, part) in &sources {
        total.additive = total.additive.wrapping_add(part.additive);
        total.average_sum = total.average_sum.wrapping_add(part.average_sum);
        total.average_count = total.average_count.wrapping_add(part.average_count);
        total.multiplier = total.multiplier.wrapping_add(part.multiplier);
    }
    let mut base = total.additive.wrapping_add(average_component(&total));
    if index == CARRIER_SIZE_STAT {
        base = base.wrapping_add(total.multiplier);
    }
    let mut ranked: Vec<(String, i64)> = sources
        .into_iter()
        .filter_map(|(name, part)| {
            let multiplied = if index == CARRIER_SIZE_STAT { part.multiplier } else { part.multiplier.wrapping_mul(base) / 100_000 };
            let value = part.additive.wrapping_add(average_component(&part)).wrapping_add(multiplied);
            (value != 0).then_some((name, value))
        })
        .chain(after.into_iter().filter(|(_, value)| *value != 0))
        .collect();
    ranked.sort_by_key(|(_, value)| *value);
    if positive {
        ranked.reverse();
    }
    let mut table = NameTable::default();
    for (name, value) in ranked {
        table.add(name, value);
    }
    table.entries.into_iter().map(|(name, value, _)| (name, value)).collect()
}

struct NameTable {
    buckets: u64,
    entries: Vec<(String, i64, u64)>,
}

impl Default for NameTable {
    fn default() -> Self {
        Self { buckets: 16, entries: Vec::new() }
    }
}

impl NameTable {
    fn hash(name: &str) -> u64 {
        name.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3))
    }

    fn add(&mut self, name: String, value: i64) {
        if let Some(held) = self.entries.iter_mut().find(|(held, _, _)| *held == name) {
            held.1 = held.1.wrapping_add(value);
            return;
        }
        if self.entries.len() as u64 + 1 > self.buckets {
            self.buckets = if self.buckets < 512 { self.buckets * 8 } else { self.buckets * 2 };
            for (name, value, hash) in std::mem::take(&mut self.entries) {
                self.place(name, value, hash);
            }
        }
        let hash = Self::hash(&name);
        self.place(name, value, hash);
    }

    fn place(&mut self, name: String, value: i64, hash: u64) {
        let mask = self.buckets - 1;
        match self.entries.iter().position(|(_, _, held)| held & mask == hash & mask) {
            Some(first) => self.entries.insert(first, (name, value, hash)),
            None => self.entries.push((name, value, hash)),
        }
    }
}

fn average_component(source: &StatContribution) -> i64 {
    if source.average_count > 0 {
        if source.average_sum <= i64::MIN + 1 || source.average_sum == i64::MAX {
            0xffff_ffff
        } else {
            source.average_sum.wrapping_mul(100_000) / (i64::from(source.average_count) * 100_000)
        }
    } else {
        0
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct StatContribution {
    pub additive: i64,
    pub average_sum: i64,
    pub average_count: i32,
    pub multiplier: i64,
}

const ORGANISATION_ADDITIVE: std::ops::RangeInclusive<usize> = 0x25..=0x27;
const AIR_DEFENCE_STAT: usize = 0x2f;
const AGILITY_STAT: usize = 0x31;
const MAXIMUM_SPEED_STAT: usize = 0x3e;
const WEIGHT_STAT: usize = 0x43;
const THRUST_STAT: usize = 0x44;
const NAVAL_STRIKE_ATTACK_STAT: usize = 0x34;
const NAVAL_STRIKE_TARGETTING_STAT: usize = 0x35;
const NAVAL_STRIKE_MISSION: u32 = 0x10;
const PORT_STRIKE_MISSION: u32 = 1 << 8;
const WEAKEST_ARMAMENT: i64 = -0x53e2_d620_fb40;

pub struct DesignParts<'a> {
    pub equipment: &'a super::Equipment,
    pub stat_count: usize,
    pub bonuses: &'a [Vec<(usize, i64)>],
    pub organisation: &'a [(usize, i64)],
    pub upgrades: &'a [(&'a StatGroup, u8)],
    pub modules: &'a [&'a StatGroup],
    pub plane: bool,
    pub modular_plane: Option<ModularPlane<'a>>,
    pub committed: bool,
}

pub struct ModularPlane<'a> {
    pub thrust_agility: i64,
    pub single_naval_armament: bool,
    pub missions: &'a [MissionTerm<'a>],
}

#[derive(Clone, Copy, Debug)]
pub struct MissionTerm<'a> {
    pub module: &'a [u8],
    pub category: &'a [u8],
    pub mask: u32,
    pub group: &'a StatGroup,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MissionGroup {
    pub mask: u32,
    pub stats: Vec<(usize, i64)>,
}

impl MissionGroup {
    fn stat(&mut self, index: usize) -> Option<&mut i64> {
        self.stats.iter_mut().find(|(held, _)| *held == index).map(|(_, value)| value)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComposedStats {
    pub stats: Vec<i64>,
    pub missions: Vec<MissionGroup>,
    pub excluded: Vec<(Vec<u8>, u32)>,
}

type Armament<'a> = (&'a [u8], Vec<(&'a [u8], &'a StatGroup)>);

#[derive(Default)]
struct MissionDeltas {
    stats: Vec<(usize, Vec<(u32, StatContribution)>)>,
}

impl MissionDeltas {
    fn entry(&mut self, index: usize, mission: u32) -> &mut StatContribution {
        let at = match self.stats.iter().position(|(held, _)| *held == index) {
            Some(at) => at,
            None => {
                self.stats.push((index, Vec::new()));
                self.stats.len() - 1
            }
        };
        let missions = &mut self.stats[at].1;
        let at = match missions.iter().position(|(held, _)| *held == mission) {
            Some(at) => at,
            None => {
                missions.push((mission, StatContribution::default()));
                missions.len() - 1
            }
        };
        &mut missions[at].1
    }

    fn collect(&mut self, mask: u32, group: &StatGroup, equipment: &super::Equipment) {
        for bit in 0..u32::BITS {
            let mission = mask & (1 << bit);
            if mission == 0 {
                continue;
            }
            for value in &group.multiply {
                let factor = stat_term(&equipment.module_multiply_stats_multiplier, value.index).wrapping_add(100_000);
                let entry = self.entry(value.index, mission);
                entry.multiplier = entry.multiplier.wrapping_add(value.value.wrapping_mul(factor) / 100_000);
            }
            for value in &group.add {
                let factor = stat_term(&equipment.module_add_stats_multiplier, value.index).wrapping_add(100_000);
                let entry = self.entry(value.index, mission);
                entry.additive = entry.additive.wrapping_add(value.value.wrapping_mul(factor) / 100_000);
            }
            for value in &group.average {
                let factor = stat_term(&equipment.module_add_stats_multiplier, value.index).wrapping_add(100_000);
                let entry = self.entry(value.index, mission);
                entry.average_sum = entry.average_sum.wrapping_add(factor.wrapping_mul(value.value) / 100_000);
                entry.average_count = entry.average_count.wrapping_add(1);
            }
        }
    }

    fn gather<'a>(raw: &StatComponents, plane: &ModularPlane<'a>, equipment: &super::Equipment) -> (Self, Vec<(Vec<u8>, u32)>) {
        fn file<'t>(armaments: &mut Vec<Armament<'t>>, term: &MissionTerm<'t>) {
            match armaments.iter_mut().find(|(category, _)| *category == term.category) {
                Some((_, members)) => members.push((term.module, term.group)),
                None => armaments.push((term.category, vec![(term.module, term.group)])),
            }
        }
        let mut deltas = Self::default();
        let mut excluded = Vec::new();
        let mut naval: Vec<Armament<'a>> = Vec::new();
        let mut port: Vec<Armament<'a>> = Vec::new();
        let armament_missions = NAVAL_STRIKE_MISSION | PORT_STRIKE_MISSION;
        for term in plane.missions {
            if !plane.single_naval_armament || term.mask & armament_missions == 0 || !term.group.touches(NAVAL_STRIKE_ATTACK_STAT) || !term.group.touches(NAVAL_STRIKE_TARGETTING_STAT) {
                deltas.collect(term.mask, term.group, equipment);
                continue;
            }
            if term.mask & NAVAL_STRIKE_MISSION != 0 {
                file(&mut naval, term);
            }
            if term.mask & PORT_STRIKE_MISSION != 0 {
                file(&mut port, term);
            }
            if term.mask & !armament_missions != 0 {
                deltas.collect(term.mask & !armament_missions, term.group, equipment);
            }
        }
        for (mission, armaments) in [(NAVAL_STRIKE_MISSION, &naval), (PORT_STRIKE_MISSION, &port)] {
            deltas.armament(raw, mission, armaments, equipment, &mut excluded);
        }
        (deltas, excluded)
    }

    fn armament(&mut self, raw: &StatComponents, mission: u32, armaments: &[Armament<'_>], equipment: &super::Equipment, excluded: &mut Vec<(Vec<u8>, u32)>) {
        if let [(_, members)] = armaments {
            for (_, group) in members {
                self.collect(mission, group, equipment);
            }
            return;
        }
        let mut strongest = WEAKEST_ARMAMENT;
        let mut chosen = None;
        for (at, (_, members)) in armaments.iter().enumerate() {
            let merged = StatGroup::merged(members.iter().map(|(_, group)| *group));
            let attack = armament_value(&raw.values[NAVAL_STRIKE_ATTACK_STAT], &merged, NAVAL_STRIKE_ATTACK_STAT, equipment);
            let targetting = armament_value(&raw.values[NAVAL_STRIKE_TARGETTING_STAT], &merged, NAVAL_STRIKE_TARGETTING_STAT, equipment);
            let score = targetting.wrapping_mul(attack) / 100_000;
            if score > strongest {
                strongest = score;
                chosen = Some(at);
            }
        }
        for (at, (_, members)) in armaments.iter().enumerate() {
            for (module, group) in members {
                if chosen == Some(at) {
                    self.collect(mission, group, equipment);
                } else {
                    match excluded.iter_mut().find(|(held, _)| held.as_slice() == *module) {
                        Some((_, mask)) => *mask |= mission,
                        None => excluded.push((module.to_vec(), mission)),
                    }
                }
            }
        }
    }

    fn groups(&self, scaled: &StatComponents) -> Vec<MissionGroup> {
        let mut groups: Vec<MissionGroup> = Vec::new();
        for (index, base) in scaled.values.iter().enumerate() {
            let Some((_, missions)) = self.stats.iter().find(|(held, _)| *held == index) else { continue };
            for (mission, delta) in missions {
                if delta.additive == 0 && delta.average_count == 0 && delta.multiplier == 0 {
                    continue;
                }
                let at = match groups.iter().position(|group| group.mask == *mission) {
                    Some(at) => at,
                    None => {
                        groups.push(MissionGroup { mask: *mission, stats: Vec::new() });
                        groups.len() - 1
                    }
                };
                let value = finish_stat(
                    &StatContribution {
                        additive: base.additive.wrapping_add(delta.additive),
                        average_sum: base.average_sum.wrapping_add(delta.average_sum),
                        average_count: base.average_count.wrapping_add(delta.average_count),
                        multiplier: base.multiplier.wrapping_add(delta.multiplier),
                    },
                    index,
                );
                groups[at].stats.push((index, value));
            }
        }
        groups
    }
}

fn armament_value(base: &StatContribution, merged: &StatGroup, index: usize, equipment: &super::Equipment) -> i64 {
    let add_factor = stat_term(&equipment.module_add_stats_multiplier, index).wrapping_add(100_000);
    let multiply_factor = stat_term(&equipment.module_multiply_stats_multiplier, index).wrapping_add(100_000);
    let mut total = base.clone();
    total.additive = total.additive.wrapping_add(stat_term(&merged.add, index).wrapping_mul(add_factor) / 100_000);
    total.multiplier = total.multiplier.wrapping_add(stat_term(&merged.multiply, index).wrapping_mul(multiply_factor) / 100_000);
    if let Some(average) = merged.average.iter().find(|term| term.index == index) {
        total.average_sum = total.average_sum.wrapping_add(add_factor.wrapping_mul(average.value) / 100_000);
        total.average_count = total.average_count.wrapping_add(1);
    }
    let value = total.additive.wrapping_add(average_component(&total));
    total.multiplier.wrapping_add(100_000).wrapping_mul(value) / 100_000
}

fn finish_stat(source: &StatContribution, index: usize) -> i64 {
    let value = source.additive.wrapping_add(average_component(source));
    if index == CARRIER_SIZE_STAT {
        let value = value.wrapping_add(source.multiplier);
        if value % 100_000 == 0 {
            value
        } else {
            (value / 100_000 + (value >> 63)).wrapping_mul(100_000)
        }
    } else {
        value.wrapping_mul(source.multiplier.wrapping_add(100_000)) / 100_000
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatComponents {
    pub values: [StatContribution; STAT_COUNT],
}
impl Default for StatComponents {
    fn default() -> Self {
        Self {
            values: std::array::from_fn(|_| StatContribution::default()),
        }
    }
}
impl StatComponents {
    pub fn base(values: &[i64; STAT_COUNT]) -> Self {
        Self {
            values: std::array::from_fn(|index| StatContribution {
                additive: values[index],
                ..Default::default()
            }),
        }
    }
    pub fn applied(
        &mut self,
        additive: bool,
        index: usize,
        value: i64,
    ) -> Result<(), &'static str> {
        if index == STAT_COUNT
            && engine_executable::executable_tables::current()
                .and_then(|tables| tables.auxiliary.as_ref().ok())
                .and_then(|auxiliary| auxiliary.stat_metadata.as_ref().ok())
                .is_some_and(|metadata| metadata.len() > index)
        {
            return if value == 0 {
                Ok(())
            } else {
                Err("max_strength_factor is valid only on sub-unit bonuses")
            };
        }
        let target = self
            .values
            .get_mut(index)
            .ok_or("applied equipment stat index outside native metadata")?;
        let target = if additive {
            &mut target.additive
        } else {
            &mut target.multiplier
        };
        *target = target.wrapping_add(value);
        Ok(())
    }
    pub fn apply(&mut self, group: &StatGroup, scale: i64) -> Result<(), &'static str> {
        for value in &group.add {
            let target = self
                .values
                .get_mut(value.index)
                .ok_or("equipment additive stat index outside native metadata")?;
            target.additive = target
                .additive
                .wrapping_add(value.value.wrapping_mul(scale) / 100_000);
        }
        for value in &group.multiply {
            let target = self
                .values
                .get_mut(value.index)
                .ok_or("equipment multiplier stat index outside native metadata")?;
            target.multiplier = target
                .multiplier
                .wrapping_add(value.value.wrapping_mul(scale) / 100_000);
        }
        for value in &group.average {
            let target = self
                .values
                .get_mut(value.index)
                .ok_or("equipment average stat index outside native metadata")?;
            target.average_sum = target
                .average_sum
                .wrapping_add(value.value.wrapping_mul(scale) / 100_000);
            target.average_count = target.average_count.wrapping_add(1);
        }
        Ok(())
    }
    pub fn apply_module(
        &mut self,
        group: &StatGroup,
        equipment: &super::Equipment,
    ) -> Result<(), &'static str> {
        for value in &group.add {
            let target = self
                .values
                .get_mut(value.index)
                .ok_or("equipment additive stat index outside native metadata")?;
            let factor = stat_term(&equipment.module_add_stats_multiplier, value.index)
                .wrapping_add(100_000);
            target.additive = target
                .additive
                .wrapping_add(factor.wrapping_mul(value.value) / 100_000);
        }
        for value in &group.multiply {
            let target = self
                .values
                .get_mut(value.index)
                .ok_or("equipment multiplier stat index outside native metadata")?;
            let factor = stat_term(&equipment.module_multiply_stats_multiplier, value.index)
                .wrapping_add(100_000);
            target.multiplier = target
                .multiplier
                .wrapping_add(factor.wrapping_mul(value.value) / 100_000);
        }
        for value in &group.average {
            let target = self
                .values
                .get_mut(value.index)
                .ok_or("equipment average stat index outside native metadata")?;
            let factor = stat_term(&equipment.module_add_stats_multiplier, value.index)
                .wrapping_add(100_000);
            target.average_sum = target
                .average_sum
                .wrapping_add(factor.wrapping_mul(value.value) / 100_000);
            target.average_count = target.average_count.wrapping_add(1);
        }
        Ok(())
    }
    pub(crate) fn effective_reliability(&self) -> i64 {
        let source = &self.values[RELIABILITY_STAT];
        let base = source.additive.wrapping_add(average_component(source));
        (source.multiplier.wrapping_add(100_000).wrapping_mul(base) / 100_000).clamp(0, 100_000)
    }
    pub(crate) fn apply_reliability_scaling(
        &mut self,
        equipment: &super::Equipment,
    ) -> Result<(), &'static str> {
        if equipment.scaled_by_reliability.is_empty() {
            return Ok(());
        }
        let reliability = self.effective_reliability();
        for term in &equipment.scaled_by_reliability {
            let target = self
                .values
                .get_mut(term.index)
                .ok_or("reliability-scaled equipment stat index outside native metadata")?;
            target.additive = target
                .additive
                .wrapping_add(term.value.wrapping_mul(reliability) / 100_000);
        }
        Ok(())
    }
    pub fn finish_for(
        &self,
        equipment: &super::Equipment,
    ) -> Result<[i64; STAT_COUNT], &'static str> {
        let mut combined = self.clone();
        combined.apply_reliability_scaling(equipment)?;
        Ok(combined.finish())
    }
    fn raw(parts: &DesignParts<'_>) -> Result<Self, &'static str> {
        let mut raw = Self::base(&parts.equipment.stats);
        for &(index, value) in parts.bonuses.iter().flatten() {
            raw.applied(false, index, value)?;
        }
        for &(index, value) in parts.organisation {
            raw.applied(ORGANISATION_ADDITIVE.contains(&index), index, value)?;
        }
        for &(group, level) in parts.upgrades {
            raw.apply(group, i64::from(level).wrapping_mul(100_000))?;
        }
        for group in parts.modules {
            raw.apply_module(group, parts.equipment)?;
        }
        Ok(raw)
    }
    pub fn sources(parts: &DesignParts<'_>, index: usize) -> Result<Vec<(StatSource, StatContribution)>, &'static str> {
        let Some(&base) = parts.equipment.stats.get(index) else {
            return Ok(Vec::new());
        };
        let sum = |terms: &[(usize, i64)]| terms.iter().filter(|(held, _)| *held == index).fold(0_i64, |total, (_, value)| total.wrapping_add(*value));
        let mut sources = Vec::with_capacity(parts.bonuses.len() + parts.upgrades.len() + parts.modules.len() + 3);
        sources.push((StatSource::Equipment, StatContribution { additive: base, ..Default::default() }));
        for (at, bonus) in parts.bonuses.iter().enumerate() {
            sources.push((StatSource::Bonus(at), StatContribution { multiplier: sum(bonus), ..Default::default() }));
        }
        let team = sum(parts.organisation);
        sources.push((
            StatSource::DesignTeam,
            if ORGANISATION_ADDITIVE.contains(&index) {
                StatContribution { additive: team, ..Default::default() }
            } else {
                StatContribution { multiplier: team, ..Default::default() }
            },
        ));
        for (at, &(group, level)) in parts.upgrades.iter().enumerate() {
            let scale = i64::from(level).wrapping_mul(100_000);
            sources.push((StatSource::Upgrade(at), component(group, index, scale, scale)));
        }
        for (at, group) in parts.modules.iter().enumerate() {
            let add = stat_term(&parts.equipment.module_add_stats_multiplier, index).wrapping_add(100_000);
            let multiply = stat_term(&parts.equipment.module_multiply_stats_multiplier, index).wrapping_add(100_000);
            sources.push((StatSource::Module(at), component(group, index, add, multiply)));
        }
        if index != RELIABILITY_STAT
            && let Some(term) = parts.equipment.scaled_by_reliability.iter().find(|term| term.index == index)
            && term.value != 0
        {
            let value = term.value.wrapping_mul(Self::raw(parts)?.effective_reliability()) / 100_000;
            if value != 0 {
                sources.push((StatSource::Reliability, StatContribution { additive: value, ..Default::default() }));
            }
        }
        Ok(sources)
    }
    pub fn compose(parts: &DesignParts<'_>) -> Result<ComposedStats, &'static str> {
        if !(STAT_COUNT..=MAX_STAT_COUNT).contains(&parts.stat_count) {
            return Err("the build's equipment stat count is outside the counts any supported build has");
        }
        let raw = Self::raw(parts)?;
        let mut scaled = raw.clone();
        scaled.apply_reliability_scaling(parts.equipment)?;
        let mut stats = scaled.finish();
        let mut missions = Vec::new();
        let mut excluded = Vec::new();
        if let Some(plane) = &parts.modular_plane {
            let (deltas, armaments) = MissionDeltas::gather(&raw, plane, parts.equipment);
            missions = deltas.groups(&scaled);
            excluded = armaments;
            let factor = plane.thrust_agility;
            let (thrust, weight, agility) = (stats[THRUST_STAT], stats[WEIGHT_STAT], stats[AGILITY_STAT]);
            if thrust > weight {
                stats[AGILITY_STAT] = agility.wrapping_add(thrust.wrapping_sub(weight).wrapping_mul(factor) / 100_000);
            }
            for group in &mut missions {
                let own_thrust = group.stat(THRUST_STAT).map_or(thrust, |value| *value);
                let own_weight = group.stat(WEIGHT_STAT).map_or(weight, |value| *value);
                if own_thrust == thrust && own_weight == weight && group.stat(AGILITY_STAT).is_none() {
                    continue;
                }
                if group.stat(AGILITY_STAT).is_none() {
                    group.stats.push((AGILITY_STAT, agility));
                }
                if let Some(held) = group.stat(AGILITY_STAT) {
                    *held = held.wrapping_add(own_thrust.wrapping_sub(own_weight).wrapping_mul(factor) / 100_000);
                }
            }
        }
        let plane_floor = if parts.plane { 100_000 } else { i64::MIN };
        for (index, floor) in [(AIR_DEFENCE_STAT, plane_floor), (AGILITY_STAT, plane_floor), (MAXIMUM_SPEED_STAT, 0), (RELIABILITY_STAT, 0)] {
            stats[index] = stats[index].max(floor);
            for group in &mut missions {
                if let Some(held) = group.stat(index) {
                    *held = (*held).max(floor);
                }
            }
        }
        if parts.committed {
            stats[RELIABILITY_STAT] = stats[RELIABILITY_STAT].min(100_000);
            for group in &mut missions {
                if let Some(held) = group.stat(RELIABILITY_STAT) {
                    *held = (*held).min(100_000);
                }
            }
        }
        let mut stats = stats.to_vec();
        stats.resize(parts.stat_count, 0);
        Ok(ComposedStats { stats, missions, excluded })
    }
    pub fn finish(&self) -> [i64; STAT_COUNT] {
        std::array::from_fn(|index| finish_stat(&self.values[index], index))
    }
}
