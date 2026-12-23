use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::fold::{self, Hour, In, Input, Seed};
use dataset::rows::reason;
use dataset::stream::{Dark, Reading};
use dataset::stream_out::SeriesOut;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Instance, Kind, Shape, State, Stream, StreamDataset, handover};
use replay_data::rows::TableId;
use views::common::{COUNTRIES, FOLLOW, TOP};
use views::series::{self, HOLDERS, KEY, LABELS, Labels, Lines, LogWindow, Look, MarkerEntry, MarkerSet, OPTIONS, part_key, split};
use views::{Beside, Family, Gain, OptionKind, OptionSpec, Options, Population, Program, Read, Slice, Stepping, View};
use widget_models::bars::{BarsBuilder, BarsModel, Who as BarWho};
use widget_data::model::{Cell, Paint, Valid};
use widget_data::{ColourRole, Direction, Fixed, Format, NumberFormat, Percent, Text, TextValue, Value};
use widget_models::time_chart::{Form, TimeChartModel};

pub(crate) const PART_CONTRIBUTION: u32 = 0;
pub(crate) const PART_TOTAL: u32 = 1;
pub(crate) const PART_SHARE: u32 = 2;
pub(crate) const PART_SUM: u32 = 3;
pub(crate) const SUM_SHOWN_FROM: i64 = 5_000;
pub(crate) const WORLD_SLOT: u64 = 0;
pub(crate) const WORLD_SCALE_FACTOR: i64 = 100;
pub const FIXED5: u8 = 5;

pub const ABSENT: &str = "World tension was not recorded for this country at this hour";
pub(crate) const CONTRIBUTION_MISSING: &str = "The country's threat contribution was not recorded at this hour";
pub const TOTAL_MISSING: &str = "World tension was not recorded at this hour";
pub(crate) const NO_WORLD_ROW: &str = "World tension was not recorded at this hour";
pub const OVERFLOW: &str = "World tension overflows the stored percentage-point scale";
pub(crate) const SUM_UNKNOWN: &str = "The sum of threat contributions was not recorded at this hour";
pub(crate) const NO_SUM_ROW: &str = "World tension totals were not recorded at this hour";
pub const NO_SHARE: &str = "Threat contributions sum to zero or less at this hour, so no share is defined";
pub(crate) const SHARE_OVERFLOW: &str = "The country's share of world tension overflows the stored percentage-point scale";
const NOT_SERIES_STATE: &str = "This race reads a series at the playhead, and its table holds no series keys";
const NO_COUNTRY_READING: &str = "The recording holds no world tension contribution for this country at this hour.";

pub const CONTRIBUTION: ColumnSpec = ColumnSpec::new("contribution", CellKind::Value, "Signed threat contribution of the country in this holder slot, in percentage points (hundred-thousandths)")
    .label("Contribution To World Tension")
    .unit("%")
    .decimals(FIXED5);

pub const TOTAL: ColumnSpec = ColumnSpec::new("total", CellKind::Value, "World tension shown by the game, scaled to percentage points (hundred-thousandths, 100 times WorldTension.total_raw)")
    .label("World Tension")
    .unit("%")
    .decimals(FIXED5);

pub const SHARE: ColumnSpec = ColumnSpec::new("share", CellKind::Value, "The country's share of the world tension the game shows: its signed contribution times world tension over the sum of every contribution (ThreatTotals.sum), in percentage points (hundred-thousandths)")
    .label("Share Of World Tension")
    .unit("%")
    .decimals(FIXED5);

pub const SUM: ColumnSpec = ColumnSpec::new("sum", CellKind::Value, "The sum of every country's signed threat contribution before the game caps world tension (ThreatTotals.sum), in percentage points (hundred-thousandths); held on the world slot only while it differs from world tension by at least 0.05 points")
    .label("Uncapped Sum")
    .unit("%")
    .decimals(FIXED5);

pub(crate) static TENSION: Descriptor = Descriptor {
    name: "world.tension",
    version: 3,
    title: "World tension and country contributions",
    shape: Shape::Series,
    key: "(slot << 32) | part: part 0 is a country's signed threat contribution keyed by holder slot (the slot of world.holders and world.countries); part 1 on slot 0 is the capped world tension total; part 2 is the country's share of world tension, keyed like part 0; part 3 on slot 0 is the uncapped sum of every contribution (ThreatTotals.sum), held only while it differs from world tension by at least 0.05 percentage points",
    columns: &[CONTRIBUTION, TOTAL, SHARE, SUM],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "An hour whose ThreatCountryAggregates table is not complete, or that no session recorded, is dark; when WorldTension is not complete or holds no row while ThreatCountryAggregates is complete, part 1 is marked not recorded naming why; a share is not recorded, naming why, while the country's contribution, world tension or the recorded sum of contributions (ThreatTotals) is not, or while that sum is zero or less and anything is nonzero; a country without a row in ThreatCountryAggregates is absent, never zero",
};

