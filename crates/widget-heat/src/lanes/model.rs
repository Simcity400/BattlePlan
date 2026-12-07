use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use widget_core::model::{Cell, Codec, CodecError, Column, DeltaError, Log, LogDelta, Model, Reader, Refusal, RowKey, Spec, Table, TableDelta, Valid, Writer};
use widget_core::legend_at::LegendAt;
use widget_core::value::Reason;
use widget_core::{Art, Fixed, TextValue, Value};

use crate::scale::{Category, Scale, check_categories, i32_of, pick, tag};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Tile {
    Level(Value),
    Category(Arc<str>),
    Parts(Arc<[(Arc<str>, Value)]>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TileTag {
    Level,
    Category,
    Parts,
}

const TILES: &[TileTag] = &[TileTag::Level, TileTag::Category, TileTag::Parts];

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Run {
    pub lane: RowKey,
    pub start: i32,
    pub end: Option<i32>,
    pub tile: Tile,
}

impl Run {
    pub fn key(lane: &RowKey, start: i32) -> RowKey {
        RowKey::new(format!("{}@{start}", lane.as_str()))
    }

    pub fn last(&self, hour: i32) -> i32 {
        self.end.unwrap_or(hour)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Gap {
    pub first: i32,
    pub last: i32,
    pub reason: Reason,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LanesSpec {
    pub scale: Scale,
    pub categories: Vec<Category>,
    pub start: i32,
    pub end: i32,
    pub gaps: Vec<Gap>,
    pub empty: Option<Arc<str>>,
    pub legend: LegendAt,
    pub ends: Option<(Arc<str>, Arc<str>)>,
    pub drill: bool,
    pub hidden: Vec<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LanesModel {
    pub hour: i32,
    pub spec: Spec<LanesSpec>,
    pub lanes: Table<Cell>,
    pub runs: Log<Run>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct LanesDelta {
    pub hour: Option<i32>,
    pub spec: Option<LanesSpec>,
    pub lanes: TableDelta<Cell>,
    pub runs: LogDelta<Run>,
}

pub mod col {
    pub const NAME: &str = "name";
    pub const ART: &str = "art";
    pub const SECTION: &str = "section";
    pub const RUN: &str = "run";
}

const LANE_COLUMNS: &[&str] = &[col::NAME, col::ART, col::SECTION];

pub const WINDOW: &str = "the displayed hour lies outside the lanes' time window, or the window is reversed";
pub const GAPS: &str = "the recording gaps are not held once each, in order, inside the window";
pub const WRONG_COLUMNS: &str = "the lane tables do not hold the columns heat lanes need";
pub const WRONG_CELL: &str = "a lane cell holds the wrong kind of content for its column";
pub const DUPLICATE_KEY: &str = "two lanes share one key";
pub const UNKNOWN_LANE: &str = "a run names a lane the view does not hold, or a heading";
pub const RUN_KEY: &str = "a run's key is not its lane and start";
pub const RUN_ORDER: &str = "runs are not held in the order they start";
pub const RUN_SPAN: &str = "a run starts before the window, after the displayed hour, or ends before it starts or after the displayed hour";
pub const OVERLAP: &str = "a run starts before the lane's previous run has ended";
pub const UNKNOWN_CATEGORY: &str = "a tile names a category the view does not declare";
pub const PARTS_OVER: &str = "a tile's parts are negative, repeated, or add up to more than the whole";

fn check_window(s: &LanesSpec, hour: i32) -> Result<(), Refusal> {
    if s.start > s.end || hour < s.start || hour > s.end {
        return Err(Refusal::new(WINDOW));
    }
    let ordered = s.gaps.iter().all(|g| g.first <= g.last && g.first >= s.start && g.last <= s.end) && s.gaps.iter().zip(s.gaps.iter().skip(1)).all(|(a, b)| a.last < b.first);
    if ordered { Ok(()) } else { Err(Refusal::new(GAPS)) }
}

fn check_lane(cells: &[Cell], key: &RowKey) -> Result<(), Refusal> {
    let ok = LANE_COLUMNS.iter().zip(cells).all(|(name, cell)| match *name {
        col::NAME => matches!(cell, Cell::Text(_)),
        col::ART => matches!(cell, Cell::Empty | Cell::Art(_)),
        _ => matches!(cell, Cell::Empty | Cell::Text(_)),
    });
    if ok { Ok(()) } else { Err(Refusal::new(WRONG_CELL).row(key.clone())) }
}

fn lane_ok(lanes: &Table<Cell>, key: &RowKey) -> bool {
    let section = lanes.column(col::SECTION);
    lanes.position(key).is_some_and(|i| section.and_then(|c| lanes.get(i, c)).is_none_or(|c| matches!(c, Cell::Empty)))
}

fn check_tile(s: &LanesSpec, tile: &Tile) -> Result<(), &'static str> {
    let declared = |k: &Arc<str>| s.categories.iter().any(|c| c.key == *k);
    match tile {
        Tile::Level(v) => s.scale.admits(v),
        Tile::Category(k) if declared(k) => Ok(()),
        Tile::Category(_) => Err(UNKNOWN_CATEGORY),
        Tile::Parts(parts) => {
            if parts.iter().any(|(k, _)| !declared(k)) {
                return Err(UNKNOWN_CATEGORY);
            }
            let mut seen = HashSet::with_capacity(parts.len());
            let mut sum = Fixed::ZERO;
            for (k, v) in parts.iter() {
                if !seen.insert(k) {
                    return Err(PARTS_OVER);
                }
                if let Some(m) = v.measured() {
                    if m.is_negative() {
                        return Err(PARTS_OVER);
                    }
                    sum = sum.checked_add(m).map_err(|_| PARTS_OVER)?;
                }
            }
            if sum > Fixed::integer(1) { Err(PARTS_OVER) } else { Ok(()) }
        }
    }
}

struct Lane {
    end: Option<i32>,
}

fn check_run(s: &LanesSpec, lanes: &Table<Cell>, hour: i32, key: &RowKey, run: &Run, last: Option<&Lane>, latest: Option<i32>) -> Result<(), Refusal> {
    let at = |rule: &'static str| Refusal::new(rule).row(key.clone());
    if !lane_ok(lanes, &run.lane) {
        return Err(at(UNKNOWN_LANE));
    }
    if *key != Run::key(&run.lane, run.start) {
        return Err(at(RUN_KEY));
    }
    if latest.is_some_and(|l| run.start < l) {
        return Err(at(RUN_ORDER));
    }
    if run.start < s.start || run.start > hour || run.end.is_some_and(|e| e < run.start || e > hour) {
        return Err(at(RUN_SPAN));
    }
    if let Some(prev) = last
        && prev.end.is_none_or(|e| e >= run.start)
    {
        return Err(at(OVERLAP));
    }
    check_tile(s, &run.tile).map_err(at)
}

pub fn check(hour: i32, s: &LanesSpec, lanes: &Table<Cell>, runs: &Log<Run>) -> Result<(), Refusal> {
    s.scale.check()?;
    check_categories(&s.categories)?;
    check_window(s, hour)?;
    let keys: Vec<&str> = lanes.columns().iter().map(|c| &*c.key).collect();
    let run_keys: Vec<&str> = runs.columns().iter().map(|c| &*c.key).collect();
    if keys != LANE_COLUMNS || run_keys != [col::RUN] {
        return Err(Refusal::new(WRONG_COLUMNS));
    }
    for r in lanes.rows() {
        check_lane(&r.cells, &r.key)?;
    }
    let mut last: HashMap<&RowKey, Lane> = HashMap::new();
    let mut latest = None;
    for row in runs.rows() {
        let Some(run) = row.cells.first() else { return Err(Refusal::new(WRONG_COLUMNS)) };
        check_run(s, lanes, hour, &row.key, run, last.get(&run.lane), latest)?;
        latest = Some(run.start);
        last.insert(&run.lane, Lane { end: run.end });
    }
    Ok(())
}

fn last_of<'a>(runs: &'a Log<Run>, lane: &RowKey) -> Option<(&'a RowKey, &'a Run)> {
    runs.rows().rev().filter_map(|r| r.cells.first().map(|run| (&r.key, run))).find(|(_, run)| run.lane == *lane)
}

impl LanesModel {
    fn admits_quickly(&self, d: &LanesDelta) -> Option<Result<(), Refusal>> {
        let hour = d.hour.unwrap_or(self.hour);
        let simple = d.spec.is_none() && d.lanes.is_empty() && d.runs.reset.is_none() && d.runs.dropped == 0 && hour >= self.hour;
        if !simple {
            return None;
        }
        let s = &self.spec.0;
        if let Err(e) = check_window(s, hour) {
            return Some(Err(e));
        }
        if let Err(e) = self.runs.check(&d.runs) {
            return Some(Err(Refusal::new(e.to_string())));
        }
        let mut lasts: HashMap<RowKey, Lane> = HashMap::new();
        for (key, _, run) in &d.runs.cells {
            let Some(old) = self.runs.row(key).and_then(|r| r.cells.first()) else { return None };
            let is_last = last_of(&self.runs, &old.lane).is_some_and(|(k, _)| k == key);
            if !is_last || old.lane != run.lane || old.start != run.start || old.tile != run.tile || run.end.is_some_and(|e| e < run.start || e > hour) {
                return None;
            }
            lasts.insert(run.lane.clone(), Lane { end: run.end });
        }
        let mut latest = self.runs.rows().next_back().and_then(|r| r.cells.first()).map(|r| r.start);
        for row in &d.runs.appended {
            let Some(run) = row.cells.first() else { return Some(Err(Refusal::new(WRONG_COLUMNS))) };
            if !lasts.contains_key(&run.lane)
                && let Some((_, r)) = last_of(&self.runs, &run.lane)
            {
                lasts.insert(run.lane.clone(), Lane { end: r.end });
            }
            if let Err(e) = check_run(s, &self.lanes, hour, &row.key, run, lasts.get(&run.lane), latest) {
                return Some(Err(e));
            }
            latest = Some(run.start);
            lasts.insert(run.lane.clone(), Lane { end: run.end });
        }
        Some(Ok(()))
    }
}

impl Model for LanesModel {
    type Delta = LanesDelta;

    fn diff(&self, next: &Self) -> LanesDelta {
        LanesDelta {
            hour: (self.hour != next.hour).then_some(next.hour),
            spec: self.spec.diff(&next.spec),
            lanes: self.lanes.diff(&next.lanes),
            runs: self.runs.diff(&next.runs),
        }
    }

    fn change(&mut self, d: &LanesDelta) -> Result<(), DeltaError> {
        self.lanes.change(&d.lanes)?;
        self.runs.change(&d.runs)?;
        if let Some(h) = d.hour {
            self.hour = h;
        }
        self.spec.change(&d.spec)
    }

    fn check(&self) -> Result<(), Refusal> {
        check(self.hour, &self.spec.0, &self.lanes, &self.runs)
    }

    fn admits(&self, d: &LanesDelta) -> Result<(), Refusal> {
        if let Some(quick) = self.admits_quickly(d) {
            return quick;
        }
        let mut after = self.clone();
        after.change(d).map_err(|e| Refusal::new(e.to_string()))?;
        after.check()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LaneHead {
    pub name: TextValue,
    pub art: Option<Art>,
}

impl LaneHead {
    pub fn named(name: &str) -> Self {
        Self { name: TextValue::from_option(Some(name), Reason::new(NO_NAME).expect("a fixed reason")), art: None }
    }

    pub fn new(name: TextValue) -> Self {
        Self { name, art: None }
    }

    pub fn art(self, art: Art) -> Self {
        Self { art: Some(art), ..self }
    }
}

pub const NO_NAME: &str = "The recording holds no name for this lane.";

pub struct LanesBuilder {
    hour: i32,
    spec: LanesSpec,
    lanes: Table<Cell>,
    runs: Log<Run>,
    error: Option<Refusal>,
}

impl LanesBuilder {
    pub fn new(hour: i32, window: (i32, i32), scale: Scale) -> Self {
        Self {
            hour,
            spec: LanesSpec { scale, categories: Vec::new(), start: window.0, end: window.1, gaps: Vec::new(), empty: None, legend: LegendAt::Top, ends: None, drill: false, hidden: Vec::new() },
            lanes: Table::new(LANE_COLUMNS.iter().map(|k| Column::new(*k, *k)).collect()),
            runs: Log::new(vec![Column::new(col::RUN, col::RUN)]),
            error: None,
        }
    }

    fn fail(&mut self, r: Refusal) {
        self.error.get_or_insert(r);
    }

    pub fn category(&mut self, category: Category) -> &mut Self {
        self.spec.categories.push(category);
        self
    }

    pub fn gap(&mut self, first: i32, last: i32, reason: Reason) -> &mut Self {
        self.spec.gaps.push(Gap { first, last, reason });
        self
    }

    pub fn empty(&mut self, message: &str) -> &mut Self {
        self.spec.empty = Some(message.into());
        self
    }

    pub fn legend(&mut self, at: LegendAt) -> &mut Self {
        self.spec.legend = at;
        self
    }

    pub fn ends(&mut self, low: &str, high: &str) -> &mut Self {
        self.spec.ends = Some((low.into(), high.into()));
        self
    }

    pub fn hidden(&mut self, ids: &[Arc<str>]) -> &mut Self {
        self.spec.hidden = ids.to_vec();
        self
    }

    pub fn drillable(&mut self) -> &mut Self {
        self.spec.drill = true;
        self
    }

    pub fn lane(&mut self, key: &str, head: LaneHead) -> &mut Self {
        let cells = vec![Cell::Text(head.name), head.art.map_or(Cell::Empty, Cell::Art), Cell::Empty];
        if self.lanes.push(RowKey::from(key), cells).is_err() {
            self.fail(Refusal::new(DUPLICATE_KEY).row(RowKey::from(key)));
        }
        self
    }

    pub fn section(&mut self, key: &str, label: &str) -> &mut Self {
        let Ok(text) = widget_core::Text::new(label) else {
            self.fail(Refusal::new(WRONG_CELL).row(RowKey::from(key)));
            return self;
        };
        let cells = vec![Cell::Text(TextValue::Known(text.clone())), Cell::Empty, Cell::Text(TextValue::Known(text))];
        if self.lanes.push(RowKey::from(key), cells).is_err() {
            self.fail(Refusal::new(DUPLICATE_KEY).row(RowKey::from(key)));
        }
        self
    }

    pub fn run(&mut self, lane: &str, start: i32, end: Option<i32>, tile: Tile) -> &mut Self {
        let lane = RowKey::from(lane);
        let key = Run::key(&lane, start);
        if self.runs.append(key.clone(), vec![Run { lane, start, end, tile }]).is_err() {
            self.fail(Refusal::new(RUN_KEY).row(key));
        }
        self
    }

    pub fn build(self) -> Result<Valid<LanesModel>, Refusal> {
        if let Some(e) = self.error {
            return Err(e);
        }
        Valid::new(LanesModel { hour: self.hour, spec: Spec(self.spec), lanes: self.lanes, runs: self.runs })
    }
}

impl Codec for Tile {
    fn encode(&self, w: &mut Writer) {
        match self {
            Tile::Level(v) => {
                w.u8(tag(TILES, &TileTag::Level));
                v.encode(w);
            }
            Tile::Category(k) => {
                w.u8(tag(TILES, &TileTag::Category));
                w.str(k);
            }
            Tile::Parts(parts) => {
                w.u8(tag(TILES, &TileTag::Parts));
                w.list(parts, |w, (k, v)| {
                    w.str(k);
                    v.encode(w);
                });
            }
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(match pick(TILES, r.u8()?)? {
            TileTag::Level => Tile::Level(Value::decode(r)?),
            TileTag::Category => Tile::Category(r.str()?),
            TileTag::Parts => Tile::Parts(r.list(|r| Ok((r.str()?, Value::decode(r)?)))?.into()),
        })
    }
}

impl Codec for Run {
    fn encode(&self, w: &mut Writer) {
        self.lane.encode(w);
        w.i64(i64::from(self.start));
        w.opt(&self.end, |w, e| w.i64(i64::from(*e)));
        self.tile.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(Run { lane: RowKey::decode(r)?, start: i32_of(r.i64()?)?, end: r.opt(|r| i32_of(r.i64()?))?, tile: Tile::decode(r)? })
    }
}

impl Codec for LanesSpec {
    fn encode(&self, w: &mut Writer) {
        self.scale.encode(w);
        w.list(&self.categories, |w, c| c.encode(w));
        w.i64(i64::from(self.start));
        w.i64(i64::from(self.end));
        w.list(&self.gaps, |w, g| {
            w.i64(i64::from(g.first));
            w.i64(i64::from(g.last));
            g.reason.encode(w);
        });
        w.opt(&self.empty, |w, s| w.str(s));
        self.legend.encode(w);
        w.opt(&self.ends, |w, (low, high)| {
            w.str(low);
            w.str(high);
        });
        w.bool(self.drill);
        w.list(&self.hidden, |w, id| w.str(id));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(LanesSpec {
            scale: Scale::decode(r)?,
            categories: r.list(Category::decode)?,
            start: i32_of(r.i64()?)?,
            end: i32_of(r.i64()?)?,
            gaps: r.list(|r| Ok(Gap { first: i32_of(r.i64()?)?, last: i32_of(r.i64()?)?, reason: Reason::decode(r)? }))?,
            empty: r.opt(Reader::str)?,
            legend: LegendAt::decode(r)?,
            ends: r.opt(|r| Ok((r.str()?, r.str()?)))?,
            drill: r.bool()?,
            hidden: r.list(Reader::str)?,
        })
    }
}

impl Codec for LanesModel {
    fn encode(&self, w: &mut Writer) {
        w.i64(i64::from(self.hour));
        self.spec.encode(w);
        self.lanes.encode(w);
        self.runs.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(LanesModel { hour: i32_of(r.i64()?)?, spec: Spec::decode(r)?, lanes: Table::decode(r)?, runs: Log::decode(r)? })
    }
}

impl Codec for LanesDelta {
    fn encode(&self, w: &mut Writer) {
        w.opt(&self.hour, |w, h| w.i64(i64::from(*h)));
        w.opt(&self.spec, |w, s| s.encode(w));
        self.lanes.encode(w);
        self.runs.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(LanesDelta { hour: r.opt(|r| i32_of(r.i64()?))?, spec: r.opt(LanesSpec::decode)?, lanes: TableDelta::decode(r)?, runs: LogDelta::decode(r)? })
    }
}
