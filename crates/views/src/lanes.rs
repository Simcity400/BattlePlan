use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::Descriptor;
use dataset::chart_read::{self, Read};
use dataset::level::{Bucket, Held, RECORDED, bucket_start};
use widget_data::model::series::flag;
use widget_data::model::{LogDelta, Row, RowKey, Valid};
use widget_data::{Bound, Fixed, Format, Value};
use widget_models::heat::{Category, LaneHead, LanesBuilder, LanesDelta, LanesModel, Run, Scale, Tile};

use crate::series::{self, Holding, Labels, Tenancy, VARIES};
use crate::window::{Base, Gain, Slice};
use crate::Beside;

pub use widget_models::heat::{ORDER, PICKS};

const PER_MILLE_DECIMALS: u8 = 3;

#[derive(Clone, Copy, Debug)]
pub enum Swatch {
    Plain,
    Series(u8),
    Ramp(widget_models::heat::Ramp, u16),
}

#[derive(Clone, Copy, Debug)]
pub struct Code {
    pub value: i64,
    pub key: &'static str,
    pub label: &'static str,
    pub swatch: Swatch,
}

fn category(code: &Code) -> Category {
    match code.swatch {
        Swatch::Plain => Category::new(code.key, code.label, None),
        Swatch::Series(slot) => Category::new(code.key, code.label, Some(widget_data::model::Paint::Series(slot))),
        Swatch::Ramp(ramp, per_mille) => Category::on_ramp(code.key, code.label, ramp, Fixed::from_i64(i64::from(per_mille), PER_MILLE_DECIMALS).unwrap_or(Fixed::ZERO)),
    }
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
    pub lane: fn(u64) -> String,
}

pub fn as_keyed(key: u64) -> String {
    lane_key(key)
}

fn lane_of(look: &LanesLook, key: u64) -> String {
    (look.lane)(key)
}

const NOT_SERIES: &str = "These lanes read a series window, and their source answered another kind";
const UNREASONED: &str = "The recording gives no reason.";
const UNSCALED: &str = "This figure is too large to show at this scale.";
const RECOVERED: &str = "The recording's coverage changes at this hour, so the lanes are projected again";
const NEW_LANE: &str = "A lane enters at this hour, so the lanes are projected again";
const BACKWARD: &str = "The lanes are stepped only forward";

fn reason(text: &str) -> widget_data::Reason {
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
            None => Tile::Level(Value::NotRecorded(reason("This recording holds a value these lanes do not name."))),
        },
    }
}

const BOUND_CODE: &str = "The recording holds only a lower bound here, and a lower bound names no code.";

fn tile(look: &LanesLook, held: &Held) -> Option<Tile> {
    match held {
        Held::Value(v) => Some(known(look, *v)),
        Held::AtLeast(v, why) => Some(Tile::Level(match look.tiles {
            Tiles::Level(_) => Fixed::new(i128::from(*v), look.decimals).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), |f| Value::partial(f, reason(why), Bound::AtLeast)),
            Tiles::Category(_) => Value::NotRecorded(reason(BOUND_CODE)),
        })),
        Held::Missing(why) => Some(Tile::Level(Value::NotRecorded(reason(why)))),
        Held::Dark(_) | Held::Absent => None,
    }
}

pub fn mixed(bucket: &Bucket) -> Option<String> {
    let sum = &bucket.sum;
    if !sum.has_value() || sum.flags & flag::MISSING == 0 {
        return None;
    }
    let at = match (sum.flags & flag::BREAK_BEFORE != 0, sum.flags & flag::BREAK_AFTER != 0) {
        (true, true) => "at its start and at its end",
        (true, false) => "at its start",
        (false, true) => "at its end",
        (false, false) => "between its recorded hours",
    };
    let why = match &bucket.reason {
        _ if sum.varied() => VARIES,
        Some(why) => why,
        None if sum.flags & flag::MISSING == 0 => "the recording holds no reading for those hours",
        None => UNREASONED,
    };
    Some(format!("Recorded for only part of these hours, and not recorded {at}: {why} The value shown is the last one recorded in them; a finer zoom shows each hour."))
}

