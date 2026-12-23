use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::banked::Banked;
use dataset::fold::{self, HOLDER_TABLES, Holding, Hour, In, Input, Seed};
use dataset::handover::{self, Kept, unit_of};
use dataset::stream::{Dark, Kind, Reading, Stream, StreamDataset};
use dataset::stream_out::SeriesOut;
use dataset::uncounted::Uncounted;
use dataset::categories::{Category, Factory};
use dataset::definitions::Definitions;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Instance, ParamSpec, Shape};
use replay_data::rows::{ProducedValueRow, TableId};

use crate::produced_designs::{self as designs, Designs, is_design};
use widget_data::model::{CodecError, Reader, Writer};
use dataset::log::hour_of;

pub const ABSENT: &str = "Production of this equipment was not recorded for this country at this hour";
pub const INCOMPLETE: &str = "The recording does not hold this whole period for this country";
pub const RESTARTED: &str = "The recording began counting production again inside this period";
pub const MISSED_AT_LOAD: &str = "Production in hours the recording missed at a load is not counted";
const BANKED_UNKNOWN: &str = "Production before a load was not recorded";

pub const WHOLE: u32 = ProducedValueRow::WHOLE;
pub(crate) const MILITARY_TOTAL: u32 = u32::MAX - 3;
pub(crate) const DOCKYARD_TOTAL: u32 = u32::MAX - 2;
const FACTORY_TOTALS: [(u32, Factory); 2] = [(MILITARY_TOTAL, Factory::Military), (DOCKYARD_TOTAL, Factory::Dockyards)];
pub(crate) const UNPLACED_TYPE: &str = "The recording does not say which factories build an equipment type produced here, so this is the sum of the types it places";
const UNPLACED_IN_PERIOD: &str = "The recording does not say which factories build an equipment type produced here, so what they made in this period is not known";

pub(crate) const fn factory_total(factory: Factory) -> u32 {
    match factory {
        Factory::Military => MILITARY_TOTAL,
        Factory::Dockyards => DOCKYARD_TOTAL,
    }
}

fn is_total(token: u32) -> bool {
    FACTORY_TOTALS.iter().any(|&(total, _)| total == token)
}
pub const UNIT_SCALE: i64 = 100_000;

pub const COUNT: ParamSpec = ParamSpec {
    name: "count",
    choices: &["units", "ic"],
    default: "units",
    meaning: "What is counted: equipment units delivered, or the factory IC put into equipment production",
};

pub const REFITS: ParamSpec = ParamSpec {
    name: "refits",
    choices: &["without", "with"],
    default: "without",
    meaning: "Whether ship refits and conversions are counted with new production",
};

pub const MEASURE: ParamSpec = ParamSpec {
    name: "measure",
    choices: &["day", "week", "month", "total"],
    default: "day",
    meaning: "The period each reading covers, ending at the latest production read: the day, the week or the month before it (the same day of the month before, or that month's last day), or everything since the branch began, across loads",
};

pub const AMOUNT: ColumnSpec = ColumnSpec::new(
    "amount",
    CellKind::Value,
    "The amount produced in the measured period, five decimals: units delivered (ProducedValues.units or units_without_refits, whole numbers) or factory IC (ProducedValues.ic or ic_without_refits); a period's amount is the running total at the latest read less the running total at the read the period's length before it",
)
.label("Produced")
.decimals(5);

pub static PRODUCED: Descriptor = Descriptor {
    name: "production.produced",
    version: 11,
    title: "Equipment produced by country",
    shape: Shape::Series,
    key: "(slot << 32) | equipment type: the slot holding the country's id (matching #slot in world.holders and world.countries) and the recorded token of the equipment type's name, or 4294967295 for every type together, or bit 31 with the high word of a design's recorded variant handle (whose low word is the game's equipment reference type) for that design alone, counted from ProductionTotals and RocketProductionOutput as ProducedValues counts its type; counting factory IC, 4294967292 for every type military factories build and 4294967293 for every type dockyards build, each the sum of those types' amounts; while a produced type's factories are not known, the total since the branch began is at least that sum, and a period's amount is not recorded; a country whose id no slot holds is not shown",
    columns: &[AMOUNT],
    cadence: Cadence::Hourly,
    content: false,
    params: &[COUNT, REFITS, MEASURE],
    missing: "A total the recording does not hold is not recorded with the recorded reason from ProducedValues; a period whose earlier read the recording does not hold for the country, or that began before the slot's holder last changed, is not recorded as incomplete; a period that began before the recording last began counting is not recorded as restarted; the total adds what earlier runs of the branch handed over at each carried join to the new run's, at least, naming the hours, when a join missed hours or the run's first hour; a country without a row for a type is absent from the hour, never zero; the hour is dark while ProducedValues is not complete, or ProductionTotals, ProductionCoverage or ProductionCountryTotals is recorded but not complete, or who holds each tag is not known",
};

const FIELDS: [&str; 10] = [
    "units",
    "units_reason",
    "units_without_refits",
    "units_without_refits_reason",
    "ic",
    "ic_reason",
    "ic_without_refits",
    "ic_without_refits_reason",
    "since",
    "as_of",
];

