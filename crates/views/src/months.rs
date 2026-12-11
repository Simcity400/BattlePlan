use std::collections::BTreeMap;

use dataset::chart_read::Read as ChartRead;
use dataset::{Descriptor, State};
use game_base::calendar::{month_index, month_last_hour};
use widget_data::model::{Cell, Valid};
use widget_data::{Fixed, Format, TextValue, Value};
use widget_models::time_chart::{TimeChartBuilder, TimeChartModel, Who};

use crate::common::COUNTRY;
use crate::series::{self, Labels};
use crate::window::{Base, Slice};
use crate::{Beside, Options, Side};

pub const SLOT: &str = "slot";
pub const MONTH: &str = "month";
pub const PART: &str = "part";
pub const NAME: &str = "name";
pub const AMOUNT: &str = "amount";

const NO_HOLDERS: &str = "world.holders is not read beside this chart, so the chosen country's slot is not known.";
const NOT_SERIES: &str = "This chart reads a series window, and its source answered another kind";
const OTHER_KEY: &str = "other";
pub const PARTS_SHOWN: usize = 8;

pub struct MonthTable<'a> {
    pub table: &'a Descriptor,
    pub prompt: &'a str,
    pub measure: &'a str,
    pub unit: &'a str,
    pub nothing: &'a str,
    /// What the recording establishes when every month shown was read and the chosen country has nothing in them, said under `nothing`; `{country}` is its recorded name.
    pub none: &'a str,
    pub absent: &'a str,
    pub fixed: Option<&'a [&'a str]>,
    pub names: Option<&'a Descriptor>,
    pub format: Format,
    pub decimals: u8,
    pub wrap: bool,
}

fn read_of(slice: &Slice) -> Result<&ChartRead, String> {
    match &slice.window.base {
        Base::Series(read) => Ok(read),
        Base::History { .. } | Base::Log(_) => Err(NOT_SERIES.to_owned()),
    }
}

fn slot_at(options: &Options, beside: &Beside<'_>, hour: i32) -> Result<Option<u64>, crate::Blocked> {
    let Some(tag) = options.country(COUNTRY.name) else { return Err(crate::common::choose_country()) };
    match beside.of(&dataset::holders::HOLDERS) {
        None => return Err(crate::not_recorded(NO_HOLDERS)),
        Some(Side::Without(why)) => return Err(crate::not_recorded(why)),
        Some(Side::Read(state)) => {
            if let Some(why) = &state.missing {
                return Err(crate::not_recorded(why));
            }
        }
    }
    let labels = Labels::of(beside);
    let tenancy = labels.tenancy().ok_or(NO_HOLDERS).map_err(crate::not_recorded)?;
    Ok(tenancy.countries(tag).iter().flat_map(|&country| tenancy.stints(country, hour, hour)).map(|(slot, ..)| slot).next())
}

fn whole(cell: &Cell) -> Option<i64> {
    cell.value().and_then(Value::exact).and_then(|f| i64::try_from(f.trunc()).ok())
}

struct Part {
    key: String,
    name: TextValue,
    months: BTreeMap<i32, Value>,
}

fn scaled(f: Fixed, decimals: u8) -> i128 {
    let shift = u32::from(decimals.saturating_sub(f.scale()));
    f.units().saturating_mul(10i128.saturating_pow(shift))
}

fn add(a: &Value, b: &Value, decimals: u8, wrap: bool) -> Value {
    match (a.exact(), b.exact()) {
        (Some(x), Some(y)) if wrap => Value::known(Fixed::integer(i128::from((x.trunc() as i32).wrapping_add(y.trunc() as i32)))),
        (Some(x), Some(y)) => Fixed::new(scaled(x, decimals).saturating_add(scaled(y, decimals)), decimals).map_or_else(|_| a.clone(), Value::known),
        (None, _) => a.clone(),
        _ => b.clone(),
    }
}

fn name_of(spec: &MonthTable<'_>, key: &str) -> TextValue {
    let label = spec.names.and_then(|names| names.column(key)).map_or(key, |column| column.label);
    TextValue::from_option(Some(label), dataset::rows::reason(spec.absent))
}

