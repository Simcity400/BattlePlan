use std::collections::BTreeMap;

use dataset::Descriptor;
use dataset::chart_read::Read as ChartRead;
use game_model::calendar::{month_index, month_last_hour};
use views::common::COUNTRY;
use views::series::{self, HOLDERS, Labels};
use views::{Base, Beside, Choose, Family, Gain, OptionKind, OptionSpec, Options, Param, Program, Read, Side, Slice, Stepping, View};
use widget_core::model::{Cell, Valid};
use widget_core::{Fixed, Format, TextValue, Value};
use widget_time_chart::{TimeChartBuilder, TimeChartModel, Who};

use crate::equipment_losses_months::{EQUIPMENT_LOSSES_MONTHS, LEDGER as EQUIPMENT_LEDGER, STACK as EQUIPMENT_STACK_PARAM};
use crate::losses_month_totals::{AMOUNT, LOSSES_MONTH_TOTALS, MONTH, NAME, PART, SLOT, STACK};
use crate::losses_months::{ABSENT, LOSSES_MONTHS};

pub const PROMPT: &str = "Choose a country to see its army losses.";
const NO_HOLDERS: &str = "world.holders is not read beside this chart, so the chosen country's slot is not known.";
const NOT_SERIES: &str = "This chart reads a series window, and its source answered another kind";
const OTHER_KEY: &str = "other";
const MISSING: &str = "Data missing";
pub const PARTS_SHOWN: usize = 8;

pub const MANPOWER_STACK: OptionSpec = OptionSpec {
    name: STACK.name,
    label: "Stack",
    kind: OptionKind::Choice { choices: &[("source", "By Source (Ground, Air, Navy)"), ("army-group", "By Army Group (Current)")], default: "source" },
};

pub const DETAIL: &str = "army:losses-month";

pub const TIME_AXIS: OptionSpec = OptionSpec {
    name: "time",
    label: "Time Axis",
    kind: OptionKind::Choice { choices: &[("fold", "Fold Unrecorded Months"), ("true", "True Time")], default: "fold" },
};

pub struct MonthTable<'a> {
    pub table: &'a Descriptor,
    pub measure: &'a str,
    pub nothing: &'a str,
    pub fixed: Option<&'a [&'a str]>,
    pub format: Format,
    pub decimals: u8,
    pub wrap: bool,
}

const MANPOWER: MonthTable<'static> = MonthTable { table: &LOSSES_MONTH_TOTALS, measure: "Manpower Lost", nothing: "No manpower lost at this date.", fixed: Some(&["ground", "air", "navy"]), format: Format::Integer, decimals: 0, wrap: true };

fn read_of(slice: &Slice) -> Result<&ChartRead, String> {
    match &slice.window.base {
        Base::Series(read) => Ok(read),
        Base::History { .. } | Base::Log(_) => Err(NOT_SERIES.to_owned()),
    }
}

