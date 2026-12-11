use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;
use std::sync::Arc;

use dataset::log::{Amendment, Entry as LogEntry, LogReplay, Occurrence};
use dataset::rows::Population;
use dataset::stream::{Dark, Decoder, Reading};
use dataset::stream_out::Light;
use dataset::stream_replay::{HistoryReplay, SeriesReplay};
use dataset::testing::Campaign;
use dataset::{Instance, Kind, Registration, State, StateCodec};
use fold_shapes::carry;
use fold_shapes::encode::{put_i64, put_len, put_u64};
use fold_shapes::{Amend, Carry, Encode, Entry, LogForm, Mode, Numeric, Open, SpanForm, Table, TableForm};
use proptest::prelude::*;
use proptest::test_runner::{Config, TestCaseError, TestError, TestRunner};
use widget_data::model::{Cell, Codec, Column, RowKey, Writer};
use widget_data::{Bound, Fixed, Reason, Value};

use crate::feed::{Fed, feed, feed_many};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Total,
    Log,
    Spans,
    Points,
}

impl Shape {
    pub fn name(self) -> &'static str {
        match self {
            Shape::Total => "running total",
            Shape::Log => "log",
            Shape::Spans => "spans",
            Shape::Points => "cell change points",
        }
    }
}

pub const SHAPES: &[(&str, Shape, Carry)] = &[
    ("wars.casualty-totals", Shape::Points, Carry::None),
    ("wars.casualty-pairs", Shape::Points, Carry::None),
    ("wars.casualty-breakdown", Shape::Points, Carry::None),
    ("wars.contributions", Shape::Points, Carry::None),
    ("wars.faction-names", Shape::Log, Carry::None),
    ("wars.territory-transfers", Shape::Total, Carry::None),
    ("wars.war-labels", Shape::Log, Carry::None),
    ("land.division-choices", Shape::Log, Carry::None),
    ("land.leader-choices", Shape::Log, Carry::None),
    ("land.leader-career", Shape::Points, Carry::None),
    ("land.leader-commands", Shape::Spans, Carry::None),
    ("land.leader-command-names", Shape::Log, Carry::Union),
    ("land.service-record", Shape::Log, Carry::None),
    ("land.losses-month-totals", Shape::Points, Carry::None),
    ("land.equipment-losses-months", Shape::Points, Carry::None),
    ("intelligence.raids", Shape::Total, Carry::None),
    ("intelligence.decryption", Shape::Points, Carry::None),
    ("intelligence.agency-upgrades", Shape::Points, Carry::None),
    ("air.aces", Shape::Points, Carry::Local),
    ("air.bombing", Shape::Total, Carry::None),
    ("naval.losses", Shape::Points, Carry::None),
    ("air.losses", Shape::Points, Carry::None),
    ("air.bombing-totals", Shape::Points, Carry::None),
    ("wars.scoreboard", Shape::Points, Carry::None),
    ("production.produced-types", Shape::Points, Carry::None),
    ("production.lines", Shape::Points, Carry::None),
    ("production.conversions", Shape::Points, Carry::None),
    ("naval.refit-history", Shape::Points, Carry::None),
    ("production.produced-models", Shape::Points, Carry::None),
    ("naval.sunk-classes", Shape::Total, Carry::None),
    ("players.apm", Shape::Total, Carry::Local),
    ("players.player-apm", Shape::Total, Carry::Local),
    ("players.clock", Shape::Total, Carry::Local),
    ("players.clock-changes", Shape::Total, Carry::Local),
    ("politics.focus", Shape::Points, Carry::None),
    ("politics.idea-names", Shape::Log, Carry::Union),
    ("politics.active-ideas", Shape::Spans, Carry::None),
    ("politics.power-spending", Shape::Total, Carry::None),
    ("production.losses", Shape::Total, Carry::None),
    ("production.repairs", Shape::Total, Carry::None),
    ("research.technologies", Shape::Log, Carry::Union),
    ("production.type-names", Shape::Log, Carry::Union),
    ("research.projects", Shape::Points, Carry::Local),
    ("research.project-names", Shape::Log, Carry::Local),
    ("wars.faction-rules", Shape::Spans, Carry::None),
    ("wars.participants", Shape::Spans, Carry::None),
    ("economy.market-ledger", Shape::Log, Carry::Concatenate),
    ("intelligence.operations-log", Shape::Log, Carry::Concatenate),
    ("intelligence.raid-log", Shape::Log, Carry::Concatenate),
    ("land.battles-log", Shape::Log, Carry::None),
    ("land.battle-links", Shape::Log, Carry::Concatenate),
    ("land.battle-details", Shape::Log, Carry::Concatenate),
    ("naval.battles-log", Shape::Log, Carry::Concatenate),
    ("naval.battle-links", Shape::Log, Carry::Concatenate),
    ("naval.battle-details", Shape::Log, Carry::Concatenate),
    ("naval.sinkings-log", Shape::Log, Carry::Concatenate),
    ("politics.feed", Shape::Log, Carry::Concatenate),
    ("politics.decisions", Shape::Log, Carry::Concatenate),
    ("politics.event-choices", Shape::Log, Carry::Concatenate),
    ("production.construction-log", Shape::Log, Carry::Concatenate),
    ("production.spending", Shape::Points, Carry::None),
    ("production.construction", Shape::Points, Carry::None),
    ("production.spending-months", Shape::Total, Carry::None),
    ("land.losses-months", Shape::Total, Carry::None),
    ("production.spending-month-totals", Shape::Points, Carry::None),
    ("production.produced", Shape::Total, Carry::None),
    ("world.threat-events", Shape::Log, Carry::Concatenate),
];

