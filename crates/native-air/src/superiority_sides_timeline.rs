use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::chart_read;
use dataset::level::{Bucket, Held, RECORDED, bucket_start};
use views::series::{self, HOLDERS, Labels, VARIES};
use views::{Beside, Family, Gain, OptionSpec, Options, Program, Read as ViewRead, Side, Slice, Stepping, View};
use widget_data::model::series::flag;
use widget_data::model::{Cell, LogDelta, Paint, Row, RowKey, Valid};
use widget_data::{Bound, Fixed, Format, Reason, TextValue, Value};
use widget_models::heat::{Category, LaneHead, LanesBuilder, LanesDelta, LanesModel, Run, Scale, Tile};

use crate::choices::{PICKED_REGIONS, STRATEGIC_REGIONS, picked};
use crate::superiority_region::strategic_name;
use crate::superiority_sides::{COL_SERIES, COL_SIDE, COL_SIDE_NAME, COL_SIDE_PAINT, KIND_COUNTRY, KIND_FACTION, KIND_REASON, KIND_WAR, SIDES_OPTION, SUPERIORITY_SIDES, side_part, split_series_key};
use crate::superiority_timeline::{LANE_ORDER, Lane, UNNAMED_REGION, arranged, partial_region_name, read_of, reason, region_names};
use crate::theatres::{THEATRE_REGIONS, THEATRES, THEATRES_OPTION, regions_of_chosen};

pub const OPTIONS: &[OptionSpec] = &[SIDES_OPTION, THEATRES_OPTION, PICKED_REGIONS, LANE_ORDER, views::chart::HIDDEN, views::chart::WINDOW, views::chart::LEGEND];
const NO_AIR_ACTIVITY: &str = "No Air Activity";
pub const READS: &[ViewRead] = &[
    ViewRead { dataset: &SUPERIORITY_SIDES, params: &[] },
    HOLDERS,
    ViewRead { dataset: &SUPERIORITY_SIDES, params: &[] },
    ViewRead { dataset: &STRATEGIC_REGIONS, params: &[] },
    ViewRead { dataset: &THEATRES, params: &[] },
    ViewRead { dataset: &THEATRE_REGIONS, params: &[] },
    ViewRead { dataset: &dataset::factions::FACTION_NAMES, params: &[] },
    ViewRead { dataset: &dataset::factions::FACTIONS, params: &[] },
];

const PARTIAL_BUCKET: &str = "Some readings in these hours are partial; a finer zoom shows each hour.";
const UNREASONED: &str = "The recording gives no reason.";
const UNNAMED: &str = "";
const ALLIES: &str = " and allies";
const RECOVERED: &str = "The recording's coverage changes at this hour, so the lanes are projected again";
const NEW_SIDE: &str = "A war side enters at this hour, so the lanes are projected again";
const BACKWARD: &str = "The lanes are stepped only forward";
const WHOLE: i64 = 10_000;

#[derive(Clone, PartialEq)]
enum Reading {
    Score(i64, Option<Reason>),
    Missing(Reason),
}

fn held_reading(held: &Held) -> Option<Reading> {
    match held {
        Held::Value(v) => Some(Reading::Score(*v, None)),
        Held::AtLeast(v, why) => Some(Reading::Score(*v, Some(reason(why)))),
        Held::Missing(why) => Some(Reading::Missing(reason(why))),
        Held::Dark(_) | Held::Absent => None,
    }
}

fn bucket_reading(bucket: &Bucket) -> Option<Reading> {
    let sum = &bucket.sum;
    if let Some(why) = views::lanes::mixed(bucket) {
        return Some(Reading::Score(sum.last, Some(reason(&why))));
    }
    if sum.has_value() {
        return Some(Reading::Score(sum.last, sum.is_partial().then(|| reason(PARTIAL_BUCKET))));
    }
    if sum.flags & flag::MISSING == 0 {
        return None;
    }
    let why = match &bucket.reason {
        _ if sum.varied() => VARIES,
        Some(why) => why,
        None => UNREASONED,
    };
    Some(Reading::Missing(reason(why)))
}

