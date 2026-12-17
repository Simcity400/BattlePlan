use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use replay_data::rows::TableId;
use widget_data::model::{Cell, Column};
use widget_data::missing::BLANK_VALUE;
use widget_data::{Format, NumberFormat, Reason};

use crate::descriptor::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, Shape, TAG};
use crate::definitions::{Definitions, FactoryBuilding};
use crate::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, Input, Seed, Stored};
use crate::rows::{Population, count, reason};
use crate::state::{Shown, State};
use crate::Names;

pub const FACTORY_GROUPS: [&str; 3] = ["military", "naval", "civilian"];
pub const FACTORY_MODES: [&str; 2] = ["built", "available"];
pub const FACTORY_FLOWS: [&str; 4] = ["from-subjects", "from-others", "to-overlord", "to-others"];
pub const CIVILIAN_USES: [&str; 5] = ["consumer-goods", "contracts", "projects", "licence-imports", "trade-imports"];
pub const OWN_BUILT: &str = "own-built";
pub const PART_BUILT: u32 = 0;
pub const PART_AVAILABLE: u32 = 1;

pub const FACTORY_TYPES: [(&str, &[usize]); 7] = [
    ("military", &[0]),
    ("naval", &[1]),
    ("civilian", &[2]),
    ("military+naval", &[0, 1]),
    ("military+civilian", &[0, 2]),
    ("naval+civilian", &[1, 2]),
    ("all", &[0, 1, 2]),
];

const MODES: usize = FACTORY_MODES.len();
const GROUPS: usize = FACTORY_GROUPS.len();
const GROUP_FIGURES: usize = MODES + 1;
const DAMAGED: usize = MODES;
const ALL_AT: usize = GROUPS * GROUP_FIGURES;
const PAIRS_AT: usize = ALL_AT + MODES;
const INTACT_AT: usize = PAIRS_AT + GROUPS * MODES;
const HURT_AT: usize = INTACT_AT + GROUPS;
const RECEIVED_AT: usize = HURT_AT + 2 * (FACTORY_TYPES.len() - GROUPS);
const OWN_AT: usize = RECEIVED_AT + FACTORY_TYPES.len();
const FLOWS_AT: usize = OWN_AT + GROUPS;
const USES_AT: usize = FLOWS_AT + GROUPS * FACTORY_FLOWS.len();
const OWN_BUILT_AT: usize = USES_AT + CIVILIAN_USES.len();
const COUNTS: usize = OWN_BUILT_AT + GROUPS;
const FIGURES: usize = 4;
const SERIES: usize = MODES * FACTORY_TYPES.len() + GROUPS * (2 + FACTORY_FLOWS.len()) + CIVILIAN_USES.len();

const fn series_id(count: usize) -> u32 {
    (FIGURES + count) as u32
}

pub const fn built_part(group: usize) -> u32 {
    series_id(count_at(group, PART_BUILT as usize))
}

pub const fn available_part(group: usize) -> u32 {
    series_id(count_at(group, PART_AVAILABLE as usize))
}

pub const fn damaged_part(group: usize) -> u32 {
    series_id(group * GROUP_FIGURES + DAMAGED)
}

pub const fn own_built_part(group: usize) -> u32 {
    series_id(OWN_BUILT_AT + group)
}

pub const fn flow_part(group: usize, flow: usize) -> u32 {
    series_id(FLOWS_AT + group * FACTORY_FLOWS.len() + flow)
}

pub const fn use_part(used: usize) -> u32 {
    series_id(USES_AT + used)
}

const fn hurt_at(types: usize) -> (usize, usize) {
    match types {
        0..=2 => (types * GROUP_FIGURES + DAMAGED, INTACT_AT + types),
        6 => (HURT_AT, HURT_AT + 1),
        _ => (HURT_AT + 2 * (types - 2), HURT_AT + 2 * (types - 2) + 1),
    }
}

const fn count_at(types: usize, mode: usize) -> usize {
    match types {
        0..=2 => types * GROUP_FIGURES + mode,
        3..=5 => PAIRS_AT + (types - 3) * MODES + mode,
        _ => ALL_AT + mode,
    }
}

