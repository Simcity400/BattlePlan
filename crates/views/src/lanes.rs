use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::Descriptor;
use dataset::chart_read::{self, Read};
use dataset::level::{Bucket, Held, RECORDED, bucket_start};
use widget_core::model::series::flag;
use widget_core::model::{LogDelta, Row, RowKey, Valid};
use widget_core::{Fixed, Format, Value};
use widget_heat::{Category, LaneHead, LanesBuilder, LanesDelta, LanesModel, Run, Scale, Tile};

use crate::series::{self, Labels, VARIES};
use crate::window::{Base, Gain, Slice};
use crate::Beside;

#[derive(Clone, Copy, Debug)]
pub struct Code {
    pub value: i64,
    pub key: &'static str,
    pub label: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub enum Tiles {
    Level(fn() -> Scale),
    Category(&'static [Code]),
}

#[derive(Clone, Copy, Debug)]
pub struct LanesLook {
    pub tiles: Tiles,
    pub decimals: u8,
    pub names: &'static Descriptor,
}

const NOT_SERIES: &str = "These lanes read a series window, and their source answered another kind";
const UNREASONED: &str = "The recording gives no reason.";
const UNSCALED: &str = "The stored value does not fit the lane's number at this scale.";
const RECOVERED: &str = "The recording's coverage changes at this hour, so the lanes are projected again";
const NEW_LANE: &str = "A lane enters at this hour, so the lanes are projected again";
const BACKWARD: &str = "The lanes are stepped only forward";

fn reason(text: &str) -> widget_core::Reason {
    dataset::rows::reason(if text.trim().is_empty() { UNREASONED } else { text })
}

pub fn lane_key(key: u64) -> String {
    key.to_string()
}

fn known(look: &LanesLook, v: i64) -> Tile {
    match look.tiles {
        Tiles::Level(_) => Tile::Level(Fixed::new(i128::from(v), look.decimals).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), Value::known)),
        Tiles::Category(codes) => match codes.iter().find(|c| c.value == v) {
            Some(code) => Tile::Category(Arc::from(code.key)),
            None => Tile::Level(Value::NotRecorded(reason(&format!("The recording holds the code {v}, which these lanes do not name.")))),
        },
    }
}

fn tile(look: &LanesLook, held: &Held) -> Option<Tile> {
    match held {
        Held::Value(v) => Some(known(look, *v)),
        Held::Missing(why) => Some(Tile::Level(Value::NotRecorded(reason(why)))),
        Held::Dark(_) | Held::Absent => None,
    }
}

fn summarised(look: &LanesLook, bucket: &Bucket) -> Option<Tile> {
    let sum = &bucket.sum;
    if sum.has_value() {
        return Some(known(look, sum.last));
    }
    if sum.flags & flag::MISSING == 0 {
        return None;
    }
    let why = match &bucket.reason {
        _ if sum.varied() => VARIES,
        Some(why) => why,
        None => UNREASONED,
    };
    Some(Tile::Level(Value::NotRecorded(reason(why))))
}

fn read_of(slice: &Slice) -> Result<&Read, String> {
    match &slice.window.base {
        Base::Series(read) => Ok(read),
        Base::History { .. } | Base::Log(_) => Err(NOT_SERIES.to_owned()),
    }
}

#[derive(Default)]
struct Lane {
    runs: Vec<(i32, Option<i32>, Tile)>,
    open: Option<(i32, Tile)>,
}

impl Lane {
    fn at(&mut self, start: i32, tile: Option<Tile>) {
        if self.open.as_ref().map(|(_, t)| t) == tile.as_ref() {
            return;
        }
        if let Some((from, t)) = self.open.take().filter(|(from, _)| *from < start) {
            self.runs.push((from, Some(start - 1), t));
        }
        self.open = tile.map(|t| (start, t));
    }

    fn end(&mut self, last: i32) {
        if let Some((from, t)) = self.open.take() {
            self.runs.push((from, None, t));
        }
        self.runs.retain(|(from, _, _)| *from <= last);
        for run in &mut self.runs {
            run.1 = run.1.filter(|e| *e < last);
        }
    }
}

fn scale(look: &LanesLook) -> Scale {
    match look.tiles {
        Tiles::Level(scale) => scale(),
        Tiles::Category(_) => Scale::sequential(Format::Integer),
    }
}