fn summarised(look: &LanesLook, bucket: &Bucket) -> Option<Tile> {
    let sum = &bucket.sum;
    if let Some(why) = mixed(bucket) {
        return Some(match known(look, sum.last) {
            Tile::Level(Value::Known(n)) => Tile::Level(Value::partial(n.get(), reason(&why), Bound::Partial)),
            Tile::Category(code) => {
                let label = match look.tiles {
                    Tiles::Category(codes) => codes.iter().find(|c| *c.key == *code).map_or("a recorded code", |c| c.label),
                    Tiles::Level(_) => "a recorded code",
                };
                Tile::Level(Value::NotRecorded(reason(&format!("{label} at its last recorded hour. {why}"))))
            }
            other => other,
        });
    }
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

pub fn lanes(look: &LanesLook, beside: &Beside<'_>, slice: &Slice, hour: i32, only: Option<&[u64]>, legend: widget_data::legend_at::LegendAt, hidden: &[Arc<str>]) -> Result<Valid<LanesModel>, crate::Blocked> {
    let read = read_of(slice).map_err(crate::not_recorded)?;
    let shift = read.shift;
    let origin = series::origin(read);
    let hour = hour.min(slice.through).max(origin);
    let first = slice.window.first.max(origin);
    let (gains, bands) = slice.window.gains(None, hour, |g| (g.to_vec(), series::gaps(read, first, g)));
    let mut lanes: BTreeMap<u64, Lane> = BTreeMap::new();
    let mut keys: BTreeSet<u64> = read.entered.keys().copied().collect();
    read.closed.keys_in(&mut keys);
    for (_, gain) in &gains {
        if let Gain::Series(chart_read::Gain::Hour { changes, .. }) = gain {
            keys.extend(changes.iter().map(|(key, _)| *key));
        }
    }
    keys.remove(&RECORDED);
    let names = Labels::from(beside, look.names);
    if let Some(tenancy) = names.tenancy() {
        return held_lanes(look, &names, tenancy, read, &keys, &gains, &bands, first, hour, slice.through);
    }
    if let Some(only) = only {
        keys.retain(|key| only.contains(key));
    }
    for &key in &keys {
        lanes.entry(key).or_default();
    }
    for i in 0..read.closed.len() {
        let start = i32::try_from(bucket_start(read.first + i as i64, shift)).unwrap_or(i32::MIN).max(first);
        for &key in &keys {
            lanes.get_mut(&key).expect("seeded").at(start, read.closed.bucket_at(i, key).as_ref().and_then(|b| summarised(look, b)));
        }
    }
    let edge = i32::try_from(bucket_start(read.first + read.closed.len() as i64, shift)).unwrap_or(i32::MAX).max(first);
    for &key in &keys {
        lanes.get_mut(&key).expect("seeded").at(edge, read.entered.get(&key).and_then(|held| tile(look, held)));
    }
    for (_, gain) in &gains {
        let Gain::Series(chart_read::Gain::Hour { hour: at, changes }) = gain else { continue };
        for (key, held) in changes.iter().filter(|(k, _)| *k != RECORDED) {
            if let Some(lane) = lanes.get_mut(key) {
                lane.at(*at, tile(look, held));
            }
        }
    }
    let mut b = LanesBuilder::new(hour, (first, slice.through.max(hour)), scale(look));
    b.legend(legend).hidden(hidden);
    if let Tiles::Category(codes) = look.tiles {
        for code in codes {
            b.category(category(code));
        }
    }
    for (start, last, kind, why) in bands.iter().filter(|band| band.0 <= hour) {
        b.gap(*start, last.map_or(hour, |l| l.min(hour)), *kind, reason(why));
    }
    let only = only.unwrap_or_default();
    let mut order: Vec<u64> = Vec::with_capacity(lanes.len().max(only.len()));
    for &key in only {
        if !order.contains(&key) {
            order.push(key);
        }
    }
    order.extend(lanes.keys().copied().filter(|key| !only.contains(key)));
    let mut runs: Vec<(i32, u64, Option<i32>, Tile)> = Vec::new();
    for key in order {
        let lane = lanes.entry(key).or_default();
        lane.end(hour);
        let (name, _, art) = names.who(key);
        let head = LaneHead::new(name);
        b.lane(&lane_of(look, key), match art {
            Some(art) => head.art(art),
            None => head,
        });
        runs.extend(lane.runs.drain(..).map(|(start, end, tile)| (start, key, end, tile)));
    }
    runs.sort_by_key(|(start, key, _, _)| (*start, *key));
    for (start, key, end, tile) in runs {
        b.run(&lane_of(look, key), start, end, tile);
    }
    b.build().map_err(crate::not_built)
}

const UNHELD: &str = "No single country held this at these hours, so these readings are not given to a country.";
const REHELD: &str = "A slot changes holder at this hour, so the lanes are projected again";

#[expect(clippy::too_many_arguments, reason = "one lanes picture: its look, names, holders, window read, keys, gains, gaps and hours")]
fn held_lanes(look: &LanesLook, names: &Labels, tenancy: &Tenancy, read: &Read, keys: &BTreeSet<u64>, gains: &[(i32, Gain)], bands: &[(i32, Option<i32>, widget_models::time_chart::Darkness, Arc<str>)], first: i32, hour: i32, through: i32) -> Result<Valid<LanesModel>, crate::Blocked> {
    let shift = read.shift;
    let mut segs: BTreeMap<String, (u64, Vec<(u64, i32, i32)>)> = BTreeMap::new();
    for &key in keys {
        for (a, z, held) in tenancy.timeline(key, first, hour) {
            let (id, seed) = match held {
                Holding::One(country) => (tenancy.id(country).to_string(), tenancy.seed(country)),
                Holding::Many => (lane_key(key), key),
                Holding::Nobody => continue,
            };
            segs.entry(id).or_insert_with(|| (seed, Vec::new())).1.push((key, a, z));
        }
    }
    let edge = i32::try_from(bucket_start(read.first + read.closed.len() as i64, shift)).unwrap_or(i32::MAX).max(first);
    let mut order: Vec<(u64, String)> = segs.iter().map(|(id, (seed, _))| (*seed, id.clone())).collect();
    order.sort();
    let mut b = LanesBuilder::new(hour, (first, through.max(hour)), scale(look));
    if let Tiles::Category(codes) = look.tiles {
        for code in codes {
            b.category(category(code));
        }
    }
    for (start, last, kind, why) in bands.iter().filter(|band| band.0 <= hour) {
        b.gap(*start, last.map_or(hour, |l| l.min(hour)), *kind, reason(why));
    }
    let mut built_lanes: Vec<Lane> = (0..order.len()).map(|_| Lane::default()).collect();
    for i in 0..read.closed.len() {
        let at = read.first + i as i64;
        let start = i32::try_from(bucket_start(at, shift)).unwrap_or(i32::MIN).max(first);
        let end = i32::try_from(bucket_start(at + 1, shift) - 1).unwrap_or(i32::MAX);
        for (idx, (_, id)) in order.iter().enumerate() {
            let held = &segs[id].1;
            let tile = match held.iter().find(|(_, a, z)| *a <= start && *z >= end) {
                Some((key, ..)) => read.closed.bucket_at(i, *key).as_ref().and_then(|b| summarised(look, b)),
                None if held.iter().any(|(_, a, z)| *a <= end && *z >= start) => Some(Tile::Level(Value::NotRecorded(reason("Another country took this place within these hours; a finer zoom shows whose each reading is.")))),
                None => None,
            };
            built_lanes[idx].at(start, tile);
        }
    }
    let mut runs: Vec<(i32, String, Option<i32>, Tile)> = Vec::new();
    for ((_, id), mut lane) in order.into_iter().zip(built_lanes) {
        let held = &segs[&id].1;
        let within = |at: i32| held.iter().find(|(_, a, z)| *a <= at && at <= *z).map(|(key, ..)| *key);
        let mut now: BTreeMap<u64, Option<Tile>> = held.iter().map(|(key, ..)| (*key, read.entered.get(key).and_then(|h| tile(look, h)))).collect();
        let shown = |at: i32, now: &BTreeMap<u64, Option<Tile>>| within(at).and_then(|key| now.get(&key).cloned().flatten());
        lane.at(edge, shown(edge, &now));
        let mut cuts: BTreeSet<i32> = held.iter().flat_map(|(_, a, z)| [*a, z.saturating_add(1)]).filter(|at| *at > edge && *at <= hour).collect();
        for (_, gain) in gains {
            let Gain::Series(chart_read::Gain::Hour { hour: at, changes }) = gain else { continue };
            if *at > hour {
                continue;
            }
            for cut in cuts.iter().copied().filter(|c| *c < *at).collect::<Vec<i32>>() {
                cuts.remove(&cut);
                lane.at(cut, shown(cut, &now));
            }
            for (key, h) in changes {
                if let Some(held) = now.get_mut(key) {
                    *held = tile(look, h);
                }
            }
            cuts.remove(at);
            lane.at(*at, shown(*at, &now));
        }
        for cut in cuts {
            lane.at(cut, shown(cut, &now));
        }
        lane.end(hour);
        let (name, art) = match tenancy.country(&id) {
            Some(country) => {
                let (name, _, art) = names.country_who(country);
                (name, art)
            }
            None => (widget_data::TextValue::NotRecorded(reason(UNHELD)), None),
        };
        let head = LaneHead::new(name);
        b.lane(&id, match art {
            Some(art) => head.art(art),
            None => head,
        });
        runs.extend(lane.runs.drain(..).map(|(start, end, tile)| (start, id.clone(), end, tile)));
    }
    runs.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    for (start, id, end, tile) in runs {
        b.run(&id, start, end, tile);
    }
    b.build().map_err(crate::not_built)
}

enum Open {
    Held(RowKey, Run),
    Added(usize),
}

pub fn step_beside(look: &LanesLook, beside: &Beside<'_>, slice: &Slice, model: &mut Valid<LanesModel>, gains: &[(i32, Gain)], hour: i32, only: Option<&[u64]>) -> Result<(), crate::Blocked> {
    let names = Labels::from(beside, look.names);
    if let Some(tenancy) = names.tenancy() {
        let base = model.hour;
        if tenancy.changes_in(base, hour) || gains.iter().any(|(at, g)| *at > base && *at <= hour && matches!(g, Gain::Series(chart_read::Gain::Hour { .. }))) {
            return Err(crate::not_recorded(REHELD));
        }
    }
    step(look, slice, model, gains, hour, only)
}

pub fn step(look: &LanesLook, slice: &Slice, model: &mut Valid<LanesModel>, gains: &[(i32, Gain)], hour: i32, only: Option<&[u64]>) -> Result<(), crate::Blocked> {
    let base = model.hour;
    let hour = hour.min(slice.through);
    if hour < base {
        return Err(crate::not_recorded(BACKWARD));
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
                return Err(crate::not_recorded(RECOVERED));
            }
            if only.is_some_and(|only| !only.contains(key)) {
                continue;
            }
            let lane = RowKey::new(lane_of(look, *key));
            if model.lanes.position(&lane).is_none() {
                return Err(crate::not_recorded(NEW_LANE));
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
                runs.appended.push(Row::new(Run::key(&lane, *at), vec![Run { lane, start: *at, end: None, tile }]));
            }
        }
    }
    let delta = LanesDelta { hour: (hour != base).then_some(hour), spec, runs, ..LanesDelta::default() };
    model.apply(&delta).map_err(crate::not_built)
}