pub fn declared(name: &str) -> Option<(Shape, Carry)> {
    SHAPES.iter().find(|(n, ..)| *n == name).map(|&(_, shape, carry)| (shape, carry))
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Rest {
    Known,
    Int,
    Partial(Reason, Bound),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct V(pub Cell);

fn integer(fixed: Fixed) -> Option<i64> {
    (fixed.scale() == 0).then(|| i64::try_from(fixed.units()).ok()).flatten()
}

impl Numeric for V {
    type Rest = Rest;

    fn split(&self) -> Option<(i64, Rest)> {
        match &self.0 {
            Cell::Value(Value::Zero) => Some((0, Rest::Known)),
            Cell::Value(Value::Known(n)) => integer(n.get()).map(|n| (n, Rest::Known)),
            Cell::Value(Value::Partial { value, reason, bound }) => integer(*value).map(|n| (n, Rest::Partial(reason.clone(), *bound))),
            Cell::Int(n) => Some((*n, Rest::Int)),
            _ => None,
        }
    }

    fn join(number: i64, rest: &Rest) -> Self {
        V(match rest {
            Rest::Known => Cell::Value(Value::known(Fixed::from(number))),
            Rest::Int => Cell::Int(number),
            Rest::Partial(reason, bound) => Cell::Value(Value::Partial { value: Fixed::from(number), reason: reason.clone(), bound: *bound }),
        })
    }
}

fn codec(out: &mut Vec<u8>, write: impl FnOnce(&mut Writer)) {
    let mut w = Writer { bytes: std::mem::take(out) };
    write(&mut w);
    *out = w.bytes;
}

impl Encode for V {
    fn encode(&self, out: &mut Vec<u8>) {
        codec(out, |w| self.0.encode(w));
    }
}

impl Encode for Rest {
    fn encode(&self, out: &mut Vec<u8>) {
        V::join(0, self).encode(out);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Attrs {
    columns: Vec<Column>,
    missing: Option<Arc<str>>,
    population: Population,
}

fn put_text(out: &mut Vec<u8>, text: Option<&str>) {
    match text {
        None => out.push(0),
        Some(text) => {
            out.push(1);
            put_len(out, text.len());
            out.extend_from_slice(text.as_bytes());
        }
    }
}

impl Encode for Attrs {
    fn encode(&self, out: &mut Vec<u8>) {
        codec(out, |w| w.list(&self.columns, |w, c| c.encode(w)));
        put_text(out, self.missing.as_deref());
        put_text(out, self.population.refused.as_ref().map(Reason::as_str));
        put_u64(out, u64::from(self.population.unplaced));
        put_text(out, self.population.breakdown.as_ref().map(Reason::as_str));
    }
}

pub type Rows = Table<String, V, Attrs>;

pub fn table_of(state: &State) -> Rows {
    let attrs = Attrs { columns: state.table.columns().to_vec(), missing: state.missing.clone(), population: state.population.clone() };
    Table { attrs, rows: state.table.rows().iter().map(|row| (row.key.as_str().to_owned(), row.cells.iter().cloned().map(V).collect())).collect() }
}

pub fn state_of(table: &Rows) -> State {
    let mut out = widget_data::model::Table::new(table.attrs.columns.clone());
    for (key, cells) in &table.rows {
        out.push(RowKey::new(key.as_str()), cells.iter().map(|v| v.0.clone()).collect::<Vec<_>>()).expect("an assembled row fits its columns");
    }
    State { table: out, missing: table.attrs.missing.clone(), population: table.attrs.population.clone() }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RRest {
    Value,
    AtLeast(Arc<str>),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct R(pub Reading);

impl Numeric for R {
    type Rest = RRest;

    fn split(&self) -> Option<(i64, RRest)> {
        match &self.0 {
            Reading::Value(v) => Some((*v, RRest::Value)),
            Reading::AtLeast(v, why) => Some((*v, RRest::AtLeast(Arc::clone(why)))),
            Reading::Missing(_) => None,
        }
    }

    fn join(number: i64, rest: &RRest) -> Self {
        R(match rest {
            RRest::Value => Reading::Value(number),
            RRest::AtLeast(why) => Reading::AtLeast(number, Arc::clone(why)),
        })
    }
}

impl Encode for R {
    fn encode(&self, out: &mut Vec<u8>) {
        match &self.0 {
            Reading::Value(v) => {
                out.push(0);
                put_i64(out, *v);
            }
            Reading::AtLeast(v, why) => {
                out.push(1);
                put_i64(out, *v);
                put_text(out, Some(why));
            }
            Reading::Missing(why) => {
                out.push(2);
                put_text(out, Some(why));
            }
        }
    }
}

impl Encode for RRest {
    fn encode(&self, out: &mut Vec<u8>) {
        R::join(0, self).encode(out);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lit(pub Light);

impl Encode for Lit {
    fn encode(&self, out: &mut Vec<u8>) {
        match &self.0 {
            Light::Never => out.push(0),
            Light::Lit => out.push(1),
            Light::Dark(dark) => {
                out.push(if matches!(dark, Dark::Gap(_)) { 2 } else { 3 });
                put_text(out, Some(dark.reason()));
            }
        }
    }
}

fn light_of(dark: Option<&Dark>, lit: bool) -> Lit {
    Lit(match dark {
        Some(dark) => Light::Dark(dark.clone()),
        None if lit => Light::Lit,
        None => Light::Never,
    })
}

pub type Series = Table<u64, R, Lit>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Occ(pub Occurrence);

impl Amend<Am> for Occ {
    fn amend(&mut self, hour: i32, change: &Am) {
        self.0.amend(hour, &change.0);
    }
}

impl Encode for Occ {
    fn encode(&self, out: &mut Vec<u8>) {
        let birth = dataset::log::Birth { id: self.0.id, index: self.0.index.clone(), cells: self.0.cells.clone(), children: self.0.children.clone() };
        codec(out, |w| dataset::log::encode(w, &LogEntry::Born(birth)));
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Am(pub Amendment);

impl Encode for Am {
    fn encode(&self, out: &mut Vec<u8>) {
        codec(out, |w| dataset::log::encode(w, &LogEntry::Amend(self.0.clone())));
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogState {
    pub light: Option<Dark>,
    pub occurrences: Vec<Occurrence>,
}

pub type Spans = Open<u64, (u64, i64, bool), Lit>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct OpenRun {
    pub key: u64,
    pub lane: u64,
    pub id: i64,
    pub start: i32,
    pub held_before: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryState {
    pub dark: Option<Dark>,
    pub open: Vec<OpenRun>,
}

#[derive(Debug, PartialEq)]
pub enum Hours {
    Chain(Vec<State>),
    Series(Vec<(Lit, BTreeMap<u64, Reading>)>),
    History(Vec<HistoryState>),
    Log(Vec<(Light, Vec<LogEntry>, LogState)>, Vec<Vec<u8>>),
}

pub fn fold(campaign: &Campaign, registration: Registration, instance: &Instance, stretches: &[(u32, i32, i32)], hours: RangeInclusive<i32>) -> Hours {
    one(campaign, Want { registration, instance, series: false, joins: None }, stretches, hours)
}

pub fn fold_joined(campaign: &Campaign, registration: Registration, instance: &Instance, stretches: &[(u32, i32, i32)], hours: RangeInclusive<i32>, joins: &[i32]) -> Hours {
    one(campaign, Want { registration, instance, series: false, joins: Some(joins) }, stretches, hours)
}

pub fn series(campaign: &Campaign, registration: Registration, instance: &Instance, stretches: &[(u32, i32, i32)], hours: RangeInclusive<i32>, joins: Option<&[i32]>) -> Hours {
    one(campaign, Want { registration, instance, series: true, joins }, stretches, hours)
}

#[derive(Clone, Copy)]
pub struct Want<'a> {
    pub registration: Registration,
    pub instance: &'a Instance,
    pub series: bool,
    pub joins: Option<&'a [i32]>,
}

fn one(campaign: &Campaign, want: Want<'_>, stretches: &[(u32, i32, i32)], hours: RangeInclusive<i32>) -> Hours {
    folds(campaign, &[want], stretches, hours).pop().expect("one fold asked, one given")
}

pub fn folds(campaign: &Campaign, wants: &[Want<'_>], stretches: &[(u32, i32, i32)], hours: RangeInclusive<i32>) -> Vec<Hours> {
    enum Kept {
        States(Vec<State>),
        Bytes(Kind, Vec<(i32, Vec<u8>)>),
    }
    let first = *hours.start();
    let mut kept: Vec<Kept> = wants
        .iter()
        .map(|want| match want.registration.streams().filter(|_| !want.registration.chain()) {
            _ if want.series => Kept::Bytes(Kind::Series, Vec::new()),
            Some(kind) => Kept::Bytes(kind, Vec::new()),
            None => Kept::States(Vec::new()),
        })
        .collect();
    let fed: Vec<Fed<'_>> = wants.iter().map(|want| Fed { registration: want.registration, instance: want.instance, joins: want.joins }).collect();
    feed_many(campaign, &fed, stretches, hours, |at, hour, fold| match &mut kept[at] {
        Kept::States(states) => {
            fold.chain().take(&mut Vec::new());
            states.push(fold.chain().shown().clone());
        }
        Kept::Bytes(_, bytes) => bytes.push((hour, fold.stream_bytes(hour == first))),
    });
    kept.into_iter()
        .map(|kept| match kept {
            Kept::States(states) => Hours::Chain(states),
            Kept::Bytes(kind, bytes) => replay(kind, &bytes),
        })
        .collect()
}

pub fn chain_faults(campaign: &Campaign, registration: Registration, instance: &Instance, stretches: &[(u32, i32, i32)], hours: RangeInclusive<i32>) -> Vec<Option<String>> {
    let mut faults = Vec::new();
    feed(campaign, registration, instance, stretches, hours, |_, fold| {
        fold.chain().take(&mut Vec::new());
        faults.push(fold.chain().fault().map(str::to_owned));
    });
    faults
}

fn replay(kind: Kind, bytes: &[(i32, Vec<u8>)]) -> Hours {
    match kind {
        Kind::Series => {
            let (mut decoder, mut replay) = (Decoder::default(), SeriesReplay::default());
            Hours::Series(
                bytes
                    .iter()
                    .map(|(hour, b)| {
                        replay.hour(*hour, &decoder.hour(*hour, b).expect("a series hour decodes"), |_| {});
                        (light_of(replay.dark(), replay.is_lit()), replay.lines.iter().map(|(&k, (r, _))| (k, r.clone())).collect())
                    })
                    .collect(),
            )
        }
        Kind::History => {
            let (mut decoder, mut replay) = (Decoder::default(), HistoryReplay::default());
            Hours::History(
                bytes
                    .iter()
                    .map(|(hour, b)| {
                        replay.hour(*hour, &decoder.hour(*hour, b).expect("a history hour decodes"));
                        let shown = replay.shown(i32::MIN);
                        let mut open: Vec<OpenRun> = shown.open.iter().map(|r| OpenRun { key: r.key, lane: r.lane, id: r.id, start: r.start, held_before: r.held_before }).collect();
                        open.sort_unstable();
                        HistoryState { dark: shown.dark, open }
                    })
                    .collect(),
            )
        }
        Kind::Log => {
            let mut replay = LogReplay::default();
            let mut light = Light::Never;
            let mut out = Vec::new();
            for (hour, b) in bytes {
                let entries = dataset::log::decode(*hour, b).expect("a log hour decodes");
                for entry in &entries {
                    match entry {
                        LogEntry::Sight => light = Light::Lit,
                        LogEntry::Dark(dark) => light = Light::Dark(dark.clone()),
                        _ => {}
                    }
                }
                replay.hour(*hour, &entries);
                out.push((light.clone(), entries.into_iter().filter(|e| matches!(e, LogEntry::Born(_) | LogEntry::Amend(_))).collect(), LogState { light: replay.light.clone(), occurrences: replay.occurrences.clone() }));
            }
            Hours::Log(out, bytes.iter().map(|(_, b)| b.clone()).collect())
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub stretches: Vec<(u32, i32, i32)>,
    pub runs: Vec<i32>,
}

pub fn layout(base: &[(u32, i32, i32)], first: i32, cuts: &[(u16, u8)]) -> Layout {
    let hours: Vec<(u32, i32)> = base.iter().flat_map(|&(run, a, b)| (a..=b).map(move |h| (run, h))).collect();
    let mut removed = BTreeSet::new();
    let mut marks = BTreeSet::new();
    for &(offset, gap) in cuts {
        if hours.is_empty() {
            break;
        }
        let at = usize::from(offset) % hours.len();
        marks.insert(at);
        removed.extend(at.saturating_sub(usize::from(gap))..at);
    }
    for pair in base.windows(2) {
        if pair[0].0 != pair[1].0
            && let Some(at) = hours.iter().position(|&(_, h)| h == pair[1].1)
        {
            marks.insert(at);
        }
    }
    let kept: Vec<(usize, u32, i32)> = hours.iter().enumerate().filter(|(at, _)| !removed.contains(at)).map(|(at, &(run, h))| (at, run, h)).collect();
    let boundaries: BTreeSet<i32> = marks.iter().filter_map(|&mark| kept.iter().find(|&&(at, ..)| at >= mark).map(|&(_, _, h)| h)).filter(|&h| h > first).collect();
    let mut stretches: Vec<(u32, i32, i32)> = Vec::new();
    for &(_, run, hour) in &kept {
        match stretches.last_mut() {
            Some((r, _, last)) if *r == run && *last + 1 == hour && !boundaries.contains(&hour) => *last = hour,
            _ => stretches.push((run, hour, hour)),
        }
    }
    let mut runs = vec![first];
    runs.extend(boundaries);
    Layout { stretches, runs }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Proof {
    pub hours: u64,
    pub runs: u64,
    pub joins: u64,
    pub rows: u64,
    pub changes: u64,
    pub bytes: u64,
    pub states: u64,
}

impl Proof {
    fn add(&mut self, other: Proof) {
        self.hours += other.hours;
        self.runs += other.runs;
        self.joins += other.joins;
        self.rows = self.rows.max(other.rows);
        self.changes += other.changes;
        self.bytes += other.bytes;
        self.states += other.states;
    }
}

fn encoded_len(value: &impl Encode) -> u64 {
    let mut out = Vec::new();
    value.encode(&mut out);
    out.len() as u64
}

fn full_bytes(state: &State) -> Vec<u8> {
    let mut out = Vec::new();
    timeline::Codec::encode_full(&mut StateCodec::default(), &Arc::new(state.clone()), &mut out);
    out
}

fn lit(tables: &[Option<Rows>], before: usize) -> &Rows {
    let held = |at: usize| tables[at].as_ref().expect("the prior hour was assembled");
    (0..=before).rev().map(held).find(|table| table.attrs.missing.is_none()).unwrap_or_else(|| held(before))
}

pub fn mode(shape: Shape, slice: i32) -> Mode {
    if shape == Shape::Total { Mode::Totals { slice } } else { Mode::Points }
}

fn sorted(table: &Rows) -> Rows {
    carry::by_key(table)
}

pub fn series_table(light: &Lit, lines: &BTreeMap<u64, Reading>) -> Series {
    Table { attrs: light.clone(), rows: lines.iter().map(|(&k, r)| (k, vec![R(r.clone())])).collect() }
}

pub fn spans_of(hour: i32, state: &HistoryState) -> Spans {
    Open { light: light_of(state.dark.as_ref(), true), open: state.open.iter().map(|r| (r.key, (r.lane, r.id, r.held_before), r.start == hour)).collect() }
}

pub fn check(campaign: &Campaign, registration: Registration, instance: &Instance, cuts: &[(u16, u8)], slice: i32) -> Result<Proof, String> {
    let name = registration.name();
    let (shape, law) = declared(name).ok_or_else(|| format!("{name} has no declared shape"))?;
    let span = campaign.span;
    let mut plan = layout(&campaign.stretches, span.first(), cuts);
    if registration.seed() == dataset::Seed::RunStart && law == Carry::Local {
        plan.runs.extend(plan.stretches.iter().map(|&(_, first, _)| first).filter(|&first| first > span.first()));
        plan.runs.sort_unstable();
        plan.runs.dedup();
    }
    let at = |hour: i32| usize::try_from(hour - span.first()).expect("an hour of the campaign");
    let branch = fold(campaign, registration, instance, &plan.stretches, span.first()..=span.last());
    let mut proof = Proof { runs: plan.runs.len() as u64, joins: plan.runs.len() as u64 - 1, ..Proof::default() };
    let fail = |hour: i32, what: String| format!("{name} ({} / carry {}) with stretches {:?} and runs from {:?}, at hour {hour}: {what}", shape.name(), law.name(), plan.stretches, plan.runs);
    let mut tables: Vec<Option<Rows>> = Vec::new();
    let mut series: Vec<Option<Series>> = Vec::new();
    let mut logs: Vec<Option<LogState>> = Vec::new();
    let mut histories: Vec<Option<HistoryState>> = Vec::new();
    for (index, &start) in plan.runs.iter().enumerate() {
        let end = plan.runs.get(index + 1).map_or(span.last(), |next| next - 1);
        let stretches: Vec<(u32, i32, i32)> = plan.stretches.iter().copied().filter(|&(_, a, _)| a >= start && a <= end).collect();
        let own = fold(campaign, registration, instance, &stretches, start..=end);
        let prior = (index > 0).then(|| at(start - 1));
        proof.hours += u64::try_from(end - start + 1).unwrap_or(0);
        match (&own, &branch) {
            (Hours::Chain(own), Hours::Chain(whole)) => {
                let form = TableForm::write(mode(shape, slice), (start..).zip(own.iter().map(table_of)));
                match shape {
                    Shape::Log => form.gathers().map_err(|b| fail(b.hour, format!("{} (row {})", b.what, b.key)))?,
                    Shape::Spans => form.spans().map_err(|b| fail(b.hour, format!("{} (row {})", b.what, b.key)))?,
                    Shape::Total | Shape::Points => {}
                }
                proof.add(Proof { rows: form.rows() as u64, changes: form.changes() as u64, bytes: encoded_len(&form), states: own.len() as u64, ..Proof::default() });
                for hour in start..=end {
                    let local = form.at(hour).ok_or_else(|| fail(hour, "the form holds no state".into()))?;
                    let want = if law == Carry::None { &own[(hour - start) as usize] } else { &whole[at(hour)] };
                    let assembled = match (law, prior) {
                        (Carry::None | Carry::Local, _) | (_, None) => local,
                        (_, Some(_)) if local.attrs.missing.is_some() => local,
                        (law, Some(p)) => carry::table(law, lit(&tables, p), &local),
                    };
                    let exact = matches!((law, prior), (Carry::None | Carry::Local, _) | (_, None));
                    if exact {
                        let got = state_of(&assembled);
                        if got != *want || full_bytes(&got) != full_bytes(want) {
                            return Err(fail(hour, format!("got {got:?}, expected {want:?}")));
                        }
                    } else if sorted(&assembled) != sorted(&table_of(want)) {
                        return Err(fail(hour, format!("carried by key: {:?}, expected {:?}", state_of(&sorted(&assembled)), state_of(&sorted(&table_of(want))))));
                    }
                    tables.push(Some(assembled));
                }
            }
            (Hours::Series(own), Hours::Series(whole)) => {
                let form = TableForm::write(mode(shape, slice), (start..).zip(own.iter().map(|(light, lines)| series_table(light, lines))));
                proof.add(Proof { rows: form.rows() as u64, changes: form.changes() as u64, bytes: encoded_len(&form), states: own.len() as u64, ..Proof::default() });
                for hour in start..=end {
                    let local = form.at(hour).ok_or_else(|| fail(hour, "the form holds no state".into()))?;
                    let assembled = match (law, prior) {
                        (Carry::None | Carry::Local, _) | (_, None) => local,
                        (law, Some(p)) => carry::table(law, series[p].as_ref().expect("the prior hour was assembled"), &local),
                    };
                    let (light, lines) = if law == Carry::None { &own[(hour - start) as usize] } else { &whole[at(hour)] };
                    let want = series_table(light, lines);
                    if assembled != want {
                        return Err(fail(hour, format!("the series is {:?}, the fold's is {:?}", assembled, want)));
                    }
                    series.push(Some(assembled));
                }
            }
            (Hours::History(own), Hours::History(whole)) => {
                let form = SpanForm::write((start..).zip(own.iter().enumerate().map(|(i, state)| spans_of(start + i as i32, state))));
                proof.add(Proof { rows: form.spans().count() as u64, changes: form.changes() as u64, bytes: encoded_len(&form), states: own.len() as u64, ..Proof::default() });
                for hour in start..=end {
                    let dark = match form.light(hour) {
                        Some(Lit(Light::Dark(dark))) => Some(dark.clone()),
                        _ => None,
                    };
                    let mut open: Vec<OpenRun> = form.open_at(hour).into_iter().map(|(&key, span)| OpenRun { key, lane: span.value.0, id: span.value.1, start: span.from, held_before: span.value.2 }).collect();
                    if let (Carry::Continue, Some(p)) = (law, prior) {
                        let before = histories[p].as_ref().expect("the prior hour was assembled");
                        for run in &mut open {
                            if run.start == start
                                && run.held_before
                                && let Some(held) = before.open.iter().find(|b| b.key == run.key && b.lane == run.lane && b.id == run.id)
                            {
                                run.start = held.start;
                                run.held_before = held.held_before;
                            }
                        }
                    }
                    open.sort_unstable();
                    let assembled = HistoryState { dark, open };
                    let want = if law == Carry::None { &own[(hour - start) as usize] } else { &whole[at(hour)] };
                    if assembled != *want {
                        return Err(fail(hour, format!("the open runs are {:?}, the fold's are {:?}", assembled, want)));
                    }
                    histories.push(Some(assembled));
                }
            }
            (Hours::Log(own, own_bytes), Hours::Log(whole, _)) => {
                let mut form: LogForm<Occ, Am, Lit> = LogForm::new();
                for (offset, (light, entries, _)) in own.iter().enumerate() {
                    let hour = start + offset as i32;
                    form.push(
                        hour,
                        Lit(light.clone()),
                        entries.iter().map(|entry| match entry {
                            LogEntry::Born(birth) => Entry::Born { id: birth.id, birth: Occ(Occurrence::of(hour, birth.clone())) },
                            LogEntry::Amend(amendment) => Entry::Amend { born: amendment.born, id: amendment.id, change: Am(amendment.clone()) },
                            _ => unreachable!("only births and amendments are kept"),
                        }),
                    );
                }
                if let Some(breach) = form.breach() {
                    return Err(fail(start, format!("the run's own log is not a log: {breach:?}")));
                }
                proof.add(Proof { rows: form.births() as u64, changes: form.changes() as u64, bytes: encoded_len(&form), states: own.len() as u64, ..Proof::default() });
                for hour in start..=end {
                    let mut entries: Vec<LogEntry> = Vec::new();
                    if hour > start && form.light(hour) != form.light(hour - 1) {
                        match form.light(hour).map(|l| &l.0) {
                            Some(Light::Lit) => entries.push(LogEntry::Sight),
                            Some(Light::Dark(dark)) => entries.push(LogEntry::Dark(dark.clone())),
                            _ => {}
                        }
                    }
                    entries.extend(form.entries_at(hour).iter().map(|(_, e)| match e {
                        Entry::Born { birth, .. } => LogEntry::Born(dataset::log::Birth { id: birth.0.id, index: birth.0.index.clone(), cells: birth.0.cells.clone(), children: birth.0.children.clone() }),
                        Entry::Amend { change, .. } => LogEntry::Amend(change.0.clone()),
                    }));
                    if hour > start && dataset::log::encoded(&entries) != own_bytes[(hour - start) as usize] {
                        return Err(fail(hour, "the hour's log bytes rebuilt from the form differ from the fold's".into()));
                    }
                    let local = form.at(hour).ok_or_else(|| fail(hour, "the form holds no state".into()))?;
                    let light = match local.light.0 {
                        Light::Dark(dark) => Some(dark),
                        _ => None,
                    };
                    let mut occurrences: Vec<Occurrence> = match (law, prior) {
                        (Carry::Concatenate, Some(p)) => logs[p].as_ref().expect("the prior hour was assembled").occurrences.clone(),
                        _ => Vec::new(),
                    };
                    occurrences.extend(local.occurrences.into_iter().map(|o| o.state.0));
                    let assembled = LogState { light, occurrences };
                    let want = if law == Carry::None { &own[(hour - start) as usize].2 } else { &whole[at(hour)].2 };
                    if assembled != *want {
                        let first = assembled.occurrences.iter().zip(&want.occurrences).position(|(a, b)| a != b);
                        return Err(fail(hour, format!("the log differs: light {:?} against {:?}; {} occurrences against {}; first differing {:?}", assembled.light, want.light, assembled.occurrences.len(), want.occurrences.len(), first.map(|i| (&assembled.occurrences[i], &want.occurrences[i])))));
                    }
                    logs.push(Some(assembled));
                }
            }
            _ => unreachable!("one registration folds to one kind"),
        }
    }
    Ok(proof)
}

pub fn cuts() -> impl Strategy<Value = (Vec<(u16, u8)>, i32)> {
    (proptest::collection::vec((any::<u16>(), prop_oneof![2 => Just(0u8), 1 => 1u8..6]), 0..5), 1i32..40)
}

pub fn property(campaign: &Campaign, registration: Registration, instance: &Instance, cases: u32) -> Result<Proof, String> {
    if matches!(registration.seed(), dataset::Seed::Hour | dataset::Seed::HourBefore) {
        return Ok(Proof::default());
    }
    let mut proof = check(campaign, registration, instance, &[], 720)?;
    let mut runner = TestRunner::new(Config { cases, failure_persistence: None, ..Config::default() });
    let total = std::cell::RefCell::new(Proof::default());
    let result = runner.run(&cuts(), |(cuts, slice)| {
        let found = check(campaign, registration, instance, &cuts, slice).map_err(TestCaseError::fail)?;
        total.borrow_mut().add(found);
        Ok(())
    });
    match result {
        Ok(()) => {
            proof.add(total.into_inner());
            eprintln!("P5B proved {} {instance}: {proof:?}", registration.name());
            Ok(proof)
        }
        Err(TestError::Fail(why, input)) => Err(format!("{why} (minimal cuts {input:?})")),
        Err(TestError::Abort(why)) => Err(why.to_string()),
    }
}
