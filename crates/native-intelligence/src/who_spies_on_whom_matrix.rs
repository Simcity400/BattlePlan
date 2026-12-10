use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::State;
use dataset::rows::reason;
use views::common::{COUNTRIES, FOLLOW, TOP};
use views::matrix::{ORDER, arranged};
use views::series::{LABELS, Labels};
use views::{Beside, Family, Options, Population, Program, Read, Side, View};
use widget_data::model::{Cell, Valid};
use widget_data::{Bound, Format, Text, TextValue, Value};
use widget_models::heat::{Entry, Head, MatrixBuilder, MatrixModel, Scale};

use crate::agencies::AGENCIES;
use crate::operative_pairs::PAIRS;

pub const UNHELD: &str = "This country was not held at this hour.";
const UNKNOWN_COL: &str = "unknown";
const UNKNOWN_LABEL: &str = "Target not known";
const TARGET_MISSING: &str = "An operative's target country is not known at this hour";
const NO_OPERATIVES: &str = "No working operatives in this target at this hour";
const NAMES: &str = "Names";

const READS: &[Read] = &[Read { dataset: &PAIRS, params: &[] }, LABELS, Read { dataset: &AGENCIES, params: &[] }];
const CAPACITY: &str = "Operatives";
const NO_AGENCY: &str = "No Agency";
const OPTIONS: &[views::OptionSpec] = &[TOP, FOLLOW, COUNTRIES, ORDER, views::chart::LEGEND, views::chart::HIDDEN];
const SPIES_FLOOR: i128 = 3;
const NO_AGENCIES: &str = "The intelligence agencies are not known at this hour";

enum Capacity {
    Known(Value, Value),
    None,
    Missing(Arc<str>),
}

fn capacities(beside: &Beside<'_>) -> Result<HashMap<String, (Value, Value, bool)>, Arc<str>> {
    let state = match beside.of(&AGENCIES) {
        Some(Side::Read(state)) => state,
        Some(Side::Without(why)) => return Err(Arc::from(why.as_ref())),
        None => return Err(Arc::from(NO_AGENCIES)),
    };
    if let Some(why) = &state.missing {
        return Err(Arc::from(why.as_ref()));
    }
    let t = &state.table;
    let (Some(active), Some(maximum), Some(status)) = (t.column("active"), t.column("maximum"), t.column("status")) else { return Err(Arc::from(NO_AGENCIES)) };
    let value = |at: usize, c: usize| t.cell(at, c).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(NO_AGENCIES)));
    Ok(t.rows().iter().enumerate().map(|(at, row)| (row.key.as_str().to_owned(), (value(at, active), value(at, maximum), matches!(t.cell(at, status), Cell::Empty)))).collect())
}

