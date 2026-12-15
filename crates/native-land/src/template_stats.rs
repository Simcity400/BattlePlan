use std::collections::HashMap;
use std::sync::Arc;

use dataset::definitions::{Definitions, EquipmentRankQuery};
use dataset::fold::{self, Hour, In, Input};
use dataset::rows::reason;
use dataset::{CellKind, ColumnSpec};
use replay_data::rows::{Recorded, SubunitDesign, SubunitDesignRow, TableId, TemplateSubunit, VariantDesignState, VariantStatsRow};
use widget_data::format::{NumberFormat, Percent};
use widget_data::model::Cell;
use widget_data::{Fixed, Format, Value};

pub mod clones;
pub mod division;
pub mod pick;

use division::{Defines, Equipment, NoFillWeight, STATS, Unit};
use pick::Candidate;

struct Stat {
    index: usize,
    label_key: &'static str,
    decimals: u8,
    percent: bool,
}

const fn stat(index: usize, label_key: &'static str, decimals: u8, percent: bool) -> Stat {
    Stat { index, label_key, decimals, percent }
}

const fn spec(key: &'static str, label: &'static str) -> ColumnSpec {
    ColumnSpec::new(key, CellKind::Value, "The figure the game's division designer shows for the template: the game's own unit stat calculation ported over the recorded sub-unit stat blocks of the template's country and the design the game picks for each equipment type, five decimals, with equipment the owner has no usable design of left out as the game leaves it out; not recorded, naming why, when an input is not recorded, the game build's stat table differs, or a sub-unit's stat block cannot be resolved").label(label).decimals(5)
}

pub const COLUMNS: [ColumnSpec; 26] = [
    spec("speed", "Speed"),
    spec("hp", "HP"),
    spec("organisation", "Organisation"),
    spec("recovery-rate", "Recovery Rate"),
    spec("reconnaissance", "Reconnaissance"),
    spec("suppression", "Suppression"),
    spec("weight", "Weight"),
    spec("supply-use", "Supply Use"),
    spec("reliability", "Reliability"),
    spec("reliability-factor", "Reliability Factor"),
    spec("trickleback", "Trickleback"),
    spec("experience-loss", "Experience Loss"),
    spec("hardness", "Hardness"),
    spec("soft-attack", "Soft Attack"),
    spec("hard-attack", "Hard Attack"),
    spec("air-attack", "Air Attack"),
    spec("defense", "Defense"),
    spec("breakthrough", "Breakthrough"),
    spec("armor", "Armor"),
    spec("piercing", "Piercing"),
    spec("initiative", "Initiative"),
    spec("entrenchment", "Entrenchment"),
    spec("equipment-capture", "Equipment Capture"),
    spec("fuel-capacity", "Fuel Capacity"),
    spec("fuel-usage", "Fuel Usage"),
    ColumnSpec::new("production-cost", CellKind::Value, "The upper end of the production cost the game's division designer estimates for the template: the equipment a division needs, priced with the owner's best design of each equipment type from the game's own best-design list, as the designer's estimate prices it (a type the owner has no design of adds nothing); where the designer's preferred designs are cheaper it shows a range that starts lower, whose lower end the recording does not hold the inputs to rank; not recorded, naming why, when an input is not recorded").label("Production Cost").decimals(5),
];