const fn series_part_of(types: usize, mode: usize) -> u32 {
    series_id(count_at(types, mode))
}

pub fn series_part(types: &str, part: u32) -> Option<u32> {
    let at = FACTORY_TYPES.iter().position(|(key, _)| *key == types)?;
    let mode = usize::try_from(part).ok().filter(|&mode| mode < MODES)?;
    Some(series_part_of(at, mode))
}

const SERIES_PARTS: [(u32, usize); SERIES] = {
    let mut out = [(0, 0); SERIES];
    let mut at = 0;
    let mut types = 0;
    while types < FACTORY_TYPES.len() {
        let mut mode = 0;
        while mode < MODES {
            out[at] = (series_part_of(types, mode), count_at(types, mode));
            at += 1;
            mode += 1;
        }
        types += 1;
    }
    let mut group = 0;
    while group < GROUPS {
        let own = [group * GROUP_FIGURES + DAMAGED, OWN_BUILT_AT + group];
        let mut k = 0;
        while k < own.len() {
            out[at] = (series_id(own[k]), own[k]);
            at += 1;
            k += 1;
        }
        let mut flow = 0;
        while flow < FACTORY_FLOWS.len() {
            let count = FLOWS_AT + group * FACTORY_FLOWS.len() + flow;
            out[at] = (series_id(count), count);
            at += 1;
            flow += 1;
        }
        group += 1;
    }
    let mut used = 0;
    while used < CIVILIAN_USES.len() {
        out[at] = (series_id(USES_AT + used), USES_AT + used);
        at += 1;
        used += 1;
    }
    out
};

const fn part_key(slot: u32, part: u32) -> u64 {
    ((slot as u64) << 32) | part as u64
}

macro_rules! factory_columns {
    ($($group:literal),*; $($pair:literal),*) => {
        &[
            NAME,
            PAINT,
            ART,
            TAG,
            $(
                ColumnSpec::new(concat!($group, ".built"), CellKind::Value, "Factories of the group built, damaged ones included").label(BLANK_VALUE).unit("Factories"),
                ColumnSpec::new(concat!($group, ".available"), CellKind::Value, "Factories of the group left after damage, factories given away and, for civilian, consumer goods, trade, projects, licences and contracts").label("Available").unit("Factories"),
                ColumnSpec::new(concat!($group, ".damaged"), CellKind::Value, "Factories of the group damaged").label("Damaged").unit("Factories"),
            )*
            ColumnSpec::new("all.built", CellKind::Value, "Factories of every group built").label("Factories").unit("Factories"),
            ColumnSpec::new("all.available", CellKind::Value, "Factories of every group available").label("Factories").unit("Factories"),
            $(
                ColumnSpec::new(concat!($pair, ".built"), CellKind::Value, "Factories of the two groups built").label("Factories").unit("Factories"),
                ColumnSpec::new(concat!($pair, ".available"), CellKind::Value, "Factories of the two groups available").label("Factories").unit("Factories"),
            )*
            $(
                ColumnSpec::new(concat!($group, ".intact"), CellKind::Value, "Factories of the group built and not damaged: built less damaged").label(BLANK_VALUE).unit("Factories"),
            )*
            ColumnSpec::new("all.damaged", CellKind::Value, "Factories of every group damaged").label("Damaged").unit("Factories"),
            ColumnSpec::new("all.intact", CellKind::Value, "Factories of every group built and not damaged").label("Undamaged").unit("Factories"),
            $(
                ColumnSpec::new(concat!($pair, ".damaged"), CellKind::Value, "Factories of the two groups damaged").label("Damaged").unit("Factories"),
                ColumnSpec::new(concat!($pair, ".intact"), CellKind::Value, "Factories of the two groups built and not damaged").label("Undamaged").unit("Factories"),
            )*
            $(
                ColumnSpec::new(concat!($group, ".received"), CellKind::Value, "Factories of the group received from subjects and from other countries, counted in its available and top bar counts").label("Received").unit("Factories"),
            )*
            $(
                ColumnSpec::new(concat!($pair, ".received"), CellKind::Value, "Factories of the two groups received from subjects and from other countries").label("Received").unit("Factories"),
            )*
            ColumnSpec::new("all.received", CellKind::Value, "Factories of every group received from subjects and from other countries").label("Received").unit("Factories"),
            $(
                ColumnSpec::new(concat!($group, ".own-available"), CellKind::Value, "The group's available factories less those it received: its part of the available count beside the Received part").label(BLANK_VALUE).unit("Factories"),
            )*
            $(
                ColumnSpec::new(concat!($group, ".from-subjects"), CellKind::Value, "Factories of the group received from subjects, counted in its built count").label("From Subjects").unit("Factories"),
                ColumnSpec::new(concat!($group, ".from-others"), CellKind::Value, "Factories of the group received from other countries, counted in its built count").label("From Other Countries").unit("Factories"),
                ColumnSpec::new(concat!($group, ".to-overlord"), CellKind::Value, "Factories of the group given to the overlord").label("To Overlord").unit("Factories"),
                ColumnSpec::new(concat!($group, ".to-others"), CellKind::Value, "Factories of the group given to other countries").label("To Other Countries").unit("Factories"),
            )*
            ColumnSpec::new("civilian.consumer-goods", CellKind::Value, "Civilian factories held for consumer goods").label("Consumer Goods").unit("Factories"),
            ColumnSpec::new("civilian.contracts", CellKind::Value, "Civilian factories paying market contracts").label("Market Contracts").unit("Factories"),
            ColumnSpec::new("civilian.projects", CellKind::Value, "Civilian factories held by national projects").label("National Projects").unit("Factories"),
            ColumnSpec::new("civilian.licence-imports", CellKind::Value, "Civilian factories paying for licences").label("Licence Imports").unit("Factories"),
            ColumnSpec::new("civilian.trade-imports", CellKind::Value, "Civilian factories paying for imported resources").label("Trade Imports").unit("Factories"),
            $(
                ColumnSpec::new(concat!($group, ".own-built"), CellKind::Value, "Factories of the group built less those received from subjects and from other countries").label("Own").unit("Factories"),
            )*
        ]
    };
}

