use std::collections::{BTreeMap, BTreeSet, HashMap};

use dataset::chart_read::{self, Read};
use dataset::level::{Bucket, Held, RECORDED, bucket_start};
use dataset::rows::reason as make_reason;
use replay_data::rows::NavalRegionControlRow;
use views::common::COUNTRY;
use views::series::{self, Labels, VARIES};
use views::{Base, Beside, Choose, Family, Gain, Options, Program, Read as ViewRead, Side, Slice, Stepping, View};
use widget_core::model::series::flag;
use widget_core::model::{LogDelta, Row, RowKey, Valid};
use widget_core::{Bound, Fixed, Format, Reason, Value};
use widget_heat::{LaneHead, LanesBuilder, LanesDelta, LanesModel, Run, Scale, Tile};

use crate::supremacy::{SUPREMACY, region_name, series_key, split_series_key};
use crate::supremacy_shares::{CHOOSE_PROMPT, OPTIONS, TOP_REGIONS};

const DECIMALS: u8 = 2;
const NOT_SERIES: &str = "These lanes read a series window, and their source answered another kind";
const UNREASONED: &str = "The recording gives no reason.";
const UNSCALED: &str = "The stored value does not fit the lane's number at this scale.";
const RECOVERED: &str = "The recording's coverage changes at this hour, so the lanes are projected again";
const NEW_LANE: &str = "A lane enters at this hour, so the lanes are projected again";
const FALLBACK_CHANGED: &str = "A shared fallback or cleared region changed at this hour, so the lanes are projected again";
const BACKWARD: &str = "The lanes are stepped only forward";

fn reason(text: &str) -> Reason {
    make_reason(if text.trim().is_empty() { UNREASONED } else { text })
}

fn share_scale() -> Scale {
    Scale::diverging(Format::RecordedPercent)
        .fixed(Fixed::ZERO, Fixed::integer(100))
        .around(Fixed::integer(50))
}

fn known_tile(v: i64) -> Tile {
    Tile::Level(
        Fixed::new(i128::from(v), DECIMALS)
            .ok()
            .filter(|f| *f >= Fixed::ZERO && *f <= Fixed::integer(100))
            .map_or_else(|| Value::NotRecorded(reason(UNSCALED)), Value::known),
    )
}

fn held_tile(held: &Held) -> Option<Tile> {
    match held {
        Held::Value(v) => Some(known_tile(*v)),
        Held::Missing(why) => Some(Tile::Level(Value::NotRecorded(reason(why)))),
        Held::Dark(_) | Held::Absent => None,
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

    fn active_at_end(&self) -> bool {
        self.runs.last().is_some_and(|(_, end, _)| end.is_none())
    }

    fn latest_hour(&self, hour: i32) -> i32 {
        self.runs.last().map_or(i32::MIN, |(_, end, _)| end.unwrap_or(hour))
    }
}

fn summarised_tile(bucket: &Bucket) -> Option<Tile> {
    let sum = &bucket.sum;
    if let Some(why) = views::lanes::mixed(bucket) {
        return Some(match known_tile(sum.last) {
            Tile::Level(Value::Known(n)) => Tile::Level(Value::partial(n.get(), reason(&why), Bound::Partial)),
            other => other,
        });
    }
    if sum.has_value() {
        return Some(known_tile(sum.last));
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
        Base::History { .. } => Err(NOT_SERIES.to_owned()),
    }
}

pub const READS: &[ViewRead] = &[ViewRead { dataset: &SUPREMACY, params: &[] }, views::series::HOLDERS];
const NO_HOLDERS: &str = "This timeline reads no holder history (world.holders), so the chosen country cannot be followed through its slots.";
const MOVED: &str = "The chosen country changed slot within these hours; a finer zoom shows each hour.";

fn viewer(options: &Options, beside: &Beside<'_>) -> Result<(Labels, usize), String> {
    let Some(tag) = options.country(COUNTRY.name) else {
        return Err(CHOOSE_PROMPT.to_owned());
    };
    match beside.of(&dataset::holders::HOLDERS) {
        None => return Err(NO_HOLDERS.to_owned()),
        Some(Side::Without(why)) => return Err(why.to_string()),
        Some(Side::Read(holders)) => {
            if let Some(why) = &holders.missing {
                return Err(why.to_string());
            }
        }
    }
    let labels = Labels::of(beside);
    let tenancy = labels.tenancy().ok_or(NO_HOLDERS)?;
    let country = match tenancy.countries(tag) {
        [] => return Err(format!("world.holders holds no country for {tag} up to this hour.")),
        [one] => *one,
        [first, second, ..] => return Err(format!("More than one country holds {tag} (as {} and {}), so its naval supremacy cannot be followed as one.", tenancy.id(*first), tenancy.id(*second))),
    };
    Ok((labels, country))
}

struct Viewed<'a> {
    stints: &'a [(u32, i32, i32)],
    own: HashMap<u64, Held>,
    every: HashMap<u32, Held>,
}

