use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::chart_read::{self, Read};
use dataset::level::{Bucket, Held, RECORDED, bucket_start};
use dataset::rows::reason as make_reason;
use dataset::sided::{self, Measure};
use game_model::naval_supremacy::{CONTROL_CONTESTED, CONTROL_ENEMY, CONTROL_FRIENDLY};
use replay_data::rows::NavalRegionControlRow;
use views::common::COUNTRY;
use views::series::{self, Labels, VARIES};
use views::{Base, Beside, Choose, Family, Gain, Options, Program, Read as ViewRead, Side, Slice, Stepping, View};
use widget_data::model::series::flag;
use widget_data::model::{Cell, LogDelta, Row, RowKey, Valid};
use widget_data::{Drillable, Fixed, Format, Reason, TextValue, Value};
use widget_models::heat::{Category, LaneHead, LanesBuilder, LanesDelta, LanesModel, Ramp, Run, Scale, Tile};

use crate::sea_regions::{PICKED_SEA_REGIONS, SEA_CHOICES, SEA_REGIONS, picked, sea_region_label};
use crate::supremacy::{COL_ENEMY_SHIPS, COL_NAME, COL_OWN_SHIPS, COL_REGION, SUPREMACY, partial_region_name, series_key};
use crate::supremacy_shares::CHOOSE_PROMPT;

pub const LANE_ORDER: views::OptionSpec = views::lanes::order(&SEA_CHOICES);
const NO_NAVAL_ACTIVITY: &str = "No Naval Activity";
pub const OPTIONS: &[views::OptionSpec] = &[COUNTRY, PICKED_SEA_REGIONS, LANE_ORDER, views::chart::HIDDEN, views::chart::WINDOW, views::chart::LEGEND];
const FRIENDLY_CONTROL: &str = "Friendly Control";
const CONTESTED_CONTROL: &str = "Contested Control";
const ENEMY_CONTROL: &str = "Enemy Control";
const FRIENDLY: &str = "Friendly";
const CONTESTED: &str = "Contested";
const ENEMY: &str = "Enemy";
pub const DOMINANCE: &str = "Dominance";
pub const CONTROL_LANE: &str = "Control";
const UNNAMED_REGION: u32 = 0;

const TIMELINE_READS: &[ViewRead] = &[ViewRead { dataset: &SUPREMACY, params: &[] }, views::series::HOLDERS, ViewRead { dataset: &SUPREMACY, params: &[] }, ViewRead { dataset: &SEA_REGIONS, params: &[] }];
const CAT_FRIENDLY: &str = "friendly";
const CAT_CONTESTED: &str = "contested";
const CAT_ENEMY: &str = "enemy";
const REHELD: &str = "The chosen country changes slot at this hour, so the lanes are projected again";
const NOT_SERIES: &str = "These lanes read a series window, and their source answered another kind";
const UNREASONED: &str = "The recording gives no reason.";
const UNKNOWN_CONTROL: &str = "The stored naval control state is not one of contested, friendly or enemy.";
const REGION_NAME_ABSENT: &str = "This sea region's name is not known at the shown date";
const RECOVERED: &str = "The recording's coverage changes at this hour, so the lanes are projected again";
const FALLBACK_CHANGED: &str = "A shared fallback or cleared region changed at this hour, so the lanes are projected again";
const BACKWARD: &str = "The lanes are stepped only forward";

fn reason(text: &str) -> Reason {
    make_reason(if text.trim().is_empty() { UNREASONED } else { text })
}

fn control_scale() -> Scale {
    Scale::sequential(Format::Integer)
}

fn known_tile(v: i64) -> Tile {
    match u8::try_from(v).ok() {
        Some(CONTROL_CONTESTED) => Tile::Category(Arc::from(CAT_CONTESTED)),
        Some(CONTROL_FRIENDLY) => Tile::Category(Arc::from(CAT_FRIENDLY)),
        Some(CONTROL_ENEMY) => Tile::Category(Arc::from(CAT_ENEMY)),
        _ => Tile::Level(Value::NotRecorded(reason(UNKNOWN_CONTROL))),
    }
}