const STATS_SHOWN: [Stat; 26] = [
    stat(0x3e, "STAT_COMMON_MAXIMUM_SPEED", 1, false),
    stat(division::stat::MAX_STRENGTH, "STAT_COMMON_MAX_STRENGTH", 1, false),
    stat(0x3c, "STAT_COMMON_MAX_ORG", 1, false),
    stat(0x00, "STAT_ARMY_DEFAULT_MORALE", 1, true),
    stat(0x06, "STAT_ARMY_RECON", 1, false),
    stat(0x0c, "STAT_ARMY_SUPRESSION", 1, false),
    stat(0x43, "STAT_COMMON_WEIGHT", 1, false),
    stat(0x0b, "STAT_ARMY_SUPPLY_CONSUMPTION", 2, false),
    stat(0x41, "STAT_COMMON_RELIABILITY", 1, true),
    stat(0x42, "STAT_COMMON_RELIABILITY_FACTOR", 1, true),
    stat(0x09, "STAT_ARMY_CASUALTY_TRICKLEBACK", 1, true),
    stat(0x0e, "STAT_ARMY_EXPERIENCE_LOSS_FACTOR", 1, true),
    stat(0x03, "STAT_ARMY_HARDNESS", 1, true),
    stat(0x04, "STAT_ARMY_SOFT_ATTACK", 1, false),
    stat(0x05, "STAT_ARMY_HARD_ATTACK", 1, false),
    stat(0x30, "STAT_AIR_ATTACK", 1, false),
    stat(0x01, "STAT_ARMY_DEFENSE", 1, false),
    stat(0x02, "STAT_ARMY_BREAKTHROUGH", 1, false),
    stat(0x3f, "STAT_COMMON_ARMOR", 1, false),
    stat(0x40, "STAT_COMMON_PIERCING", 1, false),
    stat(0x08, "STAT_ARMY_INITIATIVE", 1, true),
    stat(0x07, "STAT_ARMY_ENTRENCHMENT", 1, false),
    stat(0x0f, "STAT_ARMY_EQUIPMENT_CAPTURE_FACTOR", 1, true),
    stat(0x10, "STAT_ARMY_FUEL_CAPACITY", 1, false),
    stat(0x45, "STAT_COMMON_FUEL_CONSUMPTION", 2, false),
    stat(0x4d, "STAT_COMMON_BUILD_COST_IC", 2, false),
];

const CALCULATED: [(usize, &str); 15] = [
    (division::stat::HARDNESS, "STAT_ARMY_HARDNESS"),
    (division::stat::CASUALTY_TRICKLEBACK, "STAT_ARMY_CASUALTY_TRICKLEBACK"),
    (division::stat::SUPPLY_CONSUMPTION_FACTOR, "STAT_ARMY_SUPPLY_CONSUMPTION_FACTOR"),
    (division::stat::SUPPLY_CONSUMPTION, "STAT_ARMY_SUPPLY_CONSUMPTION"),
    (division::stat::SUPPRESSION, "STAT_ARMY_SUPRESSION"),
    (division::stat::SUPPRESSION_FACTOR, "STAT_ARMY_SUPRESSION_FACTOR"),
    (division::stat::FUEL_CAPACITY, "STAT_ARMY_FUEL_CAPACITY"),
    (division::stat::MAXIMUM_ORGANISATION, "STAT_COMMON_MAX_ORG"),
    (division::stat::MAXIMUM_SPEED, "STAT_COMMON_MAXIMUM_SPEED"),
    (division::stat::ARMOR, "STAT_COMMON_ARMOR"),
    (division::stat::PIERCING, "STAT_COMMON_PIERCING"),
    (division::stat::RELIABILITY, "STAT_COMMON_RELIABILITY"),
    (division::stat::FUEL_CONSUMPTION, "STAT_COMMON_FUEL_CONSUMPTION"),
    (division::stat::FUEL_CONSUMPTION_FACTOR, "STAT_COMMON_FUEL_CONSUMPTION_FACTOR"),
    (division::stat::BUILD_COST_IC, "STAT_COMMON_BUILD_COST_IC"),
];

pub(crate) fn stat_labels() -> impl Iterator<Item = (usize, &'static str)> {
    STATS_SHOWN.iter().map(|stat| (stat.index, stat.label_key)).chain(CALCULATED)
}

