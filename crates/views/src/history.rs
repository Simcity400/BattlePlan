use std::collections::{BTreeMap, BTreeSet};
use widget_data::hash::{HashSet, HashSetExt};
use std::sync::Arc;

use dataset::Descriptor;
use dataset::stream::Dark;
use dataset::stream_replay::{HistoryEvent, HistoryReplay, Run};
use widget_data::model::{Cell, Darkness, LogDelta, Paint, Row, RowKey, TableDelta, Valid};
use widget_data::value::Reason;
use widget_data::{Text, TextValue};
use widget_models::timeline::{Gap, L, LANES, OPENINGS, Opens, R, Shape, Since, TimelineBuilder, TimelineDelta, TimelineModel, Until, run_key, tag};

use crate::Beside;
use crate::series::{Holding, Labels, Tenancy};
use crate::window::{Base, Gain, Slice};

#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub lanes: &'static Descriptor,
    pub runs: &'static Descriptor,
    pub run: fn(&Run) -> u64,
    pub kind: Option<fn(&Run) -> Option<Paint>>,
    pub parent: Option<fn(u64) -> Option<u64>>,
    pub figure: Option<fn(&Run, &Beside<'_>) -> Option<String>>,
}

impl Look {
    pub const fn of(lanes: &'static Descriptor, runs: &'static Descriptor, run: fn(&Run) -> u64) -> Look {
        Look { lanes, runs, run, kind: None, parent: None, figure: None }
    }
}

const NOT_HISTORY: &str = "This timeline reads a history window, and its source answered another kind";
const UNREASONED: &str = "The recording gives no reason.";
const NESTED_LANE: &str = "A nested lane enters at this hour, so the timeline is projected again";

fn reason(text: &str) -> Reason {
    dataset::rows::reason(if text.trim().is_empty() { UNREASONED } else { text })
}

pub fn data_paint(paint: Option<Paint>) -> Option<Paint> {
    match paint {
        Some(Paint::Role(_)) | None => None,
        Some(other) => Some(other),
    }
}

pub fn lane_key(lane: u64) -> String {
    format!("lane{lane}")
}

fn run_id(run: &Run, held: bool) -> String {
    if held { format!("{}@{}#{}~{}", run.key, run.start, run.id, run.lane) } else { format!("{}@{}#{}", run.key, run.start, run.id) }
}

fn key_of(id: &str) -> Option<(u64, i32, i64, Option<u64>)> {
    let (key, rest) = id.split_once('@')?;
    let (start, identity) = rest.split_once('#')?;
    let (identity, lane) = match identity.split_once('~') {
        Some((identity, lane)) => (identity, Some(lane.parse().ok()?)),
        None => (identity, None),
    };
    Some((key.parse().ok()?, start.parse().ok()?, identity.parse().ok()?, lane))
}

struct Lanes<'a> {
    labels: &'a Labels,
    held: Option<&'a Tenancy>,
}