const INPUTS: [Input; 9] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::ProducedValues, columns: &FIELDS, keyed: false },
    Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
    designs::INPUTS[0],
    designs::INPUTS[1],
    designs::INPUTS[2],
    designs::INPUTS[3],
    fold::LINKS,
];
const DESIGN_TABLES: usize = 4;
const LAST_DESIGN: u32 = designs::DESIGN | ((designs::DESIGN >> 1) - 1);
const LINKS_AT: usize = DESIGN_TABLES + designs::INPUTS.len();

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &PRODUCED,
    inputs: &INPUTS,
    kind: Kind::Series,
    seed: Seed::BranchStart,
    open: |instance, facts| Box::new(Produced::new(instance, Arc::clone(&facts.definitions))),
    stored: dataset::Stored::Form(dataset::form::Form::new(dataset::form::Shape::Total, dataset::form::Carry::None, dataset::form::Served::Hours)),
};

fn of_period(why: Arc<str>) -> Arc<str> {
    if *why == *UNPLACED_TYPE { Arc::from(UNPLACED_IN_PERIOD) } else { why }
}

pub(crate) fn unknown_reason(code: u8) -> &'static str {
    match code {
        ProducedValueRow::UNITS_INEXACT => "A production line left a delivery out of its count",
        ProducedValueRow::SPENDING_UNAVAILABLE => "The factory IC a line applied was not recorded",
        ProducedValueRow::LOST_OUTPUT => "A production line went without its final count",
        ProducedValueRow::MISSED_PUBLICATION => "Production was not read at some hours",
        ProducedValueRow::TYPE_NOT_RECORDED => "Designs whose type was not recorded hold output",
        ProducedValueRow::ROCKET_TABLE_UNAVAILABLE => "Rocket site output was not recorded then",
        ProducedValueRow::ROCKET_INPUT_INEXACT => "Rocket site output was not counted exactly",
        ProducedValueRow::ROCKET_OWNER_UNREADABLE => "Rocket site output of an unknown country was recorded",
        ProducedValueRow::OUT_OF_RANGE => "The amount is too large to show exactly",
        _ => "Production was not recorded for this country then",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Measure {
    Day,
    Week,
    Month,
    Total,
}

impl Measure {
    pub fn of(choice: &str) -> Measure {
        match choice {
            "week" => Measure::Week,
            "month" => Measure::Month,
            "total" => Measure::Total,
            _ => Measure::Day,
        }
    }

    pub fn back(self, hour: i32) -> Option<i32> {
        match self {
            Measure::Day => hour.checked_sub(24),
            Measure::Week => hour.checked_sub(7 * 24),
            Measure::Month => month_before(hour),
            Measure::Total => None,
        }
    }

    pub fn reach(self) -> u32 {
        const UNREAD: u32 = 7 * 24;
        match self {
            Measure::Day => 24 + UNREAD + 1,
            Measure::Week => 7 * 24 + UNREAD + 1,
            Measure::Month => 31 * 24 + UNREAD + 1,
            Measure::Total => 1,
        }
    }
}

pub fn month_before(hour: i32) -> Option<i32> {
    use game_model::calendar::{HOUR_EPOCH, MONTH_LENGTHS};
    let elapsed = i64::from(hour) - i64::from(HOUR_EPOCH);
    if elapsed < 0 {
        return None;
    }
    let (days, hour_of_day) = (elapsed / 24, elapsed % 24);
    let (year, mut day) = (days / 365, days % 365);
    let mut month = 0;
    while day >= i64::from(MONTH_LENGTHS[month]) {
        day -= i64::from(MONTH_LENGTHS[month]);
        month += 1;
    }
    let (year, month) = if month == 0 { (year - 1, 11) } else { (year, month - 1) };
    if year < 0 {
        return None;
    }
    let day = day.min(i64::from(MONTH_LENGTHS[month]) - 1);
    let before: i64 = MONTH_LENGTHS[..month].iter().map(|days| i64::from(*days)).sum();
    i32::try_from(i64::from(HOUR_EPOCH) + (year * 365 + before + day) * 24 + hour_of_day).ok()
}

pub const fn key_of(slot: u32, token: u32) -> u64 {
    ((slot as u64) << 32) | token as u64
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Point {
    Absent,
    Held(Reading),
}

const PT_ABSENT: u8 = 0;
const PT_VALUE: u8 = 1;
const PT_AT_LEAST: u8 = 2;
const PT_MISSING: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CompactPoint {
    hour: i32,
    kind: u8,
    reason: u16,
    value: i64,
}

const _: () = assert!(std::mem::size_of::<CompactPoint>() == 16);

fn reason_table() -> &'static std::sync::RwLock<Vec<Arc<str>>> {
    static REASONS: std::sync::OnceLock<std::sync::RwLock<Vec<Arc<str>>>> = std::sync::OnceLock::new();
    REASONS.get_or_init(|| std::sync::RwLock::new(Vec::new()))
}

fn intern_point_reason(text: &Arc<str>) -> u16 {
    let table = reason_table();
    {
        let guard = table.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(pos) = guard.iter().position(|existing| existing.as_ref() == text.as_ref()) {
            return pos as u16;
        }
    }
    let mut guard = table.write().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(pos) = guard.iter().position(|existing| existing.as_ref() == text.as_ref()) {
        return pos as u16;
    }
    let idx = u16::try_from(guard.len()).expect("distinct production reasons fit u16");
    guard.push(Arc::clone(text));
    idx
}

fn point_reason(idx: u16) -> Arc<str> {
    let guard = reason_table().read().unwrap_or_else(std::sync::PoisonError::into_inner);
    Arc::clone(&guard[usize::from(idx)])
}

impl CompactPoint {
    fn pack(hour: i32, point: &Point) -> Self {
        match point {
            Point::Absent => Self { hour, kind: PT_ABSENT, reason: 0, value: 0 },
            Point::Held(Reading::Value(v)) => Self { hour, kind: PT_VALUE, reason: 0, value: *v },
            Point::Held(Reading::AtLeast(v, why)) => Self { hour, kind: PT_AT_LEAST, reason: intern_point_reason(why), value: *v },
            Point::Held(Reading::Missing(why)) => Self { hour, kind: PT_MISSING, reason: intern_point_reason(why), value: 0 },
        }
    }

    fn unpack(self) -> Point {
        match self.kind {
            PT_ABSENT => Point::Absent,
            PT_VALUE => Point::Held(Reading::Value(self.value)),
            PT_AT_LEAST => Point::Held(Reading::AtLeast(self.value, point_reason(self.reason))),
            _ => Point::Held(Reading::Missing(point_reason(self.reason))),
        }
    }

    fn same_point(self, other: Self) -> bool {
        self.kind == other.kind && self.reason == other.reason && self.value == other.value
    }
}

type Points = Vec<CompactPoint>;

const READS: u8 = handover::OWN;
const POINTS: u8 = handover::OWN + 1;
const HOLDERS: u8 = handover::OWN + 2;
const BANK: u8 = handover::OWN + 3;
const RUN_FIRST: u8 = BANK + Banked::<(u32, u32), 2>::PARTS;
const UNCOUNTED: u8 = RUN_FIRST + 1;

fn counts(reading: &Reading) -> [i64; 2] {
    match reading {
        Reading::Value(value) => [*value, 0],
        Reading::AtLeast(value, _) => [*value, 1],
        Reading::Missing(_) => [0, 1],
    }
}

fn put_unit(_: &(), _: &mut Writer) {}

fn put_points(points: &Points, w: &mut Writer) {
    w.usize(points.len());
    for &cp in points {
        w.i64(i64::from(cp.hour));
        match cp.unpack() {
            Point::Absent => w.u8(0),
            Point::Held(reading) => {
                w.u8(1);
                handover::reading(w, &reading);
            }
        }
    }
}

fn points_of(r: &mut Reader<'_>) -> Result<Points, CodecError> {
    let n = r.usize()?;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let hour = hour_of(r)?;
        let point = match r.u8()? {
            0 => Point::Absent,
            1 => Point::Held(handover::reading_of(r)?),
            tag => return Err(CodecError::BadTag(tag)),
        };
        out.push(CompactPoint::pack(hour, &point));
    }
    Ok(out)
}

