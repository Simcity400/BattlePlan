use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::chart_read::{self, Read};
use dataset::level::{Bucket, Held, RECORDED, bucket_start};
use dataset::rows::reason as make_reason;
use dataset::sided::{self, Measure};
use views::common::COUNTRY;
use views::series::{self, HOLDERS, Labels, VARIES};
use views::{Base, Beside, Choose, Family, Gain, OptionSpec, Options, Program, Read as ViewRead, Side, Slice, Stepping, View};
use widget_data::model::series::flag;
use widget_data::model::{Cell, LogDelta, Row, RowKey, TableDelta, Valid};
use widget_data::{Bound, Drillable, Fixed, Format, Reason, Text, TextValue, Value};
use widget_models::heat::{LaneHead, LanesBuilder, LanesDelta, LanesModel, Run, Scale, Tile};

use crate::choices::{PICKED_REGIONS, STRATEGIC_CHOICES, STRATEGIC_REGIONS, picked};
use crate::superiority::{COL_NAME, COL_REGION, SUPERIORITY, row_id};
use crate::superiority_region::strategic_name;
use crate::theatres::{THEATRE_REGIONS, THEATRES, THEATRES_OPTION, regions_of_chosen};

pub const LANE_ORDER: OptionSpec = views::lanes::order(&STRATEGIC_CHOICES);
const NO_AIR_ACTIVITY: &str = "No Air Activity";
pub const OPTIONS: &[OptionSpec] = &[COUNTRY, THEATRES_OPTION, PICKED_REGIONS, LANE_ORDER, views::chart::WINDOW, views::chart::LEGEND];
pub const ENEMY: &str = "Enemy";
pub const FRIENDLY: &str = "Friendly";
pub const AIR_SCORE: &str = "Air Score";
pub const FRIENDLY_SHARE: &str = "Friendly Share";
pub const UNNAMED_REGION: u32 = 0;
pub const TIMELINE_READS: &[ViewRead] = &[
    ViewRead { dataset: &SUPERIORITY, params: &[] },
    HOLDERS,
    ViewRead { dataset: &SUPERIORITY, params: &[] },
    ViewRead { dataset: &STRATEGIC_REGIONS, params: &[] },
    ViewRead { dataset: &THEATRES, params: &[] },
    ViewRead { dataset: &THEATRE_REGIONS, params: &[] },
];
pub const CHOOSE_PROMPT: &str = "Choose a country to see its air superiority over time";

const NO_HOLDERS: &str = "This timeline reads no holder history (world.holders), so the chosen country cannot be followed through its slots.";
const MOVED: &str = "The chosen country changed within these hours; a finer zoom shows each hour.";
const REHELD: &str = "The chosen country changes slot at this hour, so the lanes are projected again";
const NOT_SERIES: &str = "These lanes read a series window, and their source answered another kind";
const UNREASONED: &str = "The recording gives no reason.";
const SHARE_OUT_OF_RANGE: &str = "The recorded air superiority share is outside 0 to 100%.";
const PARTIAL_BUCKET: &str = "Some readings in these hours are partial; a finer zoom shows each hour.";
const REGION_NAME_ABSENT: &str = "This air region's name is not known at the shown date";
const RECOVERED: &str = "The recording's coverage changes at this hour, so the lanes are projected again";
const BACKWARD: &str = "The lanes are stepped only forward";

pub(crate) fn reason(text: &str) -> Reason {
    make_reason(if text.trim().is_empty() { UNREASONED } else { text })
}