pub static FACTORIES: Descriptor = Descriptor {
    name: "world.factories",
    version: 3,
    title: "Factories by country",
    shape: Shape::Table,
    key: "The holder's tag and recorded slot (TAG#slot); one row for every slot holding a tag that the recording holds factory counts for at the hour; the companion series keys a count by (slot << 32) | part, where the part is the count's column index: the built and available counts of every set of factory types, and each group's damaged, own, received and given factories and the civilian uses",
    columns: factory_columns!("military", "naval", "civilian"; "military+naval", "military+civilian", "naval+civilian"),
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "A count the recording does not hold is not recorded; a total over groups is not recorded when any group is not",
};

const FIELDS: [&str; 23] = [
    "military_total_raw", "military_damaged_raw", "military_to_overlord", "military_to_others",
    "naval_total_raw", "naval_damaged_raw", "naval_to_overlord", "naval_to_others",
    "civilian_total_raw", "civilian_damaged_raw", "civilian_to_overlord", "civilian_to_others",
    "consumer_goods", "contract_payments", "special_projects", "license_imports", "trade_imports",
    "military_from_subjects", "military_from_others", "naval_from_subjects", "naval_from_others", "civilian_from_subjects", "civilian_from_others",
];
const GROUP_FIELDS: usize = 4;
const USE_FIELDS: usize = GROUPS * GROUP_FIELDS;
const RECEIVED_FIELDS: usize = USE_FIELDS + CIVILIAN_USES.len();

pub static DATASET: Dataset = Dataset {
    descriptor: &FACTORIES,
    inputs: &[HOLDER_TABLES[0], HOLDER_TABLES[1], Input { table: TableId::CountryFactories, columns: &FIELDS, keyed: false }],
    stored: Stored::Chain,
    seed: Seed::Hour,
    series: true,
    open: |_, facts| fold::lent(Factories::new(labelled(&facts.names, &facts.definitions)), facts, DATASET.inputs),
};