fn put_holder(held: &(i32, Vec<u32>), w: &mut Writer) {
    w.i64(i64::from(held.0));
    w.usize(held.1.len());
    for id in &held.1 {
        w.u64(u64::from(*id));
    }
}

fn holder_of(r: &mut Reader<'_>) -> Result<(i32, Vec<u32>), CodecError> {
    let from = hour_of(r)?;
    let n = r.usize()?;
    let mut ids = Vec::new();
    for _ in 0..n {
        ids.push(u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)?);
    }
    Ok((from, ids))
}

pub struct Produced {
    measure: Measure,
    units: bool,
    definitions: Arc<Definitions>,
    literal_col: usize,
    factories: BTreeMap<u32, Option<Factory>>,
    out: SeriesOut,
    holding: Holding,
    aliases: fold::CountryAliases,
    value_col: usize,
    reason_col: usize,
    since_col: usize,
    as_of_col: usize,
    readings: BTreeMap<(u32, u32), CompactPoint>,
    reads: Kept<i32, ()>,
    points: Kept<u64, Points>,
    holders: Kept<u32, (i32, Vec<u32>)>,
    bank: Banked<(u32, u32), 2>,
    uncounted: Uncounted,
    run_first: Option<i32>,
    last: Option<i32>,
    told_first: handover::Scalars,
    kept_cutoff: Option<i32>,
    point_first: BTreeSet<(i32, u64)>,
    point_last: BTreeSet<(i32, u64)>,
    point_second: BTreeSet<(i32, u64)>,
    holder_from: BTreeSet<(i32, u32)>,
    prev_window: Option<(i32, i32, bool, bool)>,
    designs: Designs,
}

impl Produced {
    fn new(instance: &Instance, definitions: Arc<Definitions>) -> Self {
        let units = instance.params.get(COUNT.name) != Some("ic");
        let refits = instance.params.get(REFITS.name) == Some("with");
        let (value, reason) = match (units, refits) {
            (true, true) => ("units", "units_reason"),
            (true, false) => ("units_without_refits", "units_without_refits_reason"),
            (false, true) => ("ic", "ic_reason"),
            (false, false) => ("ic_without_refits", "ic_without_refits_reason"),
        };
        Self {
            measure: Measure::of(instance.params.get(MEASURE.name).unwrap_or(MEASURE.default)),
            units,
            definitions,
            literal_col: fold::column(TableId::LexicalTokens, "literal"),
            factories: BTreeMap::new(),
            out: SeriesOut::new(ABSENT),
            holding: Holding::default(),
            aliases: fold::CountryAliases::default(),
            value_col: fold::column(TableId::ProducedValues, value),
            reason_col: fold::column(TableId::ProducedValues, reason),
            since_col: fold::column(TableId::ProducedValues, "since"),
            as_of_col: fold::column(TableId::ProducedValues, "as_of"),
            readings: BTreeMap::new(),
            reads: Kept::new(),
            points: Kept::new(),
            holders: Kept::new(),
            bank: Banked::default(),
            uncounted: Uncounted::new(),
            run_first: None,
            last: None,
            told_first: handover::Scalars::default(),
            kept_cutoff: None,
            point_first: BTreeSet::new(),
            point_last: BTreeSet::new(),
            point_second: BTreeSet::new(),
            holder_from: BTreeSet::new(),
            prev_window: None,
            designs: Designs::new(units, refits),
        }
    }

