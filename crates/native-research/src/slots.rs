use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dataset::definitions::{Definitions, NOT_OPENED, ResearchFolder};
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, PAINT, Shape, Shown, State};
use replay_data::rows::{ResearchAssignmentRow, ResearchModifierRow as M, TableId};
use widget_core::model::{Cell, Column, Paint, RowKey};
use widget_core::{Fixed, Format, NumberFormat, Text, TextValue, Value};

pub const COL_SLOT: &str = "slot";
pub const COL_STATUS: &str = "status";
pub const COL_NAME: &str = "name";
pub const COL_ART: &str = "art";
pub const COL_PROGRESS: &str = "progress";
pub const COL_DAYS_LEFT: &str = "days-left";
pub const COL_BANKED_DAYS: &str = "banked-days";
pub const COL_READ_HOUR: &str = "read-hour";
pub const COL_TOKEN: &str = "token";
pub const COL_FOLDER_KEY: &str = "folder-key";
pub const COL_FOLDER_NAME: &str = "folder-name";
pub const COL_ORDINAL: &str = "ordinal";

pub const STATUS_RESEARCHING: &str = "Researching";
pub const STATUS_IDLE: &str = "Idle";

pub const NO_COVERAGE: &str = "No research read covers this hour";
pub const NO_READ: &str = "No research read of this country is recorded";
pub const NO_READ_BY_HOUR: &str = "No research read of this country is recorded by this hour";
pub const SLOTS_SPLIT_READ: &str = "This country's research slots were not read together";
pub const SLOTS_UNREAD: &str = "The research read of these slots is not recorded";
pub const SLOTS_INVALID: &str = "The research read of these slots cannot be observed";
pub const PROGRESS_NOT_RECORDED: &str = "Research progress was not recorded";
pub const DAYS_LEFT_NOT_RECORDED: &str = "Days left estimate was not recorded";
pub const IDLE_NOT_APPLICABLE: &str = "Slot is idle";

const INPUTS_TABLE: u32 = TableId::ResearchInputs.index() as u32;
const MODIFIERS_TABLE: u32 = TableId::ResearchModifiers.index() as u32;
const HOUR_ORIGIN: i128 = 43_800_000;

