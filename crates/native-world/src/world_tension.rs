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

pub const PART_CONTRIBUTION: u32 = 0;
pub const PART_TOTAL: u32 = 1;
pub const PART_SHARE: u32 = 2;
pub const PART_SUM: u32 = 3;
pub const SUM_SHOWN_FROM: i64 = 5_000;
pub const WORLD_SLOT: u64 = 0;
pub const WORLD_SCALE_FACTOR: i64 = 100;
pub const FIXED5: u8 = 5;

pub const ABSENT: &str = "World tension was not recorded for this country at this hour";
pub const CONTRIBUTION_MISSING: &str = "The country's threat contribution was not recorded at this hour";
pub const TOTAL_MISSING: &str = "World tension was not recorded at this hour";
pub const NO_WORLD_ROW: &str = "World tension was not recorded at this hour";
pub const OVERFLOW: &str = "World tension overflows the stored percentage-point scale";
pub const SUM_UNKNOWN: &str = "The sum of threat contributions was not recorded at this hour";
pub const NO_SUM_ROW: &str = "World tension totals were not recorded at this hour";
pub const NO_SHARE: &str = "Threat contributions sum to zero or less at this hour, so no share is defined";
pub const SHARE_OVERFLOW: &str = "The country's share of world tension overflows the stored percentage-point scale";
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

pub static TENSION: Descriptor = Descriptor {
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

pub const LINES_LOOK: Look = Look { measure: "Contribution To World Tension", format: SIGNED_PERCENT, decimals: FIXED5, step: true, absent: ABSENT };

pub const STACK_LOOK: Look = Look { measure: "Contribution To World Tension", format: SIGNED_PERCENT, decimals: FIXED5, step: true, absent: ABSENT };

const PERCENT: Format = Format::Number(NumberFormat { decimals: 1, fixed: true, signed: false, percent: Percent::Points, unit: None });

pub const SHARE_LOOK: Look = Look { measure: "Share Of World Tension", format: PERCENT, decimals: FIXED5, step: true, absent: ABSENT };

pub const UNIT: &str = "World Tension";
const FULL_TENSION: i128 = 100;

const STACK_OPTIONS: &[OptionSpec] = &[views::common::SHOWN, FOLLOW, COUNTRIES, views::chart::AREA_CHART[0], views::chart::AREA_CHART[1], views::chart::LINES_LEGEND, views::chart::HIDDEN];
const STACK_READS: &[Read] = &[Read { dataset: &TENSION, params: &[] }, HOLDERS];

pub const MARKERS: OptionSpec = OptionSpec { name: "markers", label: "Threat Markers", kind: OptionKind::Toggle { default: true } };

const HISTORY_READS: &[Read] = &[
    Read { dataset: &TENSION, params: &[] },
    HOLDERS,
    Read { dataset: &crate::threat_events::THREAT_EVENTS, params: &[] },
];
const HISTORY_OPTIONS: &[OptionSpec] = &[TOP, FOLLOW, COUNTRIES, MARKERS];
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

const UNCAPPED: &[series::Fact] = &[series::Fact { part: PART_SUM, label: "Uncapped Sum", format: PERCENT, decimals: FIXED5 }];

fn stack_lines(options: &Options, beside: &Beside<'_>) -> Lines {
    Lines::part(options, beside, PART_SHARE).with_other(series::OTHER).unit(UNIT).with_world_facts(WORLD_SLOT, UNCAPPED)
}

fn stack_project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    let mut model = series::chart(&SHARE_LOOK, &stack_lines(options, beside), slice, hour)?.into_model();
    model.spec.0.form = Form::Stacked;
    model.spec.0.area = true;
    model.spec.0.axis.full = Some(Fixed::integer(FULL_TENSION));
    Valid::new(model).map_err(views::not_built)
}

fn stack_step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    series::step(&SHARE_LOOK, &stack_lines(options, beside), slice, model, gains, hour)
}

