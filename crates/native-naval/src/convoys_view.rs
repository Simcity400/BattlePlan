use std::collections::{BTreeMap, BTreeSet, HashMap};

use dataset::chart_read::{self, Read};
use dataset::level::{Bucket, Held, RECORDED, bucket_start};
use dataset::rows::reason as make_reason;
use views::common::COUNTRY;
use views::series::{self, Labels, VARIES};
use views::{Base, Beside, Choose, Family, Gain, OptionSpec, Options, Program, Read as ViewRead, Side, Slice, Stepping, View};
use widget_data::model::series::flag;
use widget_data::model::{Cell, LogDelta, Row, RowKey, Valid};
use widget_data::{Bound, Fixed, Format, Reason, TextValue, Value};
use widget_models::heat::{LaneHead, LanesBuilder, LanesDelta, LanesModel, Run, Scale, Tile};

use crate::sea_regions::{PICKED_SEA_REGIONS, SEA_CHOICES, SEA_REGIONS, picked, sea_region_label};
use crate::convoys::{
    COL_NAME, COL_REGION, CONVOYS, PERCENT_DECIMALS, TRAFFIC_UNKNOWN_REGION, UNSCALED, WORLD_TRAFFIC_UNKNOWN_KEY, partial_region_name, series_key, split_series_key,
};

pub const READS: &[ViewRead] = &[
    ViewRead { dataset: &CONVOYS, params: &[] },
    views::series::HOLDERS,
    ViewRead { dataset: &CONVOYS, params: &[] },
    ViewRead { dataset: &SEA_REGIONS, params: &[] },
];
pub const LANE_ORDER: OptionSpec = views::lanes::order(&SEA_CHOICES);
pub const OPTIONS: &[OptionSpec] = &[COUNTRY, PICKED_SEA_REGIONS, LANE_ORDER, views::chart::WINDOW, views::chart::LEGEND];
const UNNAMED_REGION: u32 = 0;
pub const CHOOSE_PROMPT: &str = "Choose a country to see its convoy health";

const NO_HOLDERS: &str = "This view reads no holder history (world.holders), so the chosen country cannot be followed through its slots.";
const MOVED: &str = "The chosen country changed within these hours; a finer zoom shows each hour.";
const NOT_SERIES: &str = "These lanes read a series window, and their source answered another kind";
const UNREASONED: &str = "The recording gives no reason.";
const REGION_NAME_ABSENT: &str = "This sea region's name is not known at the shown date";
const REHELD: &str = "The chosen country changes slot at this hour, so the lanes are projected again";
const RECOVERED: &str = "The recording's coverage changes at this hour, so the lanes are projected again";
const TRAFFIC_CHANGED: &str = "Traffic proof status changed at this hour, so the lanes are projected again";
const BACKWARD: &str = "The lanes are stepped only forward";

fn reason(text: &str) -> Reason {
    make_reason(if text.trim().is_empty() { UNREASONED } else { text })
}

fn efficiency_scale() -> Scale {
    Scale::status(Format::RecordedPercent(widget_data::format::DEFAULT_PERCENT_DECIMALS)).fixed(Fixed::ZERO, Fixed::integer(100))
}

fn known_tile(v: i64) -> Tile {
    Tile::Level(Fixed::from_i64(v, PERCENT_DECIMALS).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), Value::known))
}

fn held_tile(held: &Held) -> Option<Tile> {
    match held {
        Held::Value(v) => Some(known_tile(*v)),
        Held::AtLeast(v, why) => Some(Tile::Level(
            Fixed::from_i64(*v, PERCENT_DECIMALS).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), |f| Value::partial(f, reason(why), Bound::AtLeast)),
        )),
        Held::Missing(why) => Some(Tile::Level(Value::NotRecorded(reason(why)))),
        Held::Dark(_) | Held::Absent => None,
    }
}

fn summarised_tile(bucket: &Bucket) -> Option<Tile> {
    let sum = &bucket.sum;
    if let Some(why) = views::lanes::mixed(bucket) {
        return Some(match known_tile(sum.last) {
            Tile::Level(v) => match v.measured() {
                Some(f) => Tile::Level(Value::partial(f, reason(&why), Bound::Partial)),
                None => Tile::Level(v),
            },
            other => other,
        });
    }
    if sum.has_value() {
        if sum.is_partial() && !sum.is_exact() {
            let why = match &bucket.reason {
                _ if sum.varied() => VARIES,
                Some(why) => why,
                None => "Some readings in these hours are lower bounds.",
            };
            return Some(Tile::Level(
                Fixed::from_i64(sum.last, PERCENT_DECIMALS).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), |f| Value::partial(f, reason(why), Bound::AtLeast)),
            ));
        }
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