const NOT_WHOLE: &str = "A factory count does not fit a whole number the game shows";
const UNPLACED_WHY: &str = "Some factory readings could not be placed on a country because who holds a tag is not known at this hour";

const NOT_READ: &str = "A count this figure is made from was not recorded at this hour";

pub(crate) use game_model::factories::Unknown as Missing;

fn missing_reason(missing: Missing) -> &'static str {
    match missing {
        Missing::NotRecorded => NOT_READ,
        Missing::NotWhole => NOT_WHOLE,
    }
}

pub(crate) type Reading = [Option<i64>; 23];
pub(crate) type Counts = [Result<i64, Missing>; COUNTS];

fn sum(values: impl IntoIterator<Item = Result<i64, Missing>>) -> Result<i64, Missing> {
    values.into_iter().try_fold(0i64, |sum, value| sum.checked_add(value?).ok_or(Missing::NotWhole))
}

fn group_count(reading: &Reading, group: usize, mode: usize) -> Result<i64, Missing> {
    use game_model::factories as rule;
    let [total_raw, damaged_raw, to_overlord, to_others] = [0, 1, 2, 3].map(|i| reading[group * GROUP_FIELDS + i]);
    let counts = rule::Group { total_raw, damaged_raw, to_overlord, to_others };
    match mode {
        0 => rule::built(counts),
        1 if group == 2 => rule::civilian_available(counts, std::array::from_fn(|i| reading[USE_FIELDS + i])),
        1 => rule::kept(counts),
        _ => rule::damaged(counts),
    }
}

pub(crate) fn counts(reading: &Reading) -> Counts {
    let mut out = [Err(Missing::NotRecorded); COUNTS];
    for group in 0..3 {
        for mode in 0..GROUP_FIGURES {
            out[group * GROUP_FIGURES + mode] = group_count(reading, group, mode);
        }
    }
    for (types, (_, groups)) in FACTORY_TYPES.iter().enumerate().skip(3) {
        for mode in 0..MODES {
            out[count_at(types, mode)] = sum(groups.iter().map(|&group| group_count(reading, group, mode)));
        }
        out[hurt_at(types).0] = sum(groups.iter().map(|&group| group_count(reading, group, DAMAGED)));
    }
    for types in 0..FACTORY_TYPES.len() {
        let (hurt, intact) = hurt_at(types);
        out[intact] = match (out[count_at(types, 0)], out[hurt]) {
            (Ok(built), Ok(damaged)) => built.checked_sub(damaged).ok_or(Missing::NotWhole),
            (Err(missing), _) | (_, Err(missing)) => Err(missing),
        };
    }
    let received = |group: usize| sum([0, 1].map(|at| reading[RECEIVED_FIELDS + group * 2 + at].ok_or(Missing::NotRecorded)));
    for (types, (_, groups)) in FACTORY_TYPES.iter().enumerate() {
        out[RECEIVED_AT + types] = sum(groups.iter().map(|&group| received(group)));
    }
    let read = |field: usize| reading[field].ok_or(Missing::NotRecorded);
    for group in 0..GROUPS {
        out[OWN_AT + group] = match (out[group * GROUP_FIGURES + PART_AVAILABLE as usize], received(group)) {
            (Ok(count), Ok(received)) => count.checked_sub(received).ok_or(Missing::NotWhole),
            (Err(missing), _) | (_, Err(missing)) => Err(missing),
        };
        let flows = [RECEIVED_FIELDS + group * 2, RECEIVED_FIELDS + group * 2 + 1, group * GROUP_FIELDS + 2, group * GROUP_FIELDS + 3];
        for (at, field) in flows.into_iter().enumerate() {
            out[FLOWS_AT + group * FACTORY_FLOWS.len() + at] = read(field);
        }
    }
    for at in 0..CIVILIAN_USES.len() {
        out[USES_AT + at] = read(USE_FIELDS + at);
    }
    for group in 0..GROUPS {
        out[OWN_BUILT_AT + group] = match (out[group * GROUP_FIGURES], received(group)) {
            (Ok(built), Ok(received)) => built.checked_sub(received).ok_or(Missing::NotWhole),
            (Err(missing), _) | (_, Err(missing)) => Err(missing),
        };
    }
    out
}