pub fn formats() -> impl Iterator<Item = (&'static str, Format)> {
    COLUMNS.iter().zip(&STATS_SHOWN).map(|(spec, stat)| {
        let mut format = NumberFormat::new(stat.decimals);
        if stat.percent {
            format.percent = Percent::Fraction;
        }
        (spec.key, Format::Number(format))
    })
}

const DESIGNER_STATS: &str = "division designer stats";

pub const ICON_FIELDS: [&str; 3] = ["subunits", "country", "excluded_variants"];
const DESIGN_FIELDS: [&str; 1] = ["design"];
const VARIANT_FIELDS: [&str; 4] = ["equipment_token", "archetype_token", "creator_link", "design"];
const LANE_FIELDS: [&str; 10] = ["values[0]", "values[1]", "values[2]", "values[3]", "values[4]", "values[5]", "values[6]", "values[7]", "values[8]", "values[9]"];
const UPGRADE_FIELDS: [&str; 1] = ["level"];
const MODULE_FIELDS: [&str; 3] = ["slot", "definition_token", "definition_active"];
const ROSTER_FIELDS: [&str; 1] = ["variant"];
const FEATURE_FIELDS: [&str; 1] = ["dlc_mask"];

pub const INPUTS: [Input; 7] = [
    Input { table: TableId::SubunitDesigns, columns: &DESIGN_FIELDS, keyed: true },
    Input { table: TableId::VariantDefinitions, columns: &VARIANT_FIELDS, keyed: true },
    Input { table: TableId::VariantStats, columns: &LANE_FIELDS, keyed: true },
    Input { table: TableId::VariantUpgrades, columns: &UPGRADE_FIELDS, keyed: true },
    Input { table: TableId::VariantModules, columns: &MODULE_FIELDS, keyed: true },
    Input { table: TableId::AvailableEquipmentVariants, columns: &ROSTER_FIELDS, keyed: true },
    Input { table: TableId::SimulationFeatures, columns: &FEATURE_FIELDS, keyed: true },
];

const PRIMARY_ROSTER: u8 = 0;
const BEST_ROSTER: u8 = 2;
const SUPPORT_GROUP: &str = "support";
const SUPPORT_CATEGORY: &str = "support";
const NO_DESIGNS: &str = "The recording holds no sub-unit stat blocks at this hour";
const NO_COMPOSITION: &str = "The template's grouped sub-units were not recorded at this hour";

struct Variant {
    archetype: u32,
    equipment: u32,
    creator: u32,
    stats: Result<Box<[i64; STATS]>, String>,
}

pub struct Designer {
    definitions: Arc<Definitions>,
    icon: [usize; 3],
    design: usize,
    variant: [usize; 4],
    lanes: [usize; 10],
    upgrade: usize,
    module: [usize; 3],
    roster: usize,
    feature: usize,
    literal: usize,
    link: usize,
    ready: Option<Result<Ready, String>>,
}

struct Ready {
    defines: Defines,
    stat_count: usize,
    support_category: u64,
    dlc_mask: u32,
    designs: HashMap<(u32, u32), Result<Arc<SubunitDesign>, String>>,
    variants: HashMap<u64, Arc<Variant>>,
    upgrades: HashMap<u64, i32>,
    modules: HashMap<u64, Vec<(u32, u32, bool)>>,
    rosters: HashMap<u32, Vec<(u32, u64)>>,
    best: HashMap<u32, Vec<(u32, u64)>>,
    ranks: HashMap<u64, Result<Candidate, String>>,
    groups: HashMap<u32, bool>,
    picks: HashMap<(u32, u32), Option<u64>>,
    best_picks: HashMap<(u32, u32), Option<u64>>,
    clones: clones::Holders,
}

pub struct Inputs<'a> {
    pub links: In<'a>,
    pub lexical: In<'a>,
    pub designs: In<'a>,
    pub variants: In<'a>,
    pub lanes: In<'a>,
    pub upgrades: In<'a>,
    pub modules: In<'a>,
    pub rosters: In<'a>,
    pub features: In<'a>,
}

