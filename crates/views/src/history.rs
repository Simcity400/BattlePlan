use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::stream_replay::{HistoryEvent, HistoryReplay, Run};
use widget_core::model::{Cell, Darkness, LogDelta, Row, RowKey, TableDelta, Valid};
use widget_core::value::Reason;
use widget_core::TextValue;
use widget_timeline::{Gap, L, LANES, R, Since, TimelineBuilder, TimelineDelta, TimelineModel, Until, run_key, tag};

use crate::window::{Base, Gain, Slice};

#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub lane: fn(u64) -> String,
    pub label: fn(u64) -> String,
}

const NOT_HISTORY: &str = "This timeline reads a history window, and its source answered another kind";
const UNREASONED: &str = "The recording gives no reason.";
const NO_NAME: &str = "The recording holds no name for this lane.";

fn reason(text: &str) -> Reason {
    dataset::rows::reason(if text.trim().is_empty() { UNREASONED } else { text })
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
        Base::Series(_) => Err(NOT_HISTORY.to_owned()),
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

fn run_cells(look: &Look, run: &Run) -> Vec<Cell> {
    let start = run.start;
    let mut cells = vec![Cell::Empty; widget_timeline::RUNS.len()];
    cells[R::Lane.at()] = Cell::Key(RowKey::new(lane_key(run.lane)));
    cells[R::Start.at()] = Cell::Int(i64::from(start));
    cells[R::End.at()] = run.end.map_or(Cell::Empty, |e| Cell::Int(i64::from(e.max(start))));
    cells[R::Label.at()] = Cell::Text(TextValue::from_option(Some((look.label)(run.key).as_str()), reason(NO_NAME)));
    cells[R::Shape.at()] = Cell::Int(tag(widget_timeline::SHAPES, &widget_timeline::Shape::Bar));
    cells[R::Since.at()] = Cell::Int(tag(widget_timeline::SINCES, &since(run)));
    cells[R::Until.at()] = Cell::Int(tag(widget_timeline::UNTILS, &if run.unseen { Until::Unseen } else { Until::Seen }));
    cells
}

fn lane_cells(look: &Look, lane: u64) -> Vec<Cell> {
    let mut cells = vec![Cell::Empty; LANES.len()];
    cells[L::Name.at()] = Cell::Text(TextValue::from_option(Some((look.lane)(lane).as_str()), reason(NO_NAME)));
    cells[L::Kind.at()] = Cell::Int(tag(widget_timeline::KINDS, &widget_timeline::Kind::Lane));
    cells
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

pub fn timeline(look: &Look, slice: &Slice, hour: i32) -> Result<Valid<TimelineModel>, String> {
    from_of(slice)?;
    let first = slice.window.first;
    let hour = hour.min(slice.through).max(first);
    let mut r = HistoryReplay::default();
    let mut gaps: Vec<Gap> = Vec::new();
    slice.window.gains(None, hour, |g| replay(&mut r, g, None, hour, &mut gaps, |_| {}));
    let runs = r.shown(first).runs;
    let mut lanes: Vec<u64> = runs.iter().map(|run| run.lane).collect();
    lanes.sort_unstable();
    lanes.dedup();
    let mut b = TimelineBuilder::new(hour, first);
    for g in gaps.into_iter().filter(|g| g.last.is_none_or(|l| l >= first)) {
        b.gap(g.first.max(first), g.last, g.kind, g.reason);
    }
    for lane in lanes {
        b.lane(&lane_key(lane), TextValue::from_option(Some((look.lane)(lane).as_str()), reason(NO_NAME)));
    }
    for run in &runs {
        b.run(&lane_key(run.lane), &run_id(run), run.start, run.end.map(|e| e.max(run.start)))
            .label(TextValue::from_option(Some((look.label)(run.key).as_str()), reason(NO_NAME)))
            .since(since(run))
            .until(if run.unseen { Until::Unseen } else { Until::Seen });
    }
    b.build().map_err(|e| e.to_string())
}

pub fn step(look: &Look, model: &mut Valid<TimelineModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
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
    for run in touched.values() {
        let key = run_key(&lane_key(run.lane), &run_id(run));
        let cells = run_cells(look, run);
        if model.runs.position(&key).is_some() {
            for column in [R::End, R::Until] {
                runs.cells.push((key.clone(), u32::try_from(column.at()).unwrap_or(u32::MAX), cells[column.at()].clone()));
            }
        } else {
            if model.lanes.position(&RowKey::new(lane_key(run.lane))).is_none() && !new_lanes.contains(&run.lane) {
                new_lanes.push(run.lane);
            }
            runs.appended.push(Row { key, cells });
        }
    }
    new_lanes.sort_unstable();
    let drawn: Vec<u64> = model.lanes.rows().iter().filter_map(|row| row.key.as_str().strip_prefix("lane")?.parse().ok()).collect();
    for (i, &lane) in new_lanes.iter().enumerate() {
        let at = drawn.partition_point(|&d| d < lane) + i;
        if at != drawn.len() + i {
            lanes.moves.push((RowKey::new(lane_key(lane)), u32::try_from(at).unwrap_or(u32::MAX)));
        }
    }
    lanes.inserted = new_lanes.iter().map(|&lane| Row { key: RowKey::new(lane_key(lane)), cells: lane_cells(look, lane) }).collect();
    let held = usize::from(open_gap.is_some());
    let tail = open_gap.zip(gaps.first()).filter(|(was, now)| was != now).map(|(_, now)| now.clone());
    let gaps = widget_timeline::GapStep { tail, appended: gaps.split_off(held) };
    let delta = TimelineDelta { hour: (hour != base).then_some(hour), gaps, lanes, runs, ..TimelineDelta::default() };
    model.apply(&delta).map_err(|e| e.to_string())
}