struct Kept(Option<BTreeSet<u64>>);

impl Kept {
    fn of(options: &Options, beside: &Beside<'_>) -> Result<Self, views::Blocked> {
        if options.rows(SIDES_OPTION.name).is_empty() {
            return Ok(Kept(None));
        }
        let picks = views::choices::any(options, beside, &SIDES_OPTION)?;
        let column = picks.state.table.column(COL_SERIES);
        Ok(Kept(Some(picks.rows.iter().filter_map(|&row| column.and_then(|c| series_side(picks.state.table.cell(row, c)))).collect())))
    }

    fn holds(&self, side: u64) -> bool {
        let (_, kind, _) = split_series_key(side);
        kind == KIND_REASON || self.0.as_ref().is_none_or(|sides| sides.contains(&side))
    }
}

fn series_side(cell: &Cell) -> Option<u64> {
    cell.value()?.measured().and_then(|f| (f.scale() == 0).then(|| u64::try_from(f.trunc()).ok()).flatten())
}

fn side_of(key: u64) -> u64 {
    side_part(key)
}

fn category_key(side: u64) -> Arc<str> {
    Arc::from(side.to_string())
}

fn tile(readings: &BTreeMap<u64, Reading>, kept: &Kept) -> Option<Tile> {
    let mut scores: Vec<(u64, i64, Option<&Reason>)> = Vec::with_capacity(readings.len());
    for (&side, reading) in readings {
        if !kept.holds(side) {
            continue;
        }
        match reading {
            Reading::Missing(why) => return Some(Tile::Level(Value::NotRecorded(why.clone()))),
            Reading::Score(score, why) => scores.push((side, (*score).max(0), why.as_ref())),
        }
    }
    let total: i128 = scores.iter().map(|(_, score, _)| i128::from(*score)).sum();
    if total <= 0 {
        return None;
    }
    let mut units: Vec<(u64, i64, i128, Option<&Reason>)> = scores
        .iter()
        .filter(|(_, score, _)| *score > 0)
        .map(|&(side, score, why)| {
            let scaled = i128::from(score) * i128::from(WHOLE);
            (side, i64::try_from(scaled / total).unwrap_or(WHOLE), scaled % total, why)
        })
        .collect();
    let mut left = WHOLE - units.iter().map(|(_, unit, _, _)| *unit).sum::<i64>();
    let mut order: Vec<usize> = (0..units.len()).collect();
    order.sort_by(|&a, &b| units[b].2.cmp(&units[a].2).then_with(|| units[a].0.cmp(&units[b].0)));
    for at in order {
        if left <= 0 {
            break;
        }
        units[at].1 += 1;
        left -= 1;
    }
    let parts: Vec<(Arc<str>, Value)> = units
        .into_iter()
        .filter_map(|(side, unit, _, why)| {
            let share = Fixed::from_i64(unit, 4).ok()?;
            Some((category_key(side), match why {
                Some(why) => Value::partial(share, why.clone(), Bound::Partial),
                None => Value::known(share),
            }))
        })
        .collect();
    Some(Tile::Parts(Arc::from(parts)))
}

fn sides_table<'s>(beside: &Beside<'s>) -> Option<&'s dataset::State> {
    match beside.of(&SUPERIORITY_SIDES) {
        Some(Side::Read(state)) if state.missing.is_none() => Some(state.as_ref()),
        _ => None,
    }
}

fn recorded_faction_name(beside: &Beside<'_>, id: u64) -> Option<String> {
    let Some(Side::Read(names)) = beside.of(&dataset::factions::FACTION_NAMES) else { return None };
    let table = &names.table;
    let row = table.position(&RowKey::from(format!("faction#{id}").as_str()))?;
    table.cell(row, table.column(dataset::NAME.key)?).text().and_then(TextValue::text).map(|t| t.as_str().to_owned())
}

