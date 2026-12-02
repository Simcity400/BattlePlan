use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use dataset::Descriptor;
use dataset::stream_replay::{HistoryEvent, HistoryReplay, Run};
use widget_core::model::{Cell, Darkness, LogDelta, Paint, Row, RowKey, TableDelta, Valid};
use widget_core::value::Reason;
use widget_core::{Text, TextValue};
use widget_timeline::{Gap, L, LANES, R, Shape, Since, TimelineBuilder, TimelineDelta, TimelineModel, Until, run_key, tag};

use crate::Beside;
use crate::series::Labels;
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

fn data_paint(paint: Option<Paint>) -> Option<Paint> {
    match paint {
        Some(Paint::Role(_)) | None => None,
        Some(other) => Some(other),
    }
}

pub fn lane_key(lane: u64) -> String {
    format!("lane{lane}")
}

fn run_id(run: &Run) -> String {
    format!("{}@{}#{}", run.key, run.start, run.id)
}

fn key_of(id: &str) -> Option<(u64, i32, i64)> {
    let (key, rest) = id.split_once('@')?;
    let (start, identity) = rest.split_once('#')?;
    Some((key.parse().ok()?, start.parse().ok()?, identity.parse().ok()?))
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

fn since(run: &Run) -> Since {
    if run.held_before { Since::HeldBefore } else { Since::Seen }
}

fn until(run: &Run) -> Until {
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
    let (name, label_paint, _) = run_labels.who((look.run)(run));
    let label = with_figure(name, look.figure.and_then(|f| f(run, beside)));
    let paint = match look.kind {
        Some(kind) => data_paint(kind(run)),
        None => data_paint(label_paint),
    };
    (label, paint)
}

fn run_cells(look: &Look, beside: &Beside<'_>, run_labels: &Labels, run: &Run) -> Vec<Cell> {
    let start = run.start;
    let (label, paint) = run_label_and_paint(look, beside, run_labels, run);
    let mut cells = vec![Cell::Empty; widget_timeline::RUNS.len()];
    cells[R::Lane.at()] = Cell::Key(RowKey::new(lane_key(run.lane)));
    cells[R::Start.at()] = Cell::Int(i64::from(start));
    cells[R::End.at()] = run.end.map_or(Cell::Empty, |e| Cell::Int(i64::from(e.max(start))));
    cells[R::Label.at()] = Cell::Text(label);
    cells[R::Paint.at()] = paint.map_or(Cell::Empty, Cell::Paint);
    cells[R::Shape.at()] = Cell::Int(tag(widget_timeline::SHAPES, &shape(run)));
    cells[R::Since.at()] = Cell::Int(tag(widget_timeline::SINCES, &since(run)));
    cells[R::Until.at()] = Cell::Int(tag(widget_timeline::UNTILS, &until(run)));
    cells
}

fn lane_cells(lane_labels: &Labels, lane: u64) -> Vec<Cell> {
    let (name, paint, art) = lane_labels.who(lane);
    let mut cells = vec![Cell::Empty; LANES.len()];
    cells[L::Name.at()] = Cell::Text(name);
    cells[L::Flag.at()] = art.map_or(Cell::Empty, Cell::Art);
    cells[L::Swatch.at()] = data_paint(paint).map_or(Cell::Empty, Cell::Paint);
    cells[L::Kind.at()] = Cell::Int(tag(widget_timeline::KINDS, &widget_timeline::Kind::Lane));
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
        let mut path: HashSet<u64> = HashSet::new();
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

fn darkness(dark: &dataset::stream::Dark) -> Darkness {
    match dark {
        dataset::stream::Dark::Gap(_) => Darkness::Gap,
        dataset::stream::Dark::Blind(_) => Darkness::Blind,
    }
}

fn kind_now(gaps: &mut [Gap], replay: &HistoryReplay) {
    if let (Some(g), Some(dark)) = (gaps.last_mut().filter(|g| g.last.is_none()), replay.dark()) {
        g.kind = darkness(dark);
    }
}

fn gap_events(gaps: &mut Vec<Gap>, event: &HistoryEvent) {
    match event {
        HistoryEvent::GapBegins { hour, dark } if gaps.last().is_none_or(|g| g.last.is_some()) => gaps.push(Gap { first: *hour, last: None, kind: Darkness::Gap, reason: reason(dark.reason()) }),
        HistoryEvent::GapEnds { last } => {
            if let Some(g) = gaps.last_mut().filter(|g| g.last.is_none()) {
                g.last = Some((*last).max(g.first));
            }
        }
        _ => {}
    }
}

pub fn timeline(look: &Look, beside: &Beside<'_>, slice: &Slice, hour: i32) -> Result<Valid<TimelineModel>, String> {
    from_of(slice)?;
    let first = slice.window.first;
    let hour = hour.min(slice.through).max(first);
    let mut r = HistoryReplay::default();
    let mut gaps: Vec<Gap> = Vec::new();
    slice.window.gains(None, hour, |g| replay(&mut r, g, None, hour, &mut gaps, |_| {}));
    let runs = r.shown(first).runs;
    let raw_lanes: Vec<u64> = runs.iter().map(|run| run.lane).collect();
    let lanes = ordered_lanes(&raw_lanes, look.parent);
    let lane_labels = Labels::from(beside, look.lanes);
    let run_labels = if look.runs.name == look.lanes.name { lane_labels.clone() } else { Labels::from(beside, look.runs) };
    let mut b = TimelineBuilder::new(hour, first);
    for g in gaps.into_iter().filter(|g| g.last.is_none_or(|l| l >= first)) {
        b.gap(g.first.max(first), g.last, g.kind, g.reason);
    }
    for (lane, parent, has_children) in lanes {
        let (name, paint, art) = lane_labels.who(lane);
        let mut l = b.lane(&lane_key(lane), name);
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
    for run in &runs {
        let (label, paint) = run_label_and_paint(look, beside, &run_labels, run);
        let key = lane_key(run.lane);
        let id = run_id(run);
        let mut r = if shape(run) == Shape::Event {
            b.event(&key, &id, run.start)
        } else {
            b.run(&key, &id, run.start, run.end.map(|e| e.max(run.start)))
        };
        r = r.label(label).since(since(run)).until(until(run));
        if let Some(paint) = paint {
            r.paint(paint);
        }
    }
    b.build().map_err(|e| e.to_string())
}

pub fn step(look: &Look, beside: &Beside<'_>, model: &mut Valid<TimelineModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    let base = model.hour;
    let open: Vec<Run> = model
        .open_runs()
        .filter_map(|row| {
            let lane = widget_timeline::lane_of(row)?;
            let id = widget_timeline::run_id(&row.key, lane)?;
            let (key, start, id) = key_of(id)?;
            let lane = lane.as_str().strip_prefix("lane")?.parse().ok()?;
            Some(Run { key, lane, start, id, held_before: false, end: None, unseen: false })
        })
        .collect();
    let dark = model.spec.0.gaps.last().filter(|g| g.last.is_none()).map(|g| match g.kind {
        Darkness::Blind => dataset::stream::Dark::Blind(Arc::from(g.reason.as_str())),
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
    let mut lanes = TableDelta::default();
    let mut runs = LogDelta::default();
    let mut new_lanes: Vec<u64> = Vec::new();
    let mut run_labels: Option<Labels> = None;
    for run in touched.values() {
        let key = run_key(&lane_key(run.lane), &run_id(run));
        if model.runs.position(&key).is_some() {
            let end_cell = run.end.map_or(Cell::Empty, |e| Cell::Int(i64::from(e.max(run.start))));
            let shape_cell = Cell::Int(tag(widget_timeline::SHAPES, &shape(run)));
            let until_cell = Cell::Int(tag(widget_timeline::UNTILS, &until(run)));
            for (column, cell) in [(R::End, end_cell), (R::Shape, shape_cell), (R::Until, until_cell)] {
                runs.cells.push((key.clone(), u32::try_from(column.at()).unwrap_or(u32::MAX), cell));
            }
            if look.figure.is_some() {
                let labels = run_labels.get_or_insert_with(|| Labels::from(beside, look.runs));
                let (label, _) = run_label_and_paint(look, beside, labels, run);
                runs.cells.push((key, u32::try_from(R::Label.at()).unwrap_or(u32::MAX), Cell::Text(label)));
            }
        } else {
            if model.lanes.position(&RowKey::new(lane_key(run.lane))).is_none() && !new_lanes.contains(&run.lane) {
                if look.parent.is_some() {
                    return Err(NESTED_LANE.to_owned());
                }
                new_lanes.push(run.lane);
            }
            let labels = run_labels.get_or_insert_with(|| Labels::from(beside, look.runs));
            let cells = run_cells(look, beside, labels, run);
            runs.appended.push(Row { key, cells });
        }
    }
    if !new_lanes.is_empty() {
        new_lanes.sort_unstable();
        let drawn: Vec<u64> = model.lanes.rows().iter().filter_map(|row| row.key.as_str().strip_prefix("lane")?.parse().ok()).collect();
        for (i, &lane) in new_lanes.iter().enumerate() {
            let at = drawn.partition_point(|&d| d < lane) + i;
            if at != drawn.len() + i {
                lanes.moves.push((RowKey::new(lane_key(lane)), u32::try_from(at).unwrap_or(u32::MAX)));
            }
        }
        let lane_labels = if look.lanes.name == look.runs.name {
            run_labels.take().unwrap_or_else(|| Labels::from(beside, look.lanes))
        } else {
            Labels::from(beside, look.lanes)
        };
        lanes.inserted = new_lanes.iter().map(|&lane| Row { key: RowKey::new(lane_key(lane)), cells: lane_cells(&lane_labels, lane) }).collect();
    }
    let held = usize::from(open_gap.is_some());
    let tail = open_gap.zip(gaps.first()).filter(|(was, now)| was != now).map(|(_, now)| now.clone());
    let gaps = widget_timeline::GapStep { tail, appended: gaps.split_off(held) };
    let delta = TimelineDelta { hour: (hour != base).then_some(hour), gaps, lanes, runs, ..TimelineDelta::default() };
    model.apply(&delta).map_err(|e| e.to_string())
}
