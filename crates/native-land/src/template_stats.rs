use std::collections::HashMap;
use std::sync::Arc;

use dataset::definitions::{Definitions, EquipmentRankQuery};
use dataset::fold::{self, Hour, In, Input};
use dataset::rows::reason;
use dataset::{CellKind, ColumnSpec};
use replay_data::rows::{
    AvailableEquipmentVariantRow, CountryLinkRow, LexicalTokenRow, Recorded, SimulationFeatureRow, SubunitDesign, SubunitDesignRow, TableId, TemplateLayout, TemplateSubunit, VariantDefinitionRow, VariantDesignState, VariantModuleRow, VariantStatsRow, VariantUpgradeRow,
};
use widget_data::format::{NumberFormat, Percent};
use widget_data::model::Cell;
use widget_data::{Fixed, Format, Value};

pub mod clones;
pub mod division;
pub mod pick;

use division::{Defines, Equipment, NoFillWeight, STATS, Unit};
use pick::{Candidate, Preference};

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
    ColumnSpec::new("production-cost", CellKind::Value, "The upper end of the production cost the game's division designer estimates for the template: the equipment a division needs, priced with the owner's best design of each equipment type from the game's own best-design list, as the designer's estimate prices it (a type the owner has no design of adds nothing); where the designer's preferred designs are cheaper the designer window shows a range that starts at their estimate; not recorded, naming why, when an input is not recorded").label("Production Cost").decimals(5),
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

pub fn stat_labels() -> impl Iterator<Item = (usize, &'static str)> {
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
const UNRECORDED_DESIGN: &str = "The owner's equipment names a design that was not recorded";
const NO_COMPOSITION: &str = "The template's grouped sub-units were not recorded at this hour";
const NO_PREFERENCE: &str = "The division designer's lower cost estimate ranks the owner's designs by their module priorities, design company and, for planes, version, which the recording does not hold for a design the template's equipment could use";

struct Variant {
    archetype: u32,
    equipment: u32,
    creator: u32,
    stats: Result<Box<[i64; STATS]>, String>,
    version: Option<u8>,
    design: Option<[i32; 2]>,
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
    preferred_picks: HashMap<(u32, u32), Option<u64>>,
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

trait Source {
    fn design(&self, key: (u32, u32)) -> Option<Result<SubunitDesign, ()>>;
    fn variant(&self, handle: u64) -> Option<Variant>;
    fn literal(&self, token: u32) -> Result<String, String>;
    fn canonical(&self, tag: u32) -> u32;
}

struct Fold<'s, 'a> {
    designer: &'s Designer,
    inputs: &'s Inputs<'a>,
}

impl Source for Fold<'_, '_> {
    fn design(&self, key: (u32, u32)) -> Option<Result<SubunitDesign, ()>> {
        let designs = &self.inputs.designs;
        let slot = designs.find((u128::from(key.0) << 32) | u128::from(key.1))?;
        designs.opaque::<SubunitDesign>(self.designer.design, slot).map(|read| read.map_err(|_| ()))
    }

    fn variant(&self, handle: u64) -> Option<Variant> {
        let (variants, lanes) = (&self.inputs.variants, &self.inputs.lanes);
        let slot = variants.find(u128::from(handle))?;
        let number = |column: usize| variants.number(self.designer.variant[column], slot).unwrap_or(0) as u32;
        let state = variants.opaque::<Recorded<VariantDesignState>>(self.designer.variant[3], slot);
        let lane = lanes.find(u128::from(handle)).map(|lane| std::array::from_fn(|column| lanes.number(self.designer.lanes[column], lane)));
        let design = match &state {
            Some(Ok(Recorded::Value(state))) => Some(ranking(state)),
            _ => None,
        };
        let state = state.as_ref().map(|read| match read {
            Ok(Recorded::Value(state)) => Ok(Recorded::Value(state)),
            Ok(Recorded::NotRecorded) => Ok(Recorded::NotRecorded),
            Err(_) => Err(()),
        });
        Some(Variant { archetype: number(1), equipment: number(0), creator: number(2), stats: variant_stats(state, lane), version: None, design })
    }

    fn literal(&self, token: u32) -> Result<String, String> {
        crate::template::literal(&self.inputs.lexical, self.designer.literal, token)
    }

    fn canonical(&self, tag: u32) -> u32 {
        let links = &self.inputs.links;
        links.find(u128::from(tag)).and_then(|row| links.number(self.designer.link, row)).map_or(u32::MAX, |slot| slot as u32)
    }
}

#[derive(Clone, Copy)]
pub struct Rows<'a> {
    pub designs: &'a [SubunitDesignRow],
    pub variants: &'a [VariantDefinitionRow],
    pub lanes: &'a [VariantStatsRow],
    pub upgrades: &'a [VariantUpgradeRow],
    pub modules: &'a [VariantModuleRow],
    pub rosters: &'a [AvailableEquipmentVariantRow],
    pub features: &'a [SimulationFeatureRow],
    pub lexical: &'a [LexicalTokenRow],
    pub links: &'a [CountryLinkRow],
}

impl Rows<'_> {
    pub fn design_row(&self, scope: u32, token: u32) -> Option<&SubunitDesignRow> {
        self.designs.binary_search_by_key(&(scope, token), |row| (row.scope, row.token)).ok().map(|at| &self.designs[at])
    }
}