pub const fn order(choices: &'static crate::Choices) -> crate::OptionSpec {
    crate::OptionSpec { name: widget_models::heat::ORDER, label: "Lane Order", kind: crate::OptionKind::Rows(choices) }
}

pub fn manual(options: &crate::Options) -> Vec<String> {
    options.rows(widget_models::heat::ORDER).iter().map(|key| key.strip_prefix('#').unwrap_or(key).to_owned()).collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub key: String,
    pub active: bool,
    pub latest: i32,
}

pub fn arrange(manual: &[String], picked: &[String], mut seen: Vec<Seen>) -> Vec<String> {
    let mut base: Vec<String> = Vec::new();
    if picked.is_empty() {
        let id = |s: &Seen| (s.key.parse::<u64>().ok(), s.key.clone());
        seen.sort_by(|a, b| b.active.cmp(&a.active).then_with(|| b.latest.cmp(&a.latest)).then_with(|| id(a).cmp(&id(b))));
        base.extend(seen.into_iter().map(|s| s.key));
    } else {
        for key in picked {
            if !base.contains(key) {
                base.push(key.clone());
            }
        }
    }
    let mut out: Vec<String> = manual.iter().filter(|key| base.contains(key)).cloned().collect();
    out.dedup();
    let rest: Vec<String> = base.into_iter().filter(|key| !out.contains(key)).collect();
    out.extend(rest);
    out
}