fn parts_of(spec: &MonthTable<'_>, state: &State, slot: u64, first: i32, last: i32) -> (Vec<Part>, Vec<i32>, Option<String>) {
    let t = &state.table;
    let col = |key: &str| t.column(key);
    let name_col = col(NAME);
    let (Some(slot_col), Some(month_col), Some(part_col), Some(amount_col)) = (col(SLOT), col(MONTH), col(PART), col(AMOUNT)) else {
        return (Vec::new(), Vec::new(), None);
    };
    let mut parts: BTreeMap<String, Part> = BTreeMap::new();
    let mut months: Vec<i32> = Vec::new();
    let mut unread: BTreeMap<i32, Value> = BTreeMap::new();
    for row in 0..t.len() {
        if whole(t.cell(row, slot_col)).and_then(|s| u64::try_from(s).ok()) != Some(slot) {
            continue;
        }
        let Some(month) = whole(t.cell(row, month_col)).and_then(|m| i32::try_from(m).ok()).filter(|&m| m <= last && month_last_hour(m) >= first) else { continue };
        let amount = t.cell(row, amount_col).value().cloned().unwrap_or_else(|| Value::NotRecorded(dataset::rows::reason(spec.absent)));
        months.push(month);
        let Some(key) = t.cell(row, part_col).text().and_then(TextValue::text).map(|k| k.as_str().to_owned()) else {
            if amount.measured().is_none() {
                unread.insert(month, amount);
            }
            continue;
        };
        let name = name_col.and_then(|at| t.cell(row, at).text().cloned()).unwrap_or_else(|| name_of(spec, &key));
        parts.entry(key.clone()).or_insert_with(|| Part { key, name, months: BTreeMap::new() }).months.insert(month, amount);
    }
    months.sort_unstable();
    months.dedup();
    let zero = Value::known(Fixed::ZERO);
    let mut ordered: Vec<Part> = match spec.fixed {
        Some(keys) => keys.iter().filter_map(|key| parts.remove(*key)).collect(),
        None => {
            let total = |p: &Part| p.months.values().filter_map(Value::measured).map(|f| scaled(f, spec.decimals).saturating_abs()).fold(0i128, i128::saturating_add);
            let mut all: Vec<Part> = parts.into_values().collect();
            all.sort_by(|a, b| total(b).cmp(&total(a)).then_with(|| a.key.cmp(&b.key)));
            all
        }
    };
    if spec.fixed.is_none() && ordered.len() > PARTS_SHOWN {
        let folded = ordered.split_off(PARTS_SHOWN - 1);
        let mut other = Part { key: OTHER_KEY.to_owned(), name: TextValue::from_option(Some(format!("Other ({})", folded.len()).as_str()), dataset::rows::reason(spec.absent)), months: BTreeMap::new() };
        for &month in &months {
            let sum = folded.iter().fold(zero.clone(), |acc, part| add(&acc, part.months.get(&month).unwrap_or(&zero), spec.decimals, spec.wrap));
            other.months.insert(month, sum);
        }
        ordered.push(other);
    }
    for part in &mut ordered {
        for &month in &months {
            part.months.entry(month).or_insert_with(|| zero.clone());
        }
        for (&month, why) in &unread {
            part.months.insert(month, why.clone());
        }
    }
    let why = unread.values().next_back().map(|why| why.reason().map_or_else(|| spec.absent.to_owned(), |reason| reason.as_str().to_owned()));
    (ordered, months, why)
}

pub fn month_bars(spec: &MonthTable<'_>, options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, crate::Blocked> {
    let read = read_of(slice).map_err(crate::not_recorded)?;
    let origin = series::origin(read);
    let hour = hour.min(slice.through).max(origin);
    let first = slice.window.first.max(origin);
    let slot = slot_at(options, beside, hour)?;
    let state = match beside.of(spec.table) {
        Some(Side::Read(state)) => state,
        Some(Side::Without(why)) => return Err(crate::not_recorded(why)),
        None => return Err(crate::not_recorded(format!("{} is not read beside this chart.", spec.table.name))),
    };
    if let Some(why) = &state.missing {
        return Err(crate::not_recorded(why));
    }
    let bands = slice.window.gains(None, hour, |g| series::gaps(read, first, g));
    let mut b = TimeChartBuilder::stacked(origin, hour, spec.measure, spec.format.clone());
    b.unit(spec.unit);
    crate::chart::Asked::of(options).apply(&mut b);
    if first > origin {
        b.first(first);
    }
    for (a, z, kind, why) in &bands {
        b.gap(*a, *z, *kind, why);
    }
    let Some(slot) = slot else {
        b.empty(spec.absent);
        return b.build().map_err(crate::not_built);
    };
    let (parts, months, unread) = parts_of(spec, state, slot, first, month_index(hour));
    let mut read_whole = false;
    if let (true, None, Some(&a), Some(&z)) = (parts.is_empty(), &unread, months.first(), months.last())
        && usize::try_from(z - a).is_ok_and(|span| span + 1 == months.len())
    {
        b.quiet_months(a, z);
        read_whole = true;
    }
    match unread.filter(|_| parts.is_empty()) {
        Some(why) => b.empty_because(widget_data::body::STATE_NOT_RECORDED, &why),
        None => match Some(slot).filter(|_| read_whole).and_then(|slot| Labels::of(beside).who(slot).0.text().map(|name| spec.none.replace("{country}", name.as_str()))) {
            Some(why) => b.empty_because(spec.nothing, &why),
            None => b.empty(spec.nothing),
        },
    };
    if months.is_empty() {
        return b.build().map_err(crate::not_built);
    }
    let keys: Vec<u64> = (0..parts.len() as u64).collect();
    for (part, (paint, stroke)) in parts.iter().zip(series::strokes(&keys)) {
        let readings: Vec<(i32, Value)> = months.iter().filter_map(|m| Some((month_last_hour(*m).min(hour), part.months.get(m)?.clone()))).collect();
        b.line(&part.key, Who::new(part.name.clone(), paint).stroke(stroke)).readings(readings);
    }
    b.build().map_err(crate::not_built)
}