pub fn lanes(look: &LanesLook, beside: &Beside<'_>, slice: &Slice, hour: i32) -> Result<Valid<LanesModel>, String> {
    let read = read_of(slice)?;
    let shift = read.shift;
    let origin = series::origin(read);
    let hour = hour.min(slice.through).max(origin);
    let first = slice.window.first.max(origin);
    let (gains, bands) = slice.window.gains(None, hour, |g| (g.to_vec(), series::gaps(read, first, g)));
    let mut lanes: BTreeMap<u64, Lane> = BTreeMap::new();
    let mut keys: BTreeSet<u64> = read.entered.keys().copied().collect();
    for bucket in &read.closed {
        keys.extend(bucket.keys().copied());
    }
    for (_, gain) in &gains {
        if let Gain::Series(chart_read::Gain::Hour { changes, .. }) = gain {
            keys.extend(changes.iter().map(|(key, _)| *key));
        }
    }
    keys.remove(&RECORDED);
    for &key in &keys {
        let lane = lanes.entry(key).or_default();
        for (i, bucket) in read.closed.iter().enumerate() {
            let start = i32::try_from(bucket_start(read.first + i as i64, shift)).unwrap_or(i32::MIN).max(first);
            lane.at(start, bucket.get(&key).and_then(|b| summarised(look, b)));
        }
        let edge = i32::try_from(bucket_start(read.first + read.closed.len() as i64, shift)).unwrap_or(i32::MAX).max(first);
        lane.at(edge, read.entered.get(&key).and_then(|held| tile(look, held)));
    }
    for (_, gain) in &gains {
        let Gain::Series(chart_read::Gain::Hour { hour: at, changes }) = gain else { continue };
        for (key, held) in changes.iter().filter(|(k, _)| *k != RECORDED) {
            if let Some(lane) = lanes.get_mut(key) {
                lane.at(*at, tile(look, held));
            }
        }
    }
    let names = Labels::from(beside, look.names);
    let mut b = LanesBuilder::new(hour, (first, slice.through.max(hour)), scale(look));
    if let Tiles::Category(codes) = look.tiles {
        for code in codes {
            b.category(Category::new(code.key, code.label, None));
        }
    }
    for (start, last, _, why) in bands.iter().filter(|band| band.0 <= hour) {
        b.gap(*start, last.map_or(hour, |l| l.min(hour)), reason(why));
    }
    let mut runs: Vec<(i32, u64, Option<i32>, Tile)> = Vec::new();
    for (&key, lane) in &mut lanes {
        lane.end(hour);
        let (name, _, art) = names.who(key);
        let head = LaneHead::new(name);
        b.lane(&lane_key(key), match art {
            Some(art) => head.art(art),
            None => head,
        });
        runs.extend(lane.runs.drain(..).map(|(start, end, tile)| (start, key, end, tile)));
    }
    runs.sort_by_key(|(start, key, _, _)| (*start, *key));
    for (start, key, end, tile) in runs {
        b.run(&lane_key(key), start, end, tile);
    }
    b.build().map_err(|e| e.to_string())
}

enum Open {
    Held(RowKey, Run),
    Added(usize),
}

pub fn step(look: &LanesLook, slice: &Slice, model: &mut Valid<LanesModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    let base = model.hour;
    let hour = hour.min(slice.through);
    if hour < base {
        return Err(BACKWARD.to_owned());
    }
    let through = slice.through.max(hour);
    let held = &model.spec.0;
    let spec = (held.end != through || hour > base && held.gaps.last().is_some_and(|g| g.last == base)).then(|| {
        let mut next = held.clone();
        next.end = through;
        if let Some(gap) = next.gaps.last_mut().filter(|g| g.last == base) {
            gap.last = hour;
        }
        next
    });
    let mut open: HashMap<RowKey, Open> = HashMap::new();
    for row in model.runs.rows() {
        if let Some(run) = row.cells.first() {
            match run.end {
                None => open.insert(run.lane.clone(), Open::Held(row.key.clone(), run.clone())),
                Some(_) => open.remove(&run.lane),
            };
        }
    }
    let mut runs: LogDelta<Run> = LogDelta::default();
    for (_, gain) in gains {
        let Gain::Series(chart_read::Gain::Hour { hour: at, changes }) = gain else { continue };
        if *at <= base || *at > hour {
            continue;
        }
        for (key, held) in changes {
            if *key == RECORDED {
                return Err(RECOVERED.to_owned());
            }
            let lane = RowKey::new(lane_key(*key));
            if model.lanes.position(&lane).is_none() {
                return Err(NEW_LANE.to_owned());
            }
            let now = tile(look, held);
            let was = match open.get(&lane) {
                Some(Open::Held(_, run)) => Some(&run.tile),
                Some(Open::Added(i)) => runs.appended[*i].cells.first().map(|run| &run.tile),
                None => None,
            };
            if was == now.as_ref() {
                continue;
            }
            match open.remove(&lane) {
                Some(Open::Held(row, run)) => runs.cells.push((row, 0, Run { end: Some(at - 1), ..run })),
                Some(Open::Added(i)) => {
                    if let Some(run) = runs.appended[i].cells.first_mut() {
                        run.end = Some(at - 1);
                    }
                }
                None => {}
            }
            if let Some(tile) = now {
                open.insert(lane.clone(), Open::Added(runs.appended.len()));
                runs.appended.push(Row { key: Run::key(&lane, *at), cells: vec![Run { lane, start: *at, end: None, tile }] });
            }
        }
    }
    let delta = LanesDelta { hour: (hour != base).then_some(hour), spec, runs, ..LanesDelta::default() };
    model.apply(&delta).map_err(|e| e.to_string())
}