const INPUTS: [Input; 3] = [
    Input { table: TableId::ThreatCountryAggregates, columns: &["total_raw"], keyed: false },
    Input { table: TableId::WorldTension, columns: &["total_raw"], keyed: false },
    Input { table: TableId::ThreatTotals, columns: &["sum"], keyed: false },
];

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &TENSION,
    inputs: &INPUTS,
    kind: Kind::Series,
    seed: Seed::HourBefore,
    open,
    stored: dataset::Stored::Form(dataset::form::Form::new(dataset::form::Shape::Total, dataset::form::Carry::Local, dataset::form::Served::Windows)),
};

fn open(_: &Instance, _: &Facts) -> Box<dyn Stream> {
    Box::new(WorldTensionStream::new())
}

type Known = Result<i64, Arc<str>>;

struct WorldTensionStream {
    out: SeriesOut,
    agg_total: usize,
    world_total: usize,
    threat_sum: usize,
    contributions: BTreeMap<u64, Option<i64>>,
    total: Known,
    sum: Known,
}

pub fn share(contribution: Option<i64>, total: &Known, sum: &Known) -> Reading {
    let Some(raw) = contribution else { return Reading::Missing(Arc::from(CONTRIBUTION_MISSING)) };
    let total = match total {
        Ok(total) => i128::from(*total),
        Err(why) => return Reading::Missing(Arc::clone(why)),
    };
    let sum = match sum {
        Ok(sum) => i128::from(*sum),
        Err(why) => return Reading::Missing(Arc::clone(why)),
    };
    if sum <= 0 {
        return if sum == 0 && total == 0 && raw == 0 { Reading::Value(0) } else { Reading::Missing(Arc::from(NO_SHARE)) };
    }
    let product = i128::from(raw) * total;
    let rounded = (2 * product + product.signum() * sum) / (2 * sum);
    i64::try_from(rounded).map_or_else(|_| Reading::Missing(Arc::from(SHARE_OVERFLOW)), Reading::Value)
}

fn one_row(table: &In<'_>) -> Option<u32> {
    let rows = table.rows();
    rows.iter().find(|&&(_, k)| k == 0).or_else(|| rows.first()).map(|&(row, _)| row)
}

impl WorldTensionStream {
    fn new() -> Self {
        Self {
            out: SeriesOut::new(ABSENT),
            agg_total: fold::column(TableId::ThreatCountryAggregates, "total_raw"),
            world_total: fold::column(TableId::WorldTension, "total_raw"),
            threat_sum: fold::column(TableId::ThreatTotals, "sum"),
            contributions: BTreeMap::new(),
            total: Err(Arc::from(TOTAL_MISSING)),
            sum: Err(Arc::from(SUM_UNKNOWN)),
        }
    }

    fn set_contribution(&mut self, agg: &In<'_>, row: u32, key: u128) {
        let slot = u64::from(key as u32);
        if slot == WORLD_SLOT {
            return;
        }
        let value = agg.number(self.agg_total, row);
        let reading = match value {
            Some(v) => Reading::Value(v),
            None => Reading::Missing(Arc::from(CONTRIBUTION_MISSING)),
        };
        self.out.set(part_key(slot, PART_CONTRIBUTION), reading);
        self.contributions.insert(slot, value);
    }

    fn remove(&mut self, slot: u64) {
        self.out.gone(part_key(slot, PART_CONTRIBUTION));
        self.out.gone(part_key(slot, PART_SHARE));
        self.contributions.remove(&slot);
    }