impl<'a> Inputs<'a> {
    pub fn of(at: &Hour<'a>, first: usize, links: usize, lexical: usize) -> Self {
        Self {
            links: at.input(links),
            lexical: at.input(lexical),
            designs: at.input(first),
            variants: at.input(first + 1),
            lanes: at.input(first + 2),
            upgrades: at.input(first + 3),
            modules: at.input(first + 4),
            rosters: at.input(first + 5),
            features: at.input(first + 6),
        }
    }

    pub fn moved(&self) -> bool {
        [&self.designs, &self.variants, &self.lanes, &self.upgrades, &self.modules, &self.rosters, &self.features, &self.lexical].iter().any(|input| input.whole || input.moved || !input.quiet())
    }

    fn incomplete(&self) -> Option<String> {
        if self.designs.unrecorded() {
            return Some(widget_data::missing::made_before(DESIGNER_STATS));
        }
        ([
            (&self.designs, TableId::SubunitDesigns),
            (&self.variants, TableId::VariantDefinitions),
            (&self.lanes, TableId::VariantStats),
            (&self.upgrades, TableId::VariantUpgrades),
            (&self.modules, TableId::VariantModules),
            (&self.rosters, TableId::AvailableEquipmentVariants),
            (&self.features, TableId::SimulationFeatures),
            (&self.lexical, TableId::LexicalTokens),
            (&self.links, TableId::CountryLinks),
        ]
        .into_iter()
        .find(|(input, _)| !input.complete())
        .map(|(input, _)| input.refused("Designer stats are"))).map(String::from)
    }
}

fn fixed(raw: i64) -> Value {
    Fixed::from_i64(raw, 5).map_or_else(|_| Value::NotRecorded(reason("The figure is too large to show")), Value::known)
}

pub(super) fn refused(why: &str) -> Vec<Cell> {
    vec![Cell::Value(Value::NotRecorded(reason(why))); COLUMNS.len()]
}

impl Designer {
    pub fn new(definitions: Arc<Definitions>) -> Self {
        Self {
            definitions,
            icon: ICON_FIELDS.map(|field| fold::column(TableId::DivisionTemplateIcons, field)),
            design: fold::column(TableId::SubunitDesigns, "design"),
            variant: VARIANT_FIELDS.map(|field| fold::column(TableId::VariantDefinitions, field)),
            lanes: LANE_FIELDS.map(|field| fold::column(TableId::VariantStats, field)),
            upgrade: fold::column(TableId::VariantUpgrades, "level"),
            module: MODULE_FIELDS.map(|field| fold::column(TableId::VariantModules, field)),
            roster: fold::column(TableId::AvailableEquipmentVariants, "variant"),
            feature: fold::column(TableId::SimulationFeatures, "dlc_mask"),
            literal: fold::column(TableId::LexicalTokens, "literal"),
            link: fold::column(TableId::CountryLinks, "canonical_slot"),
            ready: None,
        }
    }

    pub fn forget(&mut self) {
        self.ready = None;
    }

