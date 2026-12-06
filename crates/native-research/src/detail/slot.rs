use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::{Definitions, LEXICON, Lexicon};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use game_model::research::{
    AppliedBonus, AppliedBonusInput, EstimateSource, GRANT_INVENTORY_INDEX, GrantInventory, GrantKind, GrantRestriction, ModifierBreakdown,
    ModifierComponent, ModifierInputRow, ModifierKind, ModifierSource, ResearchGrant, SlotDetail, SlotModifierInput, TextState, assemble_grants,
    attribute_applied_bonuses, base_cost, compute_modifiers, days_left_at, parse_slot_subject, progress_percent_thousandths,
    rate_at_hour, remaining_estimate, saved_research_credit,
};
use replay_data::rows::{ResearchAssignmentRow, ResearchCoverageRow, TableId};
use widget_core::model::{Cell, Column, RowKey};
use widget_core::{Fixed, Format, NumberFormat, Text, TextValue, Value};

use crate::slots::{
    DAYS_LEFT_NOT_RECORDED, IDLE_NOT_APPLICABLE, NO_COVERAGE, NO_READ, NO_READ_BY_HOUR, PROGRESS_NOT_RECORDED, SLOTS_INVALID, SLOTS_SPLIT_READ,
    SLOTS_UNREAD, STATUS_IDLE, STATUS_RESEARCHING, folder_ordinals, resolve_technology,
};

pub const DETAIL: &str = "research:slot";

pub const COL_ROW_KIND: &str = "row-kind";
pub const COL_SLOT: &str = "slot";
pub const COL_STATUS: &str = "status";
pub const COL_NAME: &str = "name";
pub const COL_ART: &str = "art";
pub const COL_TOKEN: &str = "token";
pub const COL_DATABASE_INDEX: &str = "database-index";
pub const COL_TECH_HANDLE: &str = "tech-handle";
pub const COL_FOLDER_KEY: &str = "folder-key";
pub const COL_FOLDER_NAME: &str = "folder-name";
pub const COL_READ_HOUR: &str = "read-hour";
pub const COL_FIRST_OBSERVED: &str = "first-observed";
pub const COL_STARTED_AFTER: &str = "started-after";
pub const COL_PROGRESS_RAW: &str = "progress-raw";
pub const COL_BASE_COST: &str = "base-cost";
pub const COL_PROGRESS: &str = "progress";
pub const COL_BANKED_DAYS: &str = "banked-days";
pub const COL_APPLIED_DAYS: &str = "applied-days";
pub const COL_SAVED_CREDIT: &str = "saved-credit";
pub const COL_SPEED_MULTIPLIER: &str = "speed-multiplier";
pub const COL_AHEAD_REDUCTION: &str = "ahead-reduction";
pub const COL_YEAR: &str = "year";
pub const COL_AHEAD_FACTOR: &str = "ahead-factor";
pub const COL_MIN_SPEED: &str = "min-speed";
pub const COL_TOTAL_BONUS: &str = "total-bonus";
pub const COL_RATE: &str = "rate";
pub const COL_PENALTY: &str = "penalty";
pub const COL_AHEAD_DAYS: &str = "ahead-days";
pub const COL_FLOORED: &str = "floored";
pub const COL_REMAINING_DAYS: &str = "remaining-days";
pub const COL_ESTIMATE_RAW: &str = "estimate-raw";
pub const COL_ROUNDING_RAW: &str = "rounding-raw";
pub const COL_ESTIMATE_SOURCE: &str = "estimate-source";
pub const COL_MODIFIERS_STATUS: &str = "modifiers-status";
pub const COL_BONUSES_STATUS: &str = "bonuses-status";
pub const COL_GRANTS_STATUS: &str = "grants-status";
pub const COL_GRANTS_NEXT_ID: &str = "grants-next-id";

const KIND_REFUSAL: &str = "refusal";
const KIND_SLOT: &str = "slot";
const KIND_MOD_COMP: &str = "modifier-component";
const KIND_MOD_SRC: &str = "modifier-source";
const KIND_BONUS: &str = "applied-bonus";
const KIND_GRANT: &str = "grant";
const KIND_GRANT_TECH: &str = "grant-tech";
const KIND_GRANT_CAT: &str = "grant-category";

const STATUS_OK: &str = "ok";

const INPUTS_TABLE: u32 = TableId::ResearchInputs.index() as u32;
const BONUSES_TABLE: u32 = TableId::ResearchAppliedBonuses.index() as u32;
const MODIFIERS_TABLE: u32 = TableId::ResearchModifiers.index() as u32;