fn categories(sides: &BTreeSet<u64>, beside: &Beside<'_>, hour: i32) -> Vec<Category> {
    let mut named: HashMap<u64, (String, Option<Paint>, Option<String>)> = HashMap::new();
    let table = sides_table(beside).map(|state| &state.table);
    let (series_col, name_col, paint_col, key_col) = table.map_or((None, None, None, None), |t| (t.column(COL_SERIES), t.column(COL_SIDE_NAME), t.column(COL_SIDE_PAINT), t.column(COL_SIDE)));
    for (row, table) in table.into_iter().flat_map(|t| (0..t.len()).map(move |row| (row, t))) {
        let Some(side) = series_col.and_then(|c| series_side(table.cell(row, c))) else { continue };
        let Some(name) = name_col.and_then(|c| table.cell(row, c).text()).and_then(TextValue::text).map(|t| t.as_str().to_owned()) else { continue };
        let paint = paint_col.and_then(|c| table.cell(row, c).paint()).filter(|p| !matches!(p, Paint::Role(_)));
        let tag = key_col.and_then(|c| table.cell(row, c).text()).and_then(TextValue::text).and_then(|k| k.as_str().split_once(':')).filter(|(kind, _)| *kind != "f").map(|(_, tag)| tag.to_owned());
        named.entry(side).or_insert((name, paint, tag));
    }
    let labels = Labels::of(beside);
    let found: Vec<(u64, u8, String, Option<Paint>, Option<String>)> = sides
        .iter()
        .map(|&side| {
            let (_, kind, id) = split_series_key(side);
            let (label, paint, tag) = named.get(&side).cloned().unwrap_or_else(|| match kind {
                KIND_WAR | KIND_COUNTRY => {
                    let (name, paint, art) = labels.who_at(id, hour);
                    (name.text().map_or_else(|| UNNAMED.to_owned(), |t| t.as_str().to_owned()), paint.filter(|p| !matches!(p, Paint::Role(_))), art.map(|a| a.short.to_string()).filter(|t| !t.is_empty()))
                }
                KIND_FACTION => (recorded_faction_name(beside, id).unwrap_or_else(|| UNNAMED.to_owned()), None, None),
                _ => (UNNAMED.to_owned(), None, None),
            });
            (side, kind, label, paint, tag)
        })
        .collect();
    let factions = match beside.of(&dataset::factions::FACTIONS) {
        Some(Side::Read(members)) => Labels::factions(members),
        _ => Labels::default(),
    };
    let told = told_apart(&found);
    found
        .iter()
        .zip(told)
        .enumerate()
        .map(|(at, ((side, kind, _, paint, _), label))| {
            let mut category = Category::new(&category_key(*side), &label, Some(paint.unwrap_or(Paint::Series((at % 256) as u8))));
            let (_, _, id) = split_series_key(*side);
            category.art = match *kind {
                KIND_FACTION => factions.who(id).2,
                KIND_COUNTRY | KIND_WAR => labels.who_at(id, hour).2,
                _ => None,
            };
            category
        })
        .collect()
}

fn told_apart(found: &[(u64, u8, String, Option<Paint>, Option<String>)]) -> Vec<String> {
    let shared = |labels: &[String], label: &str| labels.iter().filter(|l| *l == label).count() > 1;
    let plain: Vec<String> = found.iter().map(|(_, _, label, ..)| label.clone()).collect();
    let led: Vec<String> = found.iter().zip(&plain).map(|((_, kind, ..), label)| if *kind == KIND_WAR && shared(&plain, label) { format!("{label}{ALLIES}") } else { label.clone() }).collect();
    found
        .iter()
        .zip(&led)
        .map(|((.., tag), label)| match tag {
            Some(tag) if shared(&led, label) => format!("{label} ({tag})"),
            _ => label.clone(),
        })
        .collect()
}

fn parts_sides(tile: &Tile, into: &mut BTreeSet<u64>) {
    if let Tile::Parts(parts) = tile {
        into.extend(parts.iter().filter_map(|(key, _)| key.parse::<u64>().ok()));
    }
}

fn scale() -> Scale {
    Scale::sequential(Format::Share).fixed(Fixed::ZERO, Fixed::integer(1))
}