    fn prepare(&self, inputs: &Inputs<'_>) -> Result<Ready, String> {
        if let Some(why) = inputs.incomplete() {
            return Err(why);
        }
        for (index, expected) in stat_labels() {
            let found = self.definitions.equipment_stat(index as u32)?.map(|stat| stat.label_key);
            if found.as_deref() != Some(expected) {
                return Err(format!("This game build's stat table holds {} at stat {index}, where the ported division calculation was proved with {expected}", found.as_deref().unwrap_or("nothing")));
            }
        }
        let stat_count = match self.definitions.equipment_stat(division::stat::MAX_STRENGTH_FACTOR as u32)? {
            None => VariantStatsRow::BASE_STAT_COUNT,
            Some(stat) if stat.label_key == "STAT_COMMON_MAX_STRENGTH_FACTOR" => STATS,
            Some(_) => return Err("This game build has a different stat where the division designer expects the HP bonus".to_owned()),
        };
        let define = |name: &str| self.definitions.define_fixed5("NMilitary", name);
        let defines = Defines {
            armor_vs_average: define("ARMOR_VS_AVERAGE")?,
            pen_vs_average: define("PEN_VS_AVERAGE")?,
            fuel_capacity_default_hours: define("FUEL_CAPACITY_DEFAULT_HOURS")?,
            army_fuel_cost_mult: define("ARMY_FUEL_COST_MULT")?,
            slowest_speed: define("SLOWEST_SPEED")?,
            max_casualty_trickleback: define("MAX_CASUALTY_TRICKLEBACK")?,
        };
        let support_category = self.definitions.unit_category_mask(SUPPORT_CATEGORY)?.ok_or("The recording's unit categories name no support category")?;
        let features = &inputs.features;
        let dlc_mask = features.rows().first().and_then(|&(slot, _)| features.number(self.feature, slot)).ok_or("The recording holds no DLC feature mask at this hour")? as u32;
        let mut upgrades: HashMap<u64, i32> = HashMap::new();
        for (slot, key) in inputs.upgrades.rows() {
            let level = inputs.upgrades.number(self.upgrade, slot).unwrap_or(0) as u8;
            let sum = upgrades.entry((key >> 32) as u64).or_default();
            *sum = sum.wrapping_add(i32::from(level));
        }
        let mut modules: HashMap<u64, Vec<(u32, u32, bool)>> = HashMap::new();
        for (slot, key) in inputs.modules.rows() {
            let number = |column: usize| inputs.modules.number(self.module[column], slot).unwrap_or(0);
            modules.entry((key >> 32) as u64).or_default().push((number(0) as u32, number(1) as u32, number(2) != 0));
        }
        let mut rosters: HashMap<u32, Vec<(u32, u64)>> = HashMap::new();
        let mut best: HashMap<u32, Vec<(u32, u64)>> = HashMap::new();
        for (slot, key) in inputs.rosters.rows() {
            let list = match ((key >> 32) & 3) as u8 {
                PRIMARY_ROSTER => &mut rosters,
                BEST_ROSTER => &mut best,
                _ => continue,
            };
            let variant = inputs.rosters.number(self.roster, slot).unwrap_or(0) as u64;
            list.entry((key >> 34) as u32).or_default().push((key as u32, variant));
        }
        for roster in rosters.values_mut().chain(best.values_mut()) {
            roster.sort_unstable();
        }
        Ok(Ready { defines, stat_count, support_category, dlc_mask, designs: HashMap::new(), variants: HashMap::new(), upgrades, modules, rosters, best, ranks: HashMap::new(), groups: HashMap::new(), picks: HashMap::new(), best_picks: HashMap::new(), clones: clones::Holders::of(inputs.designs.rows().into_iter().map(|(_, key)| ((key >> 32) as u32, key as u32))) })
    }

    pub fn refresh(&mut self, inputs: &Inputs<'_>) {
        if self.ready.is_none() || inputs.moved() {
            self.ready = Some(self.prepare(inputs));
        }
    }

    pub fn stats(&mut self, inputs: &Inputs<'_>, icons: &In<'_>, row: u32, owner: u32) -> Vec<Cell> {
        let mut ready = match self.ready.take() {
            Some(Ok(ready)) => ready,
            Some(Err(why)) => {
                let cells = refused(&why);
                self.ready = Some(Err(why));
                return cells;
            }
            None => return refused(NO_DESIGNS),
        };
        let cells = match self.calculate(&mut ready, inputs, icons, row, owner) {
            Ok((stats, cost)) => STATS_SHOWN
                .iter()
                .map(|stat| match &cost {
                    Err(why) if stat.index == division::stat::BUILD_COST_IC => Cell::Value(Value::NotRecorded(reason(why))),
                    Ok(cost) if stat.index == division::stat::BUILD_COST_IC => Cell::Value(fixed(*cost)),
                    _ => Cell::Value(fixed(stats[stat.index])),
                })
                .collect(),
            Err(why) => refused(&why),
        };
        self.ready = Some(Ok(ready));
        cells
    }