impl Source for Rows<'_> {
    fn design(&self, key: (u32, u32)) -> Option<Result<SubunitDesign, ()>> {
        self.design_row(key.0, key.1).map(|row| Ok(row.design.clone()))
    }

    fn variant(&self, handle: u64) -> Option<Variant> {
        let row = &self.variants[self.variants.binary_search_by_key(&handle, |row| row.id).ok()?];
        let lane = self.lanes.binary_search_by_key(&handle, |row| row.variant).ok().map(|at| self.lanes[at].values);
        let version = match row.version {
            Recorded::Value(version) => Some(version),
            Recorded::NotRecorded => None,
        };
        let design = match &row.design {
            Recorded::Value(state) => Some(ranking(state)),
            Recorded::NotRecorded => None,
        };
        let state = match &row.design {
            Recorded::Value(state) => Recorded::Value(state.as_ref()),
            Recorded::NotRecorded => Recorded::NotRecorded,
        };
        Some(Variant { archetype: row.archetype_token, equipment: row.equipment_token, creator: row.creator_link, stats: variant_stats(Some(Ok(state)), lane), version, design })
    }

    fn literal(&self, token: u32) -> Result<String, String> {
        crate::template::spelled(self.lexical.binary_search_by_key(&token, |row| row.token).ok().map(|at| self.lexical[at].literal.as_slice()))
    }

    fn canonical(&self, tag: u32) -> u32 {
        self.links.binary_search_by_key(&tag, |row| row.id).map_or(u32::MAX, |at| self.links[at].canonical_slot)
    }
}

fn ranking(state: &VariantDesignState) -> [i32; 2] {
    [state.module_priority_sum, state.design_team_traits]
}

fn variant_stats(state: Option<Result<Recorded<&VariantDesignState>, ()>>, lane: Option<[Option<i64>; 10]>) -> Result<Box<[i64; STATS]>, String> {
    let mut stats = Box::new([0_i64; STATS]);
    match state {
        Some(Ok(Recorded::Value(state))) if !state.stat_cache.is_empty() => {
            for entry in &state.stat_cache {
                if let Some(value) = stats.get_mut(entry.index as usize) {
                    *value = entry.value;
                }
            }
        }
        Some(Ok(Recorded::Value(_))) => return Err(widget_data::missing::made_before(DESIGNER_STATS)),
        Some(Err(())) => return Err("This design could not be read from the recording".to_owned()),
        _ => return Err("The stats of a design the template uses were not recorded at this hour".to_owned()),
    }
    let lane = lane.ok_or("A design this template uses has no recorded stats")?;
    for (value, &index) in lane.iter().zip(&VariantStatsRow::LANE_STATS) {
        stats[index as usize] = value.ok_or("The capture withheld a stat of a design the template uses")?;
    }
    Ok(stats)
}

pub struct Template<'t> {
    pub subunits: &'t [TemplateSubunit],
    pub scope: u32,
    pub owner: u32,
    pub excluded: &'t [u64],
    pub own: &'t [u32],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Figures {
    stats: Box<[i64; STATS]>,
    cost: Result<i64, String>,
    pub width: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ranged {
    pub figures: Figures,
    floor: Result<i64, String>,
}