    fn set_world(&mut self, world: &In<'_>) {
        self.total = if !world.complete() {
            Err(Arc::from(world.refusal()))
        } else {
            match one_row(world) {
                None => Err(Arc::from(NO_WORLD_ROW)),
                Some(row) => match world.number(self.world_total, row) {
                    Some(raw) => raw.checked_mul(WORLD_SCALE_FACTOR).ok_or_else(|| Arc::from(OVERFLOW)),
                    None => Err(Arc::from(TOTAL_MISSING)),
                },
            }
        };
        let reading = match &self.total {
            Ok(scaled) => Reading::Value(*scaled),
            Err(why) => Reading::Missing(Arc::clone(why)),
        };
        self.out.set(part_key(WORLD_SLOT, PART_TOTAL), reading);
    }

    fn set_sum(&mut self, totals: &In<'_>) {
        self.sum = if !totals.complete() {
            Err(Arc::from(totals.refusal()))
        } else {
            match one_row(totals) {
                None => Err(Arc::from(NO_SUM_ROW)),
                Some(row) => totals.number(self.threat_sum, row).ok_or_else(|| Arc::from(SUM_UNKNOWN)),
            }
        };
    }

    fn set_uncapped(&mut self) {
        let key = part_key(WORLD_SLOT, PART_SUM);
        match (&self.sum, &self.total) {
            (Ok(sum), Ok(total)) if sum.abs_diff(*total) >= SUM_SHOWN_FROM.unsigned_abs() => self.out.set(key, Reading::Value(*sum)),
            _ => self.out.gone(key),
        }
    }

    fn set_shares(&mut self) {
        for (&slot, &contribution) in &self.contributions {
            self.out.set(part_key(slot, PART_SHARE), share(contribution, &self.total, &self.sum));
        }
    }
}

impl Stream for WorldTensionStream {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        let agg = at.input(0);
        let world = at.input(1);
        let totals = at.input(2);
        if !agg.complete() {
            self.out.dark(Dark::Blind(Arc::from(agg.refusal())));
            self.contributions.clear();
            return;
        }
        let lit_or_whole = self.out.lit() || (agg.whole && !agg.resumed);
        let mut changed = lit_or_whole;
        if lit_or_whole {
            let listed = agg.rows();
            let present: BTreeSet<u64> = listed.iter().map(|&(_, k)| u64::from(k as u32)).filter(|&slot| slot != WORLD_SLOT).collect();
            let gone: Vec<u64> = self.contributions.keys().copied().filter(|slot| !present.contains(slot)).collect();
            for slot in gone {
                self.remove(slot);
            }
            for (row, key) in listed {
                self.set_contribution(&agg, row, key);
            }
        } else {
            if agg.resumed {
                self.contributions = agg.rows().into_iter().map(|(row, key)| (u64::from(key as u32), agg.number(self.agg_total, row))).filter(|&(slot, _)| slot != WORLD_SLOT).collect();
            }
            for &(_, key) in agg.deleted() {
                self.remove(u64::from(key as u32));
                changed = true;
            }
            for (row, key) in agg.touched() {
                self.set_contribution(&agg, row, key);
                changed = true;
            }
        }
        if lit_or_whole || world.whole || world.moved || !world.quiet() {
            self.set_world(&world);
            changed = true;
        }
        if lit_or_whole || totals.whole || totals.moved || !totals.quiet() {
            self.set_sum(&totals);
            changed = true;
        }
        if changed {
            self.set_shares();
            self.set_uncapped();
        }
    }

    fn gap(&mut self, hour: i32, why: &str) {
        self.out.begin(hour);
        self.out.dark(Dark::Gap(Arc::from(why)));
        self.contributions.clear();
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.out.export(handover::SERIES, out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::SERIES])?;
        self.out.import(handover::SERIES, records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        self.out.changed(handover::SERIES, out)
    }
}

const SIGNED_PERCENT: Format = Format::Number(NumberFormat { decimals: 1, fixed: true, signed: true, percent: Percent::Points, unit: None });

pub(crate) const LINES_LOOK: Look = Look { measure: "Contribution To World Tension", format: SIGNED_PERCENT, decimals: FIXED5, step: true, absent: ABSENT };


const PERCENT: Format = Format::Number(NumberFormat { decimals: 1, fixed: true, signed: false, percent: Percent::Points, unit: None });

pub const SHARE_LOOK: Look = Look { measure: "Share Of World Tension", format: PERCENT, decimals: FIXED5, step: true, absent: ABSENT };

pub const UNIT: &str = "World Tension";
const FULL_TENSION: i128 = 100;

const STACK_OPTIONS: &[OptionSpec] = &[views::common::SHOWN, FOLLOW, COUNTRIES, views::chart::AREA_CHART[0], views::chart::AREA_CHART[1], views::chart::LEGEND, views::chart::HIDDEN];
const STACK_READS: &[Read] = &[Read { dataset: &TENSION, params: &[] }, HOLDERS];