    fn first_bytes(&self) -> Vec<u8> {
        handover::bytes(|w| w.opt(&self.run_first, |w, hour| w.i64(i64::from(*hour))))
    }

    fn import_first(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        self.told_first.import();
        for (_, bytes) in handover::of(records, RUN_FIRST) {
            self.run_first = handover::read("produced run's first hour", bytes, |r| r.opt(hour_of))?;
        }
        Ok(())
    }

    fn cutoff(&self) -> Option<i32> {
        let replayed = self.last.map(|last| last.saturating_sub(i32::try_from(self.measure.reach()).unwrap_or(i32::MAX) - 1));
        self.run_first.into_iter().chain(replayed).max()
    }

    fn inherited(&self, from: i32) -> bool {
        self.cutoff().is_some_and(|first| from < first)
    }

    fn rebuild_indexes(&mut self) {
        self.point_first.clear();
        self.point_last.clear();
        self.point_second.clear();
        for (&key, points) in self.points.iter() {
            if let Some(first) = points.first() {
                self.point_first.insert((first.hour, key));
            }
            if let Some(last) = points.last() {
                self.point_last.insert((last.hour, key));
            }
            if points.len() > 1 {
                self.point_second.insert((points[1].hour, key));
            }
        }
        self.holder_from.clear();
        for (&slot, &(from, _)) in self.holders.iter() {
            self.holder_from.insert((from, slot));
        }
        self.kept_cutoff = None;
        self.prev_window = None;
    }

    fn read_row(&self, rows: &In<'_>, slot: u32) -> Reading {
        if let Some(value) = rows.number(self.value_col, slot) {
            return match self.units {
                true => value.checked_mul(UNIT_SCALE).map_or_else(|| Reading::Missing(Arc::from(unknown_reason(ProducedValueRow::OUT_OF_RANGE))), Reading::Value),
                false => Reading::Value(value),
            };
        }
        let code = rows.number(self.reason_col, slot).and_then(|c| u8::try_from(c).ok()).unwrap_or(ProducedValueRow::NOT_RECORDED);
        Reading::Missing(Arc::from(unknown_reason(code)))
    }

    fn country_part(key: u128) -> Option<(u32, u32)> {
        let country = (key >> 32) as u32;
        let archetype = key as u32;
        (country != ProducedValueRow::CLOCK && archetype != ProducedValueRow::REST).then_some((country, archetype))
    }

    fn clock(&self, rows: &In<'_>) -> (Option<i32>, Option<i32>) {
        let Some(slot) = rows.find(ProducedValueRow::clock()) else { return (None, None) };
        let hour = |column: usize| rows.number(column, slot).and_then(|hour| i32::try_from(hour).ok());
        (hour(self.since_col), hour(self.as_of_col))
    }

    fn tokens_of(&self, slot: u32) -> BTreeSet<u32> {
        self.aliases
            .ids_of_slot(&self.holding, slot)
            .flat_map(|id| self.readings.range((id, 0)..=(id, u32::MAX)).map(|(&(_, token), _)| token).chain(self.bank.banked_range((id, 0)..=(id, u32::MAX)).map(|(&(_, token), _)| token)))
            .collect()
    }

    fn held(&self, slot: u32, token: u32) -> Point {
        let mut sum: Option<i128> = None;
        for id in self.aliases.ids_of_slot(&self.holding, slot) {
            if let Some(&[before, unknown]) = self.bank.banked(&(id, token)) {
                if unknown > 0 {
                    return Point::Held(Reading::Missing(Arc::from(BANKED_UNKNOWN)));
                }
                sum = Some(sum.unwrap_or(0) + i128::from(before));
            }
            match self.readings.get(&(id, token)) {
                Some(cp) if cp.kind == PT_VALUE => sum = Some(sum.unwrap_or(0) + i128::from(cp.value)),
                Some(cp) => return cp.unpack(),
                None => {}
            }
        }
        match sum {
            None => Point::Absent,
            Some(total) => Point::Held(i64::try_from(total).map_or_else(|_| Reading::Missing(Arc::from(unknown_reason(ProducedValueRow::OUT_OF_RANGE))), Reading::Value)),
        }
    }

    fn factory_of(&mut self, lexical: &In<'_>, token: u32) -> Result<Option<Factory>, String> {
        if let Some(known) = self.factories.get(&token) {
            return Ok(*known);
        }
        let spelled = crate::organisations::spell_token(lexical, self.literal_col, token)?.ok_or_else(|| UNPLACED_TYPE.to_owned())?;
        let category = self.definitions.equipment_category(&spelled).and_then(|category| Category::of_type(category.as_deref(), false))?;
        let factory = category.map(Category::factory);
        self.factories.insert(token, factory);
        Ok(factory)
    }

    fn types_of(&self, slot: u32) -> BTreeSet<u32> {
        let types = |id| [(id, 0)..=(id, designs::DESIGN - 1), (id, LAST_DESIGN + 1)..=(id, u32::MAX)];
        self.aliases
            .ids_of_slot(&self.holding, slot)
            .flat_map(types)
            .flat_map(|range| self.readings.range(range.clone()).map(|(&(_, token), _)| token).chain(self.bank.banked_range(range).map(|(&(_, token), _)| token)))
            .filter(|&token| token != WHOLE)
            .collect()
    }