pub fn in_place(model: &mut Valid<LanesModel>, mut fresh: Valid<LanesModel>, manual: bool) -> Result<(), String> {
    let before: Vec<&RowKey> = model.lanes.rows().iter().map(|r| &r.key).collect();
    let now: Vec<&RowKey> = fresh.lanes.rows().iter().map(|r| &r.key).collect();
    let mut order: Vec<RowKey> = before.iter().filter(|k| now.contains(k)).map(|k| (*k).clone()).collect();
    let newcomers: Vec<RowKey> = now.iter().filter(|k| !before.contains(k)).map(|k| (*k).clone()).collect();
    if manual {
        order.extend(newcomers);
    } else {
        order.splice(0..0, newcomers);
    }
    let moves = order.into_iter().enumerate().map(|(i, k)| (k, u32::try_from(i).unwrap_or(u32::MAX))).collect();
    fresh.apply(&LanesDelta { lanes: widget_data::model::TableDelta { moves, ..widget_data::model::TableDelta::default() }, ..LanesDelta::default() }).map_err(|e| e.to_string())?;
    *model = fresh;
    Ok(())
}

#[cfg(test)]
mod arrange_tests {
    use super::*;

    fn seen(key: &str, active: bool, latest: i32) -> Seen {
        Seen { key: key.to_owned(), active, latest }
    }