pub static SLOTS: Descriptor = Descriptor {
    name: "research.slots",
    version: 1,
    title: "Research slots",
    shape: Shape::Table,
    key: "The country's TAG#slot and slot index (TAG#slot/s/{index}), or TAG#slot when the country's research read is unavailable at the hour",
    columns: &[
        ColumnSpec::new(COL_SLOT, CellKind::Value, "The zero-based research slot index; empty on a country-level refusal row").label("Slot"),
        ColumnSpec::new(COL_STATUS, CellKind::Text, "Researching, Idle, or not recorded naming why the country's research slots are unavailable").label("Status"),
        ColumnSpec::new(COL_NAME, CellKind::Text, "The technology's name from the recording's names fact, Idle for an idle slot, or partial with the key when unlocalised").label("Technology"),
        ColumnSpec::new(COL_ART, CellKind::Art, "The technology's sprite handle from the recorded sprite catalogue; empty when idle or undeclared"),
        ColumnSpec::new(COL_PROGRESS, CellKind::Value, "Research progress percentage from progress_raw and recorded base cost; not applicable when idle; not recorded naming why").label("Progress"),
        ColumnSpec::new(COL_DAYS_LEFT, CellKind::Value, "The game's remaining days estimate adjusted to the current hour; not applicable when idle; not recorded when rate is unavailable").label("Days Left"),
        ColumnSpec::new(COL_BANKED_DAYS, CellKind::Value, "Saved research days recorded on the slot (fixed5 days)").label("Saved Days"),
        ColumnSpec::new(COL_READ_HOUR, CellKind::Value, "The game hour of the ResearchInputs slice read supplying these slots").label("Read Hour"),
        ColumnSpec::new(COL_TOKEN, CellKind::Text, "The raw recorded technology token while researching; empty when idle").label("Token"),
        ColumnSpec::new(COL_FOLDER_KEY, CellKind::Text, "The authored research folder key from the recording's content definitions; empty when idle or unplaced").label("Folder Key"),
        ColumnSpec::new(COL_FOLDER_NAME, CellKind::Text, "The localised research folder name from the recording's content definitions; empty when idle or unplaced").label("Folder"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag, CountryLinks, ResearchCoverage, SliceReads or ResearchInputs is not complete; a country without holder coverage or a consistent ResearchInputs read carries a country-level refusal row; ResearchModifiers and ResearchAssignments absence withholds only the days-left estimate",
};

pub static FOLDERS: Descriptor = Descriptor {
    name: "research.folders",
    version: 1,
    title: "Research folders",
    shape: Shape::Table,
    key: "The authored research folder token for every available research folder in the recording's content",
    columns: &[
        NAME,
        PAINT,
        ColumnSpec::new(COL_ORDINAL, CellKind::Value, "Authored 0-based order of the research folder").label("Order"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "Refused, naming why, when the recording's content definitions are unavailable or fail to read research folders",
};

pub static FOLDERS_DATASET: Dataset = Dataset {
    descriptor: &FOLDERS,
    inputs: &[],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| Box::new(ResearchFolders::new(facts)),
};

const LINK_FIELDS: [&str; 1] = ["canonical_slot"];
const COVERAGE_FIELDS: [&str; 1] = ["since"];
const SLICE_FIELDS: [&str; 1] = ["sample_hour"];
const INPUT_FIELDS: [&str; 12] = [
    "technology_handle",
    "technology_present",
    "token",
    "progress_raw",
    "cost_raw",
    "cost_scale_raw",
    "cost_debug",
    "research_speed_raw",
    "banked_days_raw",
    "ahead_reduction_raw",
    "speed_bonus_raw",
    "database_index",
];
const ASSIGNMENT_FIELDS: [&str; 6] = ["technology_handle", "database_index", "token", "first_observed_hour", "started_after_hour", "outcome"];
const MODIFIER_FIELDS: [&str; 7] = ["technology_handle", "kind", "raw", "auxiliary", "count", "source_id", "name"];

pub static DATASET: Dataset = Dataset {
    descriptor: &SLOTS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::CountryLinks, columns: &LINK_FIELDS, keyed: false },
        Input { table: TableId::ResearchCoverage, columns: &COVERAGE_FIELDS, keyed: false },
        Input { table: TableId::SliceReads, columns: &SLICE_FIELDS, keyed: true },
        Input { table: TableId::ResearchInputs, columns: &INPUT_FIELDS, keyed: false },
        Input { table: TableId::ResearchAssignments, columns: &ASSIGNMENT_FIELDS, keyed: false },
        Input { table: TableId::ResearchModifiers, columns: &MODIFIER_FIELDS, keyed: false },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(Slots::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

pub fn table_columns() -> Vec<Column> {
    SLOTS
        .columns
        .iter()
        .map(|c| match c.key {
            COL_SLOT | COL_DAYS_LEFT | COL_READ_HOUR => Column::new(c.key, c.label).format(Format::Integer),
            COL_PROGRESS => Column::new(c.key, c.label).format(Format::RecordedPercent),
            COL_BANKED_DAYS => Column::new(c.key, c.label).format(Format::Number(NumberFormat::new(2))),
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
    ahead_reduction_raw: i64,
    speed_bonus_raw: i64,
    database_index: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ActiveAssignment {
    holder_slot: u32,
    holder_id: u32,
    index: u32,
    database_index: i32,
    token: Vec<u8>,
    first_observed_hour: i32,
    started_after_hour: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ModRow {
    country: u32,
    index: u32,
    ordinal: u32,
    technology_handle: u32,
    kind: u8,
    raw: i64,
    auxiliary: i64,
    count: u32,
    source_id: u32,
    name_valid: bool,
    name: Vec<u8>,
}

#[derive(Clone)]
struct SharedSummary {
    ahead_factor_raw: i64,
    minimum_speed_raw: i64,
    sharing_maximum: i64,
    sharing_multiplier: i64,
    country_speed: i64,
}

#[derive(Clone, Copy)]
struct ModSummary {
    total_bonus_raw: i64,
    year: i32,
    ahead_factor_raw: i64,
    minimum_speed_raw: i64,
}

pub fn base_cost(cost_debug: u8, cost_raw: i64, cost_scale_raw: i64) -> Option<i128> {
    let cost = if cost_debug != 0 {
        100_000
    } else {
        i128::from(cost_raw).checked_mul(i128::from(cost_scale_raw))? / 100_000
    };
    (cost > 0 && cost <= i128::from(i64::MAX)).then_some(cost)
}

pub fn progress_thousandths(progress_raw: i64, base_cost: i128) -> Option<i64> {
    if base_cost <= 0 || progress_raw < 0 {
        return None;
    }
    if i128::from(progress_raw) >= base_cost {
        return Some(100_000);
    }
    let ratio = i128::from(progress_raw).checked_mul(100_000)? / base_cost;
    i64::try_from(ratio.clamp(0, 100_000)).ok()
}

pub fn progress_percent(progress_raw: i64, base_cost: i128) -> Option<Fixed> {
    Fixed::from_i64(progress_thousandths(progress_raw, base_cost)?, 3).ok()
}

pub fn remaining_days(progress_raw: i64, base_cost: i128, rate: i128) -> Option<u32> {
    if rate <= 0 || progress_raw < 0 || base_cost <= 0 {
        return None;
    }
    let left = (base_cost - i128::from(progress_raw)).max(0);
    u32::try_from((left + rate - 1) / rate).ok()
}

pub fn days_left_at(remaining: u32, read_hour: i32, hour: i32) -> u32 {
    let elapsed_days = u32::try_from((i64::from(hour) - i64::from(read_hour)).max(0) / 24).unwrap_or(u32::MAX);
    remaining.saturating_sub(elapsed_days)
}

fn modifier_value(rows: &[ModRow], row: &ModRow) -> Option<i64> {
    if !matches!(row.kind, M::COUNTRY_SPEED | M::COUNTRY_SOURCE | M::SHARING_MULTIPLIER | M::SCIENTIST_SOURCE) {
        return Some(row.raw);
    }
    let mut matching = rows.iter().filter(|r| r.kind == M::MODIFIER_METADATA && r.source_id == row.ordinal);
    let Some(metadata) = matching.next() else {
        return (row.raw == 0).then_some(0);
    };
    if matching.next().is_some() {
        return None;
    }
    let flags = u32::try_from(metadata.raw).ok()?;
    let eligibility = u32::try_from(metadata.auxiliary).ok()?;
    Some(if metadata.count != 0 && metadata.count & eligibility == 0 {
        0
    } else if flags & (1 << 4) != 0 {
        row.raw.clamp(0, 100_000)
    } else {
        row.raw
    })
}

fn validate_scope(rows: &[ModRow], expected_tech: u32) -> bool {
    if rows.is_empty() {
        return false;
    }
    for (i, row) in rows.iter().enumerate() {
        if row.ordinal as usize != i || !row.name_valid || row.technology_handle != expected_tech {
            return false;
        }
        let owner = |ordinal: u32| rows.get(ordinal as usize).map(|r| r.kind);
        let valid = match row.kind {
            M::MODIFIER_METADATA => matches!(owner(row.source_id), Some(M::COUNTRY_SPEED | M::COUNTRY_SOURCE | M::SHARING_MULTIPLIER | M::SCIENTIST_SOURCE)),
            M::SHARING_MEMBER | M::SHARING_MISSING_MEMBER | M::SHARING_FILTER => owner(row.count) == Some(M::SHARING),
            M::SHARING_PREDECESSOR => owner(row.count) == Some(M::SHARING_MEMBER),
            _ => true,
        };
        if !valid {
            return false;
        }
    }
    true
}

fn shared_summary(shared: &[ModRow]) -> Option<SharedSummary> {
    if !validate_scope(shared, 0) {
        return None;
    }
    let mut ahead_factor: Option<i64> = None;
    let mut minimum_speed: Option<i64> = None;
    let mut sharing_max: Option<i64> = None;
    let mut sharing_mult: Option<&ModRow> = None;
    let mut country_speed: Option<&ModRow> = None;
    for row in shared {
        match row.kind {
            M::AHEAD_FACTOR => {
                if ahead_factor.replace(row.raw).is_some() {
                    return None;
                }
            }
            M::MINIMUM_SPEED => {
                if minimum_speed.replace(row.raw).is_some() {
                    return None;
                }
            }
            M::SHARING_MAXIMUM => {
                if sharing_max.replace(row.raw).is_some() {
                    return None;
                }
            }
            M::SHARING_MULTIPLIER => {
                if sharing_mult.replace(row).is_some() {
                    return None;
                }
            }
            M::COUNTRY_SPEED => {
                if country_speed.replace(row).is_some() {
                    return None;
                }
            }
            _ => {}
        }
    }
    let sharing_maximum = sharing_max?;
    if sharing_maximum < 0 {
        return None;
    }
    Some(SharedSummary {
        ahead_factor_raw: ahead_factor?,
        minimum_speed_raw: minimum_speed?,
        sharing_maximum,
        sharing_multiplier: modifier_value(shared, sharing_mult?)?,
        country_speed: modifier_value(shared, country_speed?)?,
    })
}

fn modifiers_summary(input: &SlotInput, shared: &SharedSummary, slot: &[ModRow]) -> Option<ModSummary> {
    if input.technology_present == 0 || !validate_scope(slot, input.technology_handle) {
        return None;
    }
    let mut tech: Option<i64> = None;
    let mut year: Option<i64> = None;
    let mut scientist_count: Option<i64> = None;
    let mut scientist_rows = 0usize;
    let mut scientist_sum = 0_i128;
    let mut category_speed: Option<i64> = None;
    let mut design_team: Option<i64> = None;
    let mut experience: Option<i64> = None;
    let mut license: Option<i64> = None;
    let mut has_sharing = false;
    for row in slot {
        match row.kind {
            M::TECHNOLOGY => {
                if tech.replace(row.raw).is_some() {
                    return None;
                }
            }
            M::YEAR => {
                if year.replace(row.raw).is_some() {
                    return None;
                }
            }
            M::SCIENTIST => {
                if scientist_count.replace(row.raw).is_some() {
                    return None;
                }
            }
            M::SCIENTIST_CATEGORY => {
                scientist_rows += 1;
                scientist_sum += i128::from(row.raw);
            }
            M::CATEGORY_SPEED => {
                if category_speed.replace(row.raw).is_some() {
                    return None;
                }
            }
            M::DESIGN_TEAM => {
                if design_team.replace(row.raw).is_some() {
                    return None;
                }
            }
            M::EXPERIENCE => {
                if experience.replace(row.raw).is_some() {
                    return None;
                }
            }
            M::LICENSE => {
                if license.replace(row.raw).is_some() {
                    return None;
                }
            }
            M::SHARING => has_sharing = true,
            _ => {}
        }
    }
    if tech? != i64::from(input.technology_handle) {
        return None;
    }
    let year = i32::try_from(year?).ok()?;
    if scientist_rows != usize::try_from(scientist_count?).ok()? {
        return None;
    }
    let scientist = i64::try_from(scientist_sum).ok()?;
    let mut sharing = 0_i128;
    if has_sharing {
        let mut groups = Vec::new();
        let mut members_of = HashMap::<u32, Vec<&ModRow>>::new();
        let mut filters_of = HashMap::<u32, Vec<&ModRow>>::new();
        let mut categories = HashSet::<(u32, &[u8])>::new();
        let mut predecessor_rows = HashMap::<u32, Vec<&ModRow>>::new();
        let mut doctrine: Option<i64> = None;
        for row in slot {
            match row.kind {
                M::SHARING => groups.push(row),
                M::SHARING_MEMBER | M::SHARING_MISSING_MEMBER => members_of.entry(row.count).or_default().push(row),
                M::SHARING_FILTER => filters_of.entry(row.count).or_default().push(row),
                M::SHARING_CATEGORY => {
                    categories.insert((row.source_id, row.name.as_slice()));
                }
                M::SHARING_PREDECESSOR => {
                    u32::try_from(row.raw).ok()?;
                    predecessor_rows.entry(row.count).or_default().push(row);
                }
                M::SHARING_DOCTRINE => {
                    if doctrine.replace(row.raw).is_some() {
                        return None;
                    }
                }
                _ => {}
            }
        }
        let doctrine = u8::try_from(doctrine?).ok()?;
        for row in &groups {
            let members = members_of.get(&row.ordinal).map_or(&[][..], Vec::as_slice);
            if members.len() != row.count as usize {
                return None;
            }
            let mut contributors = 0_u32;
            for member in members {
                i32::try_from(member.raw).ok()?;
                i32::try_from(member.auxiliary).ok()?;
                let predecessors = predecessor_rows.get(&member.ordinal).map_or(&[][..], Vec::as_slice);
                if member.kind == M::SHARING_MEMBER && member.raw >= member.auxiliary && (predecessors.is_empty() || predecessors.iter().any(|p| p.raw != 6 && p.raw != 1)) {
                    contributors += 1;
                }
            }
            let filters = filters_of.get(&row.ordinal).map_or(&[][..], Vec::as_slice);
            let matches = filters.is_empty() || filters.iter().any(|f| categories.contains(&(f.source_id, f.name.as_slice())));
            let contribution = ((i128::from(row.raw) + i128::from(row.auxiliary))
                .checked_mul(i128::from(contributors))?
                .checked_mul(100_000 + i128::from(shared.sharing_multiplier))?
                / 100_000)
                .clamp(0, i128::from(shared.sharing_maximum));
            if doctrine == 0 && matches {
                sharing += contribution;
            }
        }
        sharing = sharing.clamp(0, i128::from(shared.sharing_maximum));
    }
    let total = i128::from(shared.country_speed)
        + i128::from(category_speed?)
        + i128::from(design_team?)
        + i128::from(experience?)
        + i128::from(license?)
        + i128::from(scientist)
        + i128::from(input.speed_bonus_raw)
        + sharing;
    Some(ModSummary { total_bonus_raw: i64::try_from(total).ok()?, year, ahead_factor_raw: shared.ahead_factor_raw, minimum_speed_raw: shared.minimum_speed_raw })
}

fn modifier_rate(summary: &ModSummary, reduction: i64, hour: i32) -> Option<i128> {
    let reduction = i128::from(reduction) * 365;
    let rounded = (reduction.abs() + 50_000) / 100_000 * reduction.signum();
    let days = (i128::from(summary.year) * 365 - (i128::from(hour) - HOUR_ORIGIN) / 24 - rounded).max(0);
    let penalty = days.checked_mul(i128::from(summary.ahead_factor_raw))? / 365;
    let numerator = 100_000 + i128::from(summary.total_bonus_raw);
    let denominator = 100_000 + penalty;
    if denominator <= 0 {
        return None;
    }
    Some((numerator * 100_000 / denominator).max(i128::from(summary.minimum_speed_raw)))
}

fn valid_inputs(inputs: &[&SlotInput]) -> bool {
    inputs.iter().enumerate().all(|(at, row)| {
        row.index as usize == at
            && row.technology_present <= 1
            && (row.technology_present == 0 || (row.database_index.is_some_and(|index| index > 0) && !row.token.is_empty() && row.token.len() <= 512 && std::str::from_utf8(&row.token).is_ok()))
    })
}

fn known_text(words: &str) -> TextValue {
    Text::new(words).map_or_else(|_| TextValue::NotRecorded(reason("Text could not be formatted")), TextValue::Known)
}

fn short_of(token: &str, name: &TextValue) -> String {
    let source = name.text().map_or(token, |t| t.as_str());
    source.chars().take(12).collect()
}

fn tech_art(definitions: &Definitions, token: &str, name: &TextValue) -> Cell {
    let sprite = format!("GFX_{token}_medium");
    match definitions.sprite(&sprite) {
        Ok(Some(_)) => Cell::Art(dataset::art::sprite(&sprite, short_of(token, name))),
        Ok(None) | Err(_) => Cell::Empty,
    }
}

#[derive(Clone)]
pub(crate) struct TechResolution {
    pub name: TextValue,
    pub art: Cell,
    pub folder_key: Cell,
    pub folder_name: Cell,
    pub folder_ordinal: Option<usize>,
}

pub(crate) struct PaintedTech {
    pub name: TextValue,
    pub paint: Cell,
    pub art: Cell,
    pub folder_key: Cell,
    pub folder_name: Cell,
}

impl TechResolution {
    pub(crate) fn painted(self, id: u32) -> PaintedTech {
        let paint = match self.folder_ordinal {
            Some(ord) => Paint::Series((ord % 10) as u8),
            None => Paint::Series((id % 10) as u8),
        };
        PaintedTech { name: self.name, paint: Cell::Paint(paint), art: self.art, folder_key: self.folder_key, folder_name: self.folder_name }
    }
}

pub const FOLDERS_UNDECIDED: &str = "Whether these research folders show is decided by availability triggers naming a condition other than the recorded DLC set, which is not evaluated here, so where each later folder stands is not recorded";

struct Listed {
    shown: Vec<(String, Option<usize>)>,
    undecided: Vec<String>,
}

fn listed(list: Vec<ResearchFolder>) -> Listed {
    let mut listed = Listed { shown: Vec::new(), undecided: Vec::new() };
    for folder in list {
        match folder.available {
            Some(false) => {}
            None => listed.undecided.push(folder.key),
            Some(true) => {
                let ordinal = listed.undecided.is_empty().then_some(listed.shown.len());
                listed.shown.push((folder.key, ordinal));
            }
        }
    }
    listed
}

pub(crate) fn folder_ordinals(definitions: &Definitions) -> HashMap<String, usize> {
    let Ok(list) = definitions.research_folders() else {
        return HashMap::new();
    };
    listed(list).shown.into_iter().filter_map(|(key, ordinal)| Some((key, ordinal?))).collect()
}

pub(crate) fn resolve_technology(
    names: &Names,
    definitions: &Definitions,
    folder_order: &HashMap<String, usize>,
    token: &str,
    database_index: Option<u32>,
) -> TechResolution {
    if token.is_empty() {
        let missing = TextValue::NotRecorded(reason("The technology's token was not recorded"));
        return TechResolution {
            name: missing,
            art: Cell::Empty,
            folder_key: Cell::Empty,
            folder_name: Cell::Empty,
            folder_ordinal: None,
        };
    }
    match definitions.technology_details(token, database_index) {
        Ok(Some(details)) => {
            let name = match details.name_key {
                Ok(key) => names.text(&key),
                Err(why) => keyed(token, &why),
            };
            let art = match details.icon {
                Ok(Some(sprite)) => Cell::Art(dataset::art::sprite(&sprite, short_of(token, &name))),
                Ok(None) | Err(_) => Cell::Empty,
            };
            let (folder_key, folder_name, folder_ordinal) = match details.folder {
                Ok(Some(key)) => {
                    let ord = folder_order.get(&key).copied();
                    let label = names.text(&key);
                    (Cell::Text(known_text(&key)), Cell::Text(label), ord)
                }
                Ok(None) => (Cell::Empty, Cell::Empty, None),
                Err(why) => {
                    let nr = TextValue::NotRecorded(reason(&why));
                    (Cell::Text(nr.clone()), Cell::Text(nr), None)
                }
            };
            TechResolution { name, art, folder_key, folder_name, folder_ordinal }
        }
        Ok(None) => {
            let name = names.text(token);
            let art = tech_art(definitions, token, &name);
            let nr = TextValue::NotRecorded(reason(&format!("Technology {token} is absent from the recording's content definitions")));
            TechResolution { name, art, folder_key: Cell::Text(nr.clone()), folder_name: Cell::Text(nr), folder_ordinal: None }
        }
        Err(why) if why == NOT_OPENED => {
            let name = names.text(token);
            let art = tech_art(definitions, token, &name);
            TechResolution { name, art, folder_key: Cell::Empty, folder_name: Cell::Empty, folder_ordinal: None }
        }
        Err(why) => {
            let nr = TextValue::NotRecorded(reason(&why));
            TechResolution { name: keyed(token, &why), art: Cell::Empty, folder_key: Cell::Text(nr.clone()), folder_name: Cell::Text(nr), folder_ordinal: None }
        }
    }
}

fn keyed(token: &str, why: &str) -> TextValue {
    Text::new(token).map_or_else(|_| TextValue::NotRecorded(reason(why)), |text| TextValue::Partial { text, reason: reason(why), bound: widget_core::Bound::Partial })
}

pub fn folders_columns() -> Vec<Column> {
    FOLDERS
        .columns
        .iter()
        .map(|c| match c.key {
            COL_ORDINAL => Column::new(c.key, c.label).format(Format::Integer),
            _ => Column::new(c.key, c.label),
        })
        .collect()
}

pub struct ResearchFolders {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    shown: Shown<u32>,
    populated: bool,
}

impl ResearchFolders {
    pub fn new(facts: &Facts) -> Self {
        Self {
            names: Arc::clone(&facts.names),
            definitions: Arc::clone(&facts.definitions),
            shown: Shown::new(folders_columns()),
            populated: false,
        }
    }
}

impl Fold for ResearchFolders {
    fn hour(&mut self, at: &Hour<'_>) {
        if at.fresh {
            self.shown.clear();
            self.shown.refuse(None);
            self.populated = false;
        }
        if self.populated {
            return;
        }
        self.shown.refuse(None);
        self.populated = true;
        match self.definitions.research_folders() {
            Ok(list) => {
                let listed = listed(list);
                let undecided = (!listed.undecided.is_empty()).then(|| reason(&format!("{} ({}): {FOLDERS_UNDECIDED}", listed.undecided.join(", "), listed.undecided.len())));
                for (at, (key, ordinal)) in listed.shown.into_iter().enumerate() {
                    let row_id = u32::try_from(at).unwrap_or(u32::MAX);
                    let (paint, ordinal) = match ordinal {
                        Some(ord) => (Cell::Paint(Paint::Series((ord % 10) as u8)), Cell::Value(Value::known(Fixed::integer(ord as i128)))),
                        None => (Cell::Empty, Cell::Value(Value::NotRecorded(undecided.clone().unwrap_or_else(|| reason(FOLDERS_UNDECIDED))))),
                    };
                    self.shown.set(row_id, RowKey::new(key.clone()), vec![Cell::Text(self.names.text(&key)), paint, ordinal]);
                }
                self.shown.populate(Population { refused: undecided, ..Population::default() });
            }
            Err(why) => {
                self.shown.clear();
                self.shown.populate(Population::default());
                self.shown.refuse(Some(Arc::from(why)));
            }
        }
    }

    fn gap(&mut self, why: &str) {
        self.shown.clear();
        self.populated = false;
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn settle(&mut self) -> bool {

        self.shown.settle()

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum RowId {
    Country(u32),
    Slot(u32, u32),
}

pub struct Slots {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    folder_order: HashMap<String, usize>,
    tech_cache: RefCell<HashMap<String, HashMap<Option<u32>, TechResolution>>>,
    shown: Shown<RowId>,
    link_col: usize,
    slice_col: usize,
    input_cols: [usize; 12],
    assignment_cols: [usize; 6],
    modifier_cols: [usize; 7],
    links_by_slot: BTreeMap<u32, BTreeSet<u32>>,
    link_slot_of: HashMap<u32, u32>,
    holder_coverage: BTreeSet<(u32, u32)>,
    inputs: BTreeMap<(u32, u32), SlotInput>,
    inputs_by_owner: HashMap<u32, BTreeSet<u32>>,
    active_assignments: BTreeMap<(u32, u32, u32), ActiveAssignment>,
    modifiers: HashMap<(u32, u32), Vec<ModRow>>,
    shared_cache: RefCell<HashMap<u32, Option<SharedSummary>>>,
    slot_rate_cache: RefCell<HashMap<(u32, u32), (u32, Option<ModSummary>)>>,
    modifiers_complete: bool,
    assignments_complete: bool,
    emitted: HashMap<u32, (Vec<(RowId, Option<u32>)>, Option<i32>)>,
    emitted_meta: HashMap<RowId, (RowKey, u8, Vec<u8>, Option<i32>)>,
    last_day_offset: HashMap<u32, i32>,
    refused: bool,
    seen_holders: u64,
}

impl Slots {
    pub fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        let folder_order = folder_ordinals(&definitions);
        Self {
            names,
            definitions,
            folder_order,
            tech_cache: RefCell::new(HashMap::new()),
            shown: Shown::new(table_columns()),
            link_col: fold::column(TableId::CountryLinks, LINK_FIELDS[0]),
            slice_col: fold::column(TableId::SliceReads, SLICE_FIELDS[0]),
            input_cols: INPUT_FIELDS.map(|f| fold::column(TableId::ResearchInputs, f)),
            assignment_cols: ASSIGNMENT_FIELDS.map(|f| fold::column(TableId::ResearchAssignments, f)),
            modifier_cols: MODIFIER_FIELDS.map(|f| fold::column(TableId::ResearchModifiers, f)),
            links_by_slot: BTreeMap::new(),
            link_slot_of: HashMap::new(),
            holder_coverage: BTreeSet::new(),
            inputs: BTreeMap::new(),
            inputs_by_owner: HashMap::new(),
            active_assignments: BTreeMap::new(),
            modifiers: HashMap::new(),
            shared_cache: RefCell::new(HashMap::new()),
            slot_rate_cache: RefCell::new(HashMap::new()),
            modifiers_complete: false,
            assignments_complete: false,
            emitted: HashMap::new(),
            emitted_meta: HashMap::new(),
            last_day_offset: HashMap::new(),
            refused: false,
            seen_holders: u64::MAX,
        }
    }

    fn clear_cache(&mut self) {
        self.links_by_slot.clear();
        self.link_slot_of.clear();
        self.holder_coverage.clear();
        self.inputs.clear();
        self.inputs_by_owner.clear();
        self.active_assignments.clear();
        self.modifiers.clear();
        self.shared_cache.borrow_mut().clear();
        self.slot_rate_cache.borrow_mut().clear();
        self.modifiers_complete = false;
        self.assignments_complete = false;
        self.emitted.clear();
        self.emitted_meta.clear();
        self.last_day_offset.clear();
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
            ahead_reduction_raw: num(9),
            speed_bonus_raw: num(10),
            database_index: table.number(c[11], slot).and_then(|v| i32::try_from(v).ok()),
        }
    }

    fn read_assignment(&self, table: &In<'_>, slot: u32, key: u128) -> Option<ActiveAssignment> {
        let lane = key as u16;
        if lane != 0 {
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
            database_index: i32::try_from(table.number(c[1], slot)?).ok()?,
            token: table.text(c[2], slot).unwrap_or(&[]).to_vec(),
            first_observed_hour: i32::try_from(table.number(c[3], slot)?).ok()?,
            started_after_hour: table.number(c[4], slot).and_then(|v| i32::try_from(v).ok()),
        })
    }

    fn read_modifier(&self, table: &In<'_>, slot: u32, key: u128) -> ModRow {
        let c = self.modifier_cols;
        let num = |i: usize| table.number(c[i], slot).unwrap_or(0);
        let kind = num(1) as u8;
        let name_bytes = table.text(c[6], slot).unwrap_or(&[]);
        let name_valid = name_bytes.len() <= 512 && std::str::from_utf8(name_bytes).is_ok();
        let keep_name = matches!(kind, M::SHARING_CATEGORY | M::SHARING_FILTER);
        ModRow {
            country: (key >> 64) as u32,
            index: (key >> 32) as u32,
            ordinal: key as u32,
            technology_handle: num(0) as u32,
            kind,
            raw: num(2),
            auxiliary: num(3),
            count: num(4) as u32,
            source_id: num(5) as u32,
            name_valid,
            name: if keep_name { name_bytes.to_vec() } else { Vec::new() },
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
                let member = key as u32;
                if member == replay_data::rows::ResearchCoverageRow::HOLDER {
                    self.holder_coverage.insert(((key >> 64) as u32, (key >> 32) as u32));
                }
            }
            return;
        }
        if table.quiet() {
            return;
        }
        for &(_, key) in table.deleted() {
            let member = key as u32;
            if member == replay_data::rows::ResearchCoverageRow::HOLDER {
                let slot = (key >> 64) as u32;
                let id = (key >> 32) as u32;
                if self.holder_coverage.remove(&(slot, id)) {
                    dirty.insert(slot);
                }
            }
        }
        for (_, key) in table.touched() {
            let member = key as u32;
            if member == replay_data::rows::ResearchCoverageRow::HOLDER {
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
            let country = (key >> 32) as u32;
            let index = key as u32;
            let c = self.input_cols;
            let num = |i: usize| table.number(c[i], slot).unwrap_or(0);
            let technology_handle = num(0) as u32;
            let technology_present = num(1) as u8;
            let token_bytes = table.text(c[2], slot).unwrap_or(&[]);
            let progress_raw = num(3);
            let cost_raw = num(4);
            let cost_scale_raw = num(5);
            let cost_debug = num(6) as u8;
            let research_speed_raw = num(7);
            let banked_days_raw = num(8);
            let ahead_reduction_raw = num(9);
            let speed_bonus_raw = num(10);
            let database_index = table.number(c[11], slot).and_then(|v| i32::try_from(v).ok());
            if let Some(existing) = self.inputs.get_mut(&(country, index)) {
                if existing.technology_handle == technology_handle
                    && existing.technology_present == technology_present
                    && existing.progress_raw == progress_raw
                    && existing.cost_raw == cost_raw
                    && existing.cost_scale_raw == cost_scale_raw
                    && existing.cost_debug == cost_debug
                    && existing.research_speed_raw == research_speed_raw
                    && existing.banked_days_raw == banked_days_raw
                    && existing.ahead_reduction_raw == ahead_reduction_raw
                    && existing.speed_bonus_raw == speed_bonus_raw
                    && existing.database_index == database_index
                    && existing.token.as_slice() == token_bytes
                {
                    continue;
                }
                existing.technology_handle = technology_handle;
                existing.technology_present = technology_present;
                if existing.token.as_slice() != token_bytes {
                    existing.token.clear();
                    existing.token.extend_from_slice(token_bytes);
                }
                existing.progress_raw = progress_raw;
                existing.cost_raw = cost_raw;
                existing.cost_scale_raw = cost_scale_raw;
                existing.cost_debug = cost_debug;
                existing.research_speed_raw = research_speed_raw;
                existing.banked_days_raw = banked_days_raw;
                existing.ahead_reduction_raw = ahead_reduction_raw;
                existing.speed_bonus_raw = speed_bonus_raw;
                existing.database_index = database_index;
            } else {
                self.inputs_by_owner.entry(country).or_default().insert(index);
                self.inputs.insert(
                    (country, index),
                    SlotInput {
                        country,
                        index,
                        technology_handle,
                        technology_present,
                        token: token_bytes.to_vec(),
                        progress_raw,
                        cost_raw,
                        cost_scale_raw,
                        cost_debug,
                        research_speed_raw,
                        banked_days_raw,
                        ahead_reduction_raw,
                        speed_bonus_raw,
                        database_index,
                    },
                );
            }
            if let Some(&canon) = self.link_slot_of.get(&country) {
                dirty.insert(canon);
            }
        }
    }

    fn update_assignments(&mut self, table: &In<'_>, listing: bool, dirty: &mut BTreeSet<u32>, rebuild_all: &mut bool) {
        if !table.complete() {
            if self.assignments_complete || !self.active_assignments.is_empty() {
                self.active_assignments.clear();
                self.assignments_complete = false;
                *rebuild_all = true;
            }
            return;
        }
        let whole = listing || !self.assignments_complete || table.whole;
        self.assignments_complete = true;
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
            let next = self.read_assignment(table, slot, key);
            if self.active_assignments.get(&(h_slot, h_id, index)) == next.as_ref() {
                continue;
            }
            match next {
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
            if self.modifiers_complete || !self.modifiers.is_empty() {
                self.modifiers.clear();
                self.shared_cache.borrow_mut().clear();
                self.slot_rate_cache.borrow_mut().clear();
                self.modifiers_complete = false;
                *rebuild_all = true;
            }
            return;
        }
        let whole = listing || !self.modifiers_complete || table.whole;
        self.modifiers_complete = true;
        if whole {
            self.modifiers.clear();
            self.shared_cache.borrow_mut().clear();
            self.slot_rate_cache.borrow_mut().clear();
            for (slot, key) in table.rows() {
                let row = self.read_modifier(table, slot, key);
                self.modifiers.entry((row.country, row.index)).or_default().push(row);
            }
            for vec in self.modifiers.values_mut() {
                vec.sort_unstable_by_key(|r| r.ordinal);
            }
            if !listing {
                *rebuild_all = true;
            }
            return;
        }
        if table.quiet() {
            return;
        }
        let mut dirty_shared: HashSet<u32> = HashSet::new();
        let mut dirty_slots: HashSet<(u32, u32)> = HashSet::new();
        for &(_, key) in table.deleted() {
            let country = (key >> 64) as u32;
            let index = (key >> 32) as u32;
            let ordinal = key as u32;
            if let Some(vec) = self.modifiers.get_mut(&(country, index))
                && let Ok(pos) = vec.binary_search_by_key(&ordinal, |r| r.ordinal)
            {
                vec.remove(pos);
                if vec.is_empty() {
                    self.modifiers.remove(&(country, index));
                }
                if index == u32::MAX {
                    dirty_shared.insert(country);
                } else {
                    dirty_slots.insert((country, index));
                }
                if let Some(&canon) = self.link_slot_of.get(&country) {
                    dirty.insert(canon);
                }
            }
        }
        for (slot, key) in table.touched() {
            let country = (key >> 64) as u32;
            let index = (key >> 32) as u32;
            let ordinal = key as u32;
            let c = self.modifier_cols;
            let num = |i: usize| table.number(c[i], slot).unwrap_or(0);
            let technology_handle = num(0) as u32;
            let kind = num(1) as u8;
            let raw = num(2);
            let auxiliary = num(3);
            let count = num(4) as u32;
            let source_id = num(5) as u32;
            let name_bytes = table.text(c[6], slot).unwrap_or(&[]);
            let name_valid = name_bytes.len() <= 512 && (name_bytes.is_ascii() || std::str::from_utf8(name_bytes).is_ok());
            let keep_name = matches!(kind, M::SHARING_CATEGORY | M::SHARING_FILTER);
            let vec = self.modifiers.entry((country, index)).or_default();
            match vec.binary_search_by_key(&ordinal, |r| r.ordinal) {
                Ok(pos) => {
                    let existing = &mut vec[pos];
                    if existing.technology_handle == technology_handle
                        && existing.kind == kind
                        && existing.raw == raw
                        && existing.auxiliary == auxiliary
                        && existing.count == count
                        && existing.source_id == source_id
                        && existing.name_valid == name_valid
                        && (!keep_name || existing.name.as_slice() == name_bytes)
                    {
                        continue;
                    }
                    existing.technology_handle = technology_handle;
                    existing.kind = kind;
                    existing.raw = raw;
                    existing.auxiliary = auxiliary;
                    existing.count = count;
                    existing.source_id = source_id;
                    existing.name_valid = name_valid;
                    if keep_name {
                        if existing.name.as_slice() != name_bytes {
                            existing.name.clear();
                            existing.name.extend_from_slice(name_bytes);
                        }
                    } else if !existing.name.is_empty() {
                        existing.name.clear();
                    }
                }
                Err(pos) => {
                    vec.insert(pos, ModRow { country, index, ordinal, technology_handle, kind, raw, auxiliary, count, source_id, name_valid, name: if keep_name { name_bytes.to_vec() } else { Vec::new() } });
                }
            }
            if index == u32::MAX {
                dirty_shared.insert(country);
            } else {
                dirty_slots.insert((country, index));
            }
            if let Some(&canon) = self.link_slot_of.get(&country) {
                dirty.insert(canon);
            }
        }
        if !dirty_shared.is_empty() {
            let mut sc = self.shared_cache.borrow_mut();
            for &c in &dirty_shared {
                sc.remove(&c);
            }
            self.slot_rate_cache.borrow_mut().retain(|&(c, _), _| !dirty_shared.contains(&c));
        }
        if !dirty_slots.is_empty() {
            let mut rc = self.slot_rate_cache.borrow_mut();
            for key in dirty_slots {
                rc.remove(&key);
            }
        }
    }

    fn slice_hour(&self, slices: &In<'_>, table: u32, owner: u32) -> Option<i32> {
        let key = (u128::from(table) << 32) | u128::from(owner);
        let slot = slices.find(key)?;
        slices.number(self.slice_col, slot).and_then(|v| i32::try_from(v).ok())
    }

    fn remove_country(&mut self, slot: u32) {
        if let Some((keys, _)) = self.emitted.remove(&slot) {
            for (k, _) in keys {
                self.shown.remove(k);
                self.emitted_meta.remove(&k);
            }
        }
        self.last_day_offset.remove(&slot);
    }

    fn rebuild_country(&mut self, slot: u32, holders: &Holders, slices: &In<'_>, hour: i32) {
        let Some(country) = holders.country(slot) else {
            self.remove_country(slot);
            return;
        };
        let holder_ids: Vec<u32> = holders.holding().ids_of_slot(slot).collect();
        let covered_id = holder_ids.iter().copied().find(|&id| self.holder_coverage.contains(&(slot, id)));
        let Some(holder_id) = covered_id else {
            self.remove_country(slot);
            self.emit_country_refusal(slot, &country.key, NO_COVERAGE);
            return;
        };
        let owners: Vec<u32> = self.links_by_slot.get(&slot).into_iter().flat_map(|s| s.iter().copied()).collect();
        let mut mine: Vec<&SlotInput> = Vec::new();
        for &owner in &owners {
            if let Some(indices) = self.inputs_by_owner.get(&owner) {
                for &index in indices {
                    if let Some(row) = self.inputs.get(&(owner, index)) {
                        mine.push(row);
                    }
                }
            }
        }
        mine.sort_by_key(|r| (r.index, r.country));
        let read_hour = match mine.first() {
            Some(first_row) => {
                let Some(first) = self.slice_hour(slices, INPUTS_TABLE, first_row.country) else {
                    self.remove_country(slot);
                    self.emit_country_refusal(slot, &country.key, SLOTS_UNREAD);
                    return;
                };
                if !mine.iter().all(|r| self.slice_hour(slices, INPUTS_TABLE, r.country) == Some(first)) {
                    self.remove_country(slot);
                    self.emit_country_refusal(slot, &country.key, SLOTS_SPLIT_READ);
                    return;
                }
                first
            }
            None => match owners.iter().filter_map(|&raw| self.slice_hour(slices, INPUTS_TABLE, raw)).max() {
                Some(h) => h,
                None => {
                    self.remove_country(slot);
                    self.emit_country_refusal(slot, &country.key, NO_READ);
                    return;
                }
            },
        };
        if read_hour > hour {
            self.remove_country(slot);
            self.emit_country_refusal(slot, &country.key, NO_READ_BY_HOUR);
            return;
        }
        if !valid_inputs(&mine) {
            self.remove_country(slot);
            self.emit_country_refusal(slot, &country.key, SLOTS_INVALID);
            return;
        }
        let mut keys = Vec::with_capacity(mine.len());
        let mut keep_ids = HashSet::with_capacity(mine.len());
        let day_offset = (hour - read_hour).max(0) / 24;
        let mut mod_hours: HashMap<u32, bool> = HashMap::new();
        for input in mine {
            let row_id = RowId::Slot(slot, input.index);
            keep_ids.insert(row_id);
            let mods_match = input.technology_present != 0
                && self.modifiers_complete
                && *mod_hours.entry(input.country).or_insert_with(|| self.slice_hour(slices, MODIFIERS_TABLE, input.country) == Some(read_hour));
            let same_meta = self.emitted_meta.get(&row_id).is_some_and(|(ck, tp, tok, dbi)| {
                *ck == country.key && *tp == input.technology_present && *dbi == input.database_index && (input.technology_present == 0 || tok.as_slice() == input.token.as_slice())
            });
            if same_meta {
                let banked = Fixed::from_i64(input.banked_days_raw, 5).map_or_else(|_| Value::NotRecorded(reason("Saved days overflowed fixed range")), Value::known);
                let read_cell = Cell::Value(Value::known(Fixed::integer(i128::from(read_hour))));
                if input.technology_present == 0 {
                    self.shown.set_cell(row_id, 6, Cell::Value(banked));
                    self.shown.set_cell(row_id, 7, read_cell);
                    keys.push((row_id, None));
                } else {
                    let (progress, days_left, base_rem) = self.slot_dynamic(slot, holder_id, input, read_hour, mods_match, hour);
                    self.shown.set_cell(row_id, 4, Cell::Value(progress));
                    self.shown.set_cell(row_id, 5, Cell::Value(days_left));
                    self.shown.set_cell(row_id, 6, Cell::Value(banked));
                    self.shown.set_cell(row_id, 7, read_cell);
                    keys.push((row_id, base_rem));
                }
            } else {
                let row_key = RowKey::new(format!("{}/s/{}", country.key.as_str(), input.index));
                let (cells, base_rem) = self.slot_cells(slot, holder_id, input, read_hour, mods_match, hour);
                self.shown.set(row_id, row_key, cells);
                self.emitted_meta.insert(row_id, (country.key.clone(), input.technology_present, if input.technology_present != 0 { input.token.clone() } else { Vec::new() }, input.database_index));
                keys.push((row_id, base_rem));
            }
        }
        if let Some((old_keys, _)) = self.emitted.remove(&slot) {
            for (old_id, _) in old_keys {
                if !keep_ids.contains(&old_id) {
                    self.shown.remove(old_id);
                    self.emitted_meta.remove(&old_id);
                }
            }
        }
        self.emitted.insert(slot, (keys, Some(read_hour)));
        self.last_day_offset.insert(slot, day_offset);
    }

    fn emit_country_refusal(&mut self, slot: u32, country_key: &RowKey, why: &str) {
        let mut cells = vec![Cell::Empty; SLOTS.columns.len()];
        cells[1] = Cell::Text(TextValue::NotRecorded(reason(why)));
        self.shown.set(RowId::Country(slot), country_key.clone(), cells);
        self.emitted.insert(slot, (vec![(RowId::Country(slot), None)], None));
    }

    fn slot_dynamic(&self, holder_slot: u32, holder_id: u32, input: &SlotInput, read_hour: i32, mods_match: bool, hour: i32) -> (Value, Value, Option<u32>) {
        let cost = base_cost(input.cost_debug, input.cost_raw, input.cost_scale_raw);
        let progress = match cost.and_then(|c| progress_percent(input.progress_raw, c)) {
            Some(pct) => Value::known(pct),
            None => Value::NotRecorded(reason(PROGRESS_NOT_RECORDED)),
        };
        let mods_rate = if mods_match {
            let cached = self
                .slot_rate_cache
                .borrow()
                .get(&(input.country, input.index))
                .copied()
                .filter(|&(th, _)| th == input.technology_handle);
            let summary = match cached {
                Some((_, s)) => s,
                None => {
                    let shared = {
                        let mut cache = self.shared_cache.borrow_mut();
                        cache
                            .entry(input.country)
                            .or_insert_with(|| {
                                let shared = self.modifiers.get(&(input.country, u32::MAX)).map_or(&[][..], Vec::as_slice);
                                shared_summary(shared)
                            })
                            .clone()
                    };
                    let s = shared.as_ref().and_then(|shared| {
                        let slot_mods = self.modifiers.get(&(input.country, input.index)).map_or(&[][..], Vec::as_slice);
                        modifiers_summary(input, shared, slot_mods)
                    });
                    self.slot_rate_cache.borrow_mut().insert((input.country, input.index), (input.technology_handle, s));
                    s
                }
            };
            summary.and_then(|s| modifier_rate(&s, input.ahead_reduction_raw, read_hour))
        } else {
            None
        };
        let fresh_rate = self
            .active_assignments
            .get(&(holder_slot, holder_id, input.index))
            .filter(|a| input.database_index == Some(a.database_index) && a.token == input.token && a.started_after_hour.is_some() && read_hour - a.first_observed_hour < 24)
            .map(|_| i128::from(input.research_speed_raw));
        let base_rem = cost.and_then(|c| mods_rate.or(fresh_rate).and_then(|r| remaining_days(input.progress_raw, c, r)));
        let days_left = match base_rem {
            Some(rem) => Value::known(Fixed::integer(i128::from(days_left_at(rem, read_hour, hour)))),
            None => Value::NotRecorded(reason(DAYS_LEFT_NOT_RECORDED)),
        };
        (progress, days_left, base_rem)
    }

    fn slot_cells(&self, holder_slot: u32, holder_id: u32, input: &SlotInput, read_hour: i32, mods_match: bool, hour: i32) -> (Vec<Cell>, Option<u32>) {
        let banked = Fixed::from_i64(input.banked_days_raw, 5).map_or_else(|_| Value::NotRecorded(reason("Saved days overflowed fixed range")), Value::known);
        let slot_cell = Cell::Value(Value::known(Fixed::integer(i128::from(input.index))));
        let read_cell = Cell::Value(Value::known(Fixed::integer(i128::from(read_hour))));
        if input.technology_present == 0 {
            return (
                vec![
                    slot_cell,
                    Cell::Text(known_text(STATUS_IDLE)),
                    Cell::Text(known_text(STATUS_IDLE)),
                    Cell::Empty,
                    Cell::Value(Value::NotApplicable(reason(IDLE_NOT_APPLICABLE))),
                    Cell::Value(Value::NotApplicable(reason(IDLE_NOT_APPLICABLE))),
                    Cell::Value(banked),
                    read_cell,
                    Cell::Empty,
                    Cell::Empty,
                    Cell::Empty,
                ],
                None,
            );
        }
        let token = std::str::from_utf8(&input.token).unwrap_or("");
        let db_idx = input.database_index.and_then(|v| (v > 0).then_some(v as u32));
        let tech = {
            let mut cache = self.tech_cache.borrow_mut();
            if let Some(cached) = cache.get(token).and_then(|m| m.get(&db_idx)) {
                cached.clone()
            } else {
                let resolved = resolve_technology(&self.names, &self.definitions, &self.folder_order, token, db_idx);
                cache.entry(token.to_owned()).or_default().insert(db_idx, resolved.clone());
                resolved
            }
        };
        let (progress, days_left, base_rem) = self.slot_dynamic(holder_slot, holder_id, input, read_hour, mods_match, hour);
        (
            vec![
                slot_cell,
                Cell::Text(known_text(STATUS_RESEARCHING)),
                Cell::Text(tech.name),
                tech.art,
                Cell::Value(progress),
                Cell::Value(days_left),
                Cell::Value(banked),
                read_cell,
                Cell::Text(known_text(token)),
                tech.folder_key,
                tech.folder_name,
            ],
            base_rem,
        )
    }
}

impl Fold for Slots {
    fn hour(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let links = at.input(2);
        let coverage = at.input(3);
        let slices = at.input(4);
        let inputs = at.input(5);
        let assignments = at.input(6);
        let modifiers = at.input(7);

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
        let mut rebuild_all = listing || holders.whole() || holders.renamed() || links.whole || coverage.whole || slices.whole || inputs.whole;

        self.update_links(&links, listing, &mut dirty);
        self.update_coverage(&coverage, listing, &mut dirty);
        self.update_inputs(&inputs, listing, &mut dirty);
        self.update_assignments(&assignments, listing, &mut dirty, &mut rebuild_all);
        self.update_modifiers(&modifiers, listing, &mut dirty, &mut rebuild_all);

        if !rebuild_all && !slices.quiet() {
            for &(_, key) in slices.deleted() {
                let table_id = (key >> 32) as u32;
                let owner = key as u32;
                if (table_id == INPUTS_TABLE || table_id == MODIFIERS_TABLE)
                    && let Some(&canon) = self.link_slot_of.get(&owner)
                {
                    dirty.insert(canon);
                }
            }
            for (_, key) in slices.touched() {
                let table_id = (key >> 32) as u32;
                let owner = key as u32;
                if (table_id == INPUTS_TABLE || table_id == MODIFIERS_TABLE)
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
                self.rebuild_country(slot, holders, &slices, at.hour);
            }
        } else {
            let expired: Vec<(u32, i32, i32)> = self
                .emitted
                .iter()
                .filter(|&(slot, _)| !dirty.contains(slot))
                .filter_map(|(&slot, (_, read_hour))| {
                    let read = (*read_hour)?;
                    let offset = (at.hour - read).max(0) / 24;
                    (self.last_day_offset.get(&slot).copied() != Some(offset)).then_some((slot, read, offset))
                })
                .collect();
            for (slot, read, offset) in expired {
                if let Some((rows, _)) = self.emitted.get(&slot) {
                    for &(row_id, base_rem) in rows {
                        if let Some(rem) = base_rem {
                            self.shown.set_cell(row_id, 5, Cell::Value(Value::known(Fixed::integer(i128::from(days_left_at(rem, read, at.hour))))));
                        }
                    }
                }
                self.last_day_offset.insert(slot, offset);
            }
            for slot in dirty {
                self.rebuild_country(slot, holders, &slices, at.hour);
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

    fn settle(&mut self) -> bool {

        self.shown.settle()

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
        CountryLinkRow, Recorded, ResearchAssignmentRow, ResearchCoverageRow, ResearchInputRow, ResearchModifierRow, SliceReadRow, TableId, TagNameRow,
    };
    use timeline::Span;

    use super::*;

    struct TestDefs {
        sprites: Vec<&'static str>,
    }

    impl DefinitionSource for TestDefs {
        fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
        fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
        fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
        fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
        fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
        fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
        fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
        fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }
        fn sprite(&self, name: &str) -> Result<Option<Sprite>, String> {
            Ok(self.sprites.contains(&name).then(|| Sprite { texture: Some("gfx/syn.png".to_owned()), frames: 1 }))
        }
        fn research_folders(&self) -> Result<Vec<ResearchFolder>, String> {
            Ok(vec![
                ResearchFolder { key: "zz_optics_folder".to_owned(), available: Some(true) },
                ResearchFolder { key: "zz_chassis_folder".to_owned(), available: Some(true) },
            ])
        }
        fn technology_details(&self, token: &str, _database_index: Option<u32>) -> Result<Option<TechnologyDetails>, String> {
            match token {
                "zz_optic_relay" => Ok(Some(TechnologyDetails {
                    name_key: Ok("zz_optic_relay_eq".to_owned()),
                    folder: Ok(Some("zz_optics_folder".to_owned())),
                    icon: Ok(Some("GFX_zz_optic_relay_medium".to_owned())),
                })),
                "zz_coil_unnamed" => Ok(Some(TechnologyDetails { name_key: Err("The technology names no localisation key".to_owned()), folder: Ok(None), icon: Ok(None) })),
                "zz_refused" => Err("The technology table was refused".to_owned()),
                _ => Ok(None),
            }
        }
        fn digest(&self, hash: &mut Hasher) {
            hash.update(b"syn-research-defs");
        }
    }

    pub(crate) fn slots_campaign() -> Campaign {
        let mut names = Names::default();
        names.insert("zz_optic_relay_eq", "Optic Relay Mk I");
        names.insert("zz_optics_folder", "Optics");
        names.insert("zz_chassis_folder", "Chassis");
        let defs = Definitions::with_source(Arc::new(TestDefs { sprites: vec!["GFX_zz_optic_relay_medium"] }));
        let rec = recording(50, |s, h| {
            snapshot(
                s,
                TableId::TagNames,
                &[TagNameRow { number: 1, tag: b"KQA".to_vec() }, TagNameRow { number: 2, tag: b"KQB".to_vec() }],
            );
            snapshot(s, TableId::TagHolders, &[holder("KQA", 1, 0, 100), holder("KQB", 2, 1, 101)]);
            snapshot(
                s,
                TableId::CountryLinks,
                &[CountryLinkRow { id: 100, canonical_slot: 0 }, CountryLinkRow { id: 101, canonical_slot: 1 }],
            );
            if h == 49 {
                return;
            }
            snapshot(
                s,
                TableId::ResearchCoverage,
                &[
                    ResearchCoverageRow { holder_slot: 0, holder_id: 100, member: ResearchCoverageRow::HOLDER, since: 0 },
                    ResearchCoverageRow { holder_slot: 0, holder_id: 100, member: 0, since: 0 },
                    ResearchCoverageRow { holder_slot: 0, holder_id: 100, member: 1, since: 0 },
                ],
            );
            snapshot(
                s,
                TableId::SliceReads,
                &[
                    SliceReadRow { table: INPUTS_TABLE, owner: 100, sample_hour: 0 },
                    SliceReadRow { table: MODIFIERS_TABLE, owner: 100, sample_hour: 0 },
                ],
            );
            snapshot(
                s,
                TableId::ResearchInputs,
                &[
                    ResearchInputRow {
                        country: 100,
                        index: 0,
                        technology_handle: 22,
                        database_index: Recorded::Value(22),
                        technology_present: 1,
                        token: b"zz_optic_relay".to_vec(),
                        progress_raw: 40_000,
                        cost_raw: 100_000,
                        cost_scale_raw: 100_000,
                        research_speed_raw: 100_000,
                        banked_days_raw: 0,
                        ..Default::default()
                    },
                    ResearchInputRow {
                        country: 100,
                        index: 1,
                        technology_present: 0,
                        banked_days_raw: 1_250_000,
                        ..Default::default()
                    },
                ],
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
            let slot_mods = [
                (M::TECHNOLOGY, 22),
                (M::YEAR, -4999),
                (M::CATEGORY_SPEED, -10_000),
                (M::DESIGN_TEAM, 5_000),
                (M::EXPERIENCE, 0),
                (M::LICENSE, 0),
                (M::SCIENTIST, 0),
            ];
            let shared_mods = [
                (M::COUNTRY_SPEED, 25_000),
                (M::AHEAD_FACTOR, 200_000),
                (M::MINIMUM_SPEED, 10_000),
                (M::SHARING_MAXIMUM, 50_000),
                (M::SHARING_MULTIPLIER, 100_000),
            ];
            let mut mods: Vec<ResearchModifierRow> = slot_mods
                .into_iter()
                .enumerate()
                .map(|(ordinal, (kind, raw))| ResearchModifierRow {
                    country: 100,
                    index: 0,
                    technology_handle: 22,
                    ordinal: ordinal as u32,
                    kind,
                    raw,
                    ..Default::default()
                })
                .collect();
            mods.extend(shared_mods.into_iter().enumerate().map(|(ordinal, (kind, raw))| ResearchModifierRow {
                country: 100,
                index: u32::MAX,
                ordinal: ordinal as u32,
                kind,
                raw,
                ..Default::default()
            }));
            for (at, source_id) in [0u32, 4u32].into_iter().enumerate() {
                mods.push(ResearchModifierRow {
                    country: 100,
                    index: u32::MAX,
                    ordinal: 5 + at as u32,
                    kind: M::MODIFIER_METADATA,
                    source_id,
                    ..Default::default()
                });
            }
            snapshot(s, TableId::ResearchModifiers, &mods);
        });
        Campaign {
            facts: Facts { names: Arc::new(names), definitions: Arc::new(defs), ..Facts::default() },
            recording: rec,
            stretches: vec![(0, 0, 49)],
            span: Span::new(0, 49).unwrap(),
            witnessed: BTreeMap::new(),
        }
    }

    #[test]
    fn a_technology_the_names_cannot_name_shows_its_token_saying_why() {
        let defs = Definitions::with_source(Arc::new(TestDefs { sprites: Vec::new() }));
        let no_localisation = Names::default();
        let name = |token: &str| resolve_technology(&no_localisation, &defs, &HashMap::new(), token, None).name;
        assert_eq!(name("zz_optic_relay"), TextValue::Known(Text::new("zz_optic_relay_eq").unwrap()), "a recording holding no localisation shows the name key");
        assert!(matches!(name("zz_coil_unnamed"), TextValue::Partial { text, reason, .. } if text.as_str() == "zz_coil_unnamed" && reason.as_str().contains("names no localisation key")), "{:?}", name("zz_coil_unnamed"));
        assert!(matches!(name("zz_refused"), TextValue::Partial { text, reason, .. } if text.as_str() == "zz_refused" && reason.as_str().contains("refused")), "{:?}", name("zz_refused"));
    }

    #[test]
    fn research_slots_computes_progress_days_left_countdown_idle_banked_and_refusals() {
        let campaign = slots_campaign();
        let start = campaign.span.first();
        let states = dataset_fixtures::states(&campaign, dataset::Registration::Chain(&DATASET), &SLOTS.instance(SLOTS.defaults()));

        let s0 = &states[&start];
        assert!(s0.missing.is_none());
        let row0 = s0.table.position(&RowKey::from("KQA#0/s/0")).expect("slot 0");
        let col = |name: &str| s0.table.column(name).unwrap();
        assert_eq!(s0.table.cell(row0, col(COL_NAME)).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Optic Relay Mk I"));
        assert_eq!(s0.table.cell(row0, col(COL_FOLDER_KEY)).text().and_then(TextValue::text).map(|t| t.as_str()), Some("zz_optics_folder"));
        assert_eq!(s0.table.cell(row0, col(COL_FOLDER_NAME)).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Optics"));
        assert!(matches!(s0.table.cell(row0, col(COL_ART)), Cell::Art(a) if a.handle.contains("GFX_zz_optic_relay_medium")));
        assert_eq!(s0.table.cell(row0, col(COL_PROGRESS)).value().and_then(Value::measured), Fixed::from_i64(40_000, 3).ok());
        assert_eq!(s0.table.cell(row0, col(COL_DAYS_LEFT)).value().and_then(Value::measured), Some(Fixed::integer(2)));

        let s24 = &states[&(start + 24)];
        let row0_24 = s24.table.position(&RowKey::from("KQA#0/s/0")).expect("slot 0 day 1");
        assert_eq!(s24.table.cell(row0_24, col(COL_DAYS_LEFT)).value().and_then(Value::measured), Some(Fixed::integer(1)));

        let row1 = s0.table.position(&RowKey::from("KQA#0/s/1")).expect("idle slot 1");
        assert_eq!(s0.table.cell(row1, col(COL_STATUS)).text().and_then(TextValue::text).map(|t| t.as_str()), Some(STATUS_IDLE));
        assert_eq!(s0.table.cell(row1, col(COL_BANKED_DAYS)).value().and_then(Value::measured), Fixed::from_i64(1_250_000, 5).ok());

        let kqb = s0.table.position(&RowKey::from("KQB#1")).expect("uncovered KQB refusal row");
        assert!(matches!(s0.table.cell(kqb, col(COL_STATUS)), Cell::Text(TextValue::NotRecorded(r)) if r.as_str() == NO_COVERAGE));

        let refused = &states[&(start + 49)];
        assert!(refused.missing.as_deref().is_some_and(|m| m.contains("Research coverage")));

        let summary = ModSummary { total_bonus_raw: 20_000, year: 1938, ahead_factor_raw: 200_000, minimum_speed_raw: 10_000 };
        let epoch_hour = 43_800_000 + 1937 * 8760;
        assert_eq!(modifier_rate(&summary, 0, epoch_hour), Some(40_000));
        assert_eq!(modifier_rate(&summary, 0, epoch_hour + 23), Some(40_000));
        assert!(modifier_rate(&summary, 0, epoch_hour + 24).unwrap() > 40_000);
    }
}