    fn calculate(&self, ready: &mut Ready, inputs: &Inputs<'_>, icons: &In<'_>, row: u32, owner: u32) -> Result<([i64; STATS], Result<i64, String>), String> {
        let subunits = match icons.opaque::<Vec<TemplateSubunit>>(self.icon[0], row) {
            Some(Ok(subunits)) => subunits,
            Some(Err(_)) => return Err("The template's sub-units could not be read from the recording".to_owned()),
            None => return Err(NO_COMPOSITION.to_owned()),
        };
        let scope = icons.number(self.icon[1], row).ok_or(NO_COMPOSITION)? as u32;
        let excluded = match icons.u64s(self.icon[2], row) {
            Some(Ok(excluded)) => excluded,
            Some(Err(_)) => return Err("The template's excluded designs could not be read from the recording".to_owned()),
            None => Vec::new(),
        };
        let mut designs = Vec::with_capacity(subunits.len());
        for subunit in &subunits {
            let key = if subunit.local != 0 {
                if !ready.clones.attributed(scope, subunit.token) {
                    return Err(clones::UNATTRIBUTED.to_owned());
                }
                (scope, subunit.token)
            } else {
                (SubunitDesignRow::GLOBAL, subunit.token)
            };
            let design = self.design(ready, inputs, key)?;
            let support_group = self.support_group(ready, inputs, design.group)?;
            let support = design.types & ready.support_category != 0;
            designs.push((design, subunit.count, support_group, support));
        }
        let units: Vec<Unit<'_>> = designs.iter().map(|(design, count, support_group, support)| Unit { design, count: *count, support_group: *support_group, support: *support }).collect();
        let mut picked: HashMap<u32, Arc<Variant>> = HashMap::new();
        let mut best: HashMap<u32, Arc<Variant>> = HashMap::new();
        let mut priced = Ok(());
        let mut seen = std::collections::HashSet::new();
        for archetype in units.iter().flat_map(|unit| unit.design.requirements.iter().map(|need| need.archetype_token)) {
            if !seen.insert(archetype) {
                continue;
            }
            if let Some(variant) = self.pick(ready, inputs, owner, archetype, &excluded)? {
                picked.insert(archetype, variant);
            }
            match self.best_pick(ready, inputs, owner, archetype) {
                Ok(Some(variant)) => {
                    best.insert(archetype, variant);
                }
                Ok(None) => {}
                Err(why) => priced = Err(why),
            }
        }
        for variant in picked.values() {
            if let Err(why) = &variant.stats {
                return Err(why.clone());
            }
        }
        let result = division::division(
            &units,
            |archetype| picked.get(&archetype).and_then(|variant| variant.stats.as_ref().ok().map(|stats| Equipment { stats, archetype: variant.archetype })),
            &ready.defines,
        );
        let no_fill = |NoFillWeight(archetype)| format!("The recording holds no fill weight for equipment type {}", self.spell(inputs, archetype));
        let stats = result.map_err(no_fill)?.stats;
        let cost = priced.and_then(|()| {
            if let Some(why) = best.values().find_map(|variant| variant.stats.as_ref().err()) {
                return Err(why.clone());
            }
            let estimate = division::division(
                &units,
                |archetype| best.get(&archetype).and_then(|variant| variant.stats.as_ref().ok().map(|stats| Equipment { stats, archetype: variant.archetype })),
                &ready.defines,
            );
            Ok(estimate.map_err(no_fill)?.stats[division::stat::BUILD_COST_IC])
        });
        Ok((stats, cost))
    }