fn slot_at(options: &Options, beside: &Beside<'_>, hour: i32) -> Result<Option<u64>, String> {
    let Some(tag) = options.country(COUNTRY.name) else { return Err(PROMPT.to_owned()) };
    match beside.of(&dataset::holders::HOLDERS) {
        None => return Err(NO_HOLDERS.to_owned()),
        Some(Side::Without(why)) => return Err(why.to_string()),
        Some(Side::Read(state)) => {
            if let Some(why) = &state.missing {
                return Err(why.to_string());
            }
        }
    }
    let labels = Labels::of(beside);
    let tenancy = labels.tenancy().ok_or(NO_HOLDERS)?;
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

fn parts_of(spec: &MonthTable<'_>, state: &dataset::State, slot: u64, last: i32) -> (Vec<Part>, Vec<i32>, bool) {
    let t = &state.table;
    let col = |key: &str| t.column(key);
    let (Some(slot_col), Some(month_col), Some(part_col), Some(name_col), Some(amount_col)) = (col(SLOT.key), col(MONTH.key), col(PART.key), col(NAME.key), col(AMOUNT.key)) else {
        return (Vec::new(), Vec::new(), false);
    };
    let mut parts: BTreeMap<String, Part> = BTreeMap::new();
    let mut months: Vec<i32> = Vec::new();
    let mut unread: BTreeMap<i32, Value> = BTreeMap::new();
    for row in 0..t.len() {
        if whole(t.cell(row, slot_col)).and_then(|s| u64::try_from(s).ok()) != Some(slot) {
            continue;
        }
        let Some(month) = whole(t.cell(row, month_col)).and_then(|m| i32::try_from(m).ok()).filter(|&m| m <= last) else { continue };
        let amount = t.cell(row, amount_col).value().cloned().unwrap_or_else(|| Value::NotRecorded(dataset::rows::reason(ABSENT)));
        months.push(month);
        let Some(key) = t.cell(row, part_col).text().and_then(TextValue::text).map(|k| k.as_str().to_owned()) else {
            if amount.exact().is_none() {
                unread.insert(month, amount);
            }
            continue;
        };
        let name = t.cell(row, name_col).text().cloned().unwrap_or_else(|| TextValue::from_option(Some(key.as_str()), dataset::rows::reason(ABSENT)));
        parts.entry(key.clone()).or_insert_with(|| Part { key, name, months: BTreeMap::new() }).months.insert(month, amount);
    }
    months.sort_unstable();
    months.dedup();
    let zero = Value::known(Fixed::ZERO);
    let mut ordered: Vec<Part> = match spec.fixed {
        Some(keys) => keys.iter().filter_map(|key| parts.remove(*key)).collect(),
        None => {
            let total = |p: &Part| p.months.values().filter_map(Value::exact).map(|f| scaled(f, spec.decimals).saturating_abs()).fold(0i128, i128::saturating_add);
            let mut all: Vec<Part> = parts.into_values().collect();
            all.sort_by(|a, b| total(b).cmp(&total(a)).then_with(|| a.key.cmp(&b.key)));
            all
        }
    };
    if spec.fixed.is_none() && ordered.len() > PARTS_SHOWN {
        let folded = ordered.split_off(PARTS_SHOWN - 1);
        let mut other = Part { key: OTHER_KEY.to_owned(), name: TextValue::from_option(Some(format!("Other ({})", folded.len()).as_str()), dataset::rows::reason(ABSENT)), months: BTreeMap::new() };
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
    (ordered, months, !unread.is_empty())
}

pub fn month_bars(spec: &MonthTable<'_>, options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    let read = read_of(slice)?;
    let origin = series::origin(read);
    let hour = hour.min(slice.through).max(origin);
    let first = slice.window.first.max(origin);
    let slot = slot_at(options, beside, hour)?;
    let state = match beside.of(spec.table) {
        Some(Side::Read(state)) => state,
        Some(Side::Without(why)) => return Err(why.to_string()),
        None => return Err(format!("{} is not read beside this chart.", spec.table.name)),
    };
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let bands = slice.window.gains(None, hour, |g| series::gaps(read, first, g));
    let mut b = TimeChartBuilder::stacked(origin, hour, spec.measure, spec.format.clone());
    b.months(options.choice(TIME_AXIS.name) != "true");
    if first > origin {
        b.first(first);
    }
    for (a, z, kind, why) in &bands {
        b.gap(*a, *z, *kind, why);
    }
    let Some(slot) = slot else {
        b.empty(ABSENT);
        return b.build().map_err(|e| e.to_string());
    };
    let (parts, months, unread) = parts_of(spec, state, slot, month_index(hour));
    let months: Vec<i32> = months.into_iter().filter(|&m| month_last_hour(m) >= first).collect();
    b.empty(if parts.is_empty() && unread { MISSING } else { spec.nothing });
    if months.is_empty() {
        return b.build().map_err(|e| e.to_string());
    }
    let keys: Vec<u64> = (0..parts.len() as u64).collect();
    for (part, (paint, stroke)) in parts.iter().zip(series::strokes(&keys)) {
        let readings: Vec<(i32, Value)> = months.iter().filter_map(|m| Some((month_last_hour(*m).min(hour), part.months.get(m)?.clone()))).collect();
        b.line(&part.key, Who::new(part.name.clone(), paint).stroke(stroke)).readings(readings);
    }
    b.build().map_err(|e| e.to_string())
}

const BY_GROUP: MonthTable<'static> = MonthTable { fixed: None, ..MANPOWER };

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    let spec = if options.choice(MANPOWER_STACK.name) == "army-group" { &BY_GROUP } else { &MANPOWER };
    let chart = month_bars(spec, options, slice, beside, hour)?;
    match options.country(COUNTRY.name) {
        Some(tag) => widget_time_chart::linked(chart, DETAIL, Some(tag)).map_err(|refusal| refusal.to_string()),
        None => Ok(chart),
    }
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, _: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    *model = project(options, slice, beside, hour)?;
    Ok(())
}

pub static DEFAULT: View = View {
    kind: "army-losses-by-month",
    view: "default",
    title: "Army Losses by Month",
    group: "Army",
    label: "Manpower",
    family: Family::TimeChart,
    reads: &[Read { dataset: &LOSSES_MONTHS, params: &[] }, HOLDERS, Read { dataset: &LOSSES_MONTH_TOTALS, params: &[(STACK.name, Param::Option(MANPOWER_STACK.name))] }],
    options: &[COUNTRY, MANPOWER_STACK, TIME_AXIS],
    choose: Some(Choose { option: COUNTRY.name, prompt: PROMPT }),
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};

pub const LEDGER: OptionSpec = OptionSpec {
    name: EQUIPMENT_LEDGER.name,
    label: "Ledger",
    kind: OptionKind::Choice {
        choices: &[("combat", "Lost in Combat"), ("attrition", "Lost to Attrition"), ("recovered", "Recovered"), ("enemy", "Enemy Losses Dealt")],
        default: "combat",
    },
};

pub const EQUIPMENT_STACK: OptionSpec = OptionSpec {
    name: EQUIPMENT_STACK_PARAM.name,
    label: "Stack",
    kind: OptionKind::Choice { choices: &[("type", "By Equipment Type"), ("army-group", "By Army Group (Current)")], default: "type" },
};

const fn equipment(measure: &'static str, nothing: &'static str) -> MonthTable<'static> {
    MonthTable { table: &EQUIPMENT_LOSSES_MONTHS, measure, nothing, fixed: None, format: Format::Decimal1, decimals: 5, wrap: false }
}