pub(crate) fn partial_region_name(region: u32, why: &str) -> TextValue {
    match Text::new(format!("Region {region}")) {
        Ok(text) => TextValue::Partial { text, reason: reason(why), bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(reason(why)),
    }
}

pub(crate) fn share_scale() -> Scale {
    Scale::diverging(Format::RecordedPercent(widget_data::format::DEFAULT_PERCENT_DECIMALS))
        .fixed(Fixed::ZERO, Fixed::integer(100))
        .around(Fixed::integer(50))
        .unit("%")
}

fn share_fixed(bps: i64) -> Option<Fixed> {
    (0..=10_000).contains(&bps).then(|| Fixed::from_i64(bps, 2).ok()).flatten()
}

fn known_tile(bps: i64) -> Tile {
    match share_fixed(bps) {
        Some(fixed) => Tile::Level(Value::known(fixed)),
        None => Tile::Level(Value::NotRecorded(reason(SHARE_OUT_OF_RANGE))),
    }
}

fn at_least_tile(bps: i64, why: &str) -> Tile {
    match share_fixed(bps) {
        Some(fixed) => Tile::Level(Value::partial(fixed, reason(why), Bound::AtLeast)),
        None => Tile::Level(Value::NotRecorded(reason(SHARE_OUT_OF_RANGE))),
    }
}

pub(crate) fn region_names(beside: &Beside<'_>, named: &'static dataset::Descriptor) -> (HashMap<u32, TextValue>, widget_data::missing::Missing) {
    let mut map = HashMap::new();
    match beside.of(named) {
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

fn held_tile(held: &Held) -> Option<Tile> {
    match held {
        Held::Value(v) => Some(known_tile(*v)),
        Held::AtLeast(v, why) => Some(at_least_tile(*v, why)),
        Held::Missing(why) => Some(Tile::Level(Value::NotRecorded(reason(why)))),
        Held::Dark(_) | Held::Absent => None,
    }
}

fn summarised_tile(bucket: &Bucket) -> Option<Tile> {
    let sum = &bucket.sum;
    if let Some(why) = views::lanes::mixed(bucket) {
        return Some(match share_fixed(sum.last) {
            Some(fixed) => Tile::Level(Value::partial(fixed, reason(&why), Bound::Partial)),
            None => Tile::Level(Value::NotRecorded(reason(SHARE_OUT_OF_RANGE))),
        });
    }
    if sum.has_value() {
        return Some(if sum.is_partial() {
            match share_fixed(sum.last) {
                Some(fixed) => Tile::Level(Value::partial(fixed, reason(PARTIAL_BUCKET), Bound::Partial)),
                None => Tile::Level(Value::NotRecorded(reason(SHARE_OUT_OF_RANGE))),
            }
        } else {
            known_tile(sum.last)
        });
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

pub(crate) fn read_of(slice: &Slice) -> Result<&Read, String> {
    match &slice.window.base {
        Base::Series(read) => Ok(read),
        Base::History { .. } | Base::Log(_) => Err(NOT_SERIES.to_owned()),
    }
}

#[derive(Default)]
pub(crate) struct Lane {
    pub(crate) runs: Vec<(i32, Option<i32>, Tile)>,
    open: Option<(i32, Tile)>,
}

impl Lane {
    pub(crate) fn at(&mut self, start: i32, tile: Option<Tile>) {
        if self.open.as_ref().map(|(_, t)| t) == tile.as_ref() {
            return;
        }
        if let Some((from, t)) = self.open.take().filter(|(from, _)| *from < start) {
            self.runs.push((from, Some(start - 1), t));
        }
        self.open = tile.map(|t| (start, t));
    }

    pub(crate) fn end(&mut self, last: i32) {
        if let Some((from, t)) = self.open.take() {
            self.runs.push((from, None, t));
        }
        self.runs.retain(|(from, _, _)| *from <= last);
        for run in &mut self.runs {
            run.1 = run.1.filter(|e| *e < last);
        }
    }

    pub(crate) fn active_at_end(&self) -> bool {
        self.runs.last().is_some_and(|(_, end, _)| end.is_none())
    }

    pub(crate) fn latest_hour(&self, hour: i32) -> i32 {
        self.runs.last().map_or(i32::MIN, |(_, end, _)| end.unwrap_or(hour))
    }

    pub(crate) fn seen(&self, region: u32, hour: i32) -> views::lanes::Seen {
        views::lanes::Seen { key: region.to_string(), active: self.active_at_end(), latest: self.latest_hour(hour) }
    }
}

pub(crate) fn arranged(options: &Options, lanes: &BTreeMap<u32, Lane>, hour: i32) -> Vec<u32> {
    let picks: Vec<String> = picked(options).iter().map(u32::to_string).collect();
    let defaults = lanes.iter().filter(|(region, _)| **region != UNNAMED_REGION).map(|(region, lane)| lane.seen(*region, hour)).collect();
    views::lanes::arrange(&views::lanes::manual(options), &picks, defaults).iter().filter_map(|key| key.parse().ok()).collect()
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
        [_, _, ..] => {
            return Err(views::common::shared_tag());
        }
    };
    Ok((labels, country))
}

struct Viewed<'a> {
    stints: &'a [(u32, i32, i32)],
    own: HashMap<u64, Held>,
}

impl Viewed<'_> {
    fn slot_at(&self, hour: i32) -> Option<u32> {
        self.stints.iter().find(|(_, a, z)| *a <= hour && hour <= *z).map(|(slot, ..)| *slot)
    }

    fn tile(&self, region: u32, hour: i32) -> Option<Tile> {
        let slot = self.slot_at(hour)?;
        self.own.get(&row_id(slot, region)).and_then(held_tile)
    }

    fn scores(&self, region: u32, hour: i32) -> Option<(Value, Value)> {
        let slot = self.slot_at(hour)?;
        let side = |measure| sided::key(slot, region, measure).and_then(|key| self.own.get(&key)).and_then(views::lanes::score_held);
        views::lanes::paired((side(Measure::Friendly), side(Measure::Enemy)))
    }
}

fn bucket_scores(closed: &dataset::closed::ClosedBuckets, index: usize, slot: u32, region: u32) -> Option<(Value, Value)> {
    let side = |measure| sided::key(slot, region, measure).and_then(|key| closed.bucket_at(index, key)).as_ref().and_then(views::lanes::score_bucket);
    views::lanes::paired((side(Measure::Friendly), side(Measure::Enemy)))
}

pub fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<LanesModel>, views::Blocked> {
    let (labels, country) = viewer(options, beside)?;
    let drilled = views::lanes::drilled_region(options)?;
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
        if key == RECORDED {
            return;
        }
        let (holder, region, measure) = sided::split(key);
        if measure == Some(Measure::Main) && slots.contains(&holder) && drilled.as_ref().is_none_or(|(only, ..)| *only == region) {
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
    let mut scores: BTreeMap<u32, views::lanes::Scores> = regions.iter().map(|&r| (r, views::lanes::Scores::default())).collect();
    for i in 0..read.closed.len() {
        let at = read.first + i as i64;
        let start = i32::try_from(bucket_start(at, shift)).unwrap_or(i32::MIN).max(first);
        let end = i32::try_from(bucket_start(at + 1, shift) - 1).unwrap_or(i32::MAX);
        let slot = stints.iter().find(|(_, a, z)| *a <= start && *z >= end).map(|(slot, ..)| *slot);
        let moved = slot.is_none() && stints.iter().any(|(_, a, z)| *a <= end && *z >= start);
        for &region in &regions {
            let (tile, pair) = match slot {
                Some(slot) => (
                    read.closed.bucket_at(i, row_id(slot, region)).as_ref().and_then(summarised_tile),
                    bucket_scores(&read.closed, i, slot, region),
                ),
                None if moved => (Some(Tile::Level(Value::NotRecorded(reason(MOVED)))), None),
                None => (None, None),
            };
            lanes.get_mut(&region).expect("seeded").at(start, tile);
            scores.get_mut(&region).expect("seeded").at(start, pair);
        }
    }
    let mut viewed = Viewed { stints: &stints, own: HashMap::new() };
    for (&key, held) in &read.entered {
        if key == RECORDED {
            continue;
        }
        let (holder, ..) = sided::split(key);
        if slots.contains(&holder) {
            viewed.own.insert(key, held.clone());
        }
    }
    let mark = |lanes: &mut BTreeMap<u32, Lane>, scores: &mut BTreeMap<u32, views::lanes::Scores>, viewed: &Viewed<'_>, region: u32, at: i32| {
        if let Some(lane) = lanes.get_mut(&region) {
            lane.at(at, viewed.tile(region, at));
        }
        if let Some(scored) = scores.get_mut(&region) {
            scored.at(at, viewed.scores(region, at));
        }
    };
    for &region in &regions {
        mark(&mut lanes, &mut scores, &viewed, region, edge);
    }
    let mut cuts: BTreeSet<i32> = stints.iter().flat_map(|(_, a, z)| [*a, z.saturating_add(1)]).filter(|at| *at > edge && *at <= hour).collect();
    for (_, gain) in &gains {
        let Gain::Series(chart_read::Gain::Hour { hour: at, changes }) = gain else { continue };
        if *at > hour {
            continue;
        }
        for cut in cuts.iter().copied().filter(|c| *c < *at).collect::<Vec<i32>>() {
            cuts.remove(&cut);
            for &region in &regions {
                mark(&mut lanes, &mut scores, &viewed, region, cut);
            }
        }
        let mut touched: BTreeSet<u32> = BTreeSet::new();
        for (key, held) in changes {
            if *key == RECORDED {
                continue;
            }
            let (holder, region, _) = sided::split(*key);
            if slots.contains(&holder) {
                viewed.own.insert(*key, held.clone());
                touched.insert(region);
            }
        }
        if cuts.remove(at) {
            touched.extend(regions.iter().copied());
        }
        for region in touched {
            mark(&mut lanes, &mut scores, &viewed, region, *at);
        }
    }
    for cut in cuts {
        for &region in &regions {
            mark(&mut lanes, &mut scores, &viewed, region, cut);
        }
    }

    for lane in lanes.values_mut() {
        lane.end(hour);
    }
    let (names, missing_name_why) = region_names(beside, &SUPERIORITY);
    let name_of = |region: u32| names.get(&region).cloned().or_else(|| strategic_name(beside, region));
    let ordered = match &drilled {
        Some((region, rooted, label)) => {
            if *rooted && name_of(*region).is_none() {
                return Err(views::common::drill_gone(label));
            }
            vec![*region]
        }
        None => {
            lanes.retain(|_, lane| !lane.runs.is_empty());
            if let Some(chosen) = regions_of_chosen(options, beside).map_err(views::not_recorded)? {
                lanes.retain(|region, _| chosen.contains(region));
            }
            arranged(options, &lanes, hour)
        }
    };

    let mut b = LanesBuilder::new(hour, (first, slice.through.max(hour)), share_scale());
    b.legend(views::chart::legend_at(options)).ends(ENEMY, FRIENDLY).scored(AIR_SCORE);
    let name = options.country(COUNTRY.name).and_then(|tag| views::series::Labels::of(beside).tag_name(tag));
    match name.filter(|_| bands.is_empty()) {
        Some(name) => b.empty_because(NO_AIR_ACTIVITY, &format!("No region has seen air combat involving {name} up to this date")),
        None => b.empty(NO_AIR_ACTIVITY),
    };
    for (start, last, kind, why) in bands.iter().filter(|band| band.0 <= hour) {
        b.gap(*start, last.map_or(hour, |l| l.min(hour)), *kind, reason(why));
    }
    let mut runs: Vec<(i32, u32, Option<i32>, Tile)> = Vec::new();
    let mut pairs: Vec<(i32, String, Option<i32>, (Value, Value))> = Vec::new();
    let mut parts = Vec::new();
    for &region in &ordered {
        let key = region.to_string();
        let label = name_of(region).unwrap_or_else(|| partial_region_name(region, &missing_name_why));
        parts.push((Arc::from(key.as_str()), views::lanes::region_into(region, &label, TIMELINE.title)));
        b.lane(&key, if drilled.is_some() { LaneHead::named(FRIENDLY_SHARE) } else { LaneHead::new(label) });
        if let Some(lane) = lanes.get_mut(&region) {
            runs.extend(lane.runs.drain(..).map(|(start, end, tile)| (start, region, end, tile)));
        }
        if let Some(scored) = scores.get_mut(&region) {
            pairs.extend(scored.end(hour).into_iter().map(|(start, end, pair)| (start, key.clone(), end, pair)));
        }
    }
    b.drill(match drilled {
        Some(_) => Drillable { trail: parts.into_iter().map(|(_, into)| into).collect(), ..Drillable::default() },
        None => Drillable { parts, ..Drillable::default() },
    });
    runs.sort_by_key(|(start, region, _, _)| (*start, *region));
    for (start, region, end, tile) in runs {
        b.run(&region.to_string(), start, end, tile);
    }
    views::lanes::put_scores(&mut b, pairs);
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
    let chosen = regions_of_chosen(options, beside).map_err(views::not_recorded)?;
    let drilled = options.drill().is_some();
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
    let mut scores = views::lanes::ScoreSteps::of(model);
    let mut new_lanes: BTreeMap<u32, (RowKey, i32)> = BTreeMap::new();
    let mut pending_scores: Vec<(u32, RowKey, i32, Measure, Option<Value>)> = Vec::new();
    for (_, gain) in gains {
        let Gain::Series(chart_read::Gain::Hour { hour: at, changes }) = gain else { continue };
        if *at <= base || *at > hour {
            continue;
        }
        for (key, held) in changes {
            if *key == RECORDED {
                return Err(views::not_recorded(RECOVERED));
            }
            let (holder, region, measure) = sided::split(*key);
            if holder != viewer_slot || (!drilled && chosen.as_ref().is_some_and(|regions| !regions.contains(&region))) {
                continue;
            }
            let lane = RowKey::new(region.to_string());
            let Some(Measure::Main) = measure else {
                if let Some(measure) = measure {
                    if model.lanes.position(&lane).is_some() || new_lanes.contains_key(&region) {
                        scores.set(&lane, *at, measure, views::lanes::score_held(held));
                    } else if !drilled && picks.is_empty() && region != UNNAMED_REGION {
                        pending_scores.push((region, lane, *at, measure, views::lanes::score_held(held)));
                    }
                }
                continue;
            };
            let now = held_tile(held);
            if model.lanes.position(&lane).is_none() && !new_lanes.contains_key(&region) {
                if drilled || now.is_none() || !picks.is_empty() || region == UNNAMED_REGION {
                    continue;
                }
                new_lanes.insert(region, (lane.clone(), *at));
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
                runs.appended.push(Row::new(Run::key(&lane, *at), vec![Run { lane: lane.clone(), start: *at, end: None, tile }]));
                if let Some((_, latest)) = new_lanes.get_mut(&region) {
                    *latest = (*latest).max(*at);
                }
            }
        }
    }
    let mut lanes_delta = TableDelta::default();
    let mut spec = spec;
    if !new_lanes.is_empty() {
        for (region, lane, at, measure, value) in pending_scores {
            if new_lanes.contains_key(&region) {
                scores.set(&lane, at, measure, value);
            }
        }
        let (names, missing_name_why) = region_names(beside, &SUPERIORITY);
        let name_of = |region: u32| names.get(&region).cloned().or_else(|| strategic_name(beside, region));
        let mut newcomers: Vec<(u32, RowKey, bool, i32)> = new_lanes
            .into_iter()
            .map(|(region, (key, latest))| {
                let active = open.contains_key(&key);
                (region, key, active, latest)
            })
            .collect();
        newcomers.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| b.3.cmp(&a.3)).then_with(|| a.1.cmp(&b.1)));
        let next_spec = spec.get_or_insert_with(|| held.clone());
        let drill = next_spec.drill.get_or_insert_with(Drillable::default);
        for (idx, (region, key, _, _)) in newcomers.into_iter().enumerate() {
            let label = name_of(region).unwrap_or_else(|| partial_region_name(region, &missing_name_why));
            let head = LaneHead::new(label.clone());
            let cells = vec![Cell::Text(head.name), head.art.map_or(Cell::Empty, Cell::Art), Cell::Empty];
            lanes_delta.inserted.push(Row::new(key.clone(), cells));
            if !manual {
                lanes_delta.moves.push((key.clone(), u32::try_from(idx).unwrap_or(u32::MAX)));
            }
            drill.parts.push((Arc::from(key.as_str()), views::lanes::region_into(region, &label, TIMELINE.title)));
        }
    }
    let delta = LanesDelta { hour: (hour != base).then_some(hour), spec, lanes: lanes_delta, runs, scores: scores.delta() };
    model.apply(&delta).map_err(views::not_built)
}

pub static TIMELINE: View = View {
    kind: "air-superiority",
    view: "timeline",
    title: "Air Superiority",
    group: "Air",
    label: "Timeline",
    family: Family::HeatLanes,
    reads: TIMELINE_READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE_PROMPT }),
    program: Program::HeatLanes(Stepping { project, step, trailing: views::chart::trailing }),
};