pub const MARKERS: OptionSpec = OptionSpec { name: "markers", label: "Threat Markers", kind: OptionKind::Toggle { default: true } };

const HISTORY_READS: &[Read] = &[
    Read { dataset: &TENSION, params: &[] },
    HOLDERS,
    Read { dataset: &crate::threat_events::THREAT_EVENTS, params: &[] },
];
const HISTORY_OPTIONS: &[OptionSpec] = &[TOP, FOLLOW, COUNTRIES, MARKERS, views::chart::LEGEND, views::chart::HIDDEN];
const RACE_READS: &[Read] = &[Read { dataset: &TENSION, params: &[] }, LABELS];

fn allowed_slots(options: &Options, labels: &Labels) -> Option<BTreeSet<u64>> {
    let chosen = options.countries(COUNTRIES.name);
    if chosen.is_empty() {
        return None;
    }
    let mut slots = BTreeSet::new();
    for tag in chosen {
        slots.extend(labels.slots(tag));
    }
    Some(slots)
}

fn threat_delta_raw(cell: &Cell) -> Option<i64> {
    let fixed = cell.value()?.measured()?;
    let scale = fixed.scale();
    let units = i64::try_from(fixed.units()).ok()?;
    match scale.cmp(&FIXED5) {
        std::cmp::Ordering::Equal => Some(units),
        std::cmp::Ordering::Less => units.checked_mul(10i64.pow(u32::from(FIXED5 - scale))),
        std::cmp::Ordering::Greater => Some(units / 10i64.pow(u32::from(scale - FIXED5))),
    }
}

fn threat_paint(delta: Option<i64>) -> Paint {
    match delta {
        Some(v) if v > 0 => Paint::Role(ColourRole::Negative),
        Some(v) if v < 0 => Paint::Role(ColourRole::Positive),
        _ => Paint::Role(ColourRole::Warning),
    }
}

fn threat_marker_from_cells(
    id: u64,
    observed: i32,
    cells: &[Cell],
    history: &[dataset::log::Child],
    labels: &Labels,
    filter: Option<&BTreeSet<u64>>,
) -> Option<(i32, Option<i64>, u64, TextValue, Option<widget_data::Art>)> {
    let slot = cells.get(crate::threat_events::SLOT).and_then(series::int_cell).and_then(|v| u64::try_from(v).ok());
    if let Some(allowed) = filter
        && slot.is_none_or(|s| !allowed.contains(&s))
    {
        return None;
    }
    let at = cells.get(crate::threat_events::CREATED).and_then(series::int_cell).and_then(|v| i32::try_from(v).ok())?;
    let reading = if observed <= at { Some(cells) } else { history.last().filter(|child| child.hour <= at).map(|child| child.cells.as_slice()) };
    let added = reading.and_then(|row| row.get(crate::threat_events::ADDED)).and_then(threat_delta_raw);
    let reason_text = cells
        .get(crate::threat_events::REASON)
        .and_then(Cell::text)
        .cloned()
        .unwrap_or_else(|| TextValue::NotRecorded(reason(crate::threat_events::MISSING_REASON)));
    let art = slot.and_then(|s| labels.who(s).2);
    Some((at, added, id, reason_text, art))
}

fn threat_texts(reason_text: TextValue, delta: Option<i64>, count: usize) -> (TextValue, Option<TextValue>) {
    let (title, detail) = match &reason_text {
        TextValue::Known(lead) => game_model::chart_markers::format_threat_group(lead.as_str(), delta, count),
        _ => game_model::chart_markers::format_threat_group("", delta, count),
    };
    let detail = detail.and_then(|text| Text::new(text).ok()).map(TextValue::Known);
    match reason_text {
        TextValue::Known(_) => (Text::new(title).map_or_else(|_| TextValue::NotRecorded(reason(crate::threat_events::MISSING_REASON)), TextValue::Known), detail),
        other => (other, detail),
    }
}