impl Ranged {
    pub fn production(&self) -> Result<[i64; 2], String> {
        Ok([self.floor.clone()?, self.figures.cost.clone()?])
    }
}

impl Figures {
    pub fn raw(&self, key: &str) -> Option<Result<i64, String>> {
        let at = COLUMNS.iter().position(|spec| spec.key == key)?;
        let index = STATS_SHOWN[at].index;
        Some(if index == division::stat::BUILD_COST_IC { self.cost.clone() } else { Ok(self.stats[index]) })
    }

    pub fn cells(&self) -> Vec<Cell> {
        COLUMNS.iter().map(|spec| Cell::Value(self.raw(spec.key).map_or_else(|| Value::NotRecorded(reason(NO_DESIGNS)), |raw| raw.map_or_else(|why| Value::NotRecorded(reason(&why)), fixed)))).collect()
    }

    pub fn shown(&self) -> Vec<(String, Result<String, String>)> {
        shown(&self.cells())
    }

    pub fn changed(&self, before: &Figures) -> Vec<(&'static str, String, String)> {
        formats()
            .filter_map(|(key, format)| {
                let (Some(Ok(now)), Some(Ok(was))) = (self.raw(key), before.raw(key)) else { return None };
                let difference = now.wrapping_sub(was);
                if difference == 0 {
                    return None;
                }
                let shown = |raw: i64| Fixed::from_i64(raw, 5).ok().and_then(|fixed| widget_data::format::format_shown(fixed, &format).ok());
                let magnitude = shown(difference.wrapping_abs())?;
                let sign = if difference > 0 { '+' } else { '-' };
                Some((key, shown(now)?, format!("{sign}{magnitude}")))
            })
            .collect()
    }
}

pub fn printed(value: &Value, format: &Format, otherwise: &str) -> Result<String, String> {
    match value.measured() {
        Some(fixed) => widget_data::format::format_shown(fixed, format).map_err(|why| why.to_string()),
        None => Err(value.reason().map_or_else(|| otherwise.to_owned(), |why| why.as_str().to_owned())),
    }
}

pub fn shown(cells: &[Cell]) -> Vec<(String, Result<String, String>)> {
    formats()
        .zip(cells)
        .map(|((key, format), cell)| {
            let value = match cell {
                Cell::Value(value) => printed(value, &format, NO_DESIGNS),
                _ => Err(NO_DESIGNS.to_owned()),
            };
            (key.to_owned(), value)
        })
        .collect()
}

pub fn grouped(layout: &TemplateLayout) -> Vec<TemplateSubunit> {
    let mut grouped: Vec<TemplateSubunit> = Vec::new();
    for cell in [&layout.regiments, &layout.support, &layout.regimental_support].into_iter().flat_map(|grid| &grid.cells) {
        if !cell.occupied || cell.token == 0 {
            continue;
        }
        match grouped.iter_mut().find(|unit| unit.token == cell.token && unit.local == cell.local) {
            Some(unit) => unit.count = unit.count.wrapping_add(1),
            None => grouped.push(TemplateSubunit { token: cell.token, local: cell.local, count: 1 }),
        }
    }
    grouped
}

pub fn needs(rows: &Rows<'_>, scope: u32, subunits: &[TemplateSubunit]) -> Result<Vec<(u32, i64)>, String> {
    let mut needs: Vec<(u32, i64)> = Vec::new();
    for unit in subunits {
        let (key, local) = if unit.local != 0 { (scope, "country's own") } else { (SubunitDesignRow::GLOBAL, "global") };
        let Some(row) = rows.design_row(key, unit.token) else {
            return Err(format!("The recording holds no {local} stat block for sub-unit {}", spell(rows, unit.token)));
        };
        for need in &row.design.requirements {
            let amount = need.amount_raw.wrapping_mul(i64::from(unit.count));
            match needs.iter_mut().find(|(archetype, _)| *archetype == need.archetype_token) {
                Some((_, sum)) => *sum = sum.wrapping_add(amount),
                None => needs.push((need.archetype_token, amount)),
            }
        }
    }
    Ok(needs)
}

pub struct Framed<'a> {
    designer: Designer,
    rows: Rows<'a>,
}