    #[test]
    fn lanes_arrange_by_hand_first_then_the_rest_and_a_pick_is_exactly_the_picked_regions() {
        let defaults = || vec![seen("1", false, 50), seen("2", true, 10), seen("3", true, 90), seen("4", false, 70)];
        assert_eq!(arrange(&[], &[], defaults()), ["3", "2", "4", "1"], "active at the playhead first, then the latest activity");
        let by_hand = ["4".to_owned(), "1".to_owned()];
        assert_eq!(arrange(&by_hand, &[], defaults()), ["4", "1", "3", "2"], "a manual order keeps its regions in place and newcomers follow at the end");
        let picked = ["2".to_owned(), "9".to_owned(), "4".to_owned()];
        assert_eq!(arrange(&by_hand, &picked, defaults()), ["4", "2", "9"], "a pick shows exactly the picked regions; one removed keeps the others' order");
    }
}

pub const SCORE_DECIMALS: u8 = 5;
const ONE_SIDE: &str = "The recording holds only one side's score at this hour.";
const SCORE_BOUND: &str = "The recording holds only a lower bound for this score.";

pub type Pair = (Option<Value>, Option<Value>);

fn score_of(raw: i64) -> Value {
    Fixed::from_i64(raw, SCORE_DECIMALS).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), Value::known)
}