pub fn columns(descriptor: &Descriptor) -> Vec<Column> {
    descriptor
        .columns
        .iter()
        .filter(|c| !c.family)
        .map(|c| match c.kind {
            CellKind::Value if c.decimals > 0 => Column::new(c.key, c.label).format(Format::Number(NumberFormat::new(2))),
            CellKind::Value => Column::new(c.key, c.label).format(Format::Integer),
            _ => Column::new(c.key, c.label),
        })
        .collect()
}

fn group_label(buildings: &[FactoryBuilding], counts: fn(&FactoryBuilding) -> bool, names: &Names) -> Arc<str> {
    let named: Vec<String> = buildings
        .iter()
        .filter(|building| counts(building))
        .map(|building| match names.text(&building.name_key).text() {
            Some(name) => name.as_str().to_owned(),
            None => names.label(&building.name_key),
        })
        .collect();
    if named.is_empty() { Arc::from(BLANK_VALUE) } else { Arc::from(named.join(" \u{b7} ")) }
}

fn labelled(names: &Names, definitions: &Definitions) -> Vec<Column> {
    let groups: [fn(&FactoryBuilding) -> bool; 3] = [|b| b.military_production, |b| b.naval_production, |b| b.general_production];
    let labels: [Arc<str>; 3] = match definitions.factory_buildings() {
        Ok(buildings) => groups.map(|counts| group_label(&buildings, counts, names)),
        Err(_) => std::array::from_fn(|_| Arc::from(BLANK_VALUE)),
    };
    let mut columns = columns(&FACTORIES);
    for column in &mut columns {
        if let Some((at, mode)) = FACTORY_GROUPS.iter().enumerate().find_map(|(at, group)| column.key.strip_prefix(group).filter(|mode| mode.starts_with('.')).map(|mode| (at, mode))) {
            column.label = match mode {
                ".damaged" if *labels[at] != *BLANK_VALUE => Arc::from(format!("Damaged {}", labels[at])),
                ".received" => Arc::clone(&column.label),
                own if FACTORY_FLOWS.iter().chain(&CIVILIAN_USES).chain(&[OWN_BUILT]).any(|part| own.strip_prefix('.') == Some(part)) => Arc::clone(&column.label),
                _ => Arc::clone(&labels[at]),
            };
        }
    }
    columns
}

pub struct Factories {
    columns: Vec<Column>,
    shown: Shown<u32>,
    readings: HashMap<u32, Counts>,
    fields: [usize; 23],
    refused: bool,
    unplaced: Option<(u32, Option<Reason>)>,
    seen: u64,
    series: crate::stream_out::SeriesOut,
}

pub const ABSENT: &str = "Factories were not recorded for this country at this hour";

const EVERY: u64 = (1 << COUNTS) - 1;

fn moved(old: &Counts, new: &Counts) -> u64 {
    (0..COUNTS).filter(|&at| old[at] != new[at]).fold(0, |mask, at| mask | (1 << at))
}

fn series_reading(value: Result<i64, Missing>) -> crate::stream::Reading {
    match value {
        Ok(value) => crate::stream::Reading::Value(value),
        Err(missing) => crate::stream::Reading::Missing(Arc::from(missing_reason(missing))),
    }
}

impl Factories {
    fn new(columns: Vec<Column>) -> Self {
        Self {
            shown: Shown::compact(columns.clone()),
            columns,
            readings: HashMap::new(),
            fields: FIELDS.map(|f| fold::column(TableId::CountryFactories, f)),
            refused: false,
            unplaced: None,
            seen: u64::MAX,
            series: crate::stream_out::SeriesOut::new(ABSENT),
        }
    }