impl Viewed<'_> {
    fn slot_at(&self, hour: i32) -> Option<u32> {
        self.stints.iter().find(|(_, a, z)| *a <= hour && hour <= *z).map(|(slot, ..)| *slot)
    }

    fn tile(&self, region: u32, hour: i32) -> Option<Tile> {
        let slot = self.slot_at(hour)?;
        self.own.get(&series_key(slot, region)).and_then(held_tile).or_else(|| self.every.get(&region).and_then(held_tile))
    }
}

pub fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<LanesModel>, String> {
    let (labels, country) = viewer(options, beside)?;
    let read = read_of(slice)?;
    let every = NavalRegionControlRow::EVERY_VIEWER;
    let shift = read.shift;
    let origin = series::origin(read);
    let hour = hour.min(slice.through).max(origin);
    let first = slice.window.first.max(origin);
    let (gains, bands) = slice.window.gains(None, hour, |g| (g.to_vec(), series::gaps(read, first, g)));
    let tenancy = labels.tenancy().ok_or(NO_HOLDERS)?;
    let stints: Vec<(u32, i32, i32)> = tenancy.stints(country, first, hour).into_iter().filter_map(|(slot, a, z)| Some((u32::try_from(slot).ok()?, a, z))).collect();
    let slots: BTreeSet<u32> = stints.iter().map(|(slot, ..)| *slot).collect();

    let mut regions: BTreeSet<u32> = BTreeSet::new();
    let mut collect = |key: u64| {
        if key == RECORDED {
            return;
        }
        let (holder, region) = split_series_key(key);
        if slots.contains(&holder) || holder == every {
            regions.insert(region);
        }
    };
    for &key in read.entered.keys() {
        collect(key);
    }
    for bucket in &read.closed {
        for &key in bucket.keys() {
            collect(key);
        }
    }
    for (_, gain) in &gains {
        if let Gain::Series(chart_read::Gain::Hour { hour: at, changes }) = gain
            && *at <= hour
        {
            for (key, _) in changes {
                collect(*key);
            }
        }
    }

    let edge = i32::try_from(bucket_start(read.first + read.closed.len() as i64, shift)).unwrap_or(i32::MAX).max(first);
    let mut lanes: BTreeMap<u32, Lane> = BTreeMap::new();
    for &region in &regions {
        let lane = lanes.entry(region).or_default();
        let every_key = series_key(every, region);
        for (i, bucket) in read.closed.iter().enumerate() {
            let at = read.first + i as i64;
            let start = i32::try_from(bucket_start(at, shift)).unwrap_or(i32::MIN).max(first);
            let end = i32::try_from(bucket_start(at + 1, shift) - 1).unwrap_or(i32::MAX);
            let tile = match stints.iter().find(|(_, a, z)| *a <= start && *z >= end) {
                Some((slot, ..)) => bucket.get(&series_key(*slot, region)).and_then(summarised_tile).or_else(|| bucket.get(&every_key).and_then(summarised_tile)),
                None if stints.iter().any(|(_, a, z)| *a <= end && *z >= start) => Some(Tile::Level(Value::NotRecorded(reason(MOVED)))),
                None => None,
            };
            lane.at(start, tile);
        }
    }
    let mut viewed = Viewed { stints: &stints, own: HashMap::new(), every: HashMap::new() };
    for (&key, held) in &read.entered {
        if key == RECORDED {
            continue;
        }
        let (holder, region) = split_series_key(key);
        if holder == every {
            viewed.every.insert(region, held.clone());
        } else if slots.contains(&holder) {
            viewed.own.insert(key, held.clone());
        }
    }
    for (&region, lane) in lanes.iter_mut() {
        lane.at(edge, viewed.tile(region, edge));
    }
    let mut cuts: BTreeSet<i32> = stints.iter().flat_map(|(_, a, z)| [*a, z.saturating_add(1)]).filter(|at| *at > edge && *at <= hour).collect();
    for (_, gain) in &gains {
        let Gain::Series(chart_read::Gain::Hour { hour: at, changes }) = gain else { continue };
        if *at > hour {
            continue;
        }
        for cut in cuts.iter().copied().filter(|c| *c < *at).collect::<Vec<i32>>() {
            cuts.remove(&cut);
            for (&region, lane) in lanes.iter_mut() {
                lane.at(cut, viewed.tile(region, cut));
            }
        }
        let mut touched: BTreeSet<u32> = BTreeSet::new();
        for (key, held) in changes {
            if *key == RECORDED {
                continue;
            }
            let (holder, region) = split_series_key(*key);
            if holder == every {
                viewed.every.insert(region, held.clone());
                touched.insert(region);
            } else if slots.contains(&holder) {
                viewed.own.insert(*key, held.clone());
                touched.insert(region);
            }
        }
        if cuts.remove(at) {
            touched.extend(lanes.keys().copied());
        }
        for region in touched {
            if let Some(lane) = lanes.get_mut(&region) {
                lane.at(*at, viewed.tile(region, *at));
            }
        }
    }
    for cut in cuts {
        for (&region, lane) in lanes.iter_mut() {
            lane.at(cut, viewed.tile(region, cut));
        }
    }

    for lane in lanes.values_mut() {
        lane.end(hour);
    }
    lanes.retain(|_, lane| !lane.runs.is_empty());

    let mut ordered: Vec<u32> = lanes.keys().copied().collect();
    if let Some(top) = options.count(TOP_REGIONS.name)
        && ordered.len() > top as usize
    {
        ordered.sort_by(|a, b| {
            let la = &lanes[a];
            let lb = &lanes[b];
            lb.active_at_end()
                .cmp(&la.active_at_end())
                .then_with(|| lb.latest_hour(hour).cmp(&la.latest_hour(hour)))
                .then_with(|| a.cmp(b))
        });
        ordered.truncate(top as usize);
    }

    let mut b = LanesBuilder::new(hour, (first, slice.through.max(hour)), share_scale());
    for (start, last, _, why) in bands.iter().filter(|band| band.0 <= hour) {
        b.gap(*start, last.map_or(hour, |l| l.min(hour)), reason(why));
    }
    let mut runs: Vec<(i32, u32, Option<i32>, Tile)> = Vec::new();
    for region in ordered {
        let key = region.to_string();
        b.lane(&key, LaneHead::new(region_name(region)));
        if let Some(lane) = lanes.get_mut(&region) {
            runs.extend(lane.runs.drain(..).map(|(start, end, tile)| (start, region, end, tile)));
        }
    }
    runs.sort_by_key(|(start, region, _, _)| (*start, *region));
    for (start, region, end, tile) in runs {
        b.run(&region.to_string(), start, end, tile);
    }
    b.build().map_err(|e| e.to_string())
}