fn threat_markers(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> MarkerSet {
    if !options.toggle(MARKERS.name) {
        return MarkerSet::default();
    }
    let page = match series::log_window(beside, &crate::threat_events::THREAT_EVENTS, hour) {
        LogWindow::None => return MarkerSet::default(),
        LogWindow::Without(why) => return series::without_marker_gap(slice.window.first, hour, &why),
        LogWindow::Page(page) => page,
    };
    let labels = Labels::of(beside);
    let filter = allowed_slots(options, &labels);
    let mut by_hour: BTreeMap<i32, Vec<(Option<i64>, u64, TextValue, Option<widget_data::Art>)>> = BTreeMap::new();
    for row in &page.rows {
        let occ = &row.occurrence;
        if let Some((at, added, id, reason_text, art)) = threat_marker_from_cells(occ.id, occ.amended.unwrap_or(occ.born), &occ.cells, &occ.children, &labels, filter.as_ref()) {
            by_hour.entry(at).or_default().push((added, id, reason_text, art));
        }
    }
    let mut markers = Vec::with_capacity(by_hour.len());
    for (at, mut group) in by_hour {
        group.sort_by(|a, b| b.0.map(i64::abs).unwrap_or(-1).cmp(&a.0.map(i64::abs).unwrap_or(-1)).then_with(|| a.1.cmp(&b.1)));
        let count = group.len();
        let (delta, id, reason_text, art) = group.into_iter().next().expect("non-empty group");
        let (title, detail) = threat_texts(reason_text, delta, count);
        markers.push(MarkerEntry { key: format!("threat:{at}:{id}"), hour: at, title, detail, art, paint: Some(threat_paint(delta)) });
    }
    MarkerSet { markers, gaps: series::log_marker_gaps(&page) }
}

fn step_threat_birth(
    at: i32,
    birth: &dataset::log::Birth,
    labels: &Labels,
    filter: Option<&BTreeSet<u64>>,
) -> Option<MarkerEntry> {
    let (hour, delta, id, reason_text, art) = threat_marker_from_cells(birth.id, at, &birth.cells, &birth.children, labels, filter)?;
    let (title, detail) = threat_texts(reason_text, delta, 1);
    Some(MarkerEntry { key: format!("threat:{hour}:{id}"), hour, title, detail, art, paint: Some(threat_paint(delta)) })
}

fn lines_project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    let markers = threat_markers(options, slice, beside, hour);
    series::chart_marked(&LINES_LOOK, &Lines::part(options, beside, PART_CONTRIBUTION), slice, hour, &markers)
}

fn lines_step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    let lines = Lines::part(options, beside, PART_CONTRIBUTION);
    let filter = allowed_slots(options, &lines.labels);
    series::step_with_log_markers(
        &LINES_LOOK,
        &lines,
        slice,
        beside,
        &crate::threat_events::THREAT_EVENTS,
        options.toggle(MARKERS.name),
        model,
        gains,
        hour,
        |at, birth| step_threat_birth(at, birth, &lines.labels, filter.as_ref()),
    ).map_err(views::not_recorded)
}

const WORLD_FACTS: &[series::Fact] = &[
    series::Fact { part: PART_TOTAL, label: TOTAL.label, format: PERCENT, decimals: FIXED5 },
    series::Fact { part: PART_SUM, label: "Uncapped Sum", format: PERCENT, decimals: FIXED5 },
];

fn stack_lines(options: &Options, beside: &Beside<'_>) -> Lines {
    Lines::part(options, beside, PART_SHARE).with_other(series::OTHER).unit(UNIT).with_world_facts(WORLD_SLOT, WORLD_FACTS)
}

fn stack_project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    let mut model = series::chart(&SHARE_LOOK, &stack_lines(options, beside), slice, hour)?.into_model();
    model.spec.0.form = Form::Stacked;
    model.spec.0.headline_fact = Some(TOTAL.label.into());
    model.spec.0.area = true;
    model.spec.0.axis.full = Some(Fixed::integer(FULL_TENSION));
    Valid::new(model).map_err(views::not_built)
}

fn stack_step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    series::step(&SHARE_LOOK, &stack_lines(options, beside), slice, model, gains, hour)
}