    fn series_slot(&mut self, slot: u32, holders: &Holders) {
        let counts = self.shown.has(slot).then(|| holders.holding().ids_of_slot(slot).find_map(|id| self.readings.get(&id).copied())).flatten();
        match counts {
            Some(counts) => {
                for (part, at) in SERIES_PARTS {
                    self.series.set(part_key(slot, part), series_reading(counts[at]));
                }
            }
            None => {
                for (part, _) in SERIES_PARTS {
                    self.series.gone(part_key(slot, part));
                }
            }
        }
    }

    fn series_hour(&mut self, holders: &Holders, all: bool, touched: &[u32]) {
        if self.series.lit() || all {
            let shown: BTreeSet<u32> = self.shown.ids().chain(touched.iter().copied()).filter(|&slot| self.shown.has(slot)).collect();
            let held: Vec<u64> = self.series.keys().filter(|key| !shown.contains(&((*key >> 32) as u32))).collect();
            for key in held {
                self.series.gone(key);
            }
            for slot in shown {
                self.series_slot(slot, holders);
            }
            return;
        }
        for &slot in touched {
            self.series_slot(slot, holders);
        }
    }

    fn unplaced(&self, holders: &Holders) -> (u32, Option<Reason>) {
        let holding = holders.holding();
        fold::visit(self.readings.len());
        let mut count = 0i64;
        let mut seen: BTreeSet<u32> = BTreeSet::new();
        for &id in self.readings.keys() {
            let mut slots = holding.slots_of_id(id).filter(|&s| holding.held(s)).peekable();
            if slots.peek().is_none() {
                count += 1;
            }
            seen.extend(slots);
        }
        for slot in seen {
            count += i64::try_from(holding.ids_of_slot(slot).filter(|id| self.readings.contains_key(id)).count().saturating_sub(1)).unwrap_or(0);
        }
        (u32::try_from(count).unwrap_or(u32::MAX), holding.unresolved().map(|_| reason(UNPLACED_WHY)))
    }

    fn row(&mut self, slot: u32, whole: bool, holders: &Holders, figures: &HashMap<u32, u64>, reselected: &BTreeSet<u32>) {
        let reading = holders.holding().ids_of_slot(slot).find_map(|id| Some((id, self.readings.get(&id)?)));
        let (Some((id, reading)), Some(country)) = (reading, holders.country(slot)) else {
            self.shown.remove(slot);
            return;
        };
        let cell = |value: &Result<i64, Missing>| match value {
            Ok(value) => count(Some(*value), None, None),
            Err(missing) => count(None, Some(missing_reason(*missing)), None),
        };
        if whole || !self.shown.has(slot) {
            let mut cells: Vec<Cell> = Vec::with_capacity(FIGURES + reading.len());
            cells.extend(country.cells.iter().cloned());
            cells.extend(reading.iter().map(cell));
            self.shown.set(slot, country.key.clone(), cells);
        } else {
            let mask = if reselected.contains(&slot) { EVERY } else { figures.get(&id).copied().unwrap_or(EVERY) };
            for (at, value) in reading.iter().enumerate().filter(|&(at, _)| mask & (1 << at) != 0) {
                self.shown.set_cell(slot, FIGURES + at, cell(value));
            }
        }
    }

    fn read(&self, at: &fold::In<'_>, slot: u32) -> Counts {
        counts(&self.fields.map(|f| at.number(f, slot)))
    }
}