pub fn score_held(held: &Held) -> Option<Value> {
    match held {
        Held::Value(v) => Some(score_of(*v)),
        Held::AtLeast(v, why) => Some(Fixed::from_i64(*v, SCORE_DECIMALS).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), |f| Value::partial(f, reason(if why.trim().is_empty() { SCORE_BOUND } else { why }), Bound::AtLeast))),
        Held::Missing(why) => Some(Value::NotRecorded(reason(why))),
        Held::Dark(_) | Held::Absent => None,
    }
}

pub fn score_bucket(bucket: &Bucket) -> Option<Value> {
    let sum = &bucket.sum;
    if let Some(why) = mixed(bucket) {
        return Some(match score_of(sum.last) {
            Value::Known(n) => Value::partial(n.get(), reason(&why), Bound::Partial),
            other => other,
        });
    }
    if sum.has_value() {
        return Some(score_of(sum.last));
    }
    if sum.flags & flag::MISSING == 0 {
        return None;
    }
    let why = match &bucket.reason {
        _ if sum.varied() => VARIES,
        Some(why) => why,
        None => UNREASONED,
    };
    Some(Value::NotRecorded(reason(why)))
}

pub fn paired((friendly, enemy): Pair) -> Option<(Value, Value)> {
    let one = || Value::NotRecorded(reason(ONE_SIDE));
    match (friendly, enemy) {
        (None, None) => None,
        (f, e) => Some((f.unwrap_or_else(one), e.unwrap_or_else(one))),
    }
}

#[derive(Default)]
pub struct Scores {
    runs: Vec<(i32, Option<i32>, (Value, Value))>,
    open: Option<(i32, (Value, Value))>,
}

impl Scores {
    pub fn at(&mut self, start: i32, pair: Option<(Value, Value)>) {
        if self.open.as_ref().map(|(_, p)| p) == pair.as_ref() {
            return;
        }
        if let Some((from, p)) = self.open.take().filter(|(from, _)| *from < start) {
            self.runs.push((from, Some(start - 1), p));
        }
        self.open = pair.map(|p| (start, p));
    }

    pub fn end(&mut self, last: i32) -> Vec<(i32, Option<i32>, (Value, Value))> {
        if let Some((from, p)) = self.open.take() {
            self.runs.push((from, None, p));
        }
        let mut runs = std::mem::take(&mut self.runs);
        runs.retain(|(from, _, _)| *from <= last);
        for run in &mut runs {
            run.1 = run.1.filter(|e| *e < last);
        }
        runs
    }
}

pub fn put_scores(b: &mut LanesBuilder, scores: Vec<(i32, String, Option<i32>, (Value, Value))>) {
    let mut scores = scores;
    scores.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    for (start, lane, end, (friendly, enemy)) in scores {
        b.score(&lane, start, end, friendly, enemy);
    }
}

enum OpenScore {
    Held(RowKey, widget_models::heat::Score),
    Added(usize),
}

pub struct ScoreSteps {
    open: HashMap<RowKey, (OpenScore, Pair)>,
    appended: Vec<Option<Row<widget_models::heat::Score>>>,
    closed: Vec<(RowKey, u32, widget_models::heat::Score)>,
}