pub(crate) fn race_bars(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    views::recorded(state)?;
    let t = &state.table;
    let key_col = t.column(KEY).ok_or(NOT_SERIES_STATE).map_err(views::not_recorded)?;
    let val_col = t.column(CONTRIBUTION.key).ok_or(NOT_SERIES_STATE).map_err(views::not_recorded)?;
    let mut by_slot: BTreeMap<u64, Value> = BTreeMap::new();
    for row in t.rows() {
        let Some(raw) = row.cells[key_col].int().map(|k| k as u64) else { continue };
        let (slot, part) = split(raw);
        if part != PART_CONTRIBUTION {
            continue;
        }
        let val = row.cells[val_col].value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(CONTRIBUTION_MISSING)));
        by_slot.insert(slot, val);
    }
    let labels = Labels::of(beside);
    let chosen = options.countries(COUNTRIES.name);
    let follow = options.country(FOLLOW.name);
    let mut requested: Vec<&str> = Vec::new();
    for tag in chosen.iter().map(|s| &**s).chain(follow) {
        if !requested.contains(&tag) {
            requested.push(tag);
        }
    }
    let mut kept_slots: BTreeSet<u64> = BTreeSet::new();
    let mut missing_rows: Vec<(String, Value)> = Vec::new();
    let mut followed_key: Option<String> = None;
    let mut followed_slot: Option<u64> = None;
    for tag in requested {
        let held = labels.slots(tag);
        let present: Vec<u64> = held.into_iter().filter(|slot| by_slot.contains_key(slot)).collect();
        let resolved = match present.as_slice() {
            [one] => {
                kept_slots.insert(*one);
                if follow == Some(tag) {
                    followed_slot = Some(*one);
                }
                labels.row_key(*one).unwrap_or_else(|| format!("#{one}"))
            }
            [] => {
                missing_rows.push((tag.to_owned(), Value::NotRecorded(reason(NO_COUNTRY_READING))));
                tag.to_owned()
            }
            many => {
                let names: Vec<String> = many.iter().map(|s| labels.row_key(*s).unwrap_or_else(|| format!("#{s}"))).collect();
                let why = format!("{tag} is held by {} countries at this hour ({}); choose one of them.", many.len(), names.join(", "));
                missing_rows.push((tag.to_owned(), Value::NotApplicable(reason(&why))));
                tag.to_owned()
            }
        };
        if follow == Some(tag) {
            followed_key = Some(resolved);
        }
    }
    let slots: Vec<u64> = if chosen.is_empty() {
        by_slot
            .iter()
            .filter(|&(&slot, val)| !labels.vacant(slot) && !labels.shared(slot) && (Some(slot) == followed_slot || !val.is_nothing()))
            .map(|(&slot, _)| slot)
            .collect()
    } else {
        kept_slots.into_iter().collect()
    };
    let mut b = BarsBuilder::net(hour, "Contribution To World Tension", SIGNED_PERCENT, ("In", "Out"), Format::Integer);
    b.sorted(Direction::Descending).ranked();
    if chosen.is_empty()
        && let Some(top) = options.count(TOP.name)
    {
        b.top(top);
    }
    if let Some(ref key) = followed_key {
        b.follow(key);
    }
    b.emphasis(options.emphasis());
    for slot in slots {
        let row_key = labels.row_key(slot).unwrap_or_else(|| format!("#{slot}"));
        b.row(&row_key, series::bar_who(&labels, slot), by_slot[&slot].clone());
    }
    for (tag, val) in missing_rows {
        b.row(&tag, series::pinned_who(&labels, &tag), val);
    }
    let shared: Vec<Value> = by_slot.iter().filter(|(slot, _)| labels.shared(**slot)).map(|(_, v)| v.clone()).collect();
    if chosen.is_empty() && series::real(&shared) {
        let total = Value::sum(shared.iter()).unwrap_or_else(|_| Value::NotRecorded(reason(CONTRIBUTION_MISSING)));
        b.row(series::UNATTRIBUTED_KEY, BarWho::unpainted(series::unattributed_name()), total);
    }
    b.build().map_err(views::not_built)
}

pub static LINES: View = View {
    kind: "world-tension",
    view: "lines",
    title: "World Tension",
    label: "Contribution Lines",
    family: Family::TimeChart,
    reads: HISTORY_READS,
    options: HISTORY_OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project: lines_project, step: lines_step, trailing: |_| None }),
};

pub static RACE: View = View {
    kind: "world-tension",
    view: "race",
    title: "World Tension",
    label: "Contributions Race",
    family: Family::Bars,
    reads: RACE_READS,
    options: OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Bars(race_bars)),
};

pub(crate) static TENSION_STACK: View = View {
    kind: "world-tension",
    view: "tension",
    title: "World Tension",
    label: "Contributions Over Time",
    family: Family::TimeChart,
    reads: STACK_READS,
    options: STACK_OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project: stack_project, step: stack_step, trailing: views::chart::trailing }),
};