pub fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<LanesModel>, views::Blocked> {
    let kept = Kept::of(options, beside)?;
    let read = read_of(slice).map_err(views::not_recorded)?;
    let shift = read.shift;
    let origin = series::origin(read);
    let hour = hour.min(slice.through).max(origin);
    let first = slice.window.first.max(origin);
    let (gains, bands) = slice.window.gains(None, hour, |g| (g.to_vec(), series::gaps(read, first, g)));

    let mut regions: BTreeSet<u32> = BTreeSet::new();
    let mut collect = |key: u64| {
        if key != RECORDED {
            regions.insert(split_series_key(key).0);
        }
    };
    read.entered.keys().copied().for_each(&mut collect);
    let mut closed_keys = BTreeSet::new();
    read.closed.keys_in(&mut closed_keys);
    closed_keys.into_iter().for_each(&mut collect);
    for (_, gain) in &gains {
        if let Gain::Series(chart_read::Gain::Hour { hour: at, changes }) = gain
            && *at <= hour
        {
            changes.iter().for_each(|(key, _)| collect(*key));
        }
    }

    let edge = i32::try_from(bucket_start(read.first + read.closed.len() as i64, shift)).unwrap_or(i32::MAX).max(first);
    let mut lanes: BTreeMap<u32, Lane> = regions.iter().map(|&region| (region, Lane::default())).collect();
    for i in 0..read.closed.len() {
        let start = i32::try_from(bucket_start(read.first + i as i64, shift)).unwrap_or(i32::MIN).max(first);
        let mut by_region: BTreeMap<u32, BTreeMap<u64, Reading>> = BTreeMap::new();
        read.closed.for_each_in_bucket(i, |key, summary| {
            if key == RECORDED {
                return;
            }
            if let Some(reading) = bucket_reading(&summary) {
                by_region.entry(split_series_key(key).0).or_default().insert(side_of(key), reading);
            }
        });
        for (region, lane) in lanes.iter_mut() {
            lane.at(start, by_region.get(region).and_then(|readings| tile(readings, &kept)));
        }
    }
    let mut own: BTreeMap<u32, BTreeMap<u64, Reading>> = BTreeMap::new();
    let hold = |own: &mut BTreeMap<u32, BTreeMap<u64, Reading>>, key: u64, held: &Held| {
        let readings = own.entry(split_series_key(key).0).or_default();
        match held_reading(held) {
            Some(reading) => readings.insert(side_of(key), reading),
            None => readings.remove(&side_of(key)),
        };
    };
    for (&key, held) in &read.entered {
        if key != RECORDED {
            hold(&mut own, key, held);
        }
    }
    for (&region, lane) in lanes.iter_mut() {
        lane.at(edge, own.get(&region).and_then(|readings| tile(readings, &kept)));
    }
    for (_, gain) in &gains {
        let Gain::Series(chart_read::Gain::Hour { hour: at, changes }) = gain else { continue };
        if *at > hour {
            continue;
        }
        let mut touched: BTreeSet<u32> = BTreeSet::new();
        for (key, held) in changes {
            if *key != RECORDED {
                hold(&mut own, *key, held);
                touched.insert(split_series_key(*key).0);
            }
        }
        for region in touched {
            if let Some(lane) = lanes.get_mut(&region) {
                lane.at(*at, own.get(&region).and_then(|readings| tile(readings, &kept)));
            }
        }
    }
    for lane in lanes.values_mut() {
        lane.end(hour);
    }
    lanes.retain(|_, lane| !lane.runs.is_empty());
    if let Some(chosen) = regions_of_chosen(options, beside).map_err(views::not_recorded)? {
        lanes.retain(|region, _| chosen.contains(region));
    }

    let ordered = arranged(options, &lanes, hour);

    let mut shown_sides: BTreeSet<u64> = BTreeSet::new();
    for region in &ordered {
        for (_, _, tile) in lanes.get(region).map_or(&[][..], |lane| lane.runs.as_slice()) {
            parts_sides(tile, &mut shown_sides);
        }
    }
    let (names, missing_name_why) = region_names(beside, &SUPERIORITY_SIDES);
    let mut b = LanesBuilder::new(hour, (first, slice.through.max(hour)), scale());
    b.legend(views::chart::legend_at(options)).hidden(&views::chart::hidden(options));
    if bands.is_empty() {
        b.empty(NO_AIR_ACTIVITY);
    } else {
        b.empty(NO_AIR_ACTIVITY);
    }
    for category in categories(&shown_sides, beside, hour) {
        b.category(category);
    }
    for (start, last, kind, why) in bands.iter().filter(|band| band.0 <= hour) {
        b.gap(*start, last.map_or(hour, |l| l.min(hour)), *kind, reason(why));
    }
    let mut runs: Vec<(i32, u32, Option<i32>, Tile)> = Vec::new();
    for region in ordered {
        let label = names.get(&region).cloned().or_else(|| strategic_name(beside, region)).unwrap_or_else(|| partial_region_name(region, &missing_name_why));
        b.lane(&region.to_string(), LaneHead::new(label));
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
    let kept = Kept::of(options, beside)?;
    let chosen = regions_of_chosen(options, beside).map_err(views::not_recorded)?;
    let picks = picked(options);
    let manual = !views::lanes::manual(options).is_empty();
    let read = read_of(slice).map_err(views::not_recorded)?;
    let mut own: BTreeMap<u32, BTreeMap<u64, Reading>> = BTreeMap::new();
    let hold = |own: &mut BTreeMap<u32, BTreeMap<u64, Reading>>, key: u64, held: &Held| {
        let readings = own.entry(split_series_key(key).0).or_default();
        match held_reading(held) {
            Some(reading) => readings.insert(side_of(key), reading),
            None => readings.remove(&side_of(key)),
        };
    };
    for (&key, held) in &read.entered {
        if key != RECORDED {
            hold(&mut own, key, held);
        }
    }
    let earlier = slice.window.gains(None, base, <[(i32, Gain)]>::to_vec);
    for (_, gain) in &earlier {
        if let Gain::Series(chart_read::Gain::Hour { hour: at, changes }) = gain
            && *at <= base
        {
            for (key, held) in changes {
                if *key != RECORDED {
                    hold(&mut own, *key, held);
                }
            }
        }
    }

    let through = slice.through.max(hour);
    let held_spec = &model.spec.0;
    let spec = (held_spec.end != through || (hour > base && held_spec.gaps.last().is_some_and(|g| g.last == base))).then(|| {
        let mut next = held_spec.clone();
        next.end = through;
        if let Some(gap) = next.gaps.last_mut().filter(|g| g.last == base) {
            gap.last = hour;
        }
        next
    });
    let declared: BTreeSet<&str> = model.spec.0.categories.iter().map(|c| &*c.key).collect();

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
        let mut touched: BTreeSet<u32> = BTreeSet::new();
        for (key, held) in changes {
            if *key == RECORDED {
                return Err(views::not_recorded(RECOVERED));
            }
            hold(&mut own, *key, held);
            let region = split_series_key(*key).0;
            if chosen.as_ref().is_none_or(|regions| regions.contains(&region)) {
                touched.insert(region);
            }
        }
        for region in touched {
            let lane = RowKey::new(region.to_string());
            let now = own.get(&region).and_then(|readings| tile(readings, &kept));
            if model.lanes.position(&lane).is_none() {
                if now.is_none() || !picks.is_empty() || region == UNNAMED_REGION {
                    continue;
                }
                return views::lanes::in_place(model, project(options, slice, beside, hour)?, manual).map_err(views::not_recorded);
            }
            if let Some(Tile::Parts(parts)) = &now
                && parts.iter().any(|(key, _)| !declared.contains(&**key))
            {
                return Err(views::not_recorded(NEW_SIDE));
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

pub(crate) static SIDES_TIMELINE: View = View {
    kind: "air-superiority",
    view: "timeline-sides",
    title: "Air Superiority",
    label: "Timeline By Side",
    family: Family::HeatLanes,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::HeatLanes(Stepping { project, step, trailing: views::chart::trailing }),
};