    fn factories_held(&mut self, slot: u32, lexical: &In<'_>) -> [Point; FACTORY_TOTALS.len()] {
        if !self.holding.held(slot) {
            return FACTORY_TOTALS.map(|_| Point::Absent);
        }
        let mut totals = FACTORY_TOTALS.map(|_| (0_i128, false, None::<Arc<str>>));
        let mut missing = FACTORY_TOTALS.map(|_| None::<Reading>);
        for token in self.types_of(slot) {
            let placed = self.factory_of(lexical, token);
            let Point::Held(reading) = self.held(slot, token) else { continue };
            let of = match placed {
                Ok(None) => continue,
                Ok(Some(of)) => of,
                Err(_) => {
                    for (_, _, lower) in &mut totals {
                        lower.get_or_insert_with(|| Arc::from(UNPLACED_TYPE));
                    }
                    continue;
                }
            };
            for (at, _) in FACTORY_TOTALS.iter().enumerate().filter(|(_, (_, factory))| *factory == of) {
                let (sum, any, lower) = &mut totals[at];
                match &reading {
                    Reading::Value(value) => (*sum, *any) = (*sum + i128::from(*value), true),
                    Reading::AtLeast(value, why) => {
                        (*sum, *any) = (*sum + i128::from(*value), true);
                        lower.get_or_insert_with(|| Arc::clone(why));
                    }
                    Reading::Missing(_) => {
                        missing[at].get_or_insert_with(|| reading.clone());
                    }
                }
            }
        }
        std::array::from_fn(|at| {
            if let Some(missing) = missing[at].take() {
                return Point::Held(missing);
            }
            let (sum, any, lower) = &mut totals[at];
            let Ok(total) = i64::try_from(*sum) else { return Point::Held(Reading::Missing(Arc::from(unknown_reason(ProducedValueRow::OUT_OF_RANGE)))) };
            match lower.take() {
                Some(why) => Point::Held(Reading::AtLeast(total, why)),
                None if *any => Point::Held(Reading::Value(total)),
                None => Point::Absent,
            }
        })
    }

    fn rekey(&mut self, slots: &BTreeSet<u32>, hour: i32) {
        for &slot in slots {
            let mut ids: Vec<u32> = self.aliases.ids_of_slot(&self.holding, slot).collect();
            ids.sort_unstable();
            if !self.holding.held(slot) {
                if let Some((was_from, _)) = self.holders.remove(&slot) {
                    self.holder_from.remove(&(was_from, slot));
                }
                continue;
            }
            if self.holders.get(&slot).is_none_or(|(_, was)| *was != ids) {
                if let Some((was_from, _)) = self.holders.insert(slot, (hour, ids)) {
                    self.holder_from.remove(&(was_from, slot));
                }
                self.holder_from.insert((hour, slot));
            }
        }
    }

    fn note(&mut self, key: u64, point: Point, hour: i32) {
        let packed = CompactPoint::pack(hour, &point);
        let prev_last = self.points.get(&key).and_then(|points| points.last()).copied();
        if prev_last.is_some_and(|p| p.same_point(packed)) || prev_last.is_none() && packed.kind == PT_ABSENT {
            return;
        }
        let old_first = self.points.get(&key).and_then(|points| points.first()).map(|point| point.hour);
        let old_second = self.points.get(&key).filter(|points| points.len() > 1).map(|points| points[1].hour);
        if let Some(was) = prev_last {
            self.point_last.remove(&(was.hour, key));
        }
        let points = self.points.get_or_insert_with(key, Vec::new);
        if points.last().is_some_and(|p| p.hour == hour) {
            points.pop();
        }
        points.push(packed);
        let new_first = points.first().map(|point| point.hour);
        if old_first != new_first {
            if let Some(old) = old_first {
                self.point_first.remove(&(old, key));
            }
            if let Some(new) = new_first {
                self.point_first.insert((new, key));
            }
        }
        let new_second = (points.len() > 1).then(|| points[1].hour);
        if old_second != new_second {
            if let Some(old) = old_second {
                self.point_second.remove(&(old, key));
            }
            if let Some(new) = new_second {
                self.point_second.insert((new, key));
            }
        }
        self.point_last.insert((hour, key));
    }

    fn prune(&mut self, keep_from: i32) -> Vec<u64> {
        let old: Vec<i32> = self.reads.keys().copied().take_while(|&read| read < keep_from).collect();
        for read in old {
            self.reads.remove(&read);
        }
        let keys: Vec<u64> = self.point_second.range(..=(keep_from, u64::MAX)).map(|&(_, key)| key).collect();
        for &key in &keys {
            let Some(points) = self.points.get_mut(&key) else { continue };
            let old_first = points.first().map(|point| point.hour);
            if points.len() > 1 {
                self.point_second.remove(&(points[1].hour, key));
            }
            let cut = points.partition_point(|p| p.hour <= keep_from).saturating_sub(1);
            points.drain(..cut);
            if points.capacity() > points.len().saturating_mul(2).max(4) {
                points.shrink_to_fit();
            }
            if matches!(points.as_slice(), [p] if p.kind == PT_ABSENT) {
                if let Some(old) = old_first {
                    self.point_first.remove(&(old, key));
                }
                if let Some(removed) = self.points.remove(&key)
                    && let Some(&was) = removed.last()
                {
                    self.point_last.remove(&(was.hour, key));
                }
            } else {
                let new_first = points.first().map(|point| point.hour);
                if old_first != new_first {
                    if let Some(old) = old_first {
                        self.point_first.remove(&(old, key));
                    }
                    if let Some(new) = new_first {
                        self.point_first.insert((new, key));
                    }
                }
                if points.len() > 1 {
                    self.point_second.insert((points[1].hour, key));
                }
            }
        }
        keys
    }