    fn spell(&self, inputs: &Inputs<'_>, token: u32) -> String {
        crate::template::literal(&inputs.lexical, self.literal, token).unwrap_or_else(|_| format!("token {token}"))
    }

    fn design(&self, ready: &mut Ready, inputs: &Inputs<'_>, key: (u32, u32)) -> Result<Arc<SubunitDesign>, String> {
        ready
            .designs
            .entry(key)
            .or_insert_with(|| {
                let found = inputs.designs.find((u128::from(key.0) << 32) | u128::from(key.1));
                let local = if key.0 == SubunitDesignRow::GLOBAL { "global" } else { "country's own" };
                match found.and_then(|slot| inputs.designs.opaque::<SubunitDesign>(self.design, slot)) {
                    Some(Ok(design)) => {
                        design.check_stats().map_err(|error| error.to_string())?;
                        if design.stats.len() != ready.stat_count {
                            return Err("The sub-unit's stats do not match the recording's executable stat table".to_owned());
                        }
                        Ok(Arc::new(design))
                    }
                    Some(Err(_)) => Err("A sub-unit's stats could not be read from the recording".to_owned()),
                    None => Err(format!("The recording holds no {local} stat block for sub-unit {}", self.spell(inputs, key.1))),
                }
            })
            .clone()
    }

    fn support_group(&self, ready: &mut Ready, inputs: &Inputs<'_>, group: u32) -> Result<bool, String> {
        if let Some(&known) = ready.groups.get(&group) {
            return Ok(known);
        }
        let support = group != 0 && crate::template::literal(&inputs.lexical, self.literal, group)? == SUPPORT_GROUP;
        ready.groups.insert(group, support);
        Ok(support)
    }

    fn variant(&self, ready: &mut Ready, inputs: &Inputs<'_>, handle: u64) -> Option<Arc<Variant>> {
        if let Some(variant) = ready.variants.get(&handle) {
            return Some(Arc::clone(variant));
        }
        let (variants, lanes) = (&inputs.variants, &inputs.lanes);
        let slot = variants.find(u128::from(handle))?;
        let number = |column: usize| variants.number(self.variant[column], slot).unwrap_or(0) as u32;
        let stats = (|| {
            let mut stats = Box::new([0_i64; STATS]);
            match variants.opaque::<Recorded<VariantDesignState>>(self.variant[3], slot) {
                Some(Ok(Recorded::Value(state))) if !state.stat_cache.is_empty() => {
                    for entry in &state.stat_cache {
                        if let Some(value) = stats.get_mut(entry.index as usize) {
                            *value = entry.value;
                        }
                    }
                }
                Some(Ok(Recorded::Value(_))) => return Err(widget_data::missing::made_before(DESIGNER_STATS)),
                Some(Err(_)) => return Err("This design could not be read from the recording".to_owned()),
                _ => return Err("The stats of a design the template uses were not recorded at this hour".to_owned()),
            }
            let lane = lanes.find(u128::from(handle)).ok_or("A design this template uses has no recorded stats")?;
            for (column, &index) in VariantStatsRow::LANE_STATS.iter().enumerate() {
                stats[index as usize] = lanes.number(self.lanes[column], lane).ok_or("The capture withheld a stat of a design the template uses")?;
            }
            Ok(stats)
        })();
        let variant = Arc::new(Variant { archetype: number(1), equipment: number(0), creator: number(2), stats });
        ready.variants.insert(handle, Arc::clone(&variant));
        Some(variant)
    }