fn region_names(beside: &Beside<'_>) -> (HashMap<u32, TextValue>, widget_data::missing::Missing) {
    let mut map = HashMap::new();
    match beside.of(&SUPREMACY) {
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
        Held::AtLeast(..) => Some(Tile::Level(Value::NotRecorded(reason("The recording holds only a lower bound here, and a lower bound names no control state.")))),
        Held::Missing(why) => Some(Tile::Level(Value::NotRecorded(reason(why)))),
        Held::Dark(_) | Held::Absent => None,
    }
}

fn summarised_tile(bucket: &Bucket) -> Option<Tile> {
    let sum = &bucket.sum;
    if let Some(why) = views::lanes::mixed(bucket) {
        return Some(match known_tile(sum.last) {
            Tile::Category(code) => {
                let label = match &*code {
                    CAT_FRIENDLY => "Friendly",
                    CAT_ENEMY => "Enemy",
                    _ => "Contested",
                };
                Tile::Level(Value::NotRecorded(reason(&format!("{label} at its last recorded hour. {why}"))))
            }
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

    fn active_at_end(&self) -> bool {
        self.runs.last().is_some_and(|(_, end, _)| end.is_none())
    }

    fn latest_hour(&self, hour: i32) -> i32 {
        self.runs.last().map_or(i32::MIN, |(_, end, _)| end.unwrap_or(hour))
    }
}

const NO_HOLDERS: &str = "This timeline reads no holder history (world.holders), so the chosen country cannot be followed through its slots.";
const MOVED: &str = "The chosen country changed within these hours; a finer zoom shows each hour.";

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

struct Viewed<'a> {
    stints: &'a [(u32, i32, i32)],
    own: HashMap<u64, Held>,
    every: HashMap<u64, Held>,
}

fn sides(map: &HashMap<u64, Held>, holder: u32, region: u32) -> Option<(Value, Value)> {
    let side = |measure| sided::key(holder, region, measure).and_then(|key| map.get(&key)).and_then(views::lanes::score_held);
    views::lanes::paired((side(Measure::Friendly), side(Measure::Enemy)))
}

impl Viewed<'_> {
    fn slot_at(&self, hour: i32) -> Option<u32> {
        self.stints.iter().find(|(_, a, z)| *a <= hour && hour <= *z).map(|(slot, ..)| *slot)
    }

    fn tile(&self, region: u32, hour: i32) -> Option<Tile> {
        let slot = self.slot_at(hour)?;
        self.own.get(&series_key(slot, region)).and_then(held_tile).or_else(|| self.every.get(&series_key(NavalRegionControlRow::EVERY_VIEWER, region)).and_then(held_tile))
    }

    fn scores(&self, region: u32, hour: i32) -> Option<(Value, Value)> {
        let slot = self.slot_at(hour)?;
        match self.own.get(&series_key(slot, region)).and_then(held_tile) {
            Some(_) => sides(&self.own, slot, region),
            None => sides(&self.every, NavalRegionControlRow::EVERY_VIEWER, region),
        }
    }
}

fn bucket_scores(closed: &dataset::closed::ClosedBuckets, index: usize, slot: u32, region: u32) -> Option<(Value, Value)> {
    let holder = match closed.bucket_at(index, series_key(slot, region)).as_ref().and_then(summarised_tile) {
        Some(_) => slot,
        None => NavalRegionControlRow::EVERY_VIEWER,
    };
    let side = |measure| sided::key(holder, region, measure).and_then(|key| closed.bucket_at(index, key)).as_ref().and_then(views::lanes::score_bucket);
    views::lanes::paired((side(Measure::Friendly), side(Measure::Enemy)))
}

fn ships_at(beside: &Beside<'_>, slot: u32, region: u32) -> Option<(Value, Value)> {
    let Some(Side::Read(state)) = beside.of(&SUPREMACY) else { return None };
    let row = state.table.position(&crate::supremacy::row_key(slot, region))?;
    let cell = |col: &str| state.table.column(col).and_then(|c| state.table.cell(row, c).value().cloned());
    Some((cell(COL_OWN_SHIPS)?, cell(COL_ENEMY_SHIPS)?))
}

pub fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<LanesModel>, views::Blocked> {
    let (labels, country) = viewer(options, beside)?;
    let drilled = views::lanes::drilled_region(options)?;
    let read = read_of(slice).map_err(views::not_recorded)?;
    let every = NavalRegionControlRow::EVERY_VIEWER;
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
        if measure == Some(Measure::Main) && (slots.contains(&holder) || holder == every) && drilled.as_ref().is_none_or(|(only, ..)| *only == region) {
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
                    read.closed
                        .bucket_at(i, series_key(slot, region))
                        .as_ref()
                        .and_then(summarised_tile)
                        .or_else(|| read.closed.bucket_at(i, series_key(every, region)).as_ref().and_then(summarised_tile)),
                    bucket_scores(&read.closed, i, slot, region),
                ),
                None if moved => (Some(Tile::Level(Value::NotRecorded(reason(MOVED)))), None),
                None => (None, None),
            };
            lanes.get_mut(&region).expect("seeded").at(start, tile);
            scores.get_mut(&region).expect("seeded").at(start, pair);
        }
    }
    let mut viewed = Viewed { stints: &stints, own: HashMap::new(), every: HashMap::new() };
    for (&key, held) in &read.entered {
        if key == RECORDED {
            continue;
        }
        let (holder, ..) = sided::split(key);
        if holder == every {
            viewed.every.insert(key, held.clone());
        } else if slots.contains(&holder) {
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
            if holder == every {
                viewed.every.insert(*key, held.clone());
                touched.insert(region);
            } else if slots.contains(&holder) {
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
    let (names, missing_name_why) = region_names(beside);
    let name_of = |region: u32| names.get(&region).cloned().or_else(|| sea_region_label(beside, region));
    let ordered: Vec<u32> = match &drilled {
        Some((region, rooted, label)) => {
            if *rooted && name_of(*region).is_none() {
                return Err(views::common::drill_gone(label));
            }
            vec![*region]
        }
        None => {
            lanes.retain(|_, lane| !lane.runs.is_empty());
            let picks: Vec<String> = picked(options).iter().map(u32::to_string).collect();
            let defaults = lanes
                .iter()
                .filter(|(region, _)| **region != UNNAMED_REGION)
                .map(|(region, lane)| views::lanes::Seen { key: region.to_string(), active: lane.active_at_end(), latest: lane.latest_hour(hour) })
                .collect();
            views::lanes::arrange(&views::lanes::manual(options), &picks, defaults).iter().filter_map(|key| key.parse().ok()).collect()
        }
    };

    let mut b = LanesBuilder::new(hour, (first, slice.through.max(hour)), control_scale());
    b.legend(views::chart::legend_at(options)).hidden(&views::chart::hidden(options)).scored(DOMINANCE);
    let name = options.country(COUNTRY.name).and_then(|tag| views::series::Labels::of(beside).tag_name(tag));
    match name.filter(|_| bands.is_empty()) {
        Some(name) => b.empty_because(NO_NAVAL_ACTIVITY, &format!("{name} and its enemies have contested no sea region up to this date")),
        None => b.empty(NO_NAVAL_ACTIVITY),
    };
    if let Some((region, ..)) = &drilled
        && let Some(slot) = stints.iter().find(|(_, a, z)| *a <= hour && hour <= *z).map(|(slot, ..)| *slot)
        && let Some((own, enemy)) = ships_at(beside, slot, *region)
    {
        b.ships(own, enemy);
    }
    b.category(Category::on_ramp(CAT_FRIENDLY, FRIENDLY_CONTROL, Ramp::Diverging, Fixed::integer(1)).shortened(FRIENDLY))
        .category(Category::on_ramp(CAT_CONTESTED, CONTESTED_CONTROL, Ramp::Diverging, Fixed::from_i64(5, 1).unwrap_or(Fixed::ZERO)).shortened(CONTESTED))
        .category(Category::on_ramp(CAT_ENEMY, ENEMY_CONTROL, Ramp::Diverging, Fixed::ZERO).shortened(ENEMY));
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
        b.lane(&key, if drilled.is_some() { LaneHead::named(CONTROL_LANE) } else { LaneHead::new(label) });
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
    let every = NavalRegionControlRow::EVERY_VIEWER;
    let drilled = views::lanes::drilled_region(options)?;
    let picks = picked(options);
    let manual = !views::lanes::manual(options).is_empty();
    let through = slice.through.max(hour);
    let held = &model.spec.0;
    let ships = drilled.as_ref().and_then(|(region, ..)| ships_at(beside, viewer_slot, *region));
    let spec = (held.end != through || (hour > base && held.gaps.last().is_some_and(|g| g.last == base)) || held.ships != ships).then(|| {
        let mut next = held.clone();
        next.end = through;
        next.ships = ships;
        if let Some(gap) = next.gaps.last_mut().filter(|g| g.last == base) {
            gap.last = hour;
        }
        next
    });
    let own_values = std::cell::OnceCell::new();
    let reads_own = |region: u32| own_values.get_or_init(|| slice.window.values_at(hour)).as_ref().is_some_and(|values| values.contains_key(&series_key(viewer_slot, region)));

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
            if drilled.as_ref().is_some_and(|(only, ..)| *only != region) {
                continue;
            }
            let lane = RowKey::new(region.to_string());
            let shown = model.lanes.position(&lane).is_some();
            match measure {
                Some(Measure::Main) if holder == every => return Err(views::not_recorded(FALLBACK_CHANGED)),
                Some(Measure::Friendly | Measure::Enemy) if holder == every && shown && !reads_own(region) => return Err(views::not_recorded(FALLBACK_CHANGED)),
                Some(measure @ (Measure::Friendly | Measure::Enemy)) if holder == viewer_slot && shown => {
                    scores.set(&lane, *at, measure, views::lanes::score_held(held));
                    continue;
                }
                Some(Measure::Main) if holder == viewer_slot => {}
                _ => continue,
            }
            let now = held_tile(held);
            if !shown {
                if drilled.is_some() || now.is_none() || !picks.is_empty() || region == UNNAMED_REGION {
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
    let delta = LanesDelta { hour: (hour != base).then_some(hour), spec, runs, scores: scores.delta(), ..LanesDelta::default() };
    model.apply(&delta).map_err(views::not_built)
}

pub static TIMELINE: View = View {
    kind: "naval-supremacy",
    view: "timeline",
    title: "Naval Supremacy",
    group: "Navy",
    label: "Timeline",
    family: Family::HeatLanes,
    reads: TIMELINE_READS,
    options: OPTIONS,
    choose: Some(Choose { option: views::common::COUNTRY.name, prompt: CHOOSE_PROMPT }),
    program: Program::HeatLanes(Stepping { project, step, trailing: views::chart::trailing }),
};

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::supremacy::{series_key, table_columns};
    use dataset::State;
    use dataset::chart_read::{self, Edge, Source};
    use dataset::level::{self, LEVELS, bucket_start, level_span};
    use dataset::rows::count;
    use dataset::stream::{Dark, Reading};
    use dataset::stream_out::SeriesOut;
    use replay_data::rows::NavalRegionControlRow;
    use timeline::Span;
    use views::{Base, OptionValue, Side, Window};
    use widget_data::model::{Cell, Column, Paint, RowKey, Table};
    use widget_data::{Fixed, Text, TextValue, Value};
    use widget_models::heat::Tile;

    fn known(s: &str) -> Cell {
        Cell::Text(TextValue::Known(Text::new(s).unwrap()))
    }

    fn countries_state(entries: &[(u32, &str, &str)]) -> Arc<State> {
        let mut table = Table::new(dataset::countries::COUNTRIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
        for &(slot, tag, name) in entries {
            let art = Cell::Art(dataset::art::flag([tag], tag));
            table.push(RowKey::new(format!("{tag}#{slot}")), vec![known(name), Cell::Paint(Paint::Series(slot as u8)), art, known(tag)]).unwrap();
        }
        Arc::new(dataset::testing::holders_of(&State::new(table), 0))
    }

    fn supremacy_names(entries: &[(u32, &str)]) -> Arc<State> {
        let mut table = Table::new(table_columns());
        let zero = Cell::Value(Value::known(Fixed::ZERO));
        for &(region, name) in entries {
            table
                .push(
                    RowKey::new(format!("4>{region}")),
                    vec![
                        count(Some(4), None, None),
                        count(Some(i64::from(region)), None, None),
                        known(name),
                        zero.clone(),
                        zero.clone(),
                        zero.clone(),
                        zero.clone(),
                        zero.clone(),
                        zero.clone(),
                        zero.clone(),
                        count(Some(3), None, None),
                        count(Some(452), None, None),
                    ],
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
                out.set(k_own_7, Reading::Value(i64::from(CONTROL_FRIENDLY)));
                out.set(k_every_7, Reading::Value(i64::from(CONTROL_ENEMY)));
            } else if h < 70 {
                out.set(k_own_7, Reading::Value(i64::from(CONTROL_ENEMY)));
                out.set(k_every_7, Reading::Value(i64::from(CONTROL_CONTESTED)));
            } else {
                out.set(k_own_7, Reading::Value(i64::from(CONTROL_FRIENDLY)));
                out.set(k_every_7, Reading::Value(i64::from(CONTROL_CONTESTED)));
            }
            if h < 48 {
                out.set(k_every_9, Reading::Value(i64::from(CONTROL_CONTESTED)));
            } else {
                out.set(k_every_9, Reading::Missing(Arc::from("Dominance owner unresolved")));
            }
            out.set(k_other_11, Reading::Value(i64::from(CONTROL_FRIENDLY)));
            if h >= 72 {
                out.set(k_own_12, Reading::Value(i64::from(CONTROL_CONTESTED)));
            }
            let scores = |out: &mut SeriesOut, holder: u32, region: u32, friendly: Reading, enemy: Reading| {
                out.set(sided::key(holder, region, Measure::Friendly).unwrap(), friendly);
                out.set(sided::key(holder, region, Measure::Enemy).unwrap(), enemy);
            };
            let v = Reading::Value;
            match h {
                ..32 => scores(out, 4, 7, v(300_000), v(100_000)),
                32..70 => scores(out, 4, 7, v(100_000), v(300_000)),
                _ => scores(out, 4, 7, v(250_000), v(50_000)),
            }
            scores(out, every, 7, v(0), v(if h < 70 { 400_000 } else { 500_000 }));
            match h {
                ..48 => scores(out, every, 9, v(0), v(200_000)),
                48..75 => scores(out, every, 9, Reading::Missing(Arc::from("Dominance owner unresolved")), Reading::Missing(Arc::from("Dominance owner unresolved"))),
                _ => scores(out, every, 9, v(0), v(100_000)),
            }
        });

        let mut played = Played::open(&mut source, 0, 68, 4);
        let countries = countries_state(&[(4, "KQA", "Zedland"), (5, "KQB", "Bexmark")]);
        let places = supremacy_names(&[(7, "Outer Reef")]);
        let sides = [Side::Read(countries), Side::Read(places)];
        let beside = Beside::new(TIMELINE.beside(), &sides);
        let options = TIMELINE.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA"))))]).unwrap();

        let model_68 = project(&options, &played.slice(68), &beside, 68).unwrap();
        let lane_keys: Vec<&str> = model_68.lanes.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(lane_keys, ["7", "9"], "other viewer's region 11 is excluded, region 12 has not entered by hour 68");
        let name_col = model_68.lanes.column("name").unwrap();
        assert_eq!(model_68.lanes.cell(0, name_col), &known("Outer Reef"));
        assert!(matches!(model_68.lanes.cell(1, name_col), Cell::Text(TextValue::Partial { text, reason, .. }) if text.as_str() == "Region 9" && reason.as_str() == REGION_NAME_ABSENT));
        assert_eq!(model_68.spec.0.categories.len(), 3);
        let named: Vec<&str> = model_68.spec.0.categories.iter().map(|c| &*c.label).collect();
        assert_eq!(named, [FRIENDLY_CONTROL, CONTESTED_CONTROL, ENEMY_CONTROL], "a dated cell names whose control it shows, as the shares hover does");
        assert_eq!(model_68.spec.0.gaps.len(), 1);
        assert_eq!((model_68.spec.0.gaps[0].first, model_68.spec.0.gaps[0].last), (48, 63));

        let runs_7: Vec<_> = model_68.runs.rows().filter_map(|r| r.cells.first()).filter(|r| r.lane == RowKey::from("7")).collect();
        assert!(runs_7.iter().any(|r| r.tile == Tile::Category(Arc::from(CAT_FRIENDLY))), "viewer row overrides EVERY_VIEWER row");
        assert!(runs_7.iter().any(|r| r.tile == Tile::Category(Arc::from(CAT_ENEMY))));
        let runs_9: Vec<_> = model_68.runs.rows().filter_map(|r| r.cells.first()).filter(|r| r.lane == RowKey::from("9")).collect();
        assert!(runs_9.iter().any(|r| r.tile == Tile::Category(Arc::from(CAT_CONTESTED))));
        assert!(runs_9.iter().any(|r| matches!(&r.tile, Tile::Level(Value::NotRecorded(why)) if why.as_str().contains("Dominance owner unresolved"))));

        let score_at = |model: &LanesModel, lane: &str, hour: i32| {
            model.scores.rows().filter_map(|r| r.cells.first()).find(|s| s.lane == RowKey::from(lane) && s.start <= hour && s.end.is_none_or(|e| e >= hour)).map(|s| (s.friendly.clone(), s.enemy.clone()))
        };
        let score = |raw: i64| Value::known(Fixed::from_i64(raw, 5).unwrap());
        assert_eq!(model_68.spec.0.scores.as_deref(), Some(DOMINANCE));
        assert_eq!(score_at(&model_68, "7", 10), Some((score(300_000), score(100_000))), "the viewer's own row gives its dominance");
        assert_eq!(score_at(&model_68, "9", 10), Some((score(0), score(200_000))), "a region the viewer reads from the shared row takes that row's dominance too");
        assert_eq!(model_68.spec.0.ships, None, "ships are shown only in a drilled region");
        let part = model_68.spec.0.drill.as_ref().and_then(|d| d.part("7")).expect("a sea region drills");
        assert_eq!(&*part.title, "Outer Reef Naval Supremacy");

        let drilled = options.drilled(Some(views::Drilled { path: vec![Arc::from("7")], root: 0, label: None }));
        let mut drilled_68 = project(&drilled, &played.slice(68), &beside, 68).unwrap();
        assert_eq!(drilled_68.lanes.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["7"]);
        assert_eq!(drilled_68.spec.0.ships, Some((Value::known(Fixed::integer(3)), Value::known(Fixed::integer(452)))), "the drilled region shows the ships at the playhead from the hour's table");
        assert!(drilled_68.spec.0.drill.as_ref().is_some_and(|d| d.trail[0].title.as_ref() == "Outer Reef Naval Supremacy"));

        let mut stepped = model_68;
        let step_gains = played.extend(&mut source, 71);
        step(&drilled, &played.slice(71), &beside, &mut drilled_68, &step_gains, 71).unwrap();
        assert_eq!(*drilled_68, *project(&drilled, &played.slice(71), &beside, 71).unwrap(), "a drilled region steps like a fresh projection");
        step(&options, &played.slice(71), &beside, &mut stepped, &step_gains, 71).unwrap();
        let fresh_71 = project(&options, &played.slice(71), &beside, 71).unwrap();
        assert_eq!(*stepped, *fresh_71, "fast-path step equals fresh projection, the shared row's dominance of a region the viewer holds a row in left aside");
        assert_eq!(score_at(&stepped, "7", 71), Some((score(250_000), score(50_000))));

        let enter_gains = played.extend(&mut source, 73);
        step(&options, &played.slice(73), &beside, &mut stepped, &enter_gains, 73).unwrap();
        let fresh_73 = project(&options, &played.slice(73), &beside, 73).unwrap();
        let lane_keys_73: Vec<&str> = fresh_73.lanes.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(lane_keys_73, ["7", "9", "12"]);
        let kept: Vec<&str> = stepped.lanes.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(kept, ["12", "7", "9"], "while playing, a sea region active for the first time enters at the top and the others keep their places");
        assert_eq!(stepped.runs, fresh_73.runs, "with a fresh projection's readings");
        assert_eq!(stepped.scores, fresh_73.scores, "and scores");
        let shared_gains = played.extend(&mut source, 76);
        assert_eq!(step(&options, &played.slice(76), &beside, &mut stepped, &shared_gains, 76).unwrap_err(), views::not_recorded(FALLBACK_CHANGED), "the shared row's dominance of a region the viewer reads from it projects the lanes again");

        let mut played = Played::open(&mut source, 0, 68, 4);
        let mut seas = Table::new(vec![Column::new("name", "Sea Region")]);
        seas.push(RowKey::from("20"), vec![known("Abyss Gate")]).unwrap();
        let sides = [Side::Read(countries_state(&[(4, "KQA", "Zedland"), (5, "KQB", "Bexmark")])), Side::Read(supremacy_names(&[(7, "Outer Reef")])), Side::Read(Arc::new(State::new(seas)))];
        let beside = Beside::new(TIMELINE.beside(), &sides);
        let pinned = TIMELINE
            .options([
                ("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA")))),
                ("regions".to_owned(), OptionValue::Rows(vec![Arc::from("20"), Arc::from("9")])),
            ])
            .unwrap();
        let pinned_68 = project(&pinned, &played.slice(68), &beside, 68).unwrap();
        let lane_keys: Vec<&str> = pinned_68.lanes.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(lane_keys, ["20", "9"], "once picked, exactly the picked lanes in their order, a quiet one kept");
        let name_col = pinned_68.lanes.column("name").unwrap();
        assert_eq!(pinned_68.lanes.cell(0, name_col), &known("Abyss Gate"));
        assert!(pinned_68.runs.rows().filter_map(|r| r.cells.first()).all(|r| r.lane != RowKey::from("20")), "a picked region with no readings has no runs");
        let mut stepped = pinned_68;
        let step_gains = played.extend(&mut source, 71);
        step(&pinned, &played.slice(71), &beside, &mut stepped, &step_gains, 71).unwrap();
        assert_eq!(*stepped, *project(&pinned, &played.slice(71), &beside, 71).unwrap(), "a picked lane steps as a fresh projection draws it");
    }

    #[test]
    fn timeline_refuses_missing_country_unheld_tag_and_non_series_slice() {
        let countries = countries_state(&[(4, "KQA", "Zedland")]);
        let places = supremacy_names(&[]);
        let sides = [Side::Read(countries), Side::Read(places)];
        let beside = Beside::new(TIMELINE.beside(), &sides);
        let history_window = Window::new(Base::History { from: 0 }, 0, 10, Vec::new());
        let slice = Slice { window: history_window, through: 10 };

        let no_country = TIMELINE.options([]).unwrap();
        assert!(project(&no_country, &slice, &beside, 5).unwrap_err() == views::common::choose_country());

        let unknown = TIMELINE.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KZZ"))))]).unwrap();
        assert!(project(&unknown, &slice, &beside, 5).unwrap_err() == views::common::country_absent());

        let chosen = TIMELINE.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA"))))]).unwrap();
        assert!(project(&chosen, &slice, &beside, 5).unwrap_err().to_string().contains("series window"));
    }
}