enum Open {
    Held(RowKey, Run),
    Added(usize),
}

const REHELD: &str = "The chosen country changes slot at this hour, so the lanes are projected again";

pub fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<LanesModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    let base = model.hour;
    let hour = hour.min(slice.through);
    if hour < base {
        return Err(BACKWARD.to_owned());
    }
    let (labels, country) = viewer(options, beside)?;
    let tenancy = labels.tenancy().ok_or(NO_HOLDERS)?;
    if tenancy.changes_in(base, hour) {
        return Err(REHELD.to_owned());
    }
    let Some(viewer_slot) = tenancy.stints(country, hour, hour).first().and_then(|(slot, ..)| u32::try_from(*slot).ok()) else {
        return Err(REHELD.to_owned());
    };
    let every = NavalRegionControlRow::EVERY_VIEWER;
    let through = slice.through.max(hour);
    let held = &model.spec.0;
    let spec = (held.end != through || (hour > base && held.gaps.last().is_some_and(|g| g.last == base))).then(|| {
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
            let (holder, region) = split_series_key(*key);
            if holder == every {
                return Err(FALLBACK_CHANGED.to_owned());
            }
            if holder != viewer_slot {
                continue;
            }
            let lane = RowKey::new(region.to_string());
            if model.lanes.position(&lane).is_none() {
                return Err(NEW_LANE.to_owned());
            }
            let now = match held_tile(held) {
                Some(tile) => tile,
                None => return Err(FALLBACK_CHANGED.to_owned()),
            };
            let was = match open.get(&lane) {
                Some(Open::Held(_, run)) => Some(&run.tile),
                Some(Open::Added(i)) => runs.appended[*i].cells.first().map(|run| &run.tile),
                None => None,
            };
            if was == Some(&now) {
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
            open.insert(lane.clone(), Open::Added(runs.appended.len()));
            runs.appended.push(Row { key: Run::key(&lane, *at), cells: vec![Run { lane, start: *at, end: None, tile: now }] });
        }
    }
    let delta = LanesDelta { hour: (hour != base).then_some(hour), spec, runs, ..LanesDelta::default() };
    model.apply(&delta).map_err(|e| e.to_string())
}