    fn candidate(&self, ready: &mut Ready, inputs: &Inputs<'_>, handle: u64, variant: &Variant) -> Result<Candidate, String> {
        if let Some(known) = ready.ranks.get(&handle) {
            return known.clone();
        }
        let ranked = (|| {
            let equipment = crate::template::literal(&inputs.lexical, self.literal, variant.equipment)?;
            let spelled: Vec<(String, String, bool)> = ready
                .modules
                .get(&handle)
                .into_iter()
                .flatten()
                .map(|&(slot, module, active)| Ok((crate::template::literal(&inputs.lexical, self.literal, slot)?, if module == 0 { String::new() } else { crate::template::literal(&inputs.lexical, self.literal, module)? }, active)))
                .collect::<Result<_, String>>()?;
            let modules: Vec<(&str, &str, bool)> = spelled.iter().map(|(slot, module, active)| (slot.as_str(), module.as_str(), *active)).collect();
            let rank = self
                .definitions
                .equipment_rank(&EquipmentRankQuery { equipment: &equipment, dlc_mask: ready.dlc_mask, modules: &modules })?
                .ok_or_else(|| format!("Equipment type {equipment} is not in the recording's equipment definitions"))?;
            let upgrades = ready.upgrades.get(&handle).copied().unwrap_or(0);
            Ok(Candidate { variant: handle, creator: variant.creator, depth: rank.depth, upgrade_rank: if rank.modular { 0 } else { upgrades }, valid: rank.failures.is_empty() })
        })();
        ready.ranks.insert(handle, ranked.clone());
        ranked
    }

    fn best_pick(&self, ready: &mut Ready, inputs: &Inputs<'_>, owner: u32, archetype: u32) -> Result<Option<Arc<Variant>>, String> {
        if let Some(known) = ready.best_picks.get(&(owner, archetype)) {
            return Ok(known.and_then(|handle| ready.variants.get(&handle).cloned()));
        }
        let roster = ready.best.get(&owner).cloned().unwrap_or_default();
        let mut candidates = Vec::new();
        for (_, handle) in roster {
            let Some(variant) = self.variant(ready, inputs, handle) else {
                return Err("The owner's best equipment names a design that was not recorded".to_owned());
            };
            if variant.archetype == archetype {
                candidates.push(self.candidate(ready, inputs, handle, &variant)?);
            }
        }
        let links = &inputs.links;
        let canonical = |tag: u32| links.find(u128::from(tag)).and_then(|row| links.number(self.link, row)).map_or(u32::MAX, |slot| slot as u32);
        let shown: Vec<&Candidate> = candidates.iter().collect();
        let chosen = pick::best(owner, &shown, &canonical).map(|candidate| candidate.variant);
        ready.best_picks.insert((owner, archetype), chosen);
        Ok(chosen.and_then(|handle| ready.variants.get(&handle).cloned()))
    }

    fn pick(&self, ready: &mut Ready, inputs: &Inputs<'_>, owner: u32, archetype: u32, excluded: &[u64]) -> Result<Option<Arc<Variant>>, String> {
        if excluded.is_empty()
            && let Some(known) = ready.picks.get(&(owner, archetype))
        {
            return Ok(known.and_then(|handle| ready.variants.get(&handle).cloned()));
        }
        let roster = ready.rosters.get(&owner).cloned().unwrap_or_default();
        let mut candidates = Vec::new();
        for (_, handle) in roster {
            let Some(variant) = self.variant(ready, inputs, handle) else {
                return Err("The owner's equipment names a design that was not recorded".to_owned());
            };
            if variant.archetype == archetype {
                candidates.push(self.candidate(ready, inputs, handle, &variant)?);
            }
        }
        let links = &inputs.links;
        let canonical = |tag: u32| links.find(u128::from(tag)).and_then(|row| links.number(self.link, row)).map_or(u32::MAX, |slot| slot as u32);
        let shown: Vec<&Candidate> = candidates.iter().collect();
        let chosen = pick::pick(owner, &shown, excluded, &canonical).map(|candidate| candidate.variant);
        if excluded.is_empty() {
            ready.picks.insert((owner, archetype), chosen);
        }
        Ok(chosen.and_then(|handle| ready.variants.get(&handle).cloned()))
    }
}

#[cfg(test)]
mod tests;