pub static SLOT_DETAILS: Descriptor = Descriptor {
    name: "research.slot-details",
    version: 1,
    title: "Research slot details",
    shape: Shape::Table,
    key: "TAG#slot/s/{index} for each slot, child rows /mc/{c}, /mc/{c}/src/{s}, /b/{b}, and country grant rows TAG#slot/g/{g}, /t/{r}, /c/{r}",
    columns: &[
        ColumnSpec::new(COL_ROW_KIND, CellKind::Text, "Kind of detail row (slot, modifier-component, modifier-source, applied-bonus, grant, grant-tech, grant-category, refusal)").label("Row Kind"),
        ColumnSpec::new(COL_SLOT, CellKind::Value, "Zero-based research slot index or parent ordinal").label("Slot"),
        ColumnSpec::new(COL_STATUS, CellKind::Text, "Slot status (Researching, Idle, or refusal) or grant kind").label("Status"),
        ColumnSpec::new(COL_NAME, CellKind::Text, "Localised technology, modifier source, bonus, grant, or restriction name").label("Name"),
        ColumnSpec::new(COL_ART, CellKind::Art, "Technology sprite handle from recorded content definitions"),
        ColumnSpec::new(COL_TOKEN, CellKind::Text, "Raw recorded token or modifier kind code").label("Token"),
        ColumnSpec::new(COL_DATABASE_INDEX, CellKind::Value, "Technology database index or bonus/grant id").label("Id"),
        ColumnSpec::new(COL_TECH_HANDLE, CellKind::Value, "Technology handle or grant ordinal").label("Handle"),
        ColumnSpec::new(COL_FOLDER_KEY, CellKind::Text, "Authored research folder key or parent modifier kind").label("Folder Key"),
        ColumnSpec::new(COL_FOLDER_NAME, CellKind::Text, "Localised research folder name").label("Folder"),
        ColumnSpec::new(COL_READ_HOUR, CellKind::Value, "Game hour of the ResearchInputs slice read").label("Read Hour"),
        ColumnSpec::new(COL_FIRST_OBSERVED, CellKind::Value, "First observed hour of the active assignment, or not recorded naming why").label("First Observed"),
        ColumnSpec::new(COL_STARTED_AFTER, CellKind::Value, "Last hour before the assignment was first observed, when known").label("Started After"),
        ColumnSpec::new(COL_PROGRESS_RAW, CellKind::Value, "Recorded progress in fixed5 days").label("Progress Days"),
        ColumnSpec::new(COL_BASE_COST, CellKind::Value, "Recorded base research cost in fixed5 days, or cost reduction on bonuses/grants").label("Base Cost"),
        ColumnSpec::new(COL_PROGRESS, CellKind::Value, "Research progress percentage (scale 3)").label("Progress"),
        ColumnSpec::new(COL_BANKED_DAYS, CellKind::Value, "Recorded banked research days (fixed5)").label("Banked Days"),
        ColumnSpec::new(COL_APPLIED_DAYS, CellKind::Value, "Recorded applied saved research days (fixed5)").label("Applied Days"),
        ColumnSpec::new(COL_SAVED_CREDIT, CellKind::Value, "Saved research credit derived from applied days and speed multiplier (fixed5)").label("Saved Credit"),
        ColumnSpec::new(COL_SPEED_MULTIPLIER, CellKind::Value, "Recorded slot research speed multiplier or speed bonus (fixed5)").label("Speed"),
        ColumnSpec::new(COL_AHEAD_REDUCTION, CellKind::Value, "Recorded ahead-of-time reduction in fixed5 years").label("Ahead Reduction"),
        ColumnSpec::new(COL_YEAR, CellKind::Value, "Technology base year from ResearchModifiers").label("Base Year"),
        ColumnSpec::new(COL_AHEAD_FACTOR, CellKind::Value, "Ahead-of-time penalty factor from ResearchModifiers (fixed5)").label("Ahead Factor"),
        ColumnSpec::new(COL_MIN_SPEED, CellKind::Value, "Minimum research speed from ResearchModifiers (fixed5)").label("Minimum Speed"),
        ColumnSpec::new(COL_TOTAL_BONUS, CellKind::Value, "Total speed bonus or modifier component/source raw fixed5 value").label("Total Bonus"),
        ColumnSpec::new(COL_RATE, CellKind::Value, "Effective daily research rate at read hour (fixed5)").label("Effective Rate"),
        ColumnSpec::new(COL_PENALTY, CellKind::Value, "Ahead-of-time penalty at read hour (fixed5)").label("Ahead Penalty"),
        ColumnSpec::new(COL_AHEAD_DAYS, CellKind::Value, "Days ahead of base year at read hour, or grant uses").label("Ahead Days"),
        ColumnSpec::new(COL_FLOORED, CellKind::Value, "1 when the rate hit the minimum speed floor, 0 otherwise").label("Floored"),
        ColumnSpec::new(COL_REMAINING_DAYS, CellKind::Value, "Game remaining days estimate at read hour, or grant active claims").label("Remaining Days"),
        ColumnSpec::new(COL_ESTIMATE_RAW, CellKind::Value, "Unrounded remaining days estimate in fixed5 days").label("Exact Days Left"),
        ColumnSpec::new(COL_ROUNDING_RAW, CellKind::Value, "Whole-day rounding delta in fixed5 days").label("Rounding"),
        ColumnSpec::new(COL_ESTIMATE_SOURCE, CellKind::Text, "Source of the estimate (modifiers or fresh) or not recorded naming why").label("Estimate Source"),
        ColumnSpec::new(COL_MODIFIERS_STATUS, CellKind::Text, "ok when ResearchModifiers resolved, or not recorded naming why").label("Modifiers Status"),
        ColumnSpec::new(COL_BONUSES_STATUS, CellKind::Text, "ok when ResearchAppliedBonuses resolved, or not recorded naming why").label("Bonuses Status"),
        ColumnSpec::new(COL_GRANTS_STATUS, CellKind::Text, "ok when research grant inventory resolved, or not recorded naming why").label("Grants Status"),
        ColumnSpec::new(COL_GRANTS_NEXT_ID, CellKind::Value, "Recorded research grant counter next_id").label("Grant Counter"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused when holders, CountryLinks, ResearchCoverage, SliceReads or ResearchInputs is incomplete; absent ResearchModifiers, ResearchAppliedBonuses, ResearchAssignments, LexicalTokens or database_index withhold only their own sections by name",
};

const LINK_FIELDS: [&str; 1] = ["canonical_slot"];
const COVERAGE_FIELDS: [&str; 1] = ["since"];
const SLICE_FIELDS: [&str; 1] = ["sample_hour"];
const INPUT_FIELDS: [&str; 14] = [
    "technology_handle",
    "technology_present",
    "token",
    "progress_raw",
    "cost_raw",
    "cost_scale_raw",
    "cost_debug",
    "research_speed_raw",
    "banked_days_raw",
    "applied_days_raw",
    "ahead_reduction_raw",
    "speed_bonus_raw",
    "bonus_count",
    "database_index",
];
const ASSIGNMENT_FIELDS: [&str; 6] = [
    "technology_handle",
    "database_index",
    "token",
    "first_observed_hour",
    "started_after_hour",
    "outcome",
];
const MODIFIER_FIELDS: [&str; 7] = ["technology_handle", "kind", "raw", "auxiliary", "count", "source_id", "name"];
const BONUS_FIELDS: [&str; 7] = [
    "technology_handle",
    "id",
    "resolved",
    "name",
    "ahead_reduction_raw",
    "speed_bonus_raw",
    "cost_reduction_raw",
];

pub static QUERY: Dataset = Dataset {
    descriptor: &SLOT_DETAILS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::CountryLinks, columns: &LINK_FIELDS, keyed: false },
        Input { table: TableId::ResearchCoverage, columns: &COVERAGE_FIELDS, keyed: false },
        Input { table: TableId::SliceReads, columns: &SLICE_FIELDS, keyed: true },
        Input { table: TableId::ResearchInputs, columns: &INPUT_FIELDS, keyed: false },
        Input { table: TableId::ResearchAssignments, columns: &ASSIGNMENT_FIELDS, keyed: false },
        Input { table: TableId::ResearchModifiers, columns: &MODIFIER_FIELDS, keyed: false },
        Input { table: TableId::ResearchAppliedBonuses, columns: &BONUS_FIELDS, keyed: false },
        LEXICON,
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(SlotDetails::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, QUERY.inputs),
};

pub fn table_columns() -> Vec<Column> {
    SLOT_DETAILS
        .columns
        .iter()
        .map(|c| match c.key {
            COL_SLOT
            | COL_DATABASE_INDEX
            | COL_TECH_HANDLE
            | COL_READ_HOUR
            | COL_FIRST_OBSERVED
            | COL_STARTED_AFTER
            | COL_YEAR
            | COL_AHEAD_DAYS
            | COL_FLOORED
            | COL_REMAINING_DAYS
            | COL_GRANTS_NEXT_ID => Column::new(c.key, c.label).format(Format::Integer),
            COL_PROGRESS => Column::new(c.key, c.label).format(Format::RecordedPercent),
            COL_PROGRESS_RAW
            | COL_BASE_COST
            | COL_BANKED_DAYS
            | COL_APPLIED_DAYS
            | COL_SAVED_CREDIT
            | COL_SPEED_MULTIPLIER
            | COL_AHEAD_REDUCTION
            | COL_AHEAD_FACTOR
            | COL_MIN_SPEED
            | COL_TOTAL_BONUS
            | COL_RATE
            | COL_PENALTY
            | COL_ESTIMATE_RAW
            | COL_ROUNDING_RAW => Column::new(c.key, c.label).format(Format::Number(NumberFormat::new(2))),
            _ => Column::new(c.key, c.label),
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SlotInput {
    country: u32,
    index: u32,
    technology_handle: u32,
    technology_present: u8,
    token: Vec<u8>,
    progress_raw: i64,
    cost_raw: i64,
    cost_scale_raw: i64,
    cost_debug: u8,
    research_speed_raw: i64,
    banked_days_raw: i64,
    applied_days_raw: i64,
    ahead_reduction_raw: i64,
    speed_bonus_raw: i64,
    bonus_count: u32,
    database_index: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ActiveAssignment {
    holder_slot: u32,
    holder_id: u32,
    index: u32,
    technology_handle: u32,
    database_index: i32,
    token: Vec<u8>,
    first_observed_hour: i32,
    started_after_hour: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ModRow {
    country: u32,
    index: u32,
    input: ModifierInputRow,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct BonusRow {
    country: u32,
    index: u32,
    input: AppliedBonusInput,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum RowId {
    Country(u32),
    Slot(u32, u32),
    ModComp(u32, u32, u32),
    ModSource(u32, u32, u32, u32),
    Bonus(u32, u32, u32),
    Grant(u32, u32),
    GrantTech(u32, u32, u32),
    GrantCat(u32, u32, u32),
}

fn known_text(words: &str) -> TextValue {
    Text::new(words).map_or_else(|_| TextValue::NotRecorded(reason("Text could not be formatted")), TextValue::Known)
}

fn fixed5(raw: i64) -> Value {
    Fixed::from_i64(raw, 5).map_or_else(|_| Value::NotRecorded(reason("Research operand overflowed fixed5 range")), Value::known)
}

fn fixed5_i128(raw: i128) -> Value {
    i64::try_from(raw)
        .ok()
        .map_or_else(|| Value::NotRecorded(reason("Research operand overflowed i64 fixed5 range")), fixed5)
}

fn valid_detail_inputs(inputs: &[&SlotInput]) -> bool {
    inputs.iter().enumerate().all(|(at, row)| {
        row.index as usize == at
            && row.technology_present <= 1
            && (row.technology_present == 0
                || (!row.token.is_empty() && row.token.len() <= 512 && std::str::from_utf8(&row.token).is_ok()))
    })
}

fn localise_optional(names: &Names, token: Option<&str>) -> Option<TextValue> {
    let token = token.filter(|t| !t.is_empty())?;
    Some(names.text(token))
}

fn empty_cells() -> Vec<Cell> {
    vec![Cell::Empty; SLOT_DETAILS.columns.len()]
}

pub struct SlotDetails {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    folder_order: HashMap<String, usize>,
    shown: Shown<RowId>,
    lexicon: Lexicon,
    link_col: usize,
    slice_col: usize,
    input_cols: [usize; 14],
    assignment_cols: [usize; 6],
    modifier_cols: [usize; 7],
    bonus_cols: [usize; 7],
    links_by_slot: BTreeMap<u32, BTreeSet<u32>>,
    link_slot_of: HashMap<u32, u32>,
    holder_coverage: BTreeSet<(u32, u32)>,
    inputs: BTreeMap<(u32, u32), SlotInput>,
    inputs_by_owner: HashMap<u32, BTreeSet<u32>>,
    active_assignments: BTreeMap<(u32, u32, u32), ActiveAssignment>,
    modifiers: BTreeMap<(u32, u32, u32), ModRow>,
    bonuses: BTreeMap<(u32, u32, u32), BonusRow>,
    assignments_status: Result<(), String>,
    modifiers_status: Result<(), String>,
    bonuses_status: Result<(), String>,
    emitted: HashMap<u32, Vec<RowId>>,
    refused: bool,
    seen_holders: u64,
}

impl SlotDetails {
    pub fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        let folder_order = folder_ordinals(&definitions);
        Self {
            names,
            definitions,
            folder_order,
            shown: Shown::new(table_columns()),
            lexicon: Lexicon::default(),
            link_col: fold::column(TableId::CountryLinks, LINK_FIELDS[0]),
            slice_col: fold::column(TableId::SliceReads, SLICE_FIELDS[0]),
            input_cols: INPUT_FIELDS.map(|f| fold::column(TableId::ResearchInputs, f)),
            assignment_cols: ASSIGNMENT_FIELDS.map(|f| fold::column(TableId::ResearchAssignments, f)),
            modifier_cols: MODIFIER_FIELDS.map(|f| fold::column(TableId::ResearchModifiers, f)),
            bonus_cols: BONUS_FIELDS.map(|f| fold::column(TableId::ResearchAppliedBonuses, f)),
            links_by_slot: BTreeMap::new(),
            link_slot_of: HashMap::new(),
            holder_coverage: BTreeSet::new(),
            inputs: BTreeMap::new(),
            inputs_by_owner: HashMap::new(),
            active_assignments: BTreeMap::new(),
            modifiers: BTreeMap::new(),
            bonuses: BTreeMap::new(),
            assignments_status: Err("Research assignments are not recorded at this hour".to_owned()),
            modifiers_status: Err("Research speed modifiers are not recorded at this hour".to_owned()),
            bonuses_status: Err("Applied research bonuses are not recorded at this hour".to_owned()),
            emitted: HashMap::new(),
            refused: false,
            seen_holders: u64::MAX,
        }
    }

    fn clear_cache(&mut self) {
        self.lexicon.forget();
        self.links_by_slot.clear();
        self.link_slot_of.clear();
        self.holder_coverage.clear();
        self.inputs.clear();
        self.inputs_by_owner.clear();
        self.active_assignments.clear();
        self.modifiers.clear();
        self.bonuses.clear();
        self.assignments_status = Err("Research assignments are not recorded at this hour".to_owned());
        self.modifiers_status = Err("Research speed modifiers are not recorded at this hour".to_owned());
        self.bonuses_status = Err("Applied research bonuses are not recorded at this hour".to_owned());
        self.emitted.clear();
        self.seen_holders = u64::MAX;
    }

    fn read_input(&self, table: &In<'_>, slot: u32, key: u128) -> SlotInput {
        let c = self.input_cols;
        let num = |i: usize| table.number(c[i], slot).unwrap_or(0);
        SlotInput {
            country: (key >> 32) as u32,
            index: key as u32,
            technology_handle: num(0) as u32,
            technology_present: num(1) as u8,
            token: table.text(c[2], slot).unwrap_or(&[]).to_vec(),
            progress_raw: num(3),
            cost_raw: num(4),
            cost_scale_raw: num(5),
            cost_debug: num(6) as u8,
            research_speed_raw: num(7),
            banked_days_raw: num(8),
            applied_days_raw: num(9),
            ahead_reduction_raw: num(10),
            speed_bonus_raw: num(11),
            bonus_count: num(12) as u32,
            database_index: table.number(c[13], slot).and_then(|v| i32::try_from(v).ok()),
        }
    }

    fn read_assignment(&self, table: &In<'_>, slot: u32, key: u128) -> Option<ActiveAssignment> {
        if key as u16 != 0 {
            return None;
        }
        let c = self.assignment_cols;
        let outcome = table.number(c[5], slot)? as u8;
        if outcome != ResearchAssignmentRow::ACTIVE {
            return None;
        }
        Some(ActiveAssignment {
            holder_slot: (key >> 80) as u32,
            holder_id: (key >> 48) as u32,
            index: (key >> 16) as u32,
            technology_handle: table.number(c[0], slot).and_then(|v| u32::try_from(v).ok())?,
            database_index: i32::try_from(table.number(c[1], slot)?).ok()?,
            token: table.text(c[2], slot).unwrap_or(&[]).to_vec(),
            first_observed_hour: i32::try_from(table.number(c[3], slot)?).ok()?,
            started_after_hour: table.number(c[4], slot).and_then(|v| i32::try_from(v).ok()),
        })
    }

    fn read_modifier(&self, table: &In<'_>, slot: u32, key: u128) -> ModRow {
        let c = self.modifier_cols;
        let num = |i: usize| table.number(c[i], slot).unwrap_or(0);
        ModRow {
            country: (key >> 64) as u32,
            index: (key >> 32) as u32,
            input: ModifierInputRow {
                ordinal: key as u32,
                technology_handle: num(0) as u32,
                kind: num(1) as u8,
                raw: num(2),
                auxiliary: num(3),
                count: num(4) as u32,
                source_id: num(5) as u32,
                name: table.text(c[6], slot).unwrap_or(&[]).to_vec(),
            },
        }
    }

    fn read_bonus(&self, table: &In<'_>, slot: u32, key: u128) -> BonusRow {
        let c = self.bonus_cols;
        let num = |i: usize| table.number(c[i], slot).unwrap_or(0);
        BonusRow {
            country: (key >> 64) as u32,
            index: (key >> 32) as u32,
            input: AppliedBonusInput {
                ordinal: key as u32,
                technology_handle: num(0) as u32,
                id: num(1) as i32,
                resolved: num(2) as u8,
                name: table.text(c[3], slot).unwrap_or(&[]).to_vec(),
                ahead_reduction_raw: num(4),
                speed_bonus_raw: num(5),
                cost_reduction_raw: table.number(c[6], slot),
            },
        }
    }

    fn update_links(&mut self, table: &In<'_>, listing: bool, dirty: &mut BTreeSet<u32>) {
        if listing || table.whole {
            self.links_by_slot.clear();
            self.link_slot_of.clear();
            for (slot, key) in table.rows() {
                if let Some(canon) = table.number(self.link_col, slot).and_then(|v| u32::try_from(v).ok()) {
                    let id = key as u32;
                    self.link_slot_of.insert(id, canon);
                    self.links_by_slot.entry(canon).or_default().insert(id);
                }
            }
            return;
        }
        if table.quiet() {
            return;
        }
        for &(_, key) in table.deleted() {
            let id = key as u32;
            if let Some(old) = self.link_slot_of.remove(&id) {
                if let Some(set) = self.links_by_slot.get_mut(&old) {
                    set.remove(&id);
                    if set.is_empty() {
                        self.links_by_slot.remove(&old);
                    }
                }
                dirty.insert(old);
            }
        }
        for (slot, key) in table.touched() {
            let id = key as u32;
            let next = table.number(self.link_col, slot).and_then(|v| u32::try_from(v).ok());
            if let Some(old) = self.link_slot_of.remove(&id) {
                if let Some(set) = self.links_by_slot.get_mut(&old) {
                    set.remove(&id);
                    if set.is_empty() {
                        self.links_by_slot.remove(&old);
                    }
                }
                dirty.insert(old);
            }
            if let Some(canon) = next {
                self.link_slot_of.insert(id, canon);
                self.links_by_slot.entry(canon).or_default().insert(id);
                dirty.insert(canon);
            }
        }
    }

    fn update_coverage(&mut self, table: &In<'_>, listing: bool, dirty: &mut BTreeSet<u32>) {
        if listing || table.whole {
            self.holder_coverage.clear();
            for (_, key) in table.rows() {
                if key as u32 == ResearchCoverageRow::HOLDER {
                    self.holder_coverage.insert(((key >> 64) as u32, (key >> 32) as u32));
                }
            }
            return;
        }
        if table.quiet() {
            return;
        }
        for &(_, key) in table.deleted() {
            if key as u32 == ResearchCoverageRow::HOLDER {
                let slot = (key >> 64) as u32;
                let id = (key >> 32) as u32;
                if self.holder_coverage.remove(&(slot, id)) {
                    dirty.insert(slot);
                }
            }
        }
        for (_, key) in table.touched() {
            if key as u32 == ResearchCoverageRow::HOLDER {
                let slot = (key >> 64) as u32;
                let id = (key >> 32) as u32;
                if self.holder_coverage.insert((slot, id)) {
                    dirty.insert(slot);
                }
            }
        }
    }

    fn update_inputs(&mut self, table: &In<'_>, listing: bool, dirty: &mut BTreeSet<u32>) {
        if listing || table.whole {
            self.inputs.clear();
            self.inputs_by_owner.clear();
            for (slot, key) in table.rows() {
                let row = self.read_input(table, slot, key);
                self.inputs_by_owner.entry(row.country).or_default().insert(row.index);
                self.inputs.insert((row.country, row.index), row);
            }
            return;
        }
        if table.quiet() {
            return;
        }
        for &(_, key) in table.deleted() {
            let country = (key >> 32) as u32;
            let index = key as u32;
            if self.inputs.remove(&(country, index)).is_some() {
                if let Some(set) = self.inputs_by_owner.get_mut(&country) {
                    set.remove(&index);
                    if set.is_empty() {
                        self.inputs_by_owner.remove(&country);
                    }
                }
                if let Some(&canon) = self.link_slot_of.get(&country) {
                    dirty.insert(canon);
                }
            }
        }
        for (slot, key) in table.touched() {
            let row = self.read_input(table, slot, key);
            let country = row.country;
            let index = row.index;
            self.inputs_by_owner.entry(country).or_default().insert(index);
            self.inputs.insert((country, index), row);
            if let Some(&canon) = self.link_slot_of.get(&country) {
                dirty.insert(canon);
            }
        }
    }

    fn update_assignments(&mut self, table: &In<'_>, listing: bool, dirty: &mut BTreeSet<u32>, rebuild_all: &mut bool) {
        if !table.complete() {
            let next = Err(format!("Research assignments are not recorded at this hour: {}", table.refusal(TableId::ResearchAssignments)));
            if self.assignments_status != next || !self.active_assignments.is_empty() {
                self.active_assignments.clear();
                self.assignments_status = next;
                *rebuild_all = true;
            }
            return;
        }
        let whole = listing || self.assignments_status.is_err() || table.whole;
        self.assignments_status = Ok(());
        if whole {
            self.active_assignments.clear();
            for (slot, key) in table.rows() {
                if let Some(a) = self.read_assignment(table, slot, key) {
                    self.active_assignments.insert((a.holder_slot, a.holder_id, a.index), a);
                }
            }
            if !listing {
                *rebuild_all = true;
            }
            return;
        }
        if table.quiet() {
            return;
        }
        for &(_, key) in table.deleted() {
            if key as u16 == 0 {
                let slot = (key >> 80) as u32;
                let id = (key >> 48) as u32;
                let index = (key >> 16) as u32;
                if self.active_assignments.remove(&(slot, id, index)).is_some() {
                    dirty.insert(slot);
                }
            }
        }
        for (slot, key) in table.touched() {
            if key as u16 != 0 {
                continue;
            }
            let h_slot = (key >> 80) as u32;
            let h_id = (key >> 48) as u32;
            let index = (key >> 16) as u32;
            match self.read_assignment(table, slot, key) {
                Some(a) => {
                    self.active_assignments.insert((h_slot, h_id, index), a);
                }
                None => {
                    self.active_assignments.remove(&(h_slot, h_id, index));
                }
            }
            dirty.insert(h_slot);
        }
    }

    fn update_modifiers(&mut self, table: &In<'_>, listing: bool, dirty: &mut BTreeSet<u32>, rebuild_all: &mut bool) {
        if !table.complete() {
            let next = Err(format!("Research speed modifiers are not recorded at this hour: {}", table.refusal(TableId::ResearchModifiers)));
            if self.modifiers_status != next || !self.modifiers.is_empty() {
                self.modifiers.clear();
                self.modifiers_status = next;
                *rebuild_all = true;
            }
            return;
        }
        let whole = listing || self.modifiers_status.is_err() || table.whole;
        self.modifiers_status = Ok(());
        if whole {
            self.modifiers.clear();
            for (slot, key) in table.rows() {
                let row = self.read_modifier(table, slot, key);
                self.modifiers.insert((row.country, row.index, row.input.ordinal), row);
            }
            if !listing {
                *rebuild_all = true;
            }
            return;
        }
        if table.quiet() {
            return;
        }
        for &(_, key) in table.deleted() {
            let country = (key >> 64) as u32;
            let index = (key >> 32) as u32;
            let ordinal = key as u32;
            if self.modifiers.remove(&(country, index, ordinal)).is_some()
                && let Some(&canon) = self.link_slot_of.get(&country)
            {
                dirty.insert(canon);
            }
        }
        for (slot, key) in table.touched() {
            let row = self.read_modifier(table, slot, key);
            let country = row.country;
            self.modifiers.insert((country, row.index, row.input.ordinal), row);
            if let Some(&canon) = self.link_slot_of.get(&country) {
                dirty.insert(canon);
            }
        }
    }

    fn update_bonuses(&mut self, table: &In<'_>, listing: bool, dirty: &mut BTreeSet<u32>, rebuild_all: &mut bool) {
        if !table.complete() {
            let next = Err(format!("Applied research bonuses are not recorded at this hour: {}", table.refusal(TableId::ResearchAppliedBonuses)));
            if self.bonuses_status != next || !self.bonuses.is_empty() {
                self.bonuses.clear();
                self.bonuses_status = next;
                *rebuild_all = true;
            }
            return;
        }
        let whole = listing || self.bonuses_status.is_err() || table.whole;
        self.bonuses_status = Ok(());
        if whole {
            self.bonuses.clear();
            for (slot, key) in table.rows() {
                let row = self.read_bonus(table, slot, key);
                self.bonuses.insert((row.country, row.index, row.input.ordinal), row);
            }
            if !listing {
                *rebuild_all = true;
            }
            return;
        }
        if table.quiet() {
            return;
        }
        for &(_, key) in table.deleted() {
            let country = (key >> 64) as u32;
            let index = (key >> 32) as u32;
            let ordinal = key as u32;
            if self.bonuses.remove(&(country, index, ordinal)).is_some()
                && let Some(&canon) = self.link_slot_of.get(&country)
            {
                dirty.insert(canon);
            }
        }
        for (slot, key) in table.touched() {
            let row = self.read_bonus(table, slot, key);
            let country = row.country;
            self.bonuses.insert((country, row.index, row.input.ordinal), row);
            if let Some(&canon) = self.link_slot_of.get(&country) {
                dirty.insert(canon);
            }
        }
    }

    fn slice_hour(&self, slices: &In<'_>, table: u32, owner: u32) -> Option<i32> {
        let key = (u128::from(table) << 32) | u128::from(owner);
        let slot = slices.find(key)?;
        slices.number(self.slice_col, slot).and_then(|v| i32::try_from(v).ok())
    }

    fn remove_country(&mut self, slot: u32) {
        if let Some(keys) = self.emitted.remove(&slot) {
            for k in keys {
                self.shown.remove(k);
            }
        }
    }

    fn emit_country_refusal(&mut self, slot: u32, country_key: &RowKey, why: &str) {
        let mut cells = empty_cells();
        cells[0] = Cell::Text(known_text(KIND_REFUSAL));
        cells[2] = Cell::Text(TextValue::NotRecorded(reason(why)));
        self.shown.set(RowId::Country(slot), country_key.clone(), cells);
        self.emitted.insert(slot, vec![RowId::Country(slot)]);
    }

    fn resolve_grants(&self, owners: &[u32], read_hour: i32, slices: &In<'_>, tokens: &In<'_>) -> GrantInventory {
        if let Err(why) = &self.modifiers_status {
            return GrantInventory::unavailable(why.clone());
        }
        let mut held: Vec<(u32, &ModifierInputRow)> = Vec::new();
        for &owner in owners {
            for (_, row) in self.modifiers.range((owner, GRANT_INVENTORY_INDEX, 0)..=(owner, GRANT_INVENTORY_INDEX, u32::MAX)) {
                held.push((owner, &row.input));
            }
        }
        if held.iter().any(|(owner, _)| self.slice_hour(slices, MODIFIERS_TABLE, *owner) != Some(read_hour)) {
            return GrantInventory::unavailable("Research grants were not read with this country's slots");
        }
        let refs: Vec<&ModifierInputRow> = held.iter().map(|(_, r)| *r).collect();
        match assemble_grants(&refs, |id| match self.lexicon.spelling(tokens, id) {
            Ok(Some(spelling)) => Ok(spelling.to_owned()),
            Ok(None) => Err(format!("Research grant restriction token {id} is not recorded")),
            Err(why) => Err(why),
        }) {
            Ok(inventory) => inventory,
            Err(why) => GrantInventory::unavailable(why),
        }
    }

    fn rebuild_country(&mut self, slot: u32, holders: &Holders, slices: &In<'_>, tokens: &In<'_>, hour: i32) {
        self.remove_country(slot);
        let Some(country) = holders.country(slot) else {
            return;
        };
        let country_key = country.key.clone();
        let holder_ids: Vec<u32> = holders.holding().ids_of_slot(slot).collect();
        let Some(holder_id) = holder_ids.iter().copied().find(|&id| self.holder_coverage.contains(&(slot, id))) else {
            self.emit_country_refusal(slot, &country_key, NO_COVERAGE);
            return;
        };
        let owners: Vec<u32> = self.links_by_slot.get(&slot).into_iter().flat_map(|s| s.iter().copied()).collect();
        let mut mine: Vec<SlotInput> = Vec::new();
        for &owner in &owners {
            if let Some(indices) = self.inputs_by_owner.get(&owner) {
                for &index in indices {
                    if let Some(row) = self.inputs.get(&(owner, index)) {
                        mine.push(row.clone());
                    }
                }
            }
        }
        mine.sort_by_key(|r| (r.index, r.country));
        let mine_refs: Vec<&SlotInput> = mine.iter().collect();
        let read_hour = match mine_refs.first() {
            Some(first_row) => {
                let Some(first) = self.slice_hour(slices, INPUTS_TABLE, first_row.country) else {
                    self.emit_country_refusal(slot, &country_key, SLOTS_UNREAD);
                    return;
                };
                if !mine_refs.iter().all(|r| self.slice_hour(slices, INPUTS_TABLE, r.country) == Some(first)) {
                    self.emit_country_refusal(slot, &country_key, SLOTS_SPLIT_READ);
                    return;
                }
                first
            }
            None => match owners.iter().filter_map(|&raw| self.slice_hour(slices, INPUTS_TABLE, raw)).max() {
                Some(h) => h,
                None => {
                    self.emit_country_refusal(slot, &country_key, NO_READ);
                    return;
                }
            },
        };
        if read_hour > hour {
            self.emit_country_refusal(slot, &country_key, NO_READ_BY_HOUR);
            return;
        }
        if !valid_detail_inputs(&mine_refs) {
            self.emit_country_refusal(slot, &country_key, SLOTS_INVALID);
            return;
        }

        let grants = self.resolve_grants(&owners, read_hour, slices, tokens);
        let grants_status_cell = match &grants.unavailable {
            None => Cell::Text(known_text(STATUS_OK)),
            Some(why) => Cell::Text(TextValue::NotRecorded(reason(why))),
        };
        let grants_next_id_cell = grants
            .next_id
            .map_or(Cell::Empty, |id| Cell::Value(Value::known(Fixed::integer(i128::from(id)))));

        let mut keys = Vec::new();
        for input in &mine {
            let slot_id = RowId::Slot(slot, input.index);
            let slot_key = RowKey::new(format!("{}/s/{}", country_key.as_str(), input.index));
            let (slot_cells, mod_comps, bonuses_list) =
                self.build_slot_row(slot, holder_id, input, read_hour, slices, &grants_status_cell, &grants_next_id_cell);
            self.shown.set(slot_id, slot_key, slot_cells);
            keys.push(slot_id);

            for (c_idx, comp) in mod_comps.into_iter().enumerate() {
                let c_ord = c_idx as u32;
                let mc_id = RowId::ModComp(slot, input.index, c_ord);
                let mc_key = RowKey::new(format!("{}/s/{}/mc/{c_ord}", country_key.as_str(), input.index));
                let mut cells = empty_cells();
                cells[0] = Cell::Text(known_text(KIND_MOD_COMP));
                cells[1] = Cell::Value(Value::known(Fixed::integer(i128::from(input.index))));
                cells[3] = Cell::Text(known_text(comp.kind.label()));
                cells[5] = Cell::Text(known_text(comp.kind.code()));
                cells[24] = Cell::Value(fixed5(comp.raw));
                self.shown.set(mc_id, mc_key, cells);
                keys.push(mc_id);

                for (s_idx, src) in comp.sources.into_iter().enumerate() {
                    let s_ord = s_idx as u32;
                    let src_id = RowId::ModSource(slot, input.index, c_ord, s_ord);
                    let src_key = RowKey::new(format!("{}/s/{}/mc/{c_ord}/src/{s_ord}", country_key.as_str(), input.index));
                    let mut cells = empty_cells();
                    cells[0] = Cell::Text(known_text(KIND_MOD_SRC));
                    cells[1] = Cell::Value(Value::known(Fixed::integer(i128::from(input.index))));
                    if let Some(name) = localise_optional(&self.names, src.token.as_deref()) {
                        cells[3] = Cell::Text(name);
                    }
                    if let Some(tok) = src.token.as_deref() {
                        cells[5] = Cell::Text(known_text(tok));
                    }
                    cells[8] = Cell::Text(known_text(comp.kind.code()));
                    cells[24] = Cell::Value(fixed5(src.raw));
                    self.shown.set(src_id, src_key, cells);
                    keys.push(src_id);
                }
            }

            for (b_idx, bonus) in bonuses_list.into_iter().enumerate() {
                let b_ord = b_idx as u32;
                let b_id = RowId::Bonus(slot, input.index, b_ord);
                let b_key = RowKey::new(format!("{}/s/{}/b/{b_ord}", country_key.as_str(), input.index));
                let mut cells = empty_cells();
                cells[0] = Cell::Text(known_text(KIND_BONUS));
                cells[1] = Cell::Value(Value::known(Fixed::integer(i128::from(input.index))));
                if let Some(name) = localise_optional(&self.names, bonus.token.as_deref()) {
                    cells[3] = Cell::Text(name);
                }
                if let Some(tok) = bonus.token.as_deref() {
                    cells[5] = Cell::Text(known_text(tok));
                }
                cells[6] = Cell::Value(Value::known(Fixed::integer(i128::from(bonus.id))));
                if let Some(cost_red) = bonus.cost_reduction_raw {
                    cells[14] = Cell::Value(fixed5(cost_red));
                }
                if let Some(speed) = bonus.speed_bonus_raw {
                    cells[19] = Cell::Value(fixed5(speed));
                }
                if let Some(ahead) = bonus.ahead_reduction_years_raw {
                    cells[20] = Cell::Value(fixed5(ahead));
                }
                self.shown.set(b_id, b_key, cells);
                keys.push(b_id);
            }
        }

        if grants.unavailable.is_none() {
            for (g_idx, grant) in grants.grants.into_iter().enumerate() {
                let g_ord = g_idx as u32;
                let g_id = RowId::Grant(slot, g_ord);
                let g_key = RowKey::new(format!("{}/g/{g_ord}", country_key.as_str()));
                let mut cells = empty_cells();
                cells[0] = Cell::Text(known_text(KIND_GRANT));
                cells[1] = Cell::Value(Value::known(Fixed::integer(i128::from(g_ord))));
                cells[2] = Cell::Text(known_text(grant.kind.code()));
                if !grant.token.is_empty() {
                    cells[3] = Cell::Text(self.names.text(&grant.token));
                    cells[5] = Cell::Text(known_text(&grant.token));
                }
                cells[6] = Cell::Value(Value::known(Fixed::integer(i128::from(grant.id))));
                cells[7] = Cell::Value(Value::known(Fixed::integer(i128::from(grant.ordinal))));
                if let Some(cost_red) = grant.cost_reduction_raw {
                    cells[14] = Cell::Value(fixed5(cost_red));
                }
                if let Some(speed) = grant.speed_bonus_raw {
                    cells[19] = Cell::Value(fixed5(speed));
                }
                if let Some(ahead) = grant.ahead_reduction_raw {
                    cells[20] = Cell::Value(fixed5(ahead));
                }
                cells[27] = Cell::Value(Value::known(Fixed::integer(i128::from(grant.uses))));
                if let Some(claims) = grant.active_claims {
                    cells[29] = Cell::Value(Value::known(Fixed::integer(i128::from(claims))));
                }
                self.shown.set(g_id, g_key, cells);
                keys.push(g_id);

                for (r_idx, tech) in grant.technologies.into_iter().enumerate() {
                    let r_ord = r_idx as u32;
                    let t_id = RowId::GrantTech(slot, g_ord, r_ord);
                    let t_key = RowKey::new(format!("{}/g/{g_ord}/t/{r_ord}", country_key.as_str()));
                    let mut cells = empty_cells();
                    cells[0] = Cell::Text(known_text(KIND_GRANT_TECH));
                    cells[1] = Cell::Value(Value::known(Fixed::integer(i128::from(g_ord))));
                    cells[3] = Cell::Text(self.names.text(&tech.token));
                    cells[5] = Cell::Text(known_text(&tech.token));
                    if let Some(idx) = tech.database_index {
                        cells[6] = Cell::Value(Value::known(Fixed::integer(i128::from(idx))));
                    }
                    self.shown.set(t_id, t_key, cells);
                    keys.push(t_id);
                }

                for (r_idx, cat) in grant.categories.into_iter().enumerate() {
                    let r_ord = r_idx as u32;
                    let c_id = RowId::GrantCat(slot, g_ord, r_ord);
                    let c_key = RowKey::new(format!("{}/g/{g_ord}/c/{r_ord}", country_key.as_str()));
                    let mut cells = empty_cells();
                    cells[0] = Cell::Text(known_text(KIND_GRANT_CAT));
                    cells[1] = Cell::Value(Value::known(Fixed::integer(i128::from(g_ord))));
                    cells[3] = Cell::Text(self.names.text(&cat.token));
                    cells[5] = Cell::Text(known_text(&cat.token));
                    self.shown.set(c_id, c_key, cells);
                    keys.push(c_id);
                }
            }
        }

        self.emitted.insert(slot, keys);
    }

    #[expect(clippy::too_many_arguments, reason = "assembles all columns and child rows for one slot at one read hour")]
    fn build_slot_row(
        &self,
        holder_slot: u32,
        holder_id: u32,
        input: &SlotInput,
        read_hour: i32,
        slices: &In<'_>,
        grants_status_cell: &Cell,
        grants_next_id_cell: &Cell,
    ) -> (Vec<Cell>, Vec<ModifierComponent>, Vec<AppliedBonus>) {
        let mut cells = empty_cells();
        cells[0] = Cell::Text(known_text(KIND_SLOT));
        cells[1] = Cell::Value(Value::known(Fixed::integer(i128::from(input.index))));
        cells[10] = Cell::Value(Value::known(Fixed::integer(i128::from(read_hour))));
        cells[16] = Cell::Value(fixed5(input.banked_days_raw));
        cells[17] = Cell::Value(fixed5(input.applied_days_raw));
        cells[19] = Cell::Value(fixed5(input.research_speed_raw));
        cells[35] = grants_status_cell.clone();
        cells[36] = grants_next_id_cell.clone();
        if let Some(credit) = saved_research_credit(input.applied_days_raw, input.research_speed_raw) {
            cells[18] = Cell::Value(fixed5(credit));
        } else {
            cells[18] = Cell::Value(Value::NotRecorded(reason("Saved research credit operands are negative or overflowed")));
        }

        if input.technology_present == 0 {
            cells[2] = Cell::Text(known_text(STATUS_IDLE));
            cells[3] = Cell::Text(known_text(STATUS_IDLE));
            cells[15] = Cell::Value(Value::NotApplicable(reason(IDLE_NOT_APPLICABLE)));
            cells[29] = Cell::Value(Value::NotApplicable(reason(IDLE_NOT_APPLICABLE)));
            return (cells, Vec::new(), Vec::new());
        }

        let token = std::str::from_utf8(&input.token).unwrap_or("");
        let db_idx = input.database_index.and_then(|v| (v > 0).then_some(v as u32));
        let tech = resolve_technology(&self.names, &self.definitions, &self.folder_order, token, db_idx);
        cells[2] = Cell::Text(known_text(STATUS_RESEARCHING));
        cells[3] = Cell::Text(tech.name);
        cells[4] = tech.art;
        cells[5] = Cell::Text(known_text(token));
        cells[6] = match input.database_index {
            Some(idx) if idx > 0 => Cell::Value(Value::known(Fixed::integer(i128::from(idx)))),
            _ => Cell::Value(Value::NotRecorded(reason("Technology database index was not recorded"))),
        };
        cells[7] = Cell::Value(Value::known(Fixed::integer(i128::from(input.technology_handle))));
        cells[8] = tech.folder_key;
        cells[9] = tech.folder_name;
        cells[20] = Cell::Value(fixed5(input.ahead_reduction_raw));

        let joined_assignment: Result<&ActiveAssignment, String> = match &self.assignments_status {
            Err(why) => Err(why.clone()),
            Ok(()) => match self.active_assignments.get(&(holder_slot, holder_id, input.index)) {
                Some(a)
                    if a.token == input.token
                        && match input.database_index {
                            Some(idx) => idx == a.database_index,
                            None => a.technology_handle == input.technology_handle,
                        } =>
                {
                    Ok(a)
                }
                _ => Err("This slot's active research assignment was not joined in ResearchAssignments".to_owned()),
            },
        };
        match joined_assignment {
            Ok(a) => {
                cells[11] = Cell::Value(Value::known(Fixed::integer(i128::from(a.first_observed_hour))));
                if let Some(after) = a.started_after_hour {
                    cells[12] = Cell::Value(Value::known(Fixed::integer(i128::from(after))));
                }
            }
            Err(ref why) => {
                cells[11] = Cell::Value(Value::NotRecorded(reason(why)));
            }
        }

        let cost = base_cost(input.cost_debug, input.cost_raw, input.cost_scale_raw);
        if input.progress_raw >= 0 {
            cells[13] = Cell::Value(fixed5(input.progress_raw));
        } else {
            cells[13] = Cell::Value(Value::NotRecorded(reason("Recorded research progress is negative")));
        }
        match cost {
            Some(c) => {
                cells[14] = Cell::Value(fixed5_i128(c));
                cells[15] = match progress_percent_thousandths(input.progress_raw, c).and_then(|s| Fixed::from_i64(s, 3).ok()) {
                    Some(pct) => Cell::Value(Value::known(pct)),
                    None => Cell::Value(Value::NotRecorded(reason(PROGRESS_NOT_RECORDED))),
                };
            }
            None => {
                let why = reason("Research base cost operands were not recorded or are non-positive");
                cells[14] = Cell::Value(Value::NotRecorded(why.clone()));
                cells[15] = Cell::Value(Value::NotRecorded(why));
            }
        }

        let modifiers_res: Result<ModifierBreakdown, String> = match &self.modifiers_status {
            Err(why) => Err(why.clone()),
            Ok(()) => {
                if self.slice_hour(slices, MODIFIERS_TABLE, input.country) != Some(read_hour) {
                    Err("Research speed modifiers were not read at the same hour as this slot".to_owned())
                } else {
                    let shared: Vec<&ModifierInputRow> = self
                        .modifiers
                        .range((input.country, u32::MAX, 0)..=(input.country, u32::MAX, u32::MAX))
                        .map(|(_, r)| &r.input)
                        .collect();
                    let slot_mods: Vec<&ModifierInputRow> = self
                        .modifiers
                        .range((input.country, input.index, 0)..=(input.country, input.index, u32::MAX))
                        .map(|(_, r)| &r.input)
                        .collect();
                    let mod_input = SlotModifierInput {
                        technology_present: input.technology_present,
                        technology_handle: input.technology_handle,
                        speed_bonus_raw: input.speed_bonus_raw,
                    };
                    compute_modifiers(&mod_input, &shared, &slot_mods)
                }
            }
        };

        let mut mod_comps = Vec::new();
        let mod_rate = match modifiers_res {
            Ok(breakdown) => {
                cells[21] = Cell::Value(Value::known(Fixed::integer(i128::from(breakdown.year))));
                cells[22] = Cell::Value(fixed5(breakdown.ahead_factor_raw));
                cells[23] = Cell::Value(fixed5(breakdown.minimum_speed_raw));
                cells[24] = Cell::Value(fixed5(breakdown.total_bonus_raw));
                cells[33] = Cell::Text(known_text(STATUS_OK));
                let r = rate_at_hour(
                    breakdown.year,
                    breakdown.ahead_factor_raw,
                    breakdown.minimum_speed_raw,
                    breakdown.total_bonus_raw,
                    input.ahead_reduction_raw,
                    read_hour,
                );
                mod_comps = breakdown.components;
                match r {
                    Some(rate) => {
                        cells[25] = Cell::Value(fixed5_i128(rate.rate_raw));
                        cells[26] = Cell::Value(fixed5_i128(rate.penalty_raw));
                        cells[27] = Cell::Value(Value::known(Fixed::integer(rate.ahead_days)));
                        cells[28] = Cell::Value(Value::known(Fixed::integer(i128::from(u8::from(rate.floored)))));
                        Ok(rate.rate_raw)
                    }
                    None => {
                        let why = "Effective research rate could not be computed from recorded modifier operands".to_owned();
                        let r = reason(&why);
                        cells[25] = Cell::Value(Value::NotRecorded(r.clone()));
                        cells[26] = Cell::Value(Value::NotRecorded(r.clone()));
                        cells[27] = Cell::Value(Value::NotRecorded(r));
                        Err(why)
                    }
                }
            }
            Err(why) => {
                let r = reason(&why);
                cells[21] = Cell::Value(Value::NotRecorded(r.clone()));
                cells[22] = Cell::Value(Value::NotRecorded(r.clone()));
                cells[23] = Cell::Value(Value::NotRecorded(r.clone()));
                cells[24] = Cell::Value(Value::NotRecorded(r.clone()));
                cells[25] = Cell::Value(Value::NotRecorded(r.clone()));
                cells[26] = Cell::Value(Value::NotRecorded(r.clone()));
                cells[27] = Cell::Value(Value::NotRecorded(r.clone()));
                cells[33] = Cell::Text(TextValue::NotRecorded(r));
                Err(why)
            }
        };

        let fresh_rate = joined_assignment
            .ok()
            .filter(|a| a.started_after_hour.is_some() && read_hour - a.first_observed_hour < 24 && input.research_speed_raw > 0)
            .map(|_| i128::from(input.research_speed_raw));

        let (chosen_rate, chosen_source, rate_err) = match (mod_rate, fresh_rate) {
            (Ok(r), _) => (Some(r), Some(EstimateSource::Modifiers), None),
            (Err(_), Some(r)) => {
                cells[25] = Cell::Value(fixed5_i128(r));
                (Some(r), Some(EstimateSource::FreshSpeed), None)
            }
            (Err(why), None) => (None, None, Some(why)),
        };

        match (cost, chosen_rate, chosen_source) {
            (Some(c), Some(r), Some(src)) => match remaining_estimate(input.progress_raw, c, r) {
                Some(est) => {
                    cells[29] = Cell::Value(Value::known(Fixed::integer(i128::from(est.remaining_days))));
                    cells[30] = Cell::Value(fixed5_i128(est.estimate_raw));
                    cells[31] = Cell::Value(fixed5_i128(est.rounding_raw));
                    cells[32] = Cell::Text(known_text(src.code()));
                }
                None => {
                    let r = reason(DAYS_LEFT_NOT_RECORDED);
                    cells[29] = Cell::Value(Value::NotRecorded(r.clone()));
                    cells[30] = Cell::Value(Value::NotRecorded(r.clone()));
                    cells[31] = Cell::Value(Value::NotRecorded(r.clone()));
                    cells[32] = Cell::Text(TextValue::NotRecorded(r));
                }
            },
            (None, _, _) => {
                let r = reason("Days-left estimate unavailable: research base cost was not recorded");
                cells[29] = Cell::Value(Value::NotRecorded(r.clone()));
                cells[30] = Cell::Value(Value::NotRecorded(r.clone()));
                cells[31] = Cell::Value(Value::NotRecorded(r.clone()));
                cells[32] = Cell::Text(TextValue::NotRecorded(r));
            }
            (_, None, _) => {
                let why = rate_err.unwrap_or_else(|| DAYS_LEFT_NOT_RECORDED.to_owned());
                let r = reason(&why);
                cells[29] = Cell::Value(Value::NotRecorded(r.clone()));
                cells[30] = Cell::Value(Value::NotRecorded(r.clone()));
                cells[31] = Cell::Value(Value::NotRecorded(r.clone()));
                cells[32] = Cell::Text(TextValue::NotRecorded(r));
            }
            _ => {}
        }

        let bonuses_res: Result<Vec<AppliedBonus>, String> = match &self.bonuses_status {
            Err(why) => Err(why.clone()),
            Ok(()) => {
                if self.slice_hour(slices, BONUSES_TABLE, input.country) != Some(read_hour) {
                    Err("Applied research bonuses were not read at the same hour as this slot".to_owned())
                } else {
                    let rows: Vec<AppliedBonusInput> = self
                        .bonuses
                        .range((input.country, input.index, 0)..=(input.country, input.index, u32::MAX))
                        .map(|(_, r)| r.input.clone())
                        .collect();
                    attribute_applied_bonuses(input.bonus_count, input.technology_handle, &rows)
                }
            }
        };

        let bonuses_list = match bonuses_res {
            Ok(list) => {
                cells[34] = Cell::Text(known_text(STATUS_OK));
                list
            }
            Err(why) => {
                cells[34] = Cell::Text(TextValue::NotRecorded(reason(&why)));
                Vec::new()
            }
        };

        (cells, mod_comps, bonuses_list)
    }
}

impl Fold for SlotDetails {
    fn hour(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let links = at.input(2);
        let coverage = at.input(3);
        let slices = at.input(4);
        let inputs = at.input(5);
        let assignments = at.input(6);
        let modifiers = at.input(7);
        let bonuses = at.input(8);
        let tokens = at.input(9);
        self.lexicon.hour(&tokens);

        let refusal = holders
            .holding()
            .refused()
            .map(str::to_owned)
            .or_else(|| (!links.complete()).then(|| format!("Country links are not known at this hour: {}", links.refusal(TableId::CountryLinks))))
            .or_else(|| (!coverage.complete()).then(|| format!("Research coverage is not known at this hour: {}", coverage.refusal(TableId::ResearchCoverage))))
            .or_else(|| (!slices.complete()).then(|| format!("Research read hours are not known at this hour: {}", slices.refusal(TableId::SliceReads))))
            .or_else(|| (!inputs.complete()).then(|| format!("Research slots are not known at this hour: {}", inputs.refusal(TableId::ResearchInputs))));
        if let Some(why) = refusal {
            self.clear_cache();
            self.shown.clear();
            self.shown.refuse(Some(Arc::from(why)));
            self.refused = true;
            return;
        }

        let listing = self.refused || at.fresh;
        if listing {
            self.clear_cache();
            self.shown.clear();
            self.shown.refuse(None);
            self.refused = false;
        }
        let mut dirty: BTreeSet<u32> = BTreeSet::new();
        let mut rebuild_all = listing
            || holders.whole()
            || holders.renamed()
            || links.whole
            || coverage.whole
            || slices.whole
            || inputs.whole
            || tokens.whole
            || tokens.moved
            || !tokens.quiet();

        self.update_links(&links, listing, &mut dirty);
        self.update_coverage(&coverage, listing, &mut dirty);
        self.update_inputs(&inputs, listing, &mut dirty);
        self.update_assignments(&assignments, listing, &mut dirty, &mut rebuild_all);
        self.update_modifiers(&modifiers, listing, &mut dirty, &mut rebuild_all);
        self.update_bonuses(&bonuses, listing, &mut dirty, &mut rebuild_all);

        if !rebuild_all && !slices.quiet() {
            for &(_, key) in slices.deleted() {
                let table_id = (key >> 32) as u32;
                let owner = key as u32;
                if (table_id == INPUTS_TABLE || table_id == MODIFIERS_TABLE || table_id == BONUSES_TABLE)
                    && let Some(&canon) = self.link_slot_of.get(&owner)
                {
                    dirty.insert(canon);
                }
            }
            for (_, key) in slices.touched() {
                let table_id = (key >> 32) as u32;
                let owner = key as u32;
                if (table_id == INPUTS_TABLE || table_id == MODIFIERS_TABLE || table_id == BONUSES_TABLE)
                    && let Some(&canon) = self.link_slot_of.get(&owner)
                {
                    dirty.insert(canon);
                }
            }
        }

        let holders_changed = holders.holding().version() != self.seen_holders;
        self.seen_holders = holders.holding().version();
        if holders_changed {
            dirty.extend(holders.changed().iter().copied());
        }

        if rebuild_all {
            let old_slots: Vec<u32> = self.emitted.keys().copied().collect();
            for slot in old_slots {
                self.remove_country(slot);
            }
            for slot in holders.slots() {
                self.rebuild_country(slot, holders, &slices, &tokens, at.hour);
            }
        } else {
            for slot in dirty {
                self.rebuild_country(slot, holders, &slices, &tokens, at.hour);
            }
        }
        self.shown.populate(Population::default());
    }

    fn gap(&mut self, reason: &str) {
        self.clear_cache();
        self.shown.clear();
        self.shown.refuse(Some(Arc::from(reason)));
        self.refused = true;
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}

fn text_state(cell: &Cell, fallback: &str) -> TextState {
    match cell.text() {
        Some(TextValue::Known(t)) => TextState::Known(t.as_str().to_owned()),
        Some(TextValue::Partial { text, reason, .. }) => TextState::Partial { text: text.as_str().to_owned(), reason: reason.as_str().to_owned() },
        Some(TextValue::NotRecorded(r) | TextValue::NotApplicable(r) | TextValue::Pending(r)) => TextState::NotRecorded(r.as_str().to_owned()),
        None => TextState::NotRecorded(fallback.to_owned()),
    }
}

fn opt_text_str(cell: &Cell) -> Option<String> {
    cell.text().and_then(TextValue::text).map(|t| t.as_str().to_owned())
}

fn missing_text_reason(cell: &Cell) -> Option<String> {
    match cell.text() {
        Some(TextValue::NotRecorded(r) | TextValue::NotApplicable(r) | TextValue::Pending(r)) => Some(r.as_str().to_owned()),
        _ => None,
    }
}

fn missing_val_reason(cell: &Cell) -> Option<String> {
    cell.value().and_then(Value::reason).map(|r| r.as_str().to_owned())
}

fn int_cell(cell: &Cell) -> Option<i64> {
    cell.value().and_then(Value::measured).and_then(|f| i64::try_from(f.trunc()).ok())
}

fn fixed_scaled(cell: &Cell, target_scale: u8) -> Option<i64> {
    let f = cell.value().and_then(Value::measured)?;
    let scale = f.scale();
    let units = f.units();
    let scaled = if scale == target_scale {
        units
    } else if scale < target_scale {
        units.checked_mul(10_i128.pow(u32::from(target_scale - scale)))?
    } else {
        units / 10_i128.pow(u32::from(scale - target_scale))
    };
    i64::try_from(scaled).ok()
}

pub fn read_slot_detail(state: &State, subject: &str, hour: i32) -> Result<SlotDetail, String> {
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let Some((tag, holder_slot, slot_index)) = parse_slot_subject(subject) else {
        return Err(format!("“{subject}” does not name a research slot."));
    };
    let table = &state.table;
    let col = |key: &str| table.column(key).ok_or_else(|| format!("research.slot-details is missing column {key}"));
    let c_kind = col(COL_ROW_KIND)?;
    let c_status = col(COL_STATUS)?;
    let c_name = col(COL_NAME)?;
    let c_art = col(COL_ART)?;
    let c_token = col(COL_TOKEN)?;
    let c_db_idx = col(COL_DATABASE_INDEX)?;
    let c_handle = col(COL_TECH_HANDLE)?;
    let c_fkey = col(COL_FOLDER_KEY)?;
    let c_fname = col(COL_FOLDER_NAME)?;
    let c_read = col(COL_READ_HOUR)?;
    let c_first = col(COL_FIRST_OBSERVED)?;
    let c_after = col(COL_STARTED_AFTER)?;
    let c_prog_raw = col(COL_PROGRESS_RAW)?;
    let c_base = col(COL_BASE_COST)?;
    let c_prog = col(COL_PROGRESS)?;
    let c_banked = col(COL_BANKED_DAYS)?;
    let c_applied = col(COL_APPLIED_DAYS)?;
    let c_credit = col(COL_SAVED_CREDIT)?;
    let c_speed = col(COL_SPEED_MULTIPLIER)?;
    let c_ahead_red = col(COL_AHEAD_REDUCTION)?;
    let c_year = col(COL_YEAR)?;
    let c_ahead_fac = col(COL_AHEAD_FACTOR)?;
    let c_min = col(COL_MIN_SPEED)?;
    let c_total_bonus = col(COL_TOTAL_BONUS)?;
    let c_rate = col(COL_RATE)?;
    let c_penalty = col(COL_PENALTY)?;
    let c_ahead_days = col(COL_AHEAD_DAYS)?;
    let c_floored = col(COL_FLOORED)?;
    let c_rem_days = col(COL_REMAINING_DAYS)?;
    let c_est_raw = col(COL_ESTIMATE_RAW)?;
    let c_round_raw = col(COL_ROUNDING_RAW)?;
    let c_est_src = col(COL_ESTIMATE_SOURCE)?;
    let c_mod_st = col(COL_MODIFIERS_STATUS)?;
    let c_bon_st = col(COL_BONUSES_STATUS)?;
    let c_grant_st = col(COL_GRANTS_STATUS)?;
    let c_grant_next = col(COL_GRANTS_NEXT_ID)?;

    let holder_prefix = format!("{tag}#{holder_slot}");
    let Some(at) = table.position(&RowKey::from(subject)) else {
        if let Some(refusal_at) = table.position(&RowKey::from(holder_prefix.as_str())) {
            let cells = table.rows()[refusal_at].cells.as_slice();
            if let Some(why) = missing_text_reason(&cells[c_status]) {
                return Err(why);
            }
        }
        return Err(format!("Research slot {} for {tag} is not recorded at this hour.", slot_index + 1));
    };
    let cells = table.rows()[at].cells.as_slice();
    if opt_text_str(&cells[c_status]).as_deref() != Some(STATUS_RESEARCHING) {
        let why = missing_text_reason(&cells[c_status]).unwrap_or_else(|| format!("Research slot {} is idle at this hour.", slot_index + 1));
        return Err(why);
    }

    let read_hour = int_cell(&cells[c_read]).and_then(|v| i32::try_from(v).ok()).unwrap_or(hour);
    let token = opt_text_str(&cells[c_token]).unwrap_or_default();
    let database_index = int_cell(&cells[c_db_idx]).and_then(|v| i32::try_from(v).ok());
    let technology_handle = int_cell(&cells[c_handle]).and_then(|v| u32::try_from(v).ok()).unwrap_or(0);
    let name = text_state(&cells[c_name], "Technology name was not recorded");
    let folder_key = opt_text_str(&cells[c_fkey]);
    let folder_name = (!matches!(cells[c_fname], Cell::Empty)).then(|| text_state(&cells[c_fname], "Research folder was not recorded"));
    let art_handle = match &cells[c_art] {
        Cell::Art(art) => Some(art.handle.to_string()),
        _ => None,
    };

    let first_observed_hour = int_cell(&cells[c_first]).and_then(|v| i32::try_from(v).ok());
    let started_after_hour = int_cell(&cells[c_after]).and_then(|v| i32::try_from(v).ok());
    let assignment_missing = if first_observed_hour.is_some() { None } else { missing_val_reason(&cells[c_first]) };

    let progress_raw = fixed_scaled(&cells[c_prog_raw], 5);
    let base_cost_raw = fixed_scaled(&cells[c_base], 5);
    let progress_percent_thousandths = fixed_scaled(&cells[c_prog], 3);
    let progress_missing = if progress_percent_thousandths.is_some() {
        None
    } else {
        missing_val_reason(&cells[c_prog]).or_else(|| missing_val_reason(&cells[c_base])).or_else(|| missing_val_reason(&cells[c_prog_raw]))
    };

    let banked_days_raw = fixed_scaled(&cells[c_banked], 5);
    let applied_days_raw = fixed_scaled(&cells[c_applied], 5);
    let saved_credit_raw = fixed_scaled(&cells[c_credit], 5);
    let speed_multiplier_raw = fixed_scaled(&cells[c_speed], 5);
    let ahead_reduction_raw = fixed_scaled(&cells[c_ahead_red], 5);

    let rate_raw = fixed_scaled(&cells[c_rate], 5);
    let penalty_raw = fixed_scaled(&cells[c_penalty], 5);
    let ahead_days = int_cell(&cells[c_ahead_days]);
    let floored = int_cell(&cells[c_floored]).is_some_and(|v| v != 0);
    let remaining_days = int_cell(&cells[c_rem_days]).and_then(|v| u32::try_from(v).ok());
    let days_left_at_hour = remaining_days.map(|rem| days_left_at(rem, read_hour, hour));
    let estimate_raw = fixed_scaled(&cells[c_est_raw], 5);
    let rounding_raw = fixed_scaled(&cells[c_round_raw], 5);
    let estimate_source = opt_text_str(&cells[c_est_src]).and_then(|s| EstimateSource::parse(&s));
    let estimate_missing = if remaining_days.is_some() {
        None
    } else {
        missing_text_reason(&cells[c_est_src]).or_else(|| missing_val_reason(&cells[c_rem_days]))
    };

    let slot_child_prefix = format!("{subject}/");
    let grant_prefix = format!("{holder_prefix}/g/");
    let mut comp_map: BTreeMap<u32, ModifierComponent> = BTreeMap::new();
    let mut src_list: Vec<(u32, u32, ModifierSource)> = Vec::new();
    let mut bonus_list: Vec<(u32, AppliedBonus)> = Vec::new();
    let mut grant_map: BTreeMap<u32, ResearchGrant> = BTreeMap::new();
    let mut grant_techs: Vec<(u32, u32, GrantRestriction)> = Vec::new();
    let mut grant_cats: Vec<(u32, u32, GrantRestriction)> = Vec::new();

    for row in table.rows() {
        let key = row.key.as_str();
        let rc = row.cells.as_slice();
        let kind = opt_text_str(&rc[c_kind]);
        if let Some(rest) = key.strip_prefix(&slot_child_prefix) {
            match kind.as_deref() {
                Some(KIND_MOD_COMP) => {
                    if let Some(ord) = rest.strip_prefix("mc/").and_then(|s| s.parse::<u32>().ok())
                        && let Some(mk) = opt_text_str(&rc[c_token]).and_then(|s| ModifierKind::parse(&s))
                    {
                        comp_map.insert(ord, ModifierComponent { kind: mk, raw: fixed_scaled(&rc[c_total_bonus], 5).unwrap_or(0), sources: Vec::new() });
                    }
                }
                Some(KIND_MOD_SRC) => {
                    if let Some(after) = rest.strip_prefix("mc/")
                        && let Some((c_str, s_str)) = after.split_once("/src/")
                        && let (Ok(c_ord), Ok(s_ord)) = (c_str.parse::<u32>(), s_str.parse::<u32>())
                    {
                        src_list.push((
                            c_ord,
                            s_ord,
                            ModifierSource {
                                token: opt_text_str(&rc[c_token]),
                                name: opt_text_str(&rc[c_name]),
                                raw: fixed_scaled(&rc[c_total_bonus], 5).unwrap_or(0),
                            },
                        ));
                    }
                }
                Some(KIND_BONUS) => {
                    if let Some(b_ord) = rest.strip_prefix("b/").and_then(|s| s.parse::<u32>().ok()) {
                        bonus_list.push((
                            b_ord,
                            AppliedBonus {
                                id: int_cell(&rc[c_db_idx]).and_then(|v| i32::try_from(v).ok()).unwrap_or(0),
                                token: opt_text_str(&rc[c_token]),
                                name: opt_text_str(&rc[c_name]),
                                speed_bonus_raw: fixed_scaled(&rc[c_speed], 5),
                                cost_reduction_raw: fixed_scaled(&rc[c_base], 5),
                                ahead_reduction_years_raw: fixed_scaled(&rc[c_ahead_red], 5),
                            },
                        ));
                    }
                }
                _ => {}
            }
        } else if let Some(rest) = key.strip_prefix(&grant_prefix) {
            match kind.as_deref() {
                Some(KIND_GRANT) => {
                    if let Ok(g_ord) = rest.parse::<u32>()
                        && let Some(gk) = opt_text_str(&rc[c_status]).and_then(|s| GrantKind::parse(&s))
                    {
                        grant_map.insert(
                            g_ord,
                            ResearchGrant {
                                id: int_cell(&rc[c_db_idx]).and_then(|v| i32::try_from(v).ok()).unwrap_or(0),
                                ordinal: int_cell(&rc[c_handle]).and_then(|v| u32::try_from(v).ok()).unwrap_or(0),
                                kind: gk,
                                token: opt_text_str(&rc[c_token]).unwrap_or_default(),
                                name: opt_text_str(&rc[c_name]),
                                uses: int_cell(&rc[c_ahead_days]).and_then(|v| i32::try_from(v).ok()).unwrap_or(0),
                                active_claims: int_cell(&rc[c_rem_days]).and_then(|v| i32::try_from(v).ok()),
                                speed_bonus_raw: fixed_scaled(&rc[c_speed], 5),
                                ahead_reduction_raw: fixed_scaled(&rc[c_ahead_red], 5),
                                cost_reduction_raw: fixed_scaled(&rc[c_base], 5),
                                technologies: Vec::new(),
                                categories: Vec::new(),
                            },
                        );
                    }
                }
                Some(KIND_GRANT_TECH) => {
                    if let Some((g_str, r_str)) = rest.split_once("/t/")
                        && let (Ok(g_ord), Ok(r_ord)) = (g_str.parse::<u32>(), r_str.parse::<u32>())
                    {
                        grant_techs.push((
                            g_ord,
                            r_ord,
                            GrantRestriction {
                                token: opt_text_str(&rc[c_token]).unwrap_or_default(),
                                name: opt_text_str(&rc[c_name]),
                                database_index: int_cell(&rc[c_db_idx]).and_then(|v| i32::try_from(v).ok()),
                            },
                        ));
                    }
                }
                Some(KIND_GRANT_CAT) => {
                    if let Some((g_str, r_str)) = rest.split_once("/c/")
                        && let (Ok(g_ord), Ok(r_ord)) = (g_str.parse::<u32>(), r_str.parse::<u32>())
                    {
                        grant_cats.push((
                            g_ord,
                            r_ord,
                            GrantRestriction {
                                token: opt_text_str(&rc[c_token]).unwrap_or_default(),
                                name: opt_text_str(&rc[c_name]),
                                database_index: None,
                            },
                        ));
                    }
                }
                _ => {}
            }
        }
    }

    src_list.sort_by_key(|(c, s, _)| (*c, *s));
    for (c_ord, _, src) in src_list {
        if let Some(comp) = comp_map.get_mut(&c_ord) {
            comp.sources.push(src);
        }
    }
    bonus_list.sort_by_key(|(b, _)| *b);
    grant_techs.sort_by_key(|(g, r, _)| (*g, *r));
    for (g_ord, _, tech) in grant_techs {
        if let Some(grant) = grant_map.get_mut(&g_ord) {
            grant.technologies.push(tech);
        }
    }
    grant_cats.sort_by_key(|(g, r, _)| (*g, *r));
    for (g_ord, _, cat) in grant_cats {
        if let Some(grant) = grant_map.get_mut(&g_ord) {
            grant.categories.push(cat);
        }
    }

    let modifiers = match opt_text_str(&cells[c_mod_st]).as_deref() {
        Some(STATUS_OK) => Ok(ModifierBreakdown {
            components: comp_map.into_values().collect(),
            total_bonus_raw: fixed_scaled(&cells[c_total_bonus], 5).unwrap_or(0),
            year: int_cell(&cells[c_year]).and_then(|v| i32::try_from(v).ok()).unwrap_or(0),
            ahead_factor_raw: fixed_scaled(&cells[c_ahead_fac], 5).unwrap_or(0),
            minimum_speed_raw: fixed_scaled(&cells[c_min], 5).unwrap_or(0),
        }),
        _ => Err(missing_text_reason(&cells[c_mod_st]).unwrap_or_else(|| "Research speed modifiers were not recorded".to_owned())),
    };

    let applied_bonuses = match opt_text_str(&cells[c_bon_st]).as_deref() {
        Some(STATUS_OK) => Ok(bonus_list.into_iter().map(|(_, b)| b).collect()),
        _ => Err(missing_text_reason(&cells[c_bon_st]).unwrap_or_else(|| "Applied research bonuses were not recorded".to_owned())),
    };

    let grants = match opt_text_str(&cells[c_grant_st]).as_deref() {
        Some(STATUS_OK) => GrantInventory {
            next_id: int_cell(&cells[c_grant_next]).and_then(|v| i32::try_from(v).ok()),
            grants: grant_map.into_values().collect(),
            unavailable: None,
        },
        _ => GrantInventory::unavailable(
            missing_text_reason(&cells[c_grant_st]).unwrap_or_else(|| "Research grant inventory was not recorded".to_owned()),
        ),
    };

    Ok(SlotDetail {
        holder_tag: tag.to_owned(),
        holder_slot,
        slot_index,
        as_of_hour: hour,
        read_hour,
        token,
        database_index,
        technology_handle,
        name,
        folder_key,
        folder_name,
        art_handle,
        first_observed_hour,
        started_after_hour,
        assignment_missing,
        progress_raw,
        base_cost_raw,
        progress_percent_thousandths,
        progress_missing,
        banked_days_raw,
        applied_days_raw,
        saved_credit_raw,
        speed_multiplier_raw,
        ahead_reduction_raw,
        rate_raw,
        penalty_raw,
        ahead_days,
        floored,
        remaining_days,
        days_left_at_hour,
        estimate_raw,
        rounding_raw,
        estimate_source,
        estimate_missing,
        modifiers,
        applied_bonuses,
        grants,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use dataset::definitions::{
        Decision, DefinitionSource, Definitions, Focus, Goal, Hasher, Idea, LeaderTrait, Operation, ResearchFolder, Sprite, TechnologyDetails, TokenOf,
    };
    use dataset::testing::{Campaign, holder, recording, snapshot};
    use dataset::{Facts, Names};
    use replay_data::rows::{
        CountryLinkRow, LexicalTokenRow, Recorded, ResearchAppliedBonusRow, ResearchAssignmentRow, ResearchCoverageRow, ResearchInputRow,
        ResearchModifierRow as M, SliceReadRow, TableId, TagNameRow,
    };
    use timeline::Span;

    use super::*;

    struct SlotDetailDefs;

    impl DefinitionSource for SlotDetailDefs {
        fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
        fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
        fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
        fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
        fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
        fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
        fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
        fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }
        fn sprite(&self, name: &str) -> Result<Option<Sprite>, String> {
            Ok((name == "GFX_zz_optic_relay_medium").then(|| Sprite { texture: Some("gfx/syn.png".to_owned()), frames: 1 }))
        }
        fn research_folders(&self) -> Result<Vec<ResearchFolder>, String> {
            Ok(vec![ResearchFolder { key: "zz_optics_folder".to_owned(), available: Some(true) }])
        }
        fn technology_details(&self, token: &str, _database_index: Option<u32>) -> Result<Option<TechnologyDetails>, String> {
            Ok((token == "zz_optic_relay").then(|| TechnologyDetails {
                name_key: Ok("zz_optic_relay_title".to_owned()),
                folder: Ok(Some("zz_optics_folder".to_owned())),
                icon: Ok(Some("GFX_zz_optic_relay_medium".to_owned())),
            }))
        }
        fn digest(&self, hash: &mut Hasher) {
            hash.update(b"syn-slot-detail-defs");
        }
    }

    pub(crate) fn full_slot_detail_campaign() -> Campaign {
        let mut names = Names::default();
        names.insert("zz_optic_relay_title", "Optic Relay Mk I");
        names.insert("zz_optics_folder", "Optics");
        names.insert("zz_idea_academy", "Royal Optic Academy");
        names.insert("zz_bonus_prism", "Prism Breakthrough Bonus");
        names.insert("zz_grant_optics", "Optics Research Grant");
        names.insert("zz_cat_optics", "Optical Systems");
        let defs = Definitions::with_source(Arc::new(SlotDetailDefs));
        let rec = recording(48, |s, _h| {
            snapshot(s, TableId::TagNames, &[TagNameRow { number: 1, tag: b"KQA".to_vec() }]);
            snapshot(s, TableId::TagHolders, &[holder("KQA", 1, 0, 100)]);
            snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 0 }]);
            snapshot(
                s,
                TableId::LexicalTokens,
                &[LexicalTokenRow { token: 42, literal: b"zz_cat_optics".to_vec() }],
            );
            snapshot(
                s,
                TableId::ResearchCoverage,
                &[
                    ResearchCoverageRow { holder_slot: 0, holder_id: 100, member: ResearchCoverageRow::HOLDER, since: 0 },
                    ResearchCoverageRow { holder_slot: 0, holder_id: 100, member: 0, since: 0 },
                ],
            );
            snapshot(
                s,
                TableId::SliceReads,
                &[
                    SliceReadRow { table: INPUTS_TABLE, owner: 100, sample_hour: 0 },
                    SliceReadRow { table: MODIFIERS_TABLE, owner: 100, sample_hour: 0 },
                    SliceReadRow { table: BONUSES_TABLE, owner: 100, sample_hour: 0 },
                ],
            );
            snapshot(
                s,
                TableId::ResearchInputs,
                &[ResearchInputRow {
                    country: 100,
                    index: 0,
                    technology_handle: 22,
                    database_index: Recorded::Value(22),
                    technology_present: 1,
                    token: b"zz_optic_relay".to_vec(),
                    progress_raw: 40_000,
                    cost_raw: 100_000,
                    cost_scale_raw: 100_000,
                    research_speed_raw: 120_000,
                    banked_days_raw: 200_000,
                    applied_days_raw: 100_000,
                    ahead_reduction_raw: 0,
                    speed_bonus_raw: 50_000,
                    bonus_count: 1,
                    ..Default::default()
                }],
            );
            snapshot(
                s,
                TableId::ResearchAssignments,
                &[ResearchAssignmentRow {
                    holder_slot: 0,
                    holder_id: 100,
                    index: 0,
                    lane: 0,
                    technology_handle: 22,
                    database_index: 22,
                    token: b"zz_optic_relay".to_vec(),
                    first_observed_hour: 0,
                    started_after_hour: Some(-1),
                    outcome: ResearchAssignmentRow::ACTIVE,
                    ..Default::default()
                }],
            );
            snapshot(
                s,
                TableId::ResearchAppliedBonuses,
                &[ResearchAppliedBonusRow {
                    country: 100,
                    index: 0,
                    ordinal: 0,
                    technology_handle: 22,
                    id: 7,
                    resolved: 1,
                    name: b"zz_bonus_prism".to_vec(),
                    ahead_reduction_raw: 100_000,
                    speed_bonus_raw: 50_000,
                    cost_reduction_raw: Some(25_000),
                }],
            );
            let mut mods = vec![
                M { country: 100, index: 0, technology_handle: 22, ordinal: 0, kind: M::TECHNOLOGY, raw: 22, ..Default::default() },
                M { country: 100, index: 0, technology_handle: 22, ordinal: 1, kind: M::YEAR, raw: -4999, ..Default::default() },
                M { country: 100, index: 0, technology_handle: 22, ordinal: 2, kind: M::CATEGORY_SPEED, raw: 15_000, ..Default::default() },
                M { country: 100, index: 0, technology_handle: 22, ordinal: 3, kind: M::IDEA_SOURCE, raw: 15_000, name: b"zz_idea_academy".to_vec(), ..Default::default() },
                M { country: 100, index: 0, technology_handle: 22, ordinal: 4, kind: M::DESIGN_TEAM, raw: 5_000, ..Default::default() },
                M { country: 100, index: 0, technology_handle: 22, ordinal: 5, kind: M::EXPERIENCE, raw: 0, ..Default::default() },
                M { country: 100, index: 0, technology_handle: 22, ordinal: 6, kind: M::LICENSE, raw: 0, ..Default::default() },
                M { country: 100, index: 0, technology_handle: 22, ordinal: 7, kind: M::SCIENTIST, raw: 0, ..Default::default() },
                M { country: 100, index: u32::MAX, ordinal: 0, kind: M::COUNTRY_SPEED, raw: 20_000, ..Default::default() },
                M { country: 100, index: u32::MAX, ordinal: 1, kind: M::AHEAD_FACTOR, raw: 200_000, ..Default::default() },
                M { country: 100, index: u32::MAX, ordinal: 2, kind: M::MINIMUM_SPEED, raw: 10_000, ..Default::default() },
                M { country: 100, index: u32::MAX, ordinal: 3, kind: M::SHARING_MAXIMUM, raw: 50_000, ..Default::default() },
                M { country: 100, index: u32::MAX, ordinal: 4, kind: M::SHARING_MULTIPLIER, raw: 100_000, ..Default::default() },
                M { country: 100, index: u32::MAX, ordinal: 5, kind: M::MODIFIER_METADATA, source_id: 0, ..Default::default() },
                M { country: 100, index: u32::MAX, ordinal: 6, kind: M::MODIFIER_METADATA, source_id: 4, ..Default::default() },
            ];
            mods.extend([
                M { country: 100, index: GRANT_INVENTORY_INDEX, ordinal: 0, kind: M::GRANT_COUNTER, raw: 9, ..Default::default() },
                M { country: 100, index: GRANT_INVENTORY_INDEX, ordinal: 1, kind: M::SPEED_GRANT, raw: 50_000, auxiliary: 0, count: 0, source_id: 8, name: b"zz_grant_optics".to_vec(), ..Default::default() },
                M { country: 100, index: GRANT_INVENTORY_INDEX, ordinal: 2, kind: M::GRANT_USES, raw: 2, auxiliary: 1, count: 0, source_id: 8, ..Default::default() },
                M { country: 100, index: GRANT_INVENTORY_INDEX, ordinal: 3, kind: M::GRANT_CATEGORY, raw: 42, auxiliary: 0, count: 0, source_id: 8, ..Default::default() },
            ]);
            snapshot(s, TableId::ResearchModifiers, &mods);
        });
        Campaign {
            facts: Facts { names: Arc::new(names), definitions: Arc::new(defs), ..Facts::default() },
            recording: rec,
            stretches: vec![(0, 0, 47)],
            span: Span::new(0, 47).unwrap(),
            witnessed: BTreeMap::new(),
        }
    }

    pub(crate) fn older_recording_absent_operands_campaign() -> Campaign {
        let mut names = Names::default();
        names.insert("zz_optic_relay_title", "Optic Relay Mk I");
        names.insert("zz_optics_folder", "Optics");
        let defs = Definitions::with_source(Arc::new(SlotDetailDefs));
        let rec = recording(24, |s, _h| {
            snapshot(s, TableId::TagNames, &[TagNameRow { number: 1, tag: b"KQA".to_vec() }]);
            snapshot(s, TableId::TagHolders, &[holder("KQA", 1, 0, 100)]);
            snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 0 }]);
            snapshot(
                s,
                TableId::ResearchCoverage,
                &[
                    ResearchCoverageRow { holder_slot: 0, holder_id: 100, member: ResearchCoverageRow::HOLDER, since: 0 },
                    ResearchCoverageRow { holder_slot: 0, holder_id: 100, member: 0, since: 0 },
                ],
            );
            snapshot(s, TableId::SliceReads, &[SliceReadRow { table: INPUTS_TABLE, owner: 100, sample_hour: 0 }]);
            snapshot(
                s,
                TableId::ResearchInputs,
                &[ResearchInputRow {
                    country: 100,
                    index: 0,
                    technology_handle: 22,
                    database_index: Recorded::NotRecorded,
                    technology_present: 1,
                    token: b"zz_optic_relay".to_vec(),
                    progress_raw: 30_000,
                    cost_raw: 100_000,
                    cost_scale_raw: 100_000,
                    research_speed_raw: 100_000,
                    banked_days_raw: 150_000,
                    applied_days_raw: 0,
                    bonus_count: 1,
                    ..Default::default()
                }],
            );
        });
        Campaign {
            facts: Facts { names: Arc::new(names), definitions: Arc::new(defs), ..Facts::default() },
            recording: rec,
            stretches: vec![(0, 0, 23)],
            span: Span::new(0, 23).unwrap(),
            witnessed: BTreeMap::new(),
        }
    }

    #[test]
    fn slot_details_records_full_modifiers_applied_bonuses_grants_and_countdown() {
        let campaign = full_slot_detail_campaign();
        let registration = dataset::Registration::Chain(&QUERY);
        let instance = SLOT_DETAILS.instance(SLOT_DETAILS.defaults());
        bake::testing::check_dataset(&campaign, registration, &instance, &[24]).unwrap();
        bake::carried::check_dataset(&campaign, registration, &instance, &[24]).unwrap();

        let states = bake::testing::states(&campaign, registration, &instance);
        let detail = read_slot_detail(&states[&24], "KQA#0/s/0", 24).unwrap();
        assert_eq!(detail.name.display_text(), Some("Optic Relay Mk I"));
        assert_eq!(detail.folder_name.as_ref().and_then(TextState::display_text), Some("Optics"));
        assert_eq!(detail.first_observed_hour, Some(0));
        assert_eq!(detail.progress_percent_thousandths, Some(40_000));
        assert_eq!(detail.saved_credit_raw, Some(120_000));
        assert_eq!(detail.estimate_source, Some(EstimateSource::Modifiers));
        assert_eq!(detail.remaining_days, Some(1));
        assert_eq!(detail.days_left_at_hour, Some(0));

        let mods = detail.modifiers.unwrap();
        assert_eq!(mods.total_bonus_raw, 90_000);
        let cat = mods.components.iter().find(|c| c.kind == ModifierKind::Category).unwrap();
        assert_eq!(cat.sources.len(), 1);
        assert_eq!(cat.sources[0].name.as_deref(), Some("Royal Optic Academy"));

        let bonuses = detail.applied_bonuses.unwrap();
        assert_eq!(bonuses.len(), 1);
        assert_eq!(bonuses[0].name.as_deref(), Some("Prism Breakthrough Bonus"));
        assert_eq!(bonuses[0].cost_reduction_raw, Some(25_000));

        assert_eq!(detail.grants.unavailable, None);
        assert_eq!(detail.grants.grants.len(), 1);
        assert_eq!(detail.grants.grants[0].name.as_deref(), Some("Optics Research Grant"));
        assert_eq!(detail.grants.grants[0].categories[0].name.as_deref(), Some("Optical Systems"));
    }

    #[test]
    fn slot_details_on_older_recording_with_absent_operands_names_every_missing_reason_and_never_zeros() {
        let campaign = older_recording_absent_operands_campaign();
        let registration = dataset::Registration::Chain(&QUERY);
        let instance = SLOT_DETAILS.instance(SLOT_DETAILS.defaults());
        bake::testing::check_dataset(&campaign, registration, &instance, &[12]).unwrap();
        bake::carried::check_dataset(&campaign, registration, &instance, &[12]).unwrap();

        let states = bake::testing::states(&campaign, registration, &instance);
        let detail = read_slot_detail(&states[&0], "KQA#0/s/0", 0).unwrap();
        assert_eq!(detail.name.display_text(), Some("Optic Relay Mk I"));
        assert_eq!(detail.database_index, None);
        assert_eq!(detail.progress_percent_thousandths, Some(30_000));
        assert_eq!(detail.banked_days_raw, Some(150_000));

        assert_eq!(detail.first_observed_hour, None);
        assert!(detail.assignment_missing.as_deref().is_some_and(|m| m.contains("Research assignments")));
        assert_eq!(detail.rate_raw, None);
        assert_eq!(detail.remaining_days, None);
        assert_eq!(detail.days_left_at_hour, None);
        assert!(detail.estimate_missing.as_deref().is_some_and(|m| m.contains("modifiers")));
        assert!(detail.modifiers.unwrap_err().contains("not recorded"));
        assert!(detail.applied_bonuses.unwrap_err().contains("not recorded"));
        assert!(detail.grants.unavailable.as_deref().is_some_and(|m| m.contains("not recorded")));
    }
}