impl ScoreSteps {
    pub fn of(model: &LanesModel) -> ScoreSteps {
        let mut open = HashMap::new();
        for row in model.scores.rows() {
            if let Some(score) = row.cells.first() {
                match score.end {
                    None => open.insert(score.lane.clone(), (OpenScore::Held(row.key.clone(), score.clone()), (Some(score.friendly.clone()), Some(score.enemy.clone())))),
                    Some(_) => open.remove(&score.lane),
                };
            }
        }
        ScoreSteps { open, appended: Vec::new(), closed: Vec::new() }
    }

    pub fn set(&mut self, lane: &RowKey, at: i32, measure: dataset::sided::Measure, value: Option<Value>) {
        use dataset::sided::Measure;
        let (was, mut pair) = match self.open.remove(lane) {
            Some((open, pair)) => (Some(open), pair),
            None => (None, (None, None)),
        };
        match measure {
            Measure::Friendly => pair.0 = value,
            Measure::Enemy => pair.1 = value,
            Measure::Main => {}
        }
        let now = paired(pair.clone());
        match was {
            Some(OpenScore::Added(i)) if self.appended[i].as_ref().and_then(|r| r.cells.first()).is_some_and(|s| s.start == at) => {
                match now {
                    Some((friendly, enemy)) => {
                        if let Some(row) = self.appended[i].as_mut()
                            && let Some(score) = row.cells.make_mut().first_mut()
                        {
                            score.friendly = friendly;
                            score.enemy = enemy;
                        }
                        self.open.insert(lane.clone(), (OpenScore::Added(i), pair));
                    }
                    None => self.appended[i] = None,
                }
                return;
            }
            Some(OpenScore::Added(i)) => {
                let same = self.appended[i].as_ref().and_then(|r| r.cells.first()).is_some_and(|s| now.as_ref().is_some_and(|(f, e)| s.friendly == *f && s.enemy == *e));
                if same {
                    self.open.insert(lane.clone(), (OpenScore::Added(i), pair));
                    return;
                }
                if let Some(score) = self.appended[i].as_mut().and_then(|row| row.cells.make_mut().first_mut()) {
                    score.end = Some(at - 1);
                }
            }
            Some(OpenScore::Held(key, score)) => {
                if now.as_ref().is_some_and(|(f, e)| score.friendly == *f && score.enemy == *e) {
                    self.open.insert(lane.clone(), (OpenScore::Held(key, score), pair));
                    return;
                }
                self.closed.push((key, 0, widget_models::heat::Score { end: Some(at - 1), ..score }));
            }
            None => {}
        }
        if let Some((friendly, enemy)) = now {
            self.open.insert(lane.clone(), (OpenScore::Added(self.appended.len()), pair));
            let score = widget_models::heat::Score { lane: lane.clone(), start: at, end: None, friendly, enemy };
            self.appended.push(Some(Row::new(widget_models::heat::Run::key(lane, at), vec![score])));
        }
    }

    pub fn delta(self) -> LogDelta<widget_models::heat::Score> {
        LogDelta { cells: self.closed, appended: self.appended.into_iter().flatten().collect(), ..LogDelta::default() }
    }
}

pub fn drilled_region(options: &crate::Options) -> Result<Option<(u32, bool, String)>, crate::Blocked> {
    let Some(drill) = options.drill() else { return Ok(None) };
    let label = drill.label.as_deref().map(str::to_owned).or_else(|| drill.path.last().map(|id| id.to_string())).unwrap_or_default();
    match drill.path.first().map(|id| id.parse::<u32>()) {
        Some(Ok(region)) => Ok(Some((region, drill.root > 0, label))),
        _ => Err(crate::common::drill_gone(&label)),
    }
}

pub fn region_into(region: u32, name: &widget_data::TextValue, title: &str) -> widget_data::drill::Into {
    let name = name.text().map_or_else(|| format!("Region {region}"), |t| t.as_str().to_owned());
    widget_data::drill::Into { ids: vec![Arc::from(region.to_string())], title: Arc::from(format!("{name} {title}")), name: Arc::from(name), view: None }
}