    fn at(&self, key: u64, hour: i32) -> Point {
        let Some(points) = self.points.get(&key) else { return Point::Absent };
        match points.partition_point(|p| p.hour <= hour).checked_sub(1) {
            Some(at) => points[at].unpack(),
            None => Point::Absent,
        }
    }

    fn window(&self, key: u64, slot: u32, since: Option<i32>, read: Option<i32>) -> Option<Reading> {
        let incomplete = || Some(Reading::Missing(Arc::from(INCOMPLETE)));
        let held_now = self.at(key, i32::MAX) != Point::Absent;
        let Some(read) = read else {
            return held_now.then(incomplete).flatten();
        };
        let now = match self.at(key, read) {
            Point::Absent => return held_now.then(incomplete).flatten(),
            Point::Held(Reading::Value(value)) => value,
            Point::Held(Reading::AtLeast(_, why)) => return Some(Reading::Missing(of_period(why))),
            Point::Held(other) => return Some(other),
        };
        let Some(start) = self.measure.back(read) else { return incomplete() };
        if !self.reads.contains_key(&start) || self.holders.get(&slot).is_none_or(|(from, _)| *from > start) {
            return incomplete();
        }
        if since.is_some_and(|since| since > start) {
            return Some(Reading::Missing(Arc::from(RESTARTED)));
        }
        let before = match self.at(key, start) {
            Point::Absent => 0,
            Point::Held(Reading::Value(value)) => value,
            Point::Held(Reading::AtLeast(_, why)) => return Some(Reading::Missing(of_period(why))),
            Point::Held(other) => return Some(other),
        };
        Some(now.checked_sub(before).map_or_else(|| Reading::Missing(Arc::from(unknown_reason(ProducedValueRow::OUT_OF_RANGE))), Reading::Value))
    }

}

