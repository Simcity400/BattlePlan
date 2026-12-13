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

pub struct MonthTable<'a> {
    pub table: &'a Descriptor,
    pub prompt: &'a str,
    pub measure: &'a str,
    pub unit: &'a str,
    pub nothing: &'a str,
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
    match tenancy.slots(tag, Some(hour)).as_slice() {
        [] => Ok(None),
        &[slot] => Ok(Some(slot)),
        _ => Err(crate::common::shared_tag()),
    }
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

fn name_of(spec: &MonthTable<'_>, key: &str) -> TextValue {
    let label = spec.names.and_then(|names| names.column(key)).map_or(key, |column| column.label);
    TextValue::from_option(Some(label), dataset::rows::reason(spec.absent))
}

fn added(a: &Value, b: &Value) -> Value {
    Value::sum([a, b]).unwrap_or_else(|_| Value::NotRecorded(dataset::rows::reason("The month's spending is too large to hold")))
}

fn parts_of(spec: &MonthTable<'_>, states: &[&State], slot: u64, first: i32, last: i32) -> (Vec<Part>, Vec<i32>, Option<String>) {
    let mut parts: BTreeMap<String, Part> = BTreeMap::new();
    let mut months: Vec<i32> = Vec::new();
    let mut unread: BTreeMap<i32, Value> = BTreeMap::new();
    for state in states {
        let t = &state.table;
        let col = |key: &str| t.column(key);
        let name_col = col(NAME);
        let (Some(slot_col), Some(month_col), Some(part_col), Some(amount_col)) = (col(SLOT), col(MONTH), col(PART), col(AMOUNT)) else { continue };
        for row in 0..t.len() {
            if whole(t.cell(row, slot_col)).and_then(|s| u64::try_from(s).ok()) != Some(slot) {
                continue;
            }
            let Some(month) = whole(t.cell(row, month_col)).and_then(|m| i32::try_from(m).ok()).filter(|&m| m <= last && month_last_hour(m) >= first) else { continue };
            let amount = t.cell(row, amount_col).value().cloned().unwrap_or_else(|| Value::NotRecorded(dataset::rows::reason(spec.absent)));
            months.push(month);
            let Some(key) = t.cell(row, part_col).text().and_then(TextValue::text).map(|k| k.as_str().to_owned()) else {
                if amount.measured().is_none() {
                    unread.entry(month).or_insert(amount);
                }
                continue;
            };
            let name = name_col.and_then(|at| t.cell(row, at).text().cloned()).unwrap_or_else(|| name_of(spec, &key));
            let part = parts.entry(key.clone()).or_insert_with(|| Part { key, name, months: BTreeMap::new() });
            match part.months.get_mut(&month) {
                Some(held) => *held = added(held, &amount),
                None => {
                    part.months.insert(month, amount);
                }
            }
        }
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tables {
    First,
    Summed,
}

fn tables<'a>(spec: &MonthTable<'_>, beside: &Beside<'a>, which: Tables) -> Result<Vec<&'a State>, crate::Blocked> {
    let sides = beside.every(spec.table);
    let sides = match which {
        Tables::First => &sides[..sides.len().min(1)],
        Tables::Summed => &sides[..],
    };
    if sides.is_empty() {
        return Err(crate::not_recorded(format!("{} is not read beside this chart.", spec.table.name)));
    }
    sides
        .iter()
        .map(|side| match side {
            Side::Read(state) => state.missing.as_ref().map_or(Ok(&**state), |why| Err(crate::not_recorded(why))),
            Side::Without(why) => Err(crate::not_recorded(why)),
        })
        .collect()
}

pub fn month_bars(spec: &MonthTable<'_>, options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, crate::Blocked> {
    month_bars_of(spec, options, slice, beside, hour, Tables::First)
}

pub fn month_bars_of(spec: &MonthTable<'_>, options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32, which: Tables) -> Result<Valid<TimeChartModel>, crate::Blocked> {
    let read = read_of(slice).map_err(crate::not_recorded)?;
    let origin = series::origin(read);
    let hour = hour.min(slice.through).max(origin);
    let first = slice.window.first.max(origin);
    let slot = slot_at(options, beside, hour)?;
    let states = tables(spec, beside, which)?;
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
    let (parts, months, unread) = parts_of(spec, &states, slot, first, month_index(hour));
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
    for (part, key) in parts.iter().zip(keys) {
        let readings: Vec<(i32, Value)> = months.iter().filter_map(|m| Some((month_last_hour(*m).min(hour), part.months.get(m)?.clone()))).collect();
        b.line(&part.key, Who::new(part.name.clone(), widget_data::series::slot_of(key))).readings(readings);
    }
    b.build().map_err(crate::not_built)
}

#[cfg(test)]
mod tests {
    use dataset::{Cadence, Shape};
    use widget_data::model::{Column, RowKey, Table};
    use widget_data::Text;

    use super::*;

    static MONTHS: Descriptor = Descriptor { name: "test.months", version: 1, title: "Months", shape: Shape::Table, key: "row key", columns: &[], cadence: Cadence::Hourly, content: true, params: &[], missing: "" };

    #[test]
    fn monthly_values_require_one_matching_holder() {
        let reads = [series::HOLDERS];
        let sides = [Side::Read(crate::tests::holders_state(&[("ZZB", 3, 0, None, "One", 1), ("ZZB", 7, 0, None, "Two", 2)]))];
        let beside = Beside::new(&reads, &sides);
        let slot = |tag: &str| {
            let options = Options::of(series::PART_OPTIONS, [(COUNTRY.name.to_owned(), crate::OptionValue::Country(Some(tag.into())))]).unwrap();
            slot_at(&options, &beside, 5)
        };
        assert_eq!(slot("ZZB"), Err(crate::common::shared_tag()));
        assert_eq!(slot("ZZB#7"), Ok(Some(7)));
    }

    #[test]
    fn a_month_chart_hands_every_part_however_many() {
        let spec = MonthTable { table: &MONTHS, prompt: "", measure: "", unit: "", nothing: "", none: "", absent: "Not recorded", fixed: None, names: None, format: Format::Integer, decimals: 0, wrap: false };
        let mut table = Table::new([SLOT, MONTH, PART, AMOUNT].iter().map(|key| Column::new(*key, *key)).collect());
        let month = month_index(0);
        let whole = |n: i64| Cell::Value(Value::known(Fixed::integer(i128::from(n))));
        for at in 0..12 {
            let part = format!("zq_part_{at}");
            table.push(RowKey::new(part.clone()), vec![whole(0), whole(i64::from(month)), Cell::Text(TextValue::Known(Text::new(part.as_str()).unwrap())), whole(100 - i64::from(at))]).unwrap();
        }
        let (parts, ..) = parts_of(&spec, &[&State::new(table)], 0, 0, month_last_hour(month));
        assert_eq!(parts.len(), 12, "every part is handed; the time chart folds what it has no colour or room for");
    }
}