pub fn race_bars(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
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
    group: "Diplomacy",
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
    group: "Diplomacy",
    label: "Contributions Race",
    family: Family::Bars,
    reads: RACE_READS,
    options: OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Bars(race_bars)),
};

pub static TENSION_STACK: View = View {
    kind: "world-tension",
    view: "tension",
    title: "World Tension",
    group: "Diplomacy",
    label: "Contributions Over Time",
    family: Family::TimeChart,
    reads: STACK_READS,
    options: STACK_OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project: stack_project, step: stack_step, trailing: views::chart::trailing }),
};

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use dataset::level::{Held, RECORDED};
    use dataset::testing::{Campaign, holder, recording, snapshot};
    use dataset::{Registration, State};
    use replay_data::rows::{Recorded, TableId, TagNameRow, ThreatCountryAggregateRow, ThreatSourceRow, ThreatTotalRow, WorldTensionRow};
    use timeline::Span;
    use views::{Base, Beside, Family, Gain, OptionValue, Side, Slice, Window};
    use widget_data::model::{Cell, Column, Paint, RowKey, Table};
    use widget_data::{Fixed, Text, TextValue, Value};

    use super::*;

    fn campaign() -> Campaign {
        let recording = recording(1, |synthetic, h| {
            let holders = if h < 12 {
                vec![holder("K00", 0, 4, 100), holder("K01", 1, 1, 101), holder("K02", 2, 2, 102)]
            } else {
                vec![holder("K03", 3, 4, 103), holder("K01", 1, 1, 101), holder("K02", 2, 2, 102)]
            };
            snapshot(synthetic, TableId::TagHolders, &holders);
            snapshot(synthetic, TableId::TagNames, &[
                TagNameRow { number: 0, tag: b"K00".to_vec() },
                TagNameRow { number: 1, tag: b"K01".to_vec() },
                TagNameRow { number: 2, tag: b"K02".to_vec() },
                TagNameRow { number: 3, tag: b"K03".to_vec() },
            ]);
            if h == 7 {
                return;
            }
            let mut sources = Vec::new();
            if (3..9).contains(&h) {
                sources.push(ThreatSourceRow { ordinal: 0, country: 101, date: 3, reason: b"Border clash".to_vec(), final_raw: if h < 5 { 500_000 } else { 750_000 }, ..Default::default() });
                sources.push(ThreatSourceRow { ordinal: 1, country: 101, date: 2, reason: b"Earlier claim".to_vec(), final_raw: 300_000, ..Default::default() });
            }
            snapshot(synthetic, TableId::ThreatSources, &sources);
            let mut aggs = vec![
                ThreatCountryAggregateRow { country_slot: 0, total_raw: 0 },
                ThreatCountryAggregateRow { country_slot: 4, total_raw: 1_500_000 + i64::from(h) * 50_000 },
                ThreatCountryAggregateRow { country_slot: 1, total_raw: -350_000 },
            ];
            if h < 10 {
                aggs.push(ThreatCountryAggregateRow { country_slot: 2, total_raw: 0 });
            }
            snapshot(synthetic, TableId::ThreatCountryAggregates, &aggs);
            if h != 3 {
                let sum: i64 = aggs.iter().map(|row| row.total_raw).sum();
                let sum = if h == 4 { Recorded::NotRecorded } else { Recorded::Value(sum) };
                snapshot(synthetic, TableId::ThreatTotals, &[ThreatTotalRow { sum }]);
            }
            if h != 5 {
                let total_raw = match h {
                    6 => i64::MAX,
                    2 => 5_750,
                    _ => 11_500 + i64::from(h) * 500,
                };
                snapshot(synthetic, TableId::WorldTension, &[WorldTensionRow { total_raw, source_count: 2, country_aggregate_count: 2 }]);
            }
        });
        let stretches = vec![(0, 0, 14), (0, 17, 21)];
        Campaign { facts: dataset::Facts::default(), recording, stretches, span: Span::new(0, 21).unwrap(), witnessed: BTreeMap::new() }
    }

    fn instance() -> Instance {
        TENSION.instance(TENSION.defaults())
    }

    #[test]
    fn world_tension_dataset_records_signed_contributions_world_total_refusals_and_gaps() {
        let campaign = campaign();
        let series = dataset_fixtures::series(&campaign, Registration::Stream(&DATASET), &instance());

        assert_eq!(series.dark(0), None);
        assert_eq!(series.at(0, part_key(4, PART_CONTRIBUTION)), Held::Value(1_500_000));
        assert_eq!(series.at(0, part_key(1, PART_CONTRIBUTION)), Held::Value(-350_000));
        assert_eq!(series.at(0, part_key(2, PART_CONTRIBUTION)), Held::Value(0));
        assert_eq!(series.at(0, part_key(WORLD_SLOT, PART_TOTAL)), Held::Value(1_150_000));
        assert_eq!((series.at(0, part_key(0, PART_CONTRIBUTION)), series.at(0, part_key(0, PART_SHARE))), (Held::Absent, Held::Absent), "slot 0 is the game's zero country, never a country: its row is no contribution, and slot 0 holds only the world's total");
        assert_eq!(series.at(0, part_key(4, PART_SHARE)), Held::Value(1_500_000), "uncapped tension: shares equal contributions");

        assert_eq!(series.at(2, part_key(WORLD_SLOT, PART_TOTAL)), Held::Value(575_000));
        assert_eq!(series.at(2, part_key(4, PART_SHARE)), Held::Value(736_000), "1.6M of a 1.25M sum, scaled to 575k of world tension");
        assert_eq!(series.at(2, part_key(1, PART_SHARE)), Held::Value(-161_000));
        assert_eq!(series.at(2, part_key(2, PART_SHARE)), Held::Value(0));
        assert_eq!(series.at(0, part_key(WORLD_SLOT, PART_SUM)), Held::Absent, "a sum equal to world tension adds nothing to the hover");
        assert_eq!(series.at(2, part_key(WORLD_SLOT, PART_SUM)), Held::Value(1_250_000), "the uncapped sum of contributions where the game caps world tension below it");
        assert_eq!(series.at(4, part_key(WORLD_SLOT, PART_SUM)), Held::Absent, "no sum is held while ThreatTotals holds none");
        assert!(matches!(series.at(3, part_key(4, PART_SHARE)), Held::Missing(why) if why.ends_with("not recorded at this hour")), "{:?}", series.at(3, part_key(4, PART_SHARE)));
        assert_eq!(series.at(3, part_key(4, PART_CONTRIBUTION)), Held::Value(1_650_000), "a missing sum withholds only the share");
        assert!(matches!(series.at(4, part_key(1, PART_SHARE)), Held::Missing(why) if why.as_ref() == SUM_UNKNOWN));
        assert!(matches!(series.at(5, part_key(4, PART_SHARE)), Held::Missing(why) if why.ends_with("not recorded at this hour")));
        assert_eq!(series.at(8, part_key(4, PART_SHARE)), Held::Value(1_900_000), "shares come back once every input is recorded");

        assert_eq!(series.dark(5), None, "missing WorldTension does not blind country contributions");
        assert_eq!(series.at(5, part_key(4, PART_CONTRIBUTION)), Held::Value(1_750_000));
        assert!(matches!(series.at(5, part_key(WORLD_SLOT, PART_TOTAL)), Held::Missing(why) if why.ends_with("not recorded at this hour")));

        assert!(matches!(series.at(6, part_key(WORLD_SLOT, PART_TOTAL)), Held::Missing(why) if why.as_ref() == OVERFLOW));

        assert!(matches!(series.dark(7), Some(Dark::Blind(why)) if why.ends_with("not recorded at this hour")), "incomplete ThreatCountryAggregates blinds the hour: {:?}", series.dark(7));

        assert_eq!(series.at(11, part_key(2, PART_CONTRIBUTION)), Held::Absent, "deleted country row becomes absent");
        assert_eq!(series.at(11, part_key(2, PART_SHARE)), Held::Absent, "its share goes with it");

        assert!(matches!(series.dark(15), Some(Dark::Gap(_))), "session gap is dark");
    }

    struct Hours {
        chunks: Vec<Span>,
        hours: Vec<(i32, Vec<u8>)>,
        levels: [Vec<(i32, Vec<u8>)>; dataset::level::LEVELS.len()],
    }

    impl dataset::chart_read::Source for Hours {
        fn chunks(&self) -> &[Span] {
            &self.chunks
        }

        fn hours(&mut self, _: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
            let shows = through.min(self.chunks[0].last());
            self.hours.iter().filter(|(at, _)| (from..=shows).contains(at)).for_each(|(at, bytes)| each(*at, bytes));
            Ok(shows)
        }

        fn level(&mut self, level: usize, _: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
            let span = dataset::level::level_span(self.chunks[0], dataset::level::LEVELS[level]);
            let shows = through.min(span.last());
            self.levels[level].iter().filter(|(at, _)| (from..=shows).contains(at)).for_each(|(at, bytes)| each(*at, bytes));
            Ok(shows)
        }
    }

    fn series_source(last: i32) -> Hours {
        let mut out = SeriesOut::new(ABSENT);
        let hours: Vec<(i32, Vec<u8>)> = (0..=last)
            .map(|h| {
                out.begin(h);
                out.lit();
                out.set(part_key(0, PART_CONTRIBUTION), Reading::Value(1_000_000 + i64::from(h) * 100_000));
                out.set(part_key(1, PART_CONTRIBUTION), Reading::Value(-250_000));
                out.set(part_key(WORLD_SLOT, PART_TOTAL), Reading::Value(750_000 + i64::from(h) * 100_000));
                out.set(part_key(0, PART_SHARE), Reading::Value(1_000_000 + i64::from(h) * 100_000));
                out.set(part_key(1, PART_SHARE), Reading::Value(-250_000));
                if h >= 2 {
                    out.set(part_key(WORLD_SLOT, PART_SUM), Reading::Value(1_250_000));
                }
                let mut bytes = Vec::new();
                if h == 0 {
                    out.take(&mut Vec::new());
                    out.seed(&mut bytes);
                } else {
                    out.take(&mut bytes);
                }
                (h, bytes)
            })
            .collect();
        let chunk = Span::new(0, last).unwrap();
        let levels = dataset::level::build(chunk, &hours).unwrap();
        Hours { chunks: vec![chunk], hours, levels }
    }

    fn holders_state() -> Arc<State> {
        let mut t = Table::new(dataset::holders::HOLDERS.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
        let known = |text: &str| TextValue::Known(Text::new(text).unwrap());
        let int = |v: i64| Cell::Value(Value::known(Fixed::from(v)));
        let row = |name: &str, paint: u8, tag: &str, slot: i64, first: i64, last: Option<i64>| {
            vec![
                Cell::Text(known(name)),
                Cell::Paint(Paint::Series(paint)),
                Cell::Art(dataset::art::flag([tag], tag)),
                Cell::Text(known(tag)),
                int(slot),
                int(first),
                last.map_or(Cell::Empty, int),
            ]
        };
        t.push(RowKey::from("K00#0@0"), row("Kandor", 1, "K00", 0, 0, Some(5))).unwrap();
        t.push(RowKey::from("K03#0@6"), row("Covet", 3, "K03", 0, 6, None)).unwrap();
        t.push(RowKey::from("K01#1@0"), row("Brell", 2, "K01", 1, 0, None)).unwrap();
        Arc::new(State::new(t))
    }

    fn countries_state() -> Arc<State> {
        let mut t = Table::new(dataset::countries::COUNTRIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
        let known = |text: &str| TextValue::Known(Text::new(text).unwrap());
        for (key, name, paint, tag) in [("K00#0", "Kandor", 1, "K00"), ("K01#1", "Brell", 2, "K01"), ("K02#2", "Dren", 4, "K02")] {
            t.push(RowKey::from(key), vec![Cell::Text(known(name)), Cell::Paint(Paint::Series(paint)), Cell::Art(dataset::art::flag([tag], tag)), Cell::Text(known(tag))]).unwrap();
        }
        Arc::new(State::new(t))
    }

    #[test]
    fn world_tension_lines_and_stacked_views_follow_holders_over_time_and_step_identically() {
        assert_eq!((LINES.kind, LINES.view, LINES.title, LINES.label, LINES.group, LINES.family), ("world-tension", "lines", "World Tension", "Contribution Lines", "Diplomacy", Family::TimeChart));
        assert_eq!((TENSION_STACK.kind, TENSION_STACK.view, TENSION_STACK.title, TENSION_STACK.label, TENSION_STACK.group, TENSION_STACK.family), ("world-tension", "tension", "World Tension", "Contributions Over Time", "Diplomacy", Family::TimeChart));
        assert_eq!(LINES.hosted(), Ok(()));
        assert_eq!(TENSION_STACK.hosted(), Ok(()));

        let mut source = series_source(10);
        let read = dataset::chart_read::read(&mut source, None, 0, 9, 0).unwrap();
        let gain_at_10 = Gain::Series(dataset::chart_read::Gain::Hour {
            hour: 10,
            changes: vec![(part_key(0, PART_CONTRIBUTION), Held::Value(2_000_000)), (part_key(WORLD_SLOT, PART_TOTAL), Held::Value(1_750_000))],
        });
        let window = Window::new(Base::Series(Box::new(read)), 0, 9, Vec::new());
        assert!(window.extend(10, vec![(10, gain_at_10.clone())]));
        let slice = Slice { window, through: 10 };
        let sides = [Side::Read(holders_state())];
        let beside = Beside::new(LINES.beside(), &sides);
        let options = LINES.options([]).unwrap();

        let lines_m = lines_project(&options, &slice, &beside, 9).unwrap();
        assert_eq!(lines_m.spec.0.form, Form::Lines);
        assert!(lines_m.has_line(&RowKey::from("K00")), "early slot-0 holder keeps its own line");
        assert!(lines_m.has_line(&RowKey::from("K03")), "later slot-0 holder gets its own line");
        assert!(lines_m.has_line(&RowKey::from("K01")), "negative contributor is drawn");
        assert_eq!(lines_m.looks.len(), 3, "world total part 1 is not mixed into country lines");

        let stack_options = TENSION_STACK.options([]).unwrap();
        assert_eq!(stack_options.count(TOP.name), Some(9), "nine countries until another count is chosen");
        assert!(TENSION_STACK.options.iter().all(|o| o.name != MARKERS.name), "the stack offers no threat markers to switch on");
        let one = TENSION_STACK.options([("top".to_owned(), OptionValue::Count(Some(1)))]).unwrap();
        for (options, drawn) in [(&stack_options, 3), (&one, 3)] {
            let mut stacked = stack_project(options, &slice, &beside, 9).unwrap();
            assert_eq!(stacked.spec.0.form, Form::Stacked);
            assert!(stacked.spec.0.area && stacked.spec.0.end_labels && !stacked.spec.0.legend, "end labels name the layers, so no legend");
            assert_eq!(stacked.spec.0.unit.as_deref(), Some(UNIT));
            assert_eq!(stacked.spec.0.axis.full, Some(Fixed::integer(100)), "the stack tops out at the game's whole world tension, 100%, not at a padded 150%");
            assert!(stacked.marker_hours().is_empty(), "the stack draws no row of threat flags along its time axis");
            assert_eq!(stacked.looks.len(), drawn, "every country's share of world tension, or the top one and Other");
            stack_step(options, &slice, &beside, &mut stacked, &[(10, gain_at_10.clone())], 10).unwrap();
            let direct = stack_project(options, &slice, &beside, 10).unwrap();
            assert_eq!((stacked.hour(), stacked.looks.len()), (direct.hour(), direct.looks.len()));
        }
        let all = stack_project(&stack_options, &slice, &beside, 9).unwrap();
        let uncapped = |hour: i32| all.fact_at("", hour).into_iter().find(|(spec, _)| &*spec.label == "Uncapped Sum").and_then(|(_, value)| value.measured());
        assert_eq!(uncapped(2), Some(Fixed::from_i64(1_250_000, FIXED5).unwrap()), "the hover gives the uncapped sum where the game caps world tension below it");
        assert_eq!(uncapped(0), None, "and says nothing more where the sum is world tension itself");
        assert!(!all.has_line(&RowKey::from("world-tension")) && !all.has_line(&RowKey::from(series::OTHER_KEY)), "shares already stack to world tension, and nothing is left for Other");
        let topped = stack_project(&one, &slice, &beside, 9).unwrap();
        assert!(topped.has_line(&RowKey::from("K03")) && !topped.has_line(&RowKey::from("K01")), "the top country keeps its own layer");
        assert_eq!(topped.name(&RowKey::from(series::OTHER_KEY)).and_then(TextValue::text).map(Text::as_str), Some(series::OTHER), "the rest stack as Other, so the top still equals world tension");
        assert_eq!(
            topped.answer(&RowKey::from(series::OTHER_KEY), 9).and_then(|a| match a {
                widget_models::time_chart::Answer::At { value, .. } => value.measured(),
                _ => None,
            }),
            Some(Fixed::from_i64(-250_000, FIXED5).unwrap())
        );
        let coarse = dataset::chart_read::read(&mut series_source(400), None, 0, 399, 4).unwrap();
        let coarse = Slice { window: Window::new(Base::Series(Box::new(coarse)), 0, 399, Vec::new()), through: 399 };
        let held = stack_project(&one, &coarse, &beside, 399).unwrap();
        let other = |hour: i32| match held.answer(&RowKey::from(series::OTHER_KEY), hour) {
            Some(widget_models::time_chart::Answer::At { value, .. }) => value.measured().map(|v| (v, v)),
            Some(widget_models::time_chart::Answer::Held { exact, .. }) => exact,
            _ => None,
        };
        let less = Fixed::from_i64(-250_000, FIXED5).unwrap();
        assert_eq!((other(40), other(250)), (Some((less, less)), Some((less, less))), "Other keeps its history in a window read as columns");
        let threats = &crate::threat_events::THREAT_EVENTS;
        let mut log = dataset_fixtures::log(&campaign(), Registration::Stream(&crate::threat_events::DATASET), &threats.instance(threats.defaults()));
        let threat_page = log.page(9, dataset::log_read::Ask { offset: 0, limit: u32::MAX, filter: None, sift: Default::default() });
        assert_eq!(threat_delta_raw(&threat_page.rows[1].occurrence.cells[crate::threat_events::ADDED]), Some(750_000), "the events table keeps the revised amount");
        let threat_win = Window::new(Base::Log(Box::new(threat_page)), 0, 9, Vec::new());
        let table_reads = [HOLDERS];
        let win_reads = [Read { dataset: &crate::threat_events::THREAT_EVENTS, params: &[] }];
        let win_sides = [views::WindowSide::Read(Slice { window: threat_win, through: 9 })];
        let marked_beside = Beside::with_windows(&table_reads, &sides, &win_reads, &win_sides);
        let marked_stack = stack_project(&stack_options, &slice, &marked_beside, 9).unwrap();
        assert!(marked_stack.markers.is_empty() && marked_stack.marker_gap_spans().is_empty(), "the stack draws no threat markers even where threats are recorded");
        let marked_lines = lines_project(&LINES.options([]).unwrap(), &slice, &marked_beside, 9).unwrap();
        let title = marked_lines.markers.column("title").unwrap();
        let markers: Vec<_> = marked_lines.markers.rows().map(|row| row.cells[title].text().unwrap().text().unwrap().as_str()).collect();
        assert_eq!(markers, ["Earlier claim", "Border clash (+5%)"], "markers use only amounts witnessed by the event's creation hour, even after revision and departure");
        assert!(marked_lines.marker_gap_spans().is_empty(), "markers the threat reads miss are not a gap in the recording");

        let no_markers = LINES.options([("markers".to_owned(), OptionValue::Toggle(false))]).unwrap();
        let plain_lines = lines_project(&no_markers, &slice, &marked_beside, 9).unwrap();
        assert_eq!(plain_lines.markers.len(), 0);
        assert_eq!(plain_lines.marker_gap_spans().len(), 0);
    }

    #[test]
    fn world_tension_race_draws_signed_bars_in_net_form_and_drops_unchosen_zeros() {
        assert_eq!((RACE.kind, RACE.view, RACE.title, RACE.label, RACE.group, RACE.family), ("world-tension", "race", "World Tension", "Contributions Race", "Diplomacy", Family::Bars));
        assert_eq!(RACE.hosted(), Ok(()));

        let held: BTreeMap<u64, Held> = [
            (RECORDED, Held::Value(1)),
            (part_key(0, PART_CONTRIBUTION), Held::Value(1_500_000)),
            (part_key(1, PART_CONTRIBUTION), Held::Value(-350_000)),
            (part_key(2, PART_CONTRIBUTION), Held::Value(0)),
            (part_key(WORLD_SLOT, PART_TOTAL), Held::Value(1_150_000)),
        ]
        .into();
        let sides = [Side::Read(countries_state())];
        let beside = Beside::new(RACE.beside(), &sides);
        let state = series::label_state(&series::state(&TENSION, &held), &beside);
        let options = RACE.options([]).unwrap();
        let model = race_bars(&options, &state, &Population::default(), &beside, 10).unwrap();
        assert_eq!(model.spec.0.form, widget_models::bars::Form::Net, "signed race uses two-sided Net form");
        let keys: Vec<&str> = model.rows.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(keys, ["K00#0", "K01#1"], "unchosen 0% contributor and world total part are excluded; negative contributor stays");
        let val_col = model.rows.column(widget_models::bars::col::VALUE).unwrap();
        assert_eq!(model.rows.cell(0, val_col).value().and_then(Value::measured), Some(Fixed::from_i64(1_500_000, FIXED5).unwrap()));
        assert_eq!(model.rows.cell(1, val_col).value().and_then(Value::measured), Some(Fixed::from_i64(-350_000, FIXED5).unwrap()));

        let chosen = RACE.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("K02"), Arc::from("KZZ")]))]).unwrap();
        let filtered = race_bars(&chosen, &state, &Population::default(), &beside, 10).unwrap();
        let fkeys: Vec<&str> = filtered.rows.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(fkeys, ["K02#2", "KZZ"], "chosen 0% contributor is shown and absent tag is named missing");
        assert_eq!(filtered.rows.cell(0, val_col).value().and_then(Value::measured), Some(Fixed::from_i64(0, FIXED5).unwrap()));
        assert!(matches!(filtered.rows.cell(1, val_col).value(), Some(Value::NotRecorded(_))));

        let dark_held: BTreeMap<u64, Held> = [(RECORDED, Held::Dark(Dark::Blind(Arc::from("Threat country aggregates not recorded"))))].into();
        let dark_state = series::label_state(&series::state(&TENSION, &dark_held), &beside);
        assert!(race_bars(&options, &dark_state, &Population::default(), &beside, 10).is_err());
    }

}