static LEDGERS: [(&str, MonthTable<'static>); 4] = [
    ("combat", equipment("Lost in combat", "Nothing lost in combat at this date.")),
    ("attrition", equipment("Lost to attrition", "Nothing lost to attrition at this date.")),
    ("recovered", equipment("Recovered", "Nothing recovered at this date.")),
    ("enemy", equipment("Enemy losses dealt", "No enemy losses dealt at this date.")),
];

fn project_equipment(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    let chosen = options.choice(LEDGER.name);
    let spec = LEDGERS.iter().find(|(ledger, _)| *ledger == chosen).map_or(&LEDGERS[0].1, |(_, spec)| spec);
    month_bars(spec, options, slice, beside, hour)
}

fn step_equipment(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, _: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    *model = project_equipment(options, slice, beside, hour)?;
    Ok(())
}

pub static EQUIPMENT: View = View {
    kind: "army-losses-by-month",
    view: "equipment",
    title: "Army Losses by Month",
    group: "Army",
    label: "Equipment",
    family: Family::TimeChart,
    reads: &[
        Read { dataset: &LOSSES_MONTHS, params: &[] },
        HOLDERS,
        Read { dataset: &EQUIPMENT_LOSSES_MONTHS, params: &[(EQUIPMENT_LEDGER.name, Param::Option(LEDGER.name)), (EQUIPMENT_STACK_PARAM.name, Param::Option(EQUIPMENT_STACK.name))] },
    ],
    options: &[COUNTRY, LEDGER, EQUIPMENT_STACK, TIME_AXIS],
    choose: Some(Choose { option: COUNTRY.name, prompt: PROMPT }),
    program: Program::TimeChart(Stepping { project: project_equipment, step: step_equipment, trailing: |_| None }),
};