impl<'a> Framed<'a> {
    pub fn new(definitions: Arc<Definitions>, rows: Rows<'a>) -> Self {
        let mut designer = Designer::new(definitions);
        designer.ready = Some(designer.ready_from(
            rows.features.first().map(|row| row.dlc_mask),
            rows.upgrades.iter().map(|row| (row.variant, row.level)),
            rows.modules.iter().map(|row| (row.variant, (row.slot, row.definition_token, row.definition_active != 0))),
            rows.rosters.iter().map(|row| (row.country, row.roster_kind, row.ordinal, row.variant)),
            rows.designs.iter().map(|row| (row.scope, row.token)),
        ));
        Self { designer, rows }
    }

    pub fn rows(&self) -> &Rows<'a> {
        &self.rows
    }

    pub fn support_category(&self) -> Result<u64, String> {
        match &self.designer.ready {
            Some(Ok(ready)) => Ok(ready.support_category),
            Some(Err(why)) => Err(why.clone()),
            None => Err(NO_DESIGNS.to_owned()),
        }
    }

    pub fn literal(&self, token: u32) -> Result<String, String> {
        self.rows.literal(token)
    }

    pub fn figures(&mut self, template: &Template<'_>) -> Result<Figures, String> {
        self.with_ready(|designer, ready, rows| designer.calculate(ready, rows, template))
    }

    pub fn ranged(&mut self, template: &Template<'_>) -> Result<Ranged, String> {
        self.with_ready(|designer, ready, rows| {
            let designs = designer.designs(ready, rows, template)?;
            let units = units(&designs);
            let figures = designer.equipped(ready, rows, template, &units)?;
            Ok(Ranged { figures, floor: designer.floor(ready, rows, template.owner, &units) })
        })
    }

    fn with_ready<T>(&mut self, calculate: impl FnOnce(&Designer, &mut Ready, &Rows<'a>) -> Result<T, String>) -> Result<T, String> {
        let mut ready = match self.designer.ready.take() {
            Some(Ok(ready)) => ready,
            Some(Err(why)) => {
                self.designer.ready = Some(Err(why.clone()));
                return Err(why);
            }
            None => return Err(NO_DESIGNS.to_owned()),
        };
        let result = calculate(&self.designer, &mut ready, &self.rows);
        self.designer.ready = Some(Ok(ready));
        result
    }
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
        let features = &inputs.features;
        let number = |input: &In<'_>, column: usize, slot: u32| input.number(column, slot).unwrap_or(0);
        self.ready_from(
            features.rows().first().and_then(|&(slot, _)| features.number(self.feature, slot)).map(|mask| mask as u32),
            inputs.upgrades.rows().into_iter().map(|(slot, key)| ((key >> 32) as u64, number(&inputs.upgrades, self.upgrade, slot) as u8)),
            inputs.modules.rows().into_iter().map(|(slot, key)| {
                let module = |column: usize| number(&inputs.modules, self.module[column], slot);
                ((key >> 32) as u64, (module(0) as u32, module(1) as u32, module(2) != 0))
            }),
            inputs.rosters.rows().into_iter().map(|(slot, key)| ((key >> 34) as u32, ((key >> 32) & 3) as u8, key as u32, number(&inputs.rosters, self.roster, slot) as u64)),
            inputs.designs.rows().into_iter().map(|(_, key)| ((key >> 32) as u32, key as u32)),
        )
    }

    fn ready_from(
        &self,
        dlc_mask: Option<u32>,
        upgrade_rows: impl Iterator<Item = (u64, u8)>,
        module_rows: impl Iterator<Item = (u64, (u32, u32, bool))>,
        roster_rows: impl Iterator<Item = (u32, u8, u32, u64)>,
        clone_rows: impl Iterator<Item = (u32, u32)>,
    ) -> Result<Ready, String> {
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
        let dlc_mask = dlc_mask.ok_or("The recording holds no DLC feature mask at this hour")?;
        let mut upgrades: HashMap<u64, i32> = HashMap::new();
        for (variant, level) in upgrade_rows {
            let sum = upgrades.entry(variant).or_default();
            *sum = sum.wrapping_add(i32::from(level));
        }
        let mut modules: HashMap<u64, Vec<(u32, u32, bool)>> = HashMap::new();
        for (variant, module) in module_rows {
            modules.entry(variant).or_default().push(module);
        }
        let mut rosters: HashMap<u32, Vec<(u32, u64)>> = HashMap::new();
        let mut best: HashMap<u32, Vec<(u32, u64)>> = HashMap::new();
        for (country, kind, ordinal, variant) in roster_rows {
            let list = match kind {
                PRIMARY_ROSTER => &mut rosters,
                BEST_ROSTER => &mut best,
                _ => continue,
            };
            list.entry(country).or_default().push((ordinal, variant));
        }
        for roster in rosters.values_mut().chain(best.values_mut()) {
            roster.sort_unstable();
        }
        Ok(Ready { defines, stat_count, support_category, dlc_mask, designs: HashMap::new(), variants: HashMap::new(), upgrades, modules, rosters, best, ranks: HashMap::new(), groups: HashMap::new(), picks: HashMap::new(), best_picks: HashMap::new(), preferred_picks: HashMap::new(), clones: clones::Holders::of(clone_rows) })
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
        let cells = match self.template_of(icons, row) {
            Ok((subunits, scope, excluded)) => {
                let template = Template { subunits: &subunits, scope, owner, excluded: &excluded, own: &[] };
                match self.calculate(&mut ready, &Fold { designer: self, inputs }, &template) {
                    Ok(figures) => figures.cells(),
                    Err(why) => refused(&why),
                }
            }
            Err(why) => refused(&why),
        };
        self.ready = Some(Ok(ready));
        cells
    }

    fn template_of(&self, icons: &In<'_>, row: u32) -> Result<(Vec<TemplateSubunit>, u32, Vec<u64>), String> {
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
        Ok((subunits, scope, excluded))
    }

    fn designs(&self, ready: &mut Ready, source: &impl Source, template: &Template<'_>) -> Result<Vec<Placed>, String> {
        let Template { subunits, scope, own, .. } = *template;
        let mut designs = Vec::with_capacity(subunits.len());
        for subunit in subunits {
            let key = if subunit.local != 0 {
                if !own.contains(&subunit.token) && !ready.clones.attributed(scope, subunit.token) {
                    return Err(clones::UNATTRIBUTED.to_owned());
                }
                (scope, subunit.token)
            } else {
                (SubunitDesignRow::GLOBAL, subunit.token)
            };
            let design = self.design(ready, source, key)?;
            let support_group = self.support_group(ready, source, design.group)?;
            let support = design.types & ready.support_category != 0;
            designs.push((design, subunit.count, support_group, support));
        }
        Ok(designs)
    }

    fn calculate(&self, ready: &mut Ready, source: &impl Source, template: &Template<'_>) -> Result<Figures, String> {
        let designs = self.designs(ready, source, template)?;
        self.equipped(ready, source, template, &units(&designs))
    }

    fn equipped(&self, ready: &mut Ready, source: &impl Source, template: &Template<'_>, units: &[Unit<'_>]) -> Result<Figures, String> {
        let mut picked: HashMap<u32, Arc<Variant>> = HashMap::new();
        let mut best: HashMap<u32, Arc<Variant>> = HashMap::new();
        let mut priced = Ok(());
        for archetype in archetypes(units) {
            if let Some(variant) = self.pick(ready, source, template.owner, archetype, template.excluded)? {
                picked.insert(archetype, variant);
            }
            match self.best_pick(ready, source, template.owner, archetype) {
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
        let division = equip(units, &picked, &ready.defines, source)?;
        let cost = priced.and_then(|()| price(units, &best, &ready.defines, source));
        Ok(Figures { stats: Box::new(division.stats), cost, width: division.combat_width })
    }

    fn floor(&self, ready: &mut Ready, source: &impl Source, owner: u32, units: &[Unit<'_>]) -> Result<i64, String> {
        let mut preferred: HashMap<u32, Arc<Variant>> = HashMap::new();
        let mut preferring = Ok(());
        for archetype in archetypes(units) {
            match self.preferred_pick(ready, source, owner, archetype) {
                Ok(Some(variant)) => {
                    preferred.insert(archetype, variant);
                }
                Ok(None) => {}
                Err(why) => preferring = Err(why),
            }
        }
        preferring.and_then(|()| price(units, &preferred, &ready.defines, source))
    }

    fn design(&self, ready: &mut Ready, source: &impl Source, key: (u32, u32)) -> Result<Arc<SubunitDesign>, String> {
        ready
            .designs
            .entry(key)
            .or_insert_with(|| {
                let local = if key.0 == SubunitDesignRow::GLOBAL { "global" } else { "country's own" };
                match source.design(key) {
                    Some(Ok(design)) => {
                        design.check_stats().map_err(|error| error.to_string())?;
                        if design.stats.len() != ready.stat_count {
                            return Err("The sub-unit's stats do not match the recording's executable stat table".to_owned());
                        }
                        Ok(Arc::new(design))
                    }
                    Some(Err(())) => Err("A sub-unit's stats could not be read from the recording".to_owned()),
                    None => Err(format!("The recording holds no {local} stat block for sub-unit {}", spell(source, key.1))),
                }
            })
            .clone()
    }

    fn support_group(&self, ready: &mut Ready, source: &impl Source, group: u32) -> Result<bool, String> {
        if let Some(&known) = ready.groups.get(&group) {
            return Ok(known);
        }
        let support = group != 0 && source.literal(group)? == SUPPORT_GROUP;
        ready.groups.insert(group, support);
        Ok(support)
    }

    fn variant(&self, ready: &mut Ready, source: &impl Source, handle: u64) -> Option<Arc<Variant>> {
        if let Some(variant) = ready.variants.get(&handle) {
            return Some(Arc::clone(variant));
        }
        let variant = Arc::new(source.variant(handle)?);
        ready.variants.insert(handle, Arc::clone(&variant));
        Some(variant)
    }

    fn candidate(&self, ready: &mut Ready, source: &impl Source, handle: u64, variant: &Variant) -> Result<Candidate, String> {
        if let Some(known) = ready.ranks.get(&handle) {
            return known.clone();
        }
        let ranked = (|| {
            let equipment = source.literal(variant.equipment)?;
            let spelled: Vec<(String, String, bool)> = ready
                .modules
                .get(&handle)
                .into_iter()
                .flatten()
                .map(|&(slot, module, active)| Ok((source.literal(slot)?, if module == 0 { String::new() } else { source.literal(module)? }, active)))
                .collect::<Result<_, String>>()?;
            let modules: Vec<(&str, &str, bool)> = spelled.iter().map(|(slot, module, active)| (slot.as_str(), module.as_str(), *active)).collect();
            let rank = self
                .definitions
                .equipment_rank(&EquipmentRankQuery { equipment: &equipment, dlc_mask: ready.dlc_mask, modules: &modules })?
                .ok_or_else(|| format!("Equipment type {equipment} is not in the recording's equipment definitions"))?;
            let upgrades = ready.upgrades.get(&handle).copied().unwrap_or(0);
            Ok(Candidate { variant: handle, creator: variant.creator, depth: rank.depth, upgrade_rank: if rank.modular { 0 } else { upgrades }, plane: rank.plane, valid: rank.failures.is_empty() })
        })();
        ready.ranks.insert(handle, ranked.clone());
        ranked
    }

    fn candidates(&self, ready: &mut Ready, source: &impl Source, roster: Vec<(u32, u64)>, archetype: u32, unrecorded: &str) -> Result<Vec<Candidate>, String> {
        let mut candidates = Vec::new();
        for (_, handle) in roster {
            let Some(variant) = self.variant(ready, source, handle) else {
                return Err(unrecorded.to_owned());
            };
            if variant.archetype == archetype {
                candidates.push(self.candidate(ready, source, handle, &variant)?);
            }
        }
        Ok(candidates)
    }

    fn best_pick(&self, ready: &mut Ready, source: &impl Source, owner: u32, archetype: u32) -> Result<Option<Arc<Variant>>, String> {
        if let Some(known) = ready.best_picks.get(&(owner, archetype)) {
            return Ok(known.and_then(|handle| ready.variants.get(&handle).cloned()));
        }
        let roster = ready.best.get(&owner).cloned().unwrap_or_default();
        let candidates = self.candidates(ready, source, roster, archetype, "The owner's best equipment names a design that was not recorded")?;
        let shown: Vec<&Candidate> = candidates.iter().collect();
        let chosen = pick::best(owner, &shown, &|tag| source.canonical(tag)).map(|candidate| candidate.variant);
        ready.best_picks.insert((owner, archetype), chosen);
        Ok(chosen.and_then(|handle| ready.variants.get(&handle).cloned()))
    }

    fn preferred_pick(&self, ready: &mut Ready, source: &impl Source, owner: u32, archetype: u32) -> Result<Option<Arc<Variant>>, String> {
        if let Some(known) = ready.preferred_picks.get(&(owner, archetype)) {
            return Ok(known.and_then(|handle| ready.variants.get(&handle).cloned()));
        }
        let roster = ready.rosters.get(&owner).cloned().unwrap_or_default();
        let candidates = self.candidates(ready, source, roster, archetype, UNRECORDED_DESIGN)?;
        let mut preferences = Vec::with_capacity(candidates.len());
        for candidate in &candidates {
            let variant = ready.variants.get(&candidate.variant).ok_or(UNRECORDED_DESIGN)?;
            let [module_priorities, organisation] = variant.design.ok_or(NO_PREFERENCE)?;
            let version = if candidate.plane { variant.version.ok_or(NO_PREFERENCE)? } else { 0 };
            let upgrades = ready.upgrades.get(&candidate.variant).copied().unwrap_or(0);
            let modules = ready.modules.get(&candidate.variant).map_or(0, |modules| i32::try_from(modules.len()).unwrap_or(i32::MAX));
            let level = Preference::level(candidate.plane, version, upgrades, module_priorities, modules);
            preferences.push(Preference { variant: candidate.variant, depth: candidate.depth, level, organisation });
        }
        let shown: Vec<&Preference> = preferences.iter().collect();
        let chosen = pick::preferred(&shown).map(|preference| preference.variant);
        ready.preferred_picks.insert((owner, archetype), chosen);
        Ok(chosen.and_then(|handle| ready.variants.get(&handle).cloned()))
    }

    fn pick(&self, ready: &mut Ready, source: &impl Source, owner: u32, archetype: u32, excluded: &[u64]) -> Result<Option<Arc<Variant>>, String> {
        if excluded.is_empty()
            && let Some(known) = ready.picks.get(&(owner, archetype))
        {
            return Ok(known.and_then(|handle| ready.variants.get(&handle).cloned()));
        }
        let roster = ready.rosters.get(&owner).cloned().unwrap_or_default();
        let candidates = self.candidates(ready, source, roster, archetype, UNRECORDED_DESIGN)?;
        let shown: Vec<&Candidate> = candidates.iter().collect();
        let chosen = pick::pick(owner, &shown, excluded, &|tag| source.canonical(tag)).map(|candidate| candidate.variant);
        if excluded.is_empty() {
            ready.picks.insert((owner, archetype), chosen);
        }
        Ok(chosen.and_then(|handle| ready.variants.get(&handle).cloned()))
    }
}

type Placed = (Arc<SubunitDesign>, i32, bool, bool);

fn units(designs: &[Placed]) -> Vec<Unit<'_>> {
    designs.iter().map(|(design, count, support_group, support)| Unit { design, count: *count, support_group: *support_group, support: *support }).collect()
}

fn archetypes(units: &[Unit<'_>]) -> Vec<u32> {
    let mut seen = std::collections::HashSet::new();
    units.iter().flat_map(|unit| unit.design.requirements.iter().map(|need| need.archetype_token)).filter(|&archetype| seen.insert(archetype)).collect()
}

fn equip(units: &[Unit<'_>], pool: &HashMap<u32, Arc<Variant>>, defines: &Defines, source: &impl Source) -> Result<division::Division, String> {
    division::division(units, |archetype| pool.get(&archetype).and_then(|variant| variant.stats.as_ref().ok().map(|stats| Equipment { stats, archetype: variant.archetype })), defines)
        .map_err(|NoFillWeight(archetype)| format!("The recording holds no fill weight for equipment type {}", spell(source, archetype)))
}

fn price(units: &[Unit<'_>], pool: &HashMap<u32, Arc<Variant>>, defines: &Defines, source: &impl Source) -> Result<i64, String> {
    if let Some(why) = pool.values().find_map(|variant| variant.stats.as_ref().err()) {
        return Err(why.clone());
    }
    Ok(equip(units, pool, defines, source)?.stats[division::stat::BUILD_COST_IC])
}

fn spell(source: &impl Source, token: u32) -> String {
    source.literal(token).unwrap_or_else(|_| format!("token {token}"))
}

#[cfg(test)]
mod tests;