fn capacity(of: &Result<HashMap<String, (Value, Value, bool)>, Arc<str>>, key: &str) -> Capacity {
    match of {
        Err(why) => Capacity::Missing(Arc::clone(why)),
        Ok(found) => match found.get(key) {
            Some((active, maximum, true)) => Capacity::Known(active.clone(), maximum.clone()),
            _ => Capacity::None,
        },
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Axis {
    Held(u64),
    Unheld(Arc<str>),
}

struct End {
    key: String,
    axis: Axis,
    head: Head,
    sort: String,
}

fn slot_of(part: &str) -> Option<u64> {
    part.rsplit_once('#').and_then(|(_, s)| s.parse().ok())
}

fn meta(beside: &Beside<'_>) -> HashMap<u64, (String, Option<String>)> {
    let Some(Side::Read(state)) = beside.of(&dataset::countries::COUNTRIES) else { return HashMap::new() };
    if state.missing.is_some() {
        return HashMap::new();
    }
    let tag = state.table.column(dataset::TAG.key);
    state
        .table
        .rows()
        .iter()
        .enumerate()
        .filter_map(|(at, row)| {
            let short = tag.and_then(|c| state.table.cell(at, c).text()).and_then(TextValue::text).map(|t| t.as_str().to_owned());
            Some((slot_of(row.key.as_str())?, (row.key.as_str().to_owned(), short)))
        })
        .collect()
}

fn held(slot: u64, labels: &Labels, meta: &HashMap<u64, (String, Option<String>)>) -> End {
    let (name, _, art) = labels.who(slot);
    let (key, short) = meta.get(&slot).cloned().unwrap_or_else(|| (format!("#{slot}"), None));
    let sort = name.text().map(|t| t.as_str().to_owned()).or_else(|| short.clone()).unwrap_or_else(|| key.clone());
    let mut head = Head::new(name);
    if let Some(art) = art {
        head = head.art(art);
    }
    if let Some(short) = short.as_deref() {
        head = head.short(short);
    }
    End { key, axis: Axis::Held(slot), head, sort }
}

fn unheld(tag: &str) -> End {
    let head = Head::new(TextValue::from_option(Some(tag), reason(UNHELD))).short(tag);
    End { key: format!("unheld:{tag}"), axis: Axis::Unheld(Arc::from(tag)), head, sort: tag.to_owned() }
}

fn reason_of(cell: &Cell) -> Arc<str> {
    match cell {
        Cell::Text(TextValue::Partial { reason, .. } | TextValue::NotRecorded(reason) | TextValue::NotApplicable(reason) | TextValue::Pending(reason)) => Arc::from(reason.as_str()),
        _ => Arc::from(TARGET_MISSING),
    }
}

pub fn project(options: &Options, state: &State, _population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<MatrixModel>, String> {
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let name_col = state.table.column("name").ok_or_else(|| "intelligence.operative-pairs is missing column name".to_owned())?;
    let ops_col = state.table.column("operatives").ok_or_else(|| "intelligence.operative-pairs is missing column operatives".to_owned())?;
    let names_col = state.table.column("names").ok_or_else(|| "intelligence.operative-pairs is missing column names".to_owned())?;

    let mut pairs: BTreeMap<(u64, u64), Value> = BTreeMap::new();
    let mut unknown: BTreeMap<u64, (Value, Arc<str>)> = BTreeMap::new();
    let mut names: HashMap<(u64, Option<u64>), TextValue> = HashMap::new();
    let mut activity: HashMap<u64, Vec<Value>> = HashMap::new();

    for (at, row) in state.table.rows().iter().enumerate() {
        let Some((left, right)) = row.key.as_str().split_once('>') else { continue };
        let Some(spy) = slot_of(left) else { continue };
        let cell = state.table.cell(at, ops_col);
        if let Some(listed) = state.table.cell(at, names_col).text() {
            names.insert((spy, if right == "?" { None } else { slot_of(right) }), listed.clone());
        }
        if right == "?" {
            let why = reason_of(state.table.cell(at, name_col));
            let value = match cell.value().cloned() {
                Some(Value::Known(k)) => Value::partial(k.get(), reason(&why), Bound::Partial),
                Some(other) => other,
                None => Value::NotRecorded(reason(&why)),
            };
            activity.entry(spy).or_default().push(cell.value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(&why))));
            unknown.insert(spy, (value, why));
        } else if let Some(target) = slot_of(right) {
            let value = cell.value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(TARGET_MISSING)));
            activity.entry(spy).or_default().push(value.clone());
            activity.entry(target).or_default().push(value.clone());
            pairs.insert((spy, target), value);
        }
    }

    let activity: HashMap<u64, Value> = activity.into_iter().map(|(slot, each)| (slot, views::matrix::traffic_of(&each, TARGET_MISSING))).collect();
    let labels = Labels::of(beside);
    let chosen = options.countries(COUNTRIES.name);
    let mut slots: BTreeSet<u64> = BTreeSet::new();
    let mut tags: BTreeSet<Arc<str>> = BTreeSet::new();
    let add = |tag: &str, slots: &mut BTreeSet<u64>, tags: &mut BTreeSet<Arc<str>>| match labels.slots(tag).as_slice() {
        [] => {
            tags.insert(Arc::from(tag));
        }
        held => slots.extend(held),
    };
    let mut nothing = None;
    if chosen.is_empty() {
        let candidates: Vec<u64> = activity.keys().copied().filter(|&slot| !labels.vacant(slot)).collect();
        let (kept, empty) = views::matrix::topped(candidates, &activity, options.count(TOP.name));
        slots.extend(kept);
        nothing = empty;
    } else {
        chosen.iter().for_each(|tag| add(tag, &mut slots, &mut tags));
    }
    if let Some(tag) = options.country(FOLLOW.name).filter(|_| nothing.is_none()) {
        add(tag, &mut slots, &mut tags);
    }

    let meta = meta(beside);
    let mut ends: Vec<End> = slots.into_iter().map(|slot| held(slot, &labels, &meta)).collect();
    let busy = |e: &End| match e.axis {
        Axis::Held(slot) => Some(activity.get(&slot).unwrap_or(&Value::Zero)),
        Axis::Unheld(_) => None,
    };
    let ranked = |a: &End, b: &End| match (busy(a), busy(b)) {
        (Some(x), Some(y)) => x.compare(y, widget_data::value::Direction::Descending),
        (x, y) => y.is_some().cmp(&x.is_some()),
    };
    ends.sort_by(|a, b| ranked(a, b).then_with(|| a.sort.cmp(&b.sort)).then_with(|| a.key.cmp(&b.key)));
    ends.extend(tags.iter().map(|tag| unheld(tag)));
    let ends = arranged(ends, |e| e.key.as_str(), options.rows(ORDER.name));
    let manual = !options.rows(ORDER.name).is_empty();
    let tied = views::matrix::ties(&ends, |e| match e.axis {
        Axis::Held(slot) if !manual => activity.get(&slot).unwrap_or(&Value::Zero).measured().map(widget_data::Fixed::approx_f64),
        _ => None,
    });
    let most = pairs.values().filter_map(Value::measured).map(|v| v.trunc()).max().unwrap_or(0).max(SPIES_FLOOR);

    let has_unknown = ends.iter().any(|end| matches!(end.axis, Axis::Held(slot) if unknown.contains_key(&slot)));

    let mut b = MatrixBuilder::new(hour, Scale::sequential(Format::Integer).fixed(widget_data::Fixed::ZERO, widget_data::Fixed::integer(most)));
    match nothing {
        Some(nothing) => b.empty_state(nothing),
        None => b.empty("No Active Espionage Networks"),
    };
    b.margin(CAPACITY, Format::Integer).figure(CAPACITY).legend(views::chart::legend_at(options)).hidden(&views::chart::hidden(options));
    if let Some(tag) = options.country(FOLLOW.name) {
        let slots = labels.slots(tag);
        if let Some(key) = views::matrix::followed(ends.iter().filter(|e| match &e.axis {
            Axis::Held(slot) => slots.contains(slot),
            Axis::Unheld(unheld) => &**unheld == tag,
        }).map(|e| e.key.as_str()))
        {
            b.follow(key);
        }
    }
    let agencies = capacities(beside);
    for end in &ends {
        b.column(&end.key, end.head.clone());
    }
    if has_unknown {
        b.column(UNKNOWN_COL, Head::new(TextValue::Partial { text: Text::new(UNKNOWN_LABEL).expect("fixed unknown label"), reason: reason(TARGET_MISSING), bound: Bound::Partial }).short("?"));
    }

    for (from, tie) in ends.iter().zip(&tied) {
        let mut row = b.row(&from.key, from.head.clone());
        if let Some(t) = tie {
            row = row.tie(*t);
        }
        let absent = match &from.axis {
            Axis::Held(slot) => match unknown.get(slot) {
                Some((_, why)) => Value::NotRecorded(reason(why)),
                None => Value::NotApplicable(reason(NO_OPERATIVES)),
            },
            Axis::Unheld(_) => Value::NotRecorded(reason(UNHELD)),
        };
        row = row.absent(Entry::value(absent));
        row = match (&from.axis, capacity(&agencies, &from.key)) {
            (Axis::Unheld(_), _) => row.margin(Value::NotRecorded(reason(UNHELD))),
            (Axis::Held(_), Capacity::Known(active, maximum)) => row.margin(active).cap(maximum),
            (Axis::Held(_), Capacity::None) => row.trailing(TextValue::Known(Text::new(NO_AGENCY).expect("fixed word"))),
            (Axis::Held(_), Capacity::Missing(why)) => row.margin(Value::NotRecorded(reason(&why))),
        };
        for to in ends.iter().filter(|to| to.key != from.key) {
            match (&from.axis, &to.axis) {
                (Axis::Held(_), Axis::Unheld(_)) => row = row.cell(&to.key, Entry::value(Value::NotRecorded(reason(UNHELD)))),
                (Axis::Held(a), Axis::Held(z)) => {
                    if let Some(val) = pairs.get(&(*a, *z)) {
                        row = row.cell(&to.key, Entry::value(val.clone()));
                    }
                    if let Some(listed) = names.get(&(*a, Some(*z))) {
                        row = row.fact(&to.key, NAMES, listed.clone());
                    }
                }
                (Axis::Unheld(_), _) => {}
            }
        }
        if has_unknown {
            match &from.axis {
                Axis::Held(slot) => match unknown.get(slot) {
                    Some((value, _)) => {
                        row = row.cell(UNKNOWN_COL, Entry::value(value.clone()));
                        if let Some(listed) = names.get(&(*slot, None)) {
                            row = row.fact(UNKNOWN_COL, NAMES, listed.clone());
                        }
                    }
                    None => {
                        row = row.cell(UNKNOWN_COL, Entry::value(Value::NotApplicable(reason(NO_OPERATIVES))));
                    }
                },
                Axis::Unheld(_) => {
                    row = row.cell(UNKNOWN_COL, Entry::value(Value::NotRecorded(reason(UNHELD))));
                }
            }
        }
    }
    b.build().map_err(|e| e.to_string())
}

pub static MATRIX_VIEW: View = View {
    kind: "who-spies-on-whom",
    view: "matrix",
    title: "Who Spies On Whom",
    group: "Intelligence",
    label: "Matrix",
    family: Family::HeatMatrix,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::HeatMatrix(project)),
};