impl Fold for Factories {
    fn hour(&mut self, at: &Hour<'_>) {
        self.series.begin(at.hour);
        let held = at.holders();
        let holding = held.holding();
        let (holders, table) = (at.input(0), at.input(2));
        let rekeyed = held.changed();
        let mut touched: BTreeSet<u32> = BTreeSet::new();
        let mut figures: HashMap<u32, u64> = HashMap::new();
        let mut reselected: BTreeSet<u32> = BTreeSet::new();
        let mut counted = holding.version() != self.seen;
        self.seen = holding.version();
        let mut all = table.whole || table.moved || held.renamed();
        if table.whole {
            self.readings = table.rows().into_iter().map(|(slot, key)| (key as u32, self.read(&table, slot))).collect();
            counted = true;
        } else {
            for &(_, key) in table.deleted() {
                let id = key as u32;
                counted |= self.readings.remove(&id).is_some();
                touched.extend(holding.slots_of_id(id));
                reselected.extend(holding.slots_of_id(id));
            }
            for (slot, key) in table.touched() {
                let id = key as u32;
                let counts = self.read(&table, slot);
                let mask = match self.readings.insert(id, counts) {
                    Some(old) if old == counts => continue,
                    Some(old) => moved(&old, &counts),
                    None => {
                        counted = true;
                        reselected.extend(holding.slots_of_id(id));
                        EVERY
                    }
                };
                figures.insert(id, mask);
                touched.extend(holding.slots_of_id(id));
            }
        }
        let why = holding.refused().cloned().or_else(|| (!table.complete()).then(|| table.refused("Factories are")));
        if let Some(why) = why {
            let dark: Arc<str> = if table.complete() { Arc::from(&*why) } else { Arc::from(&*table.refusal()) };
            self.series.dark(crate::stream::Dark::Blind(dark));
            if !self.refused || table.moved || holders.moved {
                self.shown.clear();
                self.shown.populate(Population::default());
                self.shown.refuse(Some(why));
                self.refused = true;
                self.unplaced = None;
            }
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
            all = true;
            counted = true;
        }
        if counted || self.unplaced.is_none() {
            let (unplaced, refused) = self.unplaced(held);
            self.shown.populate(Population { refused: refused.clone(), unplaced, breakdown: None });
            self.unplaced = Some((unplaced, refused));
        }
        if all {
            fold::visit(self.readings.len());
            touched.extend(self.shown.ids());
            touched.extend(self.readings.keys().flat_map(|&id| holding.slots_of_id(id)));
        }
        touched.extend(rekeyed);
        let touched: Vec<u32> = touched.into_iter().collect();
        for &slot in &touched {
            self.row(slot, all || rekeyed.contains(&slot), held, &figures, &reselected);
        }
        self.series_hour(held, all, &touched);
    }

    fn gap_at(&mut self, hour: i32, why: &str) {
        let mut series = std::mem::replace(&mut self.series, crate::stream_out::SeriesOut::new(ABSENT));
        self.gap(why);
        series.begin(hour);
        series.dark(crate::stream::Dark::Gap(Arc::from(why)));
        self.series = series;
    }

    fn series(&mut self) -> Option<&mut crate::stream_out::SeriesOut> {
        Some(&mut self.series)
    }

    fn gap(&mut self, why: &str) {
        let mut shown = std::mem::replace(&mut self.shown, Shown::new(Vec::new()));
        *self = Factories::new(std::mem::take(&mut self.columns));
        shown.clear();
        shown.populate(Population::default());
        shown.refuse(Some(why.into()));
        self.shown = shown;
        self.refused = true;
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut crate::Changed) -> bool {
        self.shown.take_changed(out)
    }


    fn settle(&mut self) -> bool {

        self.shown.settle()

    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn settle_day(&mut self) {
        self.shown.settle_day();
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn shown_view(&self) -> crate::ShownView<'_> {
        self.shown.view()
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_withheld_factory_name_heads_its_column_as_withheld_never_blank() {
        struct Withheld;
        impl crate::NameSource for Withheld {
            fn lookup(&self, key: &str) -> Result<Option<String>, String> {
                Ok((key == "arms_factory").then(|| "Military Factory".to_owned()))
            }
            fn withheld(&self, key: &str) -> Option<String> {
                (key == "dockyard").then(|| "the text dockyard is withheld: mod Utility defines it".to_owned())
            }
            fn digest(&self, _: &mut blake3::Hasher) {}
        }
        let names = Names::with_source(Arc::new(Withheld));
        let building = |name_key: &str| FactoryBuilding { name_key: name_key.into(), military_production: true, naval_production: false, general_production: false };
        let label = group_label(&[building("arms_factory"), building("dockyard")], |building| building.military_production, &names);
        assert_eq!(&*label, "Military Factory \u{b7} \u{2039}withheld\u{203a}");
    }
}