fn region_names(beside: &Beside<'_>) -> (HashMap<u32, TextValue>, widget_data::missing::Missing) {
    let mut map = HashMap::new();
    match beside.of(&CONVOYS) {
        None => return (map, widget_data::missing::Missing::whole(REGION_NAME_ABSENT)),
        Some(Side::Without(why)) => return (map, why.clone()),
        Some(Side::Read(state)) => {
            if let Some(why) = &state.missing {
                return (map, why.clone());
            }
            let (Some(region_col), Some(name_col)) = (state.table.column(COL_REGION), state.table.column(COL_NAME)) else {
                return (map, widget_data::missing::Missing::whole(REGION_NAME_ABSENT));
            };
            for row_idx in 0..state.table.len() {
                let Some(region) = state
                    .table
                    .cell(row_idx, region_col)
                    .value()
                    .and_then(Value::measured)
                    .and_then(|f| (f.scale() == 0).then(|| u32::try_from(f.trunc()).ok()).flatten())
                else {
                    continue;
                };
                if let Cell::Text(name) = state.table.cell(row_idx, name_col) {
                    map.entry(region).or_insert_with(|| name.clone());
                }
            }
        }
    }
    (map, widget_data::missing::Missing::whole(REGION_NAME_ABSENT))
}

fn read_of(slice: &Slice) -> Result<&Read, String> {
    match &slice.window.base {
        Base::Series(read) => Ok(read),
        Base::History { .. } | Base::Log(_) => Err(NOT_SERIES.to_owned()),
    }
}

fn viewer(options: &Options, beside: &Beside<'_>) -> Result<(Labels, usize), views::Blocked> {
    let Some(tag) = options.country(COUNTRY.name) else {
        return Err(views::common::choose_country());
    };
    match beside.of(&dataset::holders::HOLDERS) {
        None => return Err(views::not_recorded(NO_HOLDERS)),
        Some(Side::Without(why)) => return Err(views::not_recorded(why)),
        Some(Side::Read(holders)) => {
            if let Some(why) = &holders.missing {
                return Err(views::not_recorded(why));
            }
        }
    }
    let labels = Labels::of(beside);
    let tenancy = labels.tenancy().ok_or(NO_HOLDERS).map_err(views::not_recorded)?;
    let country = match tenancy.countries(tag) {
        [] => return Err(views::common::country_absent()),
        [one] => *one,
        [_, _, ..] => return Err(views::common::shared_tag()),
    };
    Ok((labels, country))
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

struct Viewed<'a> {
    stints: &'a [(u32, i32, i32)],
    own: HashMap<u64, Held>,
    slot_unknown: HashMap<u32, Held>,
    world_unknown: Option<Held>,
}

impl Viewed<'_> {
    fn slot_at(&self, hour: i32) -> Option<u32> {
        self.stints.iter().find(|(_, a, z)| *a <= hour && hour <= *z).map(|(slot, ..)| *slot)
    }

    fn tile(&self, region: u32, hour: i32) -> Option<Tile> {
        let slot = self.slot_at(hour)?;
        if let Some(tile) = self.own.get(&series_key(slot, region)).and_then(held_tile) {
            return Some(tile);
        }
        if let Some(tile) = self.slot_unknown.get(&slot).and_then(held_tile) {
            return Some(tile);
        }
        self.world_unknown.as_ref().and_then(held_tile)
    }
}