pub static TIMELINE: View = View {
    kind: "naval-supremacy",
    view: "timeline",
    title: "Naval supremacy",
    group: "Navy",
    label: "Timeline",
    family: Family::HeatLanes,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: views::common::COUNTRY.name, prompt: CHOOSE_PROMPT }),
    program: Program::HeatLanes(Stepping { project, step, trailing: |_| None }),
};

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::supremacy::{REGION_NAME_MISSING, series_key};
    use dataset::State;
    use dataset::chart_read::{self, Edge, Source};
    use dataset::level::{self, LEVELS, bucket_start, level_span};
    use dataset::stream::{Dark, Reading};
    use dataset::stream_out::SeriesOut;
    use replay_data::rows::NavalRegionControlRow;
    use timeline::Span;
    use views::{Base, OptionValue, Side, Window};
    use widget_core::model::{Cell, Column, Paint, RowKey, Table};
    use widget_core::{Fixed, Text, TextValue, Value};
    use widget_heat::Tile;

    fn known(s: &str) -> Cell {
        Cell::Text(TextValue::Known(Text::new(s).unwrap()))
    }

    fn countries_state(entries: &[(u32, &str, &str)]) -> Arc<State> {
        holders_state(&entries.iter().map(|&(slot, tag, name)| (slot, tag, name, 0, None)).collect::<Vec<_>>())
    }

    fn holders_state(entries: &[(u32, &str, &str, i32, Option<i32>)]) -> Arc<State> {
        let mut table = Table::new(dataset::holders::HOLDERS.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
        let n = |v: i64| Cell::Value(Value::known(Fixed::from(v)));
        for &(slot, tag, name, first, last) in entries {
            let art = Cell::Art(dataset::art::flag([tag], tag));
            let cells = vec![known(name), Cell::Paint(Paint::Series(slot as u8)), art, known(tag), n(i64::from(slot)), n(i64::from(first)), last.map_or(Cell::Empty, |l| n(i64::from(l)))];
            table.push(RowKey::new(format!("{tag}#{slot}@{first}")), cells).unwrap();
        }
        Arc::new(State::new(table))
    }

    struct Hours {
        chunks: Vec<Span>,
        hours: Vec<(i32, Vec<u8>)>,
        levels: [Vec<(i32, Vec<u8>)>; LEVELS.len()],
    }

    impl Source for Hours {
        fn chunks(&self) -> &[Span] {
            &self.chunks
        }

        fn hours(&mut self, _: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
            let shows = through.min(self.chunks[0].last());
            self.hours.iter().filter(|(at, _)| (from..=shows).contains(at)).for_each(|(at, bytes)| each(*at, bytes));
            Ok(shows)
        }

        fn level(&mut self, level: usize, _: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
            let span = level_span(self.chunks[0], LEVELS[level]);
            let shows = through.min(span.last());
            self.levels[level].iter().filter(|(at, _)| (from..=shows).contains(at)).for_each(|(at, bytes)| each(*at, bytes));
            Ok(shows)
        }
    }

    fn series_hours(first: i32, last: i32, mut each: impl FnMut(i32, &mut SeriesOut)) -> Hours {
        let mut out = SeriesOut::new("absent");
        let hours: Vec<(i32, Vec<u8>)> = (first..=last)
            .map(|hour| {
                out.begin(hour);
                each(hour, &mut out);
                let mut bytes = Vec::new();
                if hour == first {
                    out.take(&mut Vec::new());
                    out.seed(&mut bytes);
                } else {
                    out.take(&mut bytes);
                }
                (hour, bytes)
            })
            .collect();
        let chunk = Span::new(first, last).unwrap();
        let levels = level::build(chunk, &hours).unwrap();
        Hours { chunks: vec![chunk], hours, levels }
    }

    fn tagged(gains: Vec<chart_read::Gain>, shift: u32) -> Vec<(i32, Gain)> {
        gains
            .into_iter()
            .map(|g| {
                let hour = match &g {
                    chart_read::Gain::Hour { hour, .. } => *hour,
                    chart_read::Gain::Closed { bucket } => i32::try_from((bucket + 1) << shift).unwrap(),
                };
                (hour, Gain::Series(g))
            })
            .collect()
    }

    struct Played {
        window: Arc<Window>,
        edge: Edge,
        shift: u32,
    }

    impl Played {
        fn open(source: &mut Hours, first: i32, last: i32, shift: u32) -> Self {
            let mut read = chart_read::read(source, None, first, last, shift).unwrap();
            let gains = tagged(std::mem::take(&mut read.gains), shift);
            let edge = read.edge.clone();
            let from = i32::try_from(bucket_start(read.first, shift)).unwrap().max(source.chunks[0].first());
            Self { window: Window::new(Base::Series(Box::new(read)), from, last, gains), edge, shift }
        }

        fn slice(&self, through: i32) -> Slice {
            Slice { window: Arc::clone(&self.window), through }
        }

        fn extend(&mut self, source: &mut Hours, through: i32) -> Vec<(i32, Gain)> {
            let appended = self.edge.append(source, through);
            assert_eq!(appended.failed, None);
            let gains = tagged(appended.gains, self.shift);
            assert!(self.window.extend(through, gains.clone()));
            gains
        }
    }

    #[test]
    fn timeline_projects_viewer_regions_with_fallback_gaps_missing_and_steps_identically() {
        let every = NavalRegionControlRow::EVERY_VIEWER;
        let k_own_7 = series_key(4, 7);
        let k_every_7 = series_key(every, 7);
        let k_every_9 = series_key(every, 9);
        let k_other_11 = series_key(5, 11);
        let k_own_12 = series_key(4, 12);

        let mut source = series_hours(0, 80, |h, out| {
            if (48..=63).contains(&h) {
                out.dark(Dark::Gap(Arc::from("Recording paused")));
                return;
            }
            out.lit();
            if h < 32 {
                out.set(k_own_7, Reading::Value(7_500));
                out.set(k_every_7, Reading::Value(1_000));
            } else if h < 70 {
                out.set(k_own_7, Reading::Value(2_500));
                out.set(k_every_7, Reading::Value(1_000));
            } else {
                out.set(k_own_7, Reading::Value(8_000));
                out.set(k_every_7, Reading::Value(1_000));
            }
            if h < 48 {
                out.set(k_every_9, Reading::Value(0));
            } else {
                out.set(k_every_9, Reading::Missing(Arc::from("Dominance owner unresolved")));
            }
            out.set(k_other_11, Reading::Value(10_000));
            if h >= 72 {
                out.set(k_own_12, Reading::Value(5_000));
            }
        });

        let mut played = Played::open(&mut source, 0, 68, 4);
        let countries = countries_state(&[(4, "KQA", "Zedland"), (5, "KQB", "Bexmark")]);
        let sides = [Side::Read(countries)];
        let beside = Beside::new(TIMELINE.beside(), &sides);
        let options = TIMELINE.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA"))))]).unwrap();

        let model_68 = project(&options, &played.slice(68), &beside, 68).unwrap();
        let lane_keys: Vec<&str> = model_68.lanes.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(lane_keys, ["7", "9"], "other viewer's region 11 is excluded, region 12 has not entered by hour 68");
        let name_col = model_68.lanes.column("name").unwrap();
        assert!(matches!(model_68.lanes.cell(0, name_col), Cell::Text(TextValue::Partial { text, reason, .. }) if text.as_str() == "Region 7" && reason.as_str() == REGION_NAME_MISSING));
        assert_eq!(model_68.spec.0.gaps.len(), 1);
        assert_eq!((model_68.spec.0.gaps[0].first, model_68.spec.0.gaps[0].last), (48, 63));

        let runs_7: Vec<_> = model_68.runs.rows().filter_map(|r| r.cells.first()).filter(|r| r.lane == RowKey::from("7")).collect();
        assert!(runs_7.iter().any(|r| r.tile == Tile::Level(Value::known(Fixed::from_i64(7_500, 2).unwrap()))), "viewer row overrides EVERY_VIEWER row");
        assert!(runs_7.iter().any(|r| r.tile == Tile::Level(Value::known(Fixed::from_i64(2_500, 2).unwrap()))));
        let runs_9: Vec<_> = model_68.runs.rows().filter_map(|r| r.cells.first()).filter(|r| r.lane == RowKey::from("9")).collect();
        assert!(runs_9.iter().any(|r| matches!(&r.tile, Tile::Level(Value::NotRecorded(why)) if why.as_str().contains("Dominance owner unresolved"))));

        let mut stepped = model_68;
        let step_gains = played.extend(&mut source, 71);
        step(&options, &played.slice(71), &beside, &mut stepped, &step_gains, 71).unwrap();
        let fresh_71 = project(&options, &played.slice(71), &beside, 71).unwrap();
        assert_eq!(*stepped, *fresh_71, "fast-path step equals fresh projection");

        let enter_gains = played.extend(&mut source, 73);
        assert!(step(&options, &played.slice(73), &beside, &mut stepped, &enter_gains, 73).is_err(), "entering lane triggers clean re-projection");
        let fresh_73 = project(&options, &played.slice(73), &beside, 73).unwrap();
        let lane_keys_73: Vec<&str> = fresh_73.lanes.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(lane_keys_73, ["7", "9", "12"]);
    }

    #[test]
    fn timeline_refuses_missing_country_unheld_tag_and_non_series_slice() {
        let countries = countries_state(&[(4, "KQA", "Zedland")]);
        let sides = [Side::Read(countries)];
        let beside = Beside::new(TIMELINE.beside(), &sides);
        let history_window = Window::new(Base::History { from: 0 }, 0, 10, Vec::new());
        let slice = Slice { window: history_window, through: 10 };

        let no_country = TIMELINE.options([]).unwrap();
        assert!(project(&no_country, &slice, &beside, 5).unwrap_err().contains("Choose a country"));

        let unknown = TIMELINE.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KZZ"))))]).unwrap();
        assert!(project(&unknown, &slice, &beside, 5).unwrap_err().contains("KZZ"));

        let chosen = TIMELINE.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA"))))]).unwrap();
        assert!(project(&chosen, &slice, &beside, 5).unwrap_err().contains("series window"));
    }
}