impl<'a> Lanes<'a> {
    fn of(look: &Look, labels: &'a Labels) -> Lanes<'a> {
        Lanes { labels, held: labels.tenancy().filter(|_| look.parent.is_none()) }
    }

    fn key(&self, run: &Run) -> String {
        match self.held.map(|t| (t, t.at(run.lane, run.start))) {
            Some((t, Holding::One(country))) => format!("lane@{}", t.id(country)),
            _ => lane_key(run.lane),
        }
    }

    fn rank(&self, key: &str, lane: u64) -> (u64, String) {
        match self.held.and_then(|t| key.strip_prefix("lane@").and_then(|id| t.country(id)).map(|c| t.seed(c))) {
            Some(seed) => (seed, key.to_owned()),
            None => (lane, key.to_owned()),
        }
    }

    fn who(&self, key: &str, run: &Run) -> (TextValue, Option<Paint>, Option<widget_data::Art>) {
        match self.held.and_then(|t| key.strip_prefix("lane@").and_then(|id| t.country(id))) {
            Some(country) => self.labels.country_who(country),
            None if self.held.is_some() => self.labels.who_at(run.lane, run.start),
            None => self.labels.who(run.lane),
        }
    }
}

fn from_of(slice: &Slice) -> Result<i32, String> {
    match &slice.window.base {
        Base::History { from } => Ok(*from),
        Base::Series(_) | Base::Log(_) => Err(NOT_HISTORY.to_owned()),
    }
}

fn replay(replay: &mut HistoryReplay, gains: &[(i32, Gain)], after: Option<i32>, through: i32, gaps: &mut Vec<Gap>, mut f: impl FnMut(HistoryEvent)) {
    for (hour, gain) in gains {
        if after.is_some_and(|after| *hour <= after) || *hour > through {
            continue;
        }
        if let Gain::History { hour, records } = gain {
            for event in replay.hour(*hour, records) {
                gap_events(gaps, &event);
                f(event);
            }
            kind_now(gaps, replay);
        }
    }
}

pub fn since(run: &Run) -> Since {
    if run.held_before { Since::HeldBefore } else { Since::Seen }
}

pub fn until(run: &Run) -> Until {
    if run.unseen { Until::Unseen } else { Until::Seen }
}

fn shape(run: &Run) -> Shape {
    if run.end.is_some_and(|e| e.max(run.start) == run.start) { Shape::Event } else { Shape::Bar }
}

fn with_figure(name: TextValue, figure: Option<String>) -> TextValue {
    let Some(fig) = figure.filter(|f| !f.trim().is_empty()) else {
        return name;
    };
    match name {
        TextValue::Known(text) => match Text::new(format!("{} ({fig})", text.as_str())) {
            Ok(joined) => TextValue::Known(joined),
            Err(_) => TextValue::Known(text),
        },
        TextValue::Partial { text, reason, bound } => match Text::new(format!("{} ({fig})", text.as_str())) {
            Ok(joined) => TextValue::Partial { text: joined, reason, bound },
            Err(_) => TextValue::Partial { text, reason, bound },
        },
        other => other,
    }
}

fn run_label_and_paint(look: &Look, beside: &Beside<'_>, run_labels: &Labels, run: &Run) -> (TextValue, Option<Paint>) {
    let (name, label_paint, _) = if run_labels.tenancy().is_some() { run_labels.who_at((look.run)(run), run.start) } else { run_labels.who((look.run)(run)) };
    let label = with_figure(name, look.figure.and_then(|f| f(run, beside)));
    let paint = match look.kind {
        Some(kind) => data_paint(kind(run)),
        None => data_paint(label_paint),
    };
    (label, paint)
}

fn run_cells(look: &Look, beside: &Beside<'_>, run_labels: &Labels, lane: &str, run: &Run) -> Vec<Cell> {
    let start = run.start;
    let (label, paint) = run_label_and_paint(look, beside, run_labels, run);
    let mut cells = vec![Cell::Empty; widget_models::timeline::RUNS.len()];
    cells[R::Lane.at()] = Cell::Key(RowKey::new(lane));
    cells[R::Start.at()] = Cell::Int(i64::from(start));
    cells[R::End.at()] = run.end.map_or(Cell::Empty, |e| Cell::Int(i64::from(e.max(start))));
    cells[R::Label.at()] = Cell::Text(label);
    cells[R::Paint.at()] = paint.map_or(Cell::Empty, Cell::Paint);
    cells[R::Shape.at()] = Cell::Int(tag(widget_models::timeline::SHAPES, &shape(run)));
    cells[R::Since.at()] = Cell::Int(tag(widget_models::timeline::SINCES, &since(run)));
    cells[R::Until.at()] = Cell::Int(tag(widget_models::timeline::UNTILS, &until(run)));
    cells
}

fn lane_cells(lanes: &Lanes<'_>, key: &str, run: &Run) -> Vec<Cell> {
    let (name, paint, art) = lanes.who(key, run);
    let mut cells = vec![Cell::Empty; LANES.len()];
    cells[L::Name.at()] = Cell::Text(name);
    cells[L::Flag.at()] = art.map_or(Cell::Empty, Cell::Art);
    cells[L::Swatch.at()] = data_paint(paint).map_or(Cell::Empty, Cell::Paint);
    cells[L::Kind.at()] = Cell::Int(tag(widget_models::timeline::KINDS, &widget_models::timeline::Kind::Lane));
    cells
}

fn ordered_lanes(lanes: &[u64], parent: Option<fn(u64) -> Option<u64>>) -> Vec<(u64, Option<u64>, bool)> {
    let mut seeds: Vec<u64> = lanes.to_vec();
    seeds.sort_unstable();
    seeds.dedup();
    let Some(parent_of) = parent else {
        return seeds.into_iter().map(|lane| (lane, None, false)).collect();
    };
    let mut all: BTreeSet<u64> = seeds.iter().copied().collect();
    let mut parents: BTreeMap<u64, Option<u64>> = BTreeMap::new();
    for lane in seeds {
        let mut curr = lane;
        let mut path: HashSet<u64> = HashSet::default();
        while !parents.contains_key(&curr) {
            path.insert(curr);
            match parent_of(curr) {
                Some(p) if !path.contains(&p) => {
                    parents.insert(curr, Some(p));
                    all.insert(p);
                    curr = p;
                }
                _ => {
                    parents.insert(curr, None);
                    break;
                }
            }
        }
    }
    let mut children: BTreeMap<Option<u64>, Vec<u64>> = BTreeMap::new();
    for &lane in &all {
        let p = parents.get(&lane).copied().flatten();
        children.entry(p).or_default().push(lane);
    }
    for kids in children.values_mut() {
        kids.sort_unstable();
    }
    fn visit(node: u64, parents: &BTreeMap<u64, Option<u64>>, children: &BTreeMap<Option<u64>, Vec<u64>>, seen: &mut HashSet<u64>, out: &mut Vec<(u64, Option<u64>, bool)>) {
        if !seen.insert(node) {
            return;
        }
        let has_children = children.get(&Some(node)).is_some_and(|kids| !kids.is_empty());
        let p = parents.get(&node).copied().flatten().filter(|p| seen.contains(p));
        out.push((node, p, has_children));
        if let Some(kids) = children.get(&Some(node)) {
            for &kid in kids {
                visit(kid, parents, children, seen, out);
            }
        }
    }
    let mut out = Vec::with_capacity(all.len());
    let mut seen = HashSet::with_capacity(all.len());
    if let Some(roots) = children.get(&None) {
        for &root in roots {
            visit(root, &parents, &children, &mut seen, &mut out);
        }
    }
    for lane in all {
        visit(lane, &parents, &children, &mut seen, &mut out);
    }
    out
}

fn kind_now(gaps: &mut [Gap], replay: &HistoryReplay) {
    if let (Some(g), Some(dark)) = (gaps.last_mut().filter(|g| g.last.is_none()), replay.dark()) {
        g.kind = darkness(dark);
    }
}

fn gap_events(gaps: &mut Vec<Gap>, event: &HistoryEvent) {
    match event {
        HistoryEvent::GapBegins { hour, dark } if gaps.last().is_none_or(|g| g.last.is_some()) => gaps.push(Gap { first: *hour, last: None, kind: dark.darkness(), reason: reason(dark.reason()) }),
        HistoryEvent::GapEnds { last } => {
            if let Some(g) = gaps.last_mut().filter(|g| g.last.is_none()) {
                g.last = Some((*last).max(g.first));
            }
        }
        _ => {}
    }
}

pub fn runs(slice: &Slice, hour: i32) -> Result<(Vec<Run>, Vec<Gap>, i32), String> {
    from_of(slice)?;
    let first = slice.window.first;
    let hour = hour.min(slice.through).max(first);
    let mut r = HistoryReplay::default();
    let mut gaps: Vec<Gap> = Vec::new();
    slice.window.gains(None, hour, |g| replay(&mut r, g, None, hour, &mut gaps, |_| {}));
    gaps.retain(|g| g.last.is_none_or(|l| l >= first));
    gaps.iter_mut().for_each(|g| g.first = g.first.max(first));
    Ok((r.shown(first).runs, gaps, hour))
}

pub fn timeline(look: &Look, beside: &Beside<'_>, slice: &Slice, hour: i32) -> Result<Valid<TimelineModel>, crate::Blocked> {
    let (runs, gaps, hour) = runs(slice, hour).map_err(crate::not_recorded)?;
    let first = slice.window.first;
    let lane_labels = Labels::from(beside, look.lanes);
    let run_labels = if look.runs.name == look.lanes.name { lane_labels.clone() } else { Labels::from(beside, look.runs) };
    let lanes = Lanes::of(look, &lane_labels);
    let held = lanes.held.is_some();
    let mut b = TimelineBuilder::new(hour, first);
    for g in gaps {
        b.gap(g.first, g.last, g.kind, g.reason);
    }
    let keys: Vec<String> = runs.iter().map(|run| lanes.key(run)).collect();
    let ordered: Vec<(String, Option<u64>, bool, usize)> = if held {
        let mut first_run: BTreeMap<(u64, String), usize> = BTreeMap::new();
        for (at, (key, run)) in keys.iter().zip(&runs).enumerate() {
            first_run.entry(lanes.rank(key, run.lane)).or_insert(at);
        }
        first_run.into_iter().map(|((_, key), at)| (key, None, false, at)).collect()
    } else {
        let raw_lanes: Vec<u64> = runs.iter().map(|run| run.lane).collect();
        let at = |lane: u64| runs.iter().position(|run| run.lane == lane);
        ordered_lanes(&raw_lanes, look.parent).into_iter().map(|(lane, parent, kids)| (lane_key(lane), parent, kids, at(lane).unwrap_or(usize::MAX))).collect()
    };
    for (key, parent, has_children, at) in ordered {
        let (name, paint, art) = match runs.get(at) {
            Some(run) => lanes.who(&key, run),
            None => lane_labels.who(key.strip_prefix("lane").and_then(|l| l.parse().ok()).unwrap_or(u64::MAX)),
        };
        let mut l = b.lane(&key, name);
        if let Some(paint) = data_paint(paint) {
            l = l.swatch(paint);
        }
        if let Some(art) = art {
            l = l.flag(art);
        }
        if let Some(parent) = parent {
            l = l.within(&lane_key(parent));
        }
        if has_children {
            l.opens(true);
        }
    }
    for (run, key) in runs.iter().zip(&keys) {
        let (label, paint) = run_label_and_paint(look, beside, &run_labels, run);
        let id = run_id(run, held);
        let mut r = if shape(run) == Shape::Event {
            b.event(key, &id, run.start)
        } else {
            b.run(key, &id, run.start, run.end.map(|e| e.max(run.start)))
        };
        r = r.label(label).since(since(run)).until(until(run));
        if let Some(paint) = paint {
            r.paint(paint);
        }
    }
    b.build().map_err(crate::not_built)
}

const REHELD: &str = "A slot changes holder at this hour, so the timeline is projected again";

pub fn step(look: &Look, beside: &Beside<'_>, model: &mut Valid<TimelineModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), crate::Blocked> {
    let base = model.hour;
    let lane_labels = Labels::from(beside, look.lanes);
    let lanes = Lanes::of(look, &lane_labels);
    let held = lanes.held.is_some();
    if lanes.held.is_some_and(|t| t.changes_in(base, hour)) {
        return Err(crate::not_recorded(REHELD));
    }
    let open: Vec<Run> = model
        .open_runs()
        .filter_map(|row| {
            let lane = widget_models::timeline::lane_of(row)?;
            let id = widget_models::timeline::run_id(&row.key, lane)?;
            let (key, start, id, carried) = key_of(id)?;
            let lane = match carried {
                Some(lane) => lane,
                None => lane.as_str().strip_prefix("lane")?.parse().ok()?,
            };
            Some(Run { key, lane, start, id, held_before: false, end: None, unseen: false })
        })
        .collect();
    let dark = model.spec.0.gaps.last().filter(|g| g.last.is_none()).map(|g| match g.kind {
        Darkness::Blind | Darkness::Load => dataset::stream::Dark::Blind(Arc::from(g.reason.as_str())),
        Darkness::Gap | Darkness::Varies => dataset::stream::Dark::Gap(Arc::from(g.reason.as_str())),
    });
    let mut r = HistoryReplay::resume(open, dark);
    let open_gap = model.spec.0.gaps.last().filter(|g| g.last.is_none());
    let mut gaps: Vec<Gap> = open_gap.cloned().into_iter().collect();
    let mut touched: BTreeMap<(i32, u64), Run> = BTreeMap::new();
    replay(&mut r, gains, Some(base), hour, &mut gaps, |event| {
        if let HistoryEvent::Opened(run) | HistoryEvent::Closed(run) = event {
            touched.insert((run.start, run.key), run);
        }
    });
    let mut lanes_delta = TableDelta::default();
    let mut runs = LogDelta::default();
    let mut new_lanes: Vec<(u64, String, Run)> = Vec::new();
    let mut run_labels: Option<Labels> = None;
    for run in touched.values() {
        let lane = lanes.key(run);
        let key = run_key(&lane, &run_id(run, held));
        if model.runs.position(&key).is_some() {
            let end_cell = run.end.map_or(Cell::Empty, |e| Cell::Int(i64::from(e.max(run.start))));
            let shape_cell = Cell::Int(tag(widget_models::timeline::SHAPES, &shape(run)));
            let until_cell = Cell::Int(tag(widget_models::timeline::UNTILS, &until(run)));
            for (column, cell) in [(R::End, end_cell), (R::Shape, shape_cell), (R::Until, until_cell)] {
                runs.cells.push((key.clone(), u32::try_from(column.at()).unwrap_or(u32::MAX), cell));
            }
            if look.figure.is_some() {
                let labels = run_labels.get_or_insert_with(|| Labels::from(beside, look.runs));
                let (label, _) = run_label_and_paint(look, beside, labels, run);
                runs.cells.push((key, u32::try_from(R::Label.at()).unwrap_or(u32::MAX), Cell::Text(label)));
            }
        } else {
            if model.lanes.position(&RowKey::new(&*lane)).is_none() && !new_lanes.iter().any(|(_, l, _)| *l == lane) {
                new_lanes.push((run.lane, lane.clone(), run.clone()));
            }
            let labels = run_labels.get_or_insert_with(|| Labels::from(beside, look.runs));
            let cells = run_cells(look, beside, labels, &lane, run);
            runs.appended.push(Row::new(key, cells));
        }
    }
    if !new_lanes.is_empty() {
        if look.parent.is_some() {
            let mut existing_ids: Vec<u64> = Vec::with_capacity(model.lanes.rows().len());
            for row in model.lanes.rows() {
                let Some(id) = row.key.as_str().strip_prefix("lane").and_then(|s| s.parse().ok()) else {
                    return Err(crate::not_recorded(NESTED_LANE));
                };
                existing_ids.push(id);
            }
            let mut all_raw = existing_ids.clone();
            all_raw.extend(new_lanes.iter().map(|(lane, ..)| *lane));
            let ordered = ordered_lanes(&all_raw, look.parent);
            let mut seen_existing = 0usize;
            for &(lane_id, ..) in &ordered {
                if seen_existing < existing_ids.len() && existing_ids[seen_existing] == lane_id {
                    seen_existing += 1;
                }
            }
            if seen_existing != existing_ids.len() {
                return Err(crate::not_recorded(NESTED_LANE));
            }
            let by_id: BTreeMap<u64, &Run> = new_lanes.iter().map(|(lane, _, run)| (*lane, run)).collect();
            for (idx, (lane_id, parent, has_children)) in ordered.into_iter().enumerate() {
                let key = lane_key(lane_id);
                let row_key = RowKey::new(&*key);
                if let Some(pos) = model.lanes.position(&row_key) {
                    if has_children && model.lanes.rows()[pos].cells[L::Opens.at()] == Cell::Empty {
                        lanes_delta.cells.push((
                            row_key,
                            u32::try_from(L::Opens.at()).unwrap_or(u32::MAX),
                            Cell::Int(tag(OPENINGS, &Opens::Open)),
                        ));
                    }
                } else {
                    let mut cells = match by_id.get(&lane_id) {
                        Some(run) => lane_cells(&lanes, &key, run),
                        None => {
                            let (name, paint, art) = lane_labels.who(lane_id);
                            let mut cells = vec![Cell::Empty; LANES.len()];
                            cells[L::Name.at()] = Cell::Text(name);
                            cells[L::Flag.at()] = art.map_or(Cell::Empty, Cell::Art);
                            cells[L::Swatch.at()] = data_paint(paint).map_or(Cell::Empty, Cell::Paint);
                            cells[L::Kind.at()] = Cell::Int(tag(widget_models::timeline::KINDS, &widget_models::timeline::Kind::Lane));
                            cells
                        }
                    };
                    if let Some(parent) = parent {
                        cells[L::Parent.at()] = Cell::Key(RowKey::new(&*lane_key(parent)));
                    }
                    if has_children {
                        cells[L::Opens.at()] = Cell::Int(tag(OPENINGS, &Opens::Open));
                    }
                    lanes_delta.inserted.push(Row::new(row_key.clone(), cells));
                    lanes_delta.moves.push((row_key, u32::try_from(idx).unwrap_or(u32::MAX)));
                }
            }
        } else if held {
            let mut ranked: Vec<((u64, String), String, Run)> = new_lanes
                .into_iter()
                .map(|(lane, key, run)| (lanes.rank(&key, lane), key, run))
                .collect();
            ranked.sort_by(|a, b| a.0.cmp(&b.0));
            let drawn: Vec<(u64, String)> = model
                .lanes
                .rows()
                .iter()
                .map(|row| {
                    let raw = row.key.as_str().strip_prefix("lane").and_then(|s| s.parse().ok()).unwrap_or(u64::MAX);
                    lanes.rank(row.key.as_str(), raw)
                })
                .collect();
            for (i, (rank, key, _)) in ranked.iter().enumerate() {
                let at = drawn.partition_point(|d| d < rank) + i;
                if at != drawn.len() + i {
                    lanes_delta.moves.push((RowKey::new(&**key), u32::try_from(at).unwrap_or(u32::MAX)));
                }
            }
            lanes_delta.inserted = ranked
                .iter()
                .map(|(_, key, run)| Row::new(RowKey::new(&**key), lane_cells(&lanes, key, run)))
                .collect();
        } else {
            new_lanes.sort_by_key(|(lane, ..)| *lane);
            let drawn: Vec<u64> = model.lanes.rows().iter().filter_map(|row| row.key.as_str().strip_prefix("lane")?.parse().ok()).collect();
            for (i, (lane, key, _)) in new_lanes.iter().enumerate() {
                let at = drawn.partition_point(|d| d < lane) + i;
                if at != drawn.len() + i {
                    lanes_delta.moves.push((RowKey::new(&**key), u32::try_from(at).unwrap_or(u32::MAX)));
                }
            }
            lanes_delta.inserted = new_lanes.iter().map(|(_, key, run)| Row::new(RowKey::new(&**key), lane_cells(&lanes, key, run))).collect();
        }
    }
    let held_gaps = usize::from(open_gap.is_some());
    let tail = open_gap.zip(gaps.first()).filter(|(was, now)| was != now).map(|(_, now)| now.clone());
    let gaps = widget_models::timeline::GapStep { tail, appended: gaps.split_off(held_gaps) };
    let delta = TimelineDelta { hour: (hour != base).then_some(hour), gaps, lanes: lanes_delta, runs, ..TimelineDelta::default() };
    model.apply(&delta).map_err(crate::not_built)
}

pub fn darkness(dark: &Dark) -> Darkness {
    match dark {
        Dark::Gap(_) => Darkness::Gap,
        Dark::Blind(_) => Darkness::Blind,
    }
}