impl Stream for Produced {
    fn hour(&mut self, at: &Hour<'_>) {
        if at.fresh {
            self.run_first = Some(at.hour);
        }
        self.last = Some(at.hour);
        self.out.begin(at.hour);
        let rekeyed = self.holding.update(&at.input(0), &at.input(1));
        let rows = at.input(2);
        let lexical = at.input(3);
        let tables = designs::Tables { totals: at.input(DESIGN_TABLES), coverage: at.input(DESIGN_TABLES + 1), rockets: at.input(DESIGN_TABLES + 2), countries: at.input(DESIGN_TABLES + 3) };
        let refused = if rows.complete() { Designs::refusal(&tables) } else { Some(rows.refusal()) };
        if let Some(why) = refused {
            self.bank.stale();
            self.designs.forget();
            self.prev_window = None;
            self.out.dark(Dark::Blind(Arc::from(why)));
            self.settle();
            return;
        }
        if let Some(why) = self.holding.refused() {
            self.bank.unread();
            self.designs.forget();
            self.prev_window = None;
            self.out.dark(Dark::Blind(Arc::from(why)));
            self.settle();
            return;
        }
        let aliases_changed = self.aliases.update(&self.holding, &at.input(LINKS_AT));
        let listing = self.out.lit() || rows.whole || aliases_changed;
        let mut touched_parts: BTreeSet<(u32, u32)> = BTreeSet::new();
        self.bank.fresh();
        if listing {
            self.readings.clear();
            self.bank.clear_held();
            for (slot, key) in rows.rows() {
                if let Some(part) = Self::country_part(key) {
                    let reading = self.read_row(&rows, slot);
                    self.bank.hold(part, counts(&reading));
                    self.readings.insert(part, CompactPoint::pack(0, &Point::Held(reading)));
                }
            }
        } else {
            for &(_, key) in rows.deleted() {
                if let Some(part) = Self::country_part(key) {
                    self.readings.remove(&part);
                    self.bank.release(&part);
                    touched_parts.insert(part);
                }
            }
            for (slot, key) in rows.touched() {
                if let Some(part) = Self::country_part(key) {
                    let reading = self.read_row(&rows, slot);
                    self.bank.hold(part, counts(&reading));
                    self.readings.insert(part, CompactPoint::pack(0, &Point::Held(reading)));
                    touched_parts.insert(part);
                }
            }
        }
        for (part, reading) in self.designs.hour(&tables, listing, at.hour) {
            match reading {
                Some(reading) => {
                    self.bank.hold(part, counts(&reading));
                    self.readings.insert(part, CompactPoint::pack(0, &Point::Held(reading)));
                }
                None => {
                    self.readings.remove(&part);
                    self.bank.release(&part);
                }
            }
            touched_parts.insert(part);
        }
        let rekeyed: BTreeSet<u32> = if listing { self.holding.slots().chain(self.holders.keys().copied()).collect() } else { rekeyed };
        if self.measure != Measure::Total {
            self.rekey(&rekeyed, at.hour);
        }
        let mut current: BTreeMap<u64, Point> = BTreeMap::new();
        if listing {
            let changed: BTreeSet<u32> = self.readings.keys().chain(self.bank.banked_keys()).flat_map(|&(id, _)| self.aliases.slots_of_id(&self.holding, id)).filter(|&slot| self.holding.held(slot)).collect();
            for &slot in &changed {
                let tokens: BTreeSet<u32> = self.tokens_of(slot).into_iter().chain(self.out.keys_range(key_of(slot, 0)..=key_of(slot, u32::MAX)).map(|key| key as u32)).collect();
                for token in tokens.into_iter().filter(|&token| !is_total(token)) {
                    current.insert(key_of(slot, token), if self.holding.held(slot) { self.held(slot, token) } else { Point::Absent });
                }
                if !self.units {
                    let points = self.factories_held(slot, &lexical);
                    current.extend(FACTORY_TOTALS.iter().zip(points).map(|(&(token, _), point)| (key_of(slot, token), point)));
                }
            }
            let gone: Vec<u64> = self.out.keys().filter(|key| !current.contains_key(key)).collect();
            for key in gone {
                current.insert(key, Point::Absent);
            }
        } else {
            for &slot in &rekeyed {
                let tokens: BTreeSet<u32> = self.tokens_of(slot).into_iter().chain(self.out.keys_range(key_of(slot, 0)..=key_of(slot, u32::MAX)).map(|key| key as u32)).collect();
                for token in tokens.into_iter().filter(|&token| !is_total(token)) {
                    current.insert(key_of(slot, token), if self.holding.held(slot) { self.held(slot, token) } else { Point::Absent });
                }
                if !self.units {
                    let points = self.factories_held(slot, &lexical);
                    current.extend(FACTORY_TOTALS.iter().zip(points).map(|(&(token, _), point)| (key_of(slot, token), point)));
                }
            }
            let mut factory_slots: BTreeSet<u32> = BTreeSet::new();
            for (id, token) in touched_parts {
                for slot in self.aliases.slots_of_id(&self.holding, id) {
                    if rekeyed.contains(&slot) {
                        continue;
                    }
                    if !is_total(token) {
                        current.insert(key_of(slot, token), if self.holding.held(slot) { self.held(slot, token) } else { Point::Absent });
                    }
                    if !self.units && token != WHOLE && !is_design(token) {
                        factory_slots.insert(slot);
                    }
                }
            }
            for slot in factory_slots {
                let points = self.factories_held(slot, &lexical);
                current.extend(FACTORY_TOTALS.iter().zip(points).map(|(&(token, _), point)| (key_of(slot, token), point)));
            }
        }
        if self.measure == Measure::Total {
            let missed: Option<Arc<str>> = self.bank.missed().then(|| Arc::from(self.uncounted.reason().unwrap_or_else(|| MISSED_AT_LOAD.to_owned())));
            for (key, point) in current {
                match (point, &missed) {
                    (Point::Held(Reading::Value(value)), Some(why)) => self.out.set(key, Reading::AtLeast(value, why.clone())),
                    (Point::Held(reading), _) => self.out.set(key, reading),
                    (Point::Absent, _) => self.out.gone(key),
                }
            }
            self.settle();
            return;
        }
        if listing {
            let stale: Vec<u64> = self.points.keys().copied().filter(|key| !current.contains_key(key)).collect();
            for key in stale {
                current.insert(key, Point::Absent);
            }
        }
        for (&key, point) in &current {
            self.note(key, point.clone(), at.hour);
        }
        let (since, read) = self.clock(&rows);
        let fresh = read == Some(at.hour);
        if fresh {
            self.reads.insert(at.hour, ());
        }
        let start = read.and_then(|read| self.measure.back(read));
        let pruned = if let Some(keep) = start { self.prune(keep) } else { Vec::new() };
        let has_start_read = start.is_some_and(|s| self.reads.contains_key(&s));
        let since_gt = matches!((since, start), (Some(si), Some(st)) if si > st);
        let next_window = match (read, start) {
            (Some(r), Some(st)) => Some((r, st, has_start_read, since_gt)),
            _ => None,
        };
        let prev_window = std::mem::replace(&mut self.prev_window, next_window);
        let shown: BTreeSet<u64> = if listing {
            self.points.keys().copied().chain(self.out.keys()).collect()
        } else if let (Some((pr, p_start, p_has, p_since)), Some((r, st, has, s_gt))) = (prev_window, next_window)
            && r >= pr
            && st >= p_start
            && p_has == has
            && p_since == s_gt
            && (r == pr || r == at.hour)
        {
            let mut keys: BTreeSet<u64> = current.keys().copied().collect();
            keys.extend(pruned);
            if st > p_start {
                keys.extend(self.point_first.range((p_start + 1, 0)..=(st, u64::MAX)).map(|&(_, k)| k));
                for &(_, slot) in self.holder_from.range((p_start + 1, 0)..=(st, u32::MAX)) {
                    keys.extend(self.points.range(key_of(slot, 0)..=key_of(slot, u32::MAX)).map(|(&k, _)| k));
                    keys.extend(self.out.keys_range(key_of(slot, 0)..=key_of(slot, u32::MAX)));
                }
            }
            if r > pr {
                keys.extend(self.point_last.range((pr + 1, 0)..=(r, u64::MAX)).map(|&(_, k)| k));
            }
            for &slot in &rekeyed {
                keys.extend(self.points.range(key_of(slot, 0)..=key_of(slot, u32::MAX)).map(|(&k, _)| k));
                keys.extend(self.out.keys_range(key_of(slot, 0)..=key_of(slot, u32::MAX)));
            }
            keys
        } else if fresh || prev_window != next_window {
            self.points.keys().copied().chain(self.out.keys()).collect()
        } else {
            let mut keys: BTreeSet<u64> = current.keys().copied().collect();
            for &slot in &rekeyed {
                keys.extend(self.out.keys_range(key_of(slot, 0)..=key_of(slot, u32::MAX)));
            }
            keys
        };
        for key in shown {
            let slot = (key >> 32) as u32;
            match self.holding.held(slot).then(|| self.window(key, slot, since, read)).flatten() {
                Some(reading) => self.out.set(key, reading),
                None => self.out.gone(key),
            }
        }
        self.settle();
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.holding = Holding::default();
        self.designs.forget();
        self.readings.clear();
        self.reads.clear();
        self.points.clear();
        self.holders.clear();
        self.point_first.clear();
        self.point_last.clear();
        self.point_second.clear();
        self.holder_from.clear();
        self.prev_window = None;
        self.out.begin(hour);
        self.out.dark(Dark::Gap(Arc::from(reason)));
        self.settle();
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.out.export(handover::SERIES, out)
            && self.reads.export(READS, out, put_unit)
            && self.points.export(POINTS, out, put_points)
            && self.holders.export(HOLDERS, out, put_holder)
            && self.bank.export(BANK, out)
            && self.uncounted.export(UNCOUNTED, out)
            && {
                out(handover::key(RUN_FIRST, 0), &self.first_bytes());
                true
            }
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::SERIES, READS, POINTS, HOLDERS, BANK, BANK + 1, BANK + 2, RUN_FIRST, UNCOUNTED, UNCOUNTED + 1])?;
        self.out.import(handover::SERIES, records)?;
        self.reads.import(READS, records, unit_of)?;
        self.points.import(POINTS, records, points_of)?;
        self.holders.import(HOLDERS, records, holder_of)?;
        self.import_first(records)?;
        self.bank.import(BANK, records)?;
        self.uncounted.import(UNCOUNTED, records)?;
        self.rebuild_indexes();
        Ok(())
    }

    fn takes_up_load_hour(&self) -> bool {
        true
    }

    fn joined(&mut self, seam: dataset::fold::Seam) {
        if self.measure == Measure::Total {
            let lost = self.uncounted.restarted(seam, self.bank.is_stale());
            self.bank.joined(lost);
        }
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let series = self.out.changed(handover::SERIES, out);
        let reads = self.reads.changed(READS, out, put_unit);
        let points = self.points.changed(POINTS, out, put_points);
        let holders = self.holders.changed(HOLDERS, out, put_holder);
        let bank = self.bank.changed(BANK, out);
        let uncounted = self.uncounted.changed(UNCOUNTED, out);
        let first = self.told_first.changed(handover::key(RUN_FIRST, 0), self.first_bytes(), out);
        series && reads && points && holders && bank && uncounted && first
    }

    fn reach(&self) -> Option<u32> {
        Some(self.measure.reach())
    }

    fn export_kept(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(RUN_FIRST, 0), &self.first_bytes());
        self.bank.export_kept(BANK, out)
            && self.uncounted.export_packed(UNCOUNTED, out)
            && self.points.export_by_key_where(POINTS, out, put_points, |_, points| points.last().is_some_and(|p| self.inherited(p.hour)))
            && self.holders.export_by_key_where(HOLDERS, out, put_holder, |_, &(from, _)| self.inherited(from))
    }

    fn import_kept(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[BANK, BANK + 1, BANK + 2, POINTS, HOLDERS, RUN_FIRST, UNCOUNTED, UNCOUNTED + 1])?;
        self.import_first(records)?;
        self.points.import_by_key(POINTS, records, points_of)?;
        self.holders.import_by_key(HOLDERS, records, holder_of)?;
        self.bank.import_kept(BANK, records)?;
        self.uncounted.import_packed(UNCOUNTED, records)?;
        self.rebuild_indexes();
        Ok(())
    }

    fn changed_kept(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let first = self.told_first.changed(handover::key(RUN_FIRST, 0), self.first_bytes(), out);
        let bank = self.bank.changed_kept(BANK, out);
        let uncounted = self.uncounted.changed_packed(UNCOUNTED, out);
        let next = self.cutoff();
        let prev = std::mem::replace(&mut self.kept_cutoff, next);
        let points = self.points.changed_by_key_where(POINTS, out, put_points, |_, points| points.last().is_some_and(|p| next.is_some_and(|c| p.hour < c)));
        let holders = self.holders.changed_by_key_where(HOLDERS, out, put_holder, |_, &(from, _)| next.is_some_and(|c| from < c));
        if !(first && bank && uncounted && points && holders) {
            return false;
        }
        if self.measure == Measure::Total {
            return true;
        }
        match (prev, next) {
            (Some(p), Some(n)) if n == p => true,
            (Some(p), Some(n)) if n > p => {
                for &(_, key) in self.point_last.range((p, 0)..(n, 0)) {
                    if let Some(pts) = self.points.get(&key) {
                        let rec = handover::bytes(|w| {
                            handover::StateKey::put(key, w);
                            put_points(pts, w);
                        });
                        out(handover::key(POINTS, Kept::<u64, Points>::stable_key(&key)), Some(rec.as_slice()));
                    }
                }
                for &(_, slot) in self.holder_from.range((p, 0)..(n, 0)) {
                    if let Some(holder) = self.holders.get(&slot) {
                        let rec = handover::bytes(|w| {
                            handover::StateKey::put(slot, w);
                            put_holder(holder, w);
                        });
                        out(handover::key(HOLDERS, Kept::<u32, (i32, Vec<u32>)>::stable_key(&slot)), Some(rec.as_slice()));
                    }
                }
                true
            }
            (None, None) => true,
            _ => false,
        }
    }

    fn shed(&mut self) {
        self.points.rewrite_values_in_place(|pts| {
            if pts.capacity() > pts.len().saturating_add(4) {
                pts.shrink_to_fit();
            }
        });
    }

    fn next_wake(&self) -> Option<i32> {
        None
    }
}

impl Produced {
    fn settle(&mut self) {
        self.reads.settle();
        self.points.settle();
        self.holders.settle();
        self.bank.settle();
        self.uncounted.settle();
    }
}