pub fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<LanesModel>, views::Blocked> {
    let (labels, country) = viewer(options, beside)?;
    let read = read_of(slice).map_err(views::not_recorded)?;
    let shift = read.shift;
    let origin = series::origin(read);
    let hour = hour.min(slice.through).max(origin);
    let first = slice.window.first.max(origin);
    let (gains, bands) = slice.window.gains(None, hour, |g| (g.to_vec(), series::gaps(read, first, g)));
    let tenancy = labels.tenancy().ok_or(NO_HOLDERS).map_err(views::not_recorded)?;
    let stints: Vec<(u32, i32, i32)> = tenancy.stints(country, first, hour).into_iter().filter_map(|(slot, a, z)| Some((u32::try_from(slot).ok()?, a, z))).collect();
    let slots: BTreeSet<u32> = stints.iter().map(|(slot, ..)| *slot).collect();

    let mut regions: BTreeSet<u32> = BTreeSet::new();
    let mut collect = |key: u64| {
        if key == RECORDED || key == WORLD_TRAFFIC_UNKNOWN_KEY {
            return;
        }
        let (holder, region) = split_series_key(key);
        if region != TRAFFIC_UNKNOWN_REGION && slots.contains(&holder) {
            regions.insert(region);
        }
    };
    for &key in read.entered.keys() {
        collect(key);
    }
    let mut closed_keys = BTreeSet::new();
    read.closed.keys_in(&mut closed_keys);
    for key in closed_keys {
        collect(key);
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
    let mut lanes: BTreeMap<u32, Lane> = regions.iter().map(|&r| (r, Lane::default())).collect();
    for i in 0..read.closed.len() {
        let at = read.first + i as i64;
        let start = i32::try_from(bucket_start(at, shift)).unwrap_or(i32::MIN).max(first);
        let end = i32::try_from(bucket_start(at + 1, shift) - 1).unwrap_or(i32::MAX);
        let slot = stints.iter().find(|(_, a, z)| *a <= start && *z >= end).map(|(slot, ..)| *slot);
        let moved = slot.is_none() && stints.iter().any(|(_, a, z)| *a <= end && *z >= start);
        let fallback = slot.and_then(|s| {
            read.closed
                .bucket_at(i, series_key(s, TRAFFIC_UNKNOWN_REGION))
                .as_ref()
                .and_then(summarised_tile)
                .or_else(|| read.closed.bucket_at(i, WORLD_TRAFFIC_UNKNOWN_KEY).as_ref().and_then(summarised_tile))
        });
        for &region in &regions {
            let tile = match slot {
                Some(slot) => read
                    .closed
                    .bucket_at(i, series_key(slot, region))
                    .as_ref()
                    .and_then(summarised_tile)
                    .or_else(|| fallback.clone()),
                None if moved => Some(Tile::Level(Value::NotRecorded(reason(MOVED)))),
                None => None,
            };
            lanes.get_mut(&region).expect("seeded").at(start, tile);
        }
    }

    let mut viewed = Viewed { stints: &stints, own: HashMap::new(), slot_unknown: HashMap::new(), world_unknown: None };
    for (&key, held) in &read.entered {
        if key == RECORDED {
            continue;
        }
        if key == WORLD_TRAFFIC_UNKNOWN_KEY {
            viewed.world_unknown = Some(held.clone());
            continue;
        }
        let (holder, region) = split_series_key(key);
        if slots.contains(&holder) {
            if region == TRAFFIC_UNKNOWN_REGION {
                viewed.slot_unknown.insert(holder, held.clone());
            } else {
                viewed.own.insert(key, held.clone());
            }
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
        let mut touch_all = false;
        for (key, held) in changes {
            if *key == RECORDED {
                continue;
            }
            if *key == WORLD_TRAFFIC_UNKNOWN_KEY {
                viewed.world_unknown = Some(held.clone());
                touch_all = true;
                continue;
            }
            let (holder, region) = split_series_key(*key);
            if slots.contains(&holder) {
                if region == TRAFFIC_UNKNOWN_REGION {
                    viewed.slot_unknown.insert(holder, held.clone());
                    touch_all = true;
                } else {
                    viewed.own.insert(*key, held.clone());
                    touched.insert(region);
                }
            }
        }
        if cuts.remove(at) || touch_all {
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

    let picks: Vec<String> = picked(options).iter().map(u32::to_string).collect();
    let defaults = lanes
        .iter()
        .filter(|(region, _)| **region != UNNAMED_REGION)
        .map(|(region, lane)| views::lanes::Seen { key: region.to_string(), active: lane.active_at_end(), latest: lane.latest_hour(hour) })
        .collect();
    let ordered: Vec<u32> = views::lanes::arrange(&views::lanes::manual(options), &picks, defaults).iter().filter_map(|key| key.parse().ok()).collect();

    let (names, missing_name_why) = region_names(beside);
    let mut b = LanesBuilder::new(hour, (first, slice.through.max(hour)), efficiency_scale());
    b.legend(views::chart::legend_at(options));
    for (start, last, kind, why) in bands.iter().filter(|band| band.0 <= hour) {
        b.gap(*start, last.map_or(hour, |l| l.min(hour)), *kind, reason(why));
    }
    let mut runs: Vec<(i32, u32, Option<i32>, Tile)> = Vec::new();
    for region in ordered {
        let key = region.to_string();
        let label = names.get(&region).cloned().or_else(|| sea_region_label(beside, region)).unwrap_or_else(|| partial_region_name(region, &missing_name_why));
        b.lane(&key, LaneHead::new(label));
        if let Some(lane) = lanes.get_mut(&region) {
            runs.extend(lane.runs.drain(..).map(|(start, end, tile)| (start, region, end, tile)));
        }
    }
    runs.sort_by_key(|(start, region, _, _)| (*start, *region));
    for (start, region, end, tile) in runs {
        b.run(&region.to_string(), start, end, tile);
    }
    b.build().map_err(views::not_built)
}

enum Open {
    Held(RowKey, Run),
    Added(usize),
}

pub fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<LanesModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    let base = model.hour;
    let hour = hour.min(slice.through);
    if hour < base {
        return Err(views::not_recorded(BACKWARD));
    }
    let (labels, country) = viewer(options, beside)?;
    let tenancy = labels.tenancy().ok_or(NO_HOLDERS).map_err(views::not_recorded)?;
    if tenancy.changes_in(base, hour) {
        return Err(views::not_recorded(REHELD));
    }
    let Some(viewer_slot) = tenancy.stints(country, hour, hour).first().and_then(|(slot, ..)| u32::try_from(*slot).ok()) else {
        return Err(views::not_recorded(REHELD));
    };
    let picks = picked(options);
    let manual = !views::lanes::manual(options).is_empty();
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
                return Err(views::not_recorded(RECOVERED));
            }
            if *key == WORLD_TRAFFIC_UNKNOWN_KEY {
                return Err(views::not_recorded(TRAFFIC_CHANGED));
            }
            let (holder, region) = split_series_key(*key);
            if holder != viewer_slot {
                continue;
            }
            if region == TRAFFIC_UNKNOWN_REGION {
                return Err(views::not_recorded(TRAFFIC_CHANGED));
            }
            let lane = RowKey::new(region.to_string());
            let now = held_tile(held);
            if model.lanes.position(&lane).is_none() {
                if now.is_none() || !picks.is_empty() || region == UNNAMED_REGION {
                    continue;
                }
                return views::lanes::in_place(model, project(options, slice, beside, hour)?, manual).map_err(views::not_recorded);
            }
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
                    if let Some(run) = runs.appended[i].cells.make_mut().first_mut() {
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
    model.apply(&delta).map_err(views::not_built)
}

pub static CONVOY_HEALTH: View = View {
    kind: "convoy-health",
    view: "default",
    title: "Convoy Health",
    group: "Economy",
    label: "Lanes",
    family: Family::HeatLanes,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE_PROMPT }),
    program: Program::HeatLanes(Stepping { project, step, trailing: views::chart::trailing }),
};

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::convoys::{ROUTE_NOT_RECORDED, SCALE, row_key, table_columns};
    use dataset::State;
    use dataset::chart_read::{Edge, Source};
    use dataset::level::{self, LEVELS, level_span};
    use dataset::rows::count;
    use dataset::stream::{Dark, Reading};
    use dataset::stream_out::SeriesOut;
    use timeline::Span;
    use views::{OptionValue, Window};
    use widget_data::model::{Column, Paint, Table};
    use widget_data::Text;

    fn known(s: &str) -> Cell {
        Cell::Text(TextValue::Known(Text::new(s).unwrap()))
    }

    fn holders_state(entries: &[(u32, &str, &str)]) -> Arc<State> {
        let mut table = Table::new(dataset::countries::COUNTRIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
        for &(slot, tag, name) in entries {
            let art = Cell::Art(dataset::art::flag([tag], tag));
            table.push(RowKey::new(format!("{tag}#{slot}")), vec![known(name), Cell::Paint(Paint::Series(slot as u8)), art, known(tag)]).unwrap();
        }
        Arc::new(dataset::testing::holders_of(&State::new(table), 0))
    }

    fn convoy_names(entries: &[(u32, &str)]) -> Arc<State> {
        let mut table = Table::new(table_columns());
        let hundred = Cell::Value(Value::known(Fixed::from_i64(SCALE, PERCENT_DECIMALS).unwrap()));
        for &(region, name) in entries {
            table
                .push(
                    row_key(4, region),
                    vec![count(Some(4), None, None), count(Some(i64::from(region)), None, None), known(name), hundred.clone()],
                )
                .unwrap();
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

    fn build_source(last: i32, feed: impl Fn(i32, &mut SeriesOut)) -> Hours {
        let chunk = Span::new(0, last).unwrap();
        let mut out = SeriesOut::new("absent");
        let mut hours = Vec::new();
        for h in 0..=last {
            out.begin(h);
            feed(h, &mut out);
            let mut bytes = Vec::new();
            if h == 0 {
                out.take(&mut Vec::new());
                out.seed(&mut bytes);
            } else {
                out.take(&mut bytes);
            }
            hours.push((h, bytes));
        }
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
    fn convoy_health_projects_efficiency_traffic_unknown_gaps_and_steps_identically() {
        assert_eq!(CONVOY_HEALTH.hosted(), Ok(()));
        let mut source = build_source(72, |h, out| {
            if (48..=63).contains(&h) {
                out.dark(Dark::Gap(Arc::from("session gap")));
                return;
            }
            out.lit();
            if (32..48).contains(&h) {
                out.gone(series_key(4, 11));
                out.set(series_key(4, TRAFFIC_UNKNOWN_REGION), Reading::Missing(Arc::from(ROUTE_NOT_RECORDED)));
            } else {
                out.gone(series_key(4, TRAFFIC_UNKNOWN_REGION));
                out.set(series_key(4, 11), Reading::Value(if h >= 70 { 82_000 } else { SCALE }));
            }
            out.set(series_key(4, 10), Reading::Value(if h >= 71 { 55_000 } else { 70_000 }));
            if h == 72 {
                out.set(series_key(4, 12), Reading::Value(90_000));
            }
            out.set(series_key(9, 99), Reading::Value(40_000));
        });

        let holders = holders_state(&[(4, "KQA", "Aldenmark"), (9, "KQB", "Bexholm")]);
        let names = convoy_names(&[(10, "Tarnreach Bay"), (11, "Valkor Strait")]);
        let sides = [Side::Read(holders), Side::Read(names)];
        let beside = Beside::new(CONVOY_HEALTH.beside(), &sides);
        let options = CONVOY_HEALTH.options([(COUNTRY.name.to_owned(), OptionValue::Country(Some(Arc::from("KQA"))))]).unwrap();

        let mut played = Played::open(&mut source, 0, 70, 4);
        let slice_70 = played.slice(70);
        let mut stepped = project(&options, &slice_70, &beside, 70).unwrap();
        assert_eq!(stepped.lanes.len(), 2);
        assert_eq!(stepped.lanes.rows()[0].key.as_str(), "10");
        assert_eq!(stepped.lanes.rows()[1].key.as_str(), "11");
        assert_eq!(stepped.spec.0.gaps.len(), 1);

        let gains_71 = played.extend(&mut source, 71);
        let slice_71 = played.slice(71);
        step(&options, &slice_71, &beside, &mut stepped, &gains_71, 71).unwrap();
        let fresh_71 = project(&options, &slice_71, &beside, 71).unwrap();
        assert_eq!(*stepped, *fresh_71);

        let gains_72 = played.extend(&mut source, 72);
        let slice_72 = played.slice(72);
        let before: Vec<String> = stepped.lanes.rows().iter().map(|r| r.key.as_str().to_owned()).collect();
        step(&options, &slice_72, &beside, &mut stepped, &gains_72, 72).unwrap();
        let after: Vec<String> = stepped.lanes.rows().iter().map(|r| r.key.as_str().to_owned()).collect();
        assert!(after.ends_with(&before), "while playing the lanes keep their places, a newly active region entering at the top: {before:?} then {after:?}");
        assert_eq!(stepped.runs, project(&options, &slice_72, &beside, 72).unwrap().runs, "and the readings match a fresh projection");

        let has_missing_r11 = fresh_71.runs.rows().any(|row| {
            row.cells.first().is_some_and(|run| {
                run.lane.as_str() == "11"
                    && matches!(&run.tile, Tile::Level(Value::NotRecorded(why)) if why.as_str() == ROUTE_NOT_RECORDED)
            })
        });
        assert!(has_missing_r11);

        let no_country = CONVOY_HEALTH.options([]).unwrap();
        assert!(project(&no_country, &slice_70, &beside, 70).is_err());
    }
}
