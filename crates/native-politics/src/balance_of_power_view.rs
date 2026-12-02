use std::sync::Arc;

use views::common::COUNTRY;
use views::series::{self, HOLDERS, Lines, Look, Names, PART_OPTIONS, Parts};
use views::{Beside, Choose, Family, Gain, Options, Program, Read, Side, Slice, Stepping, View};
use widget_core::model::{Cell, RowKey, Valid};
use widget_core::{Format, NumberFormat};
use widget_time_chart::{Answer, TimeChartDelta, TimeChartModel};

use crate::power_balance::{ABSENT, LEFT, MAX, MIN, POWER_BALANCE, RANGES, RIGHT, parse_ranges};

const PARTS: Parts = Parts::lines(Names::Labels(&POWER_BALANCE));

const READS: &[Read] = &[
    Read { dataset: &POWER_BALANCE, params: &[] },
    HOLDERS,
    Read { dataset: &POWER_BALANCE, params: &[] },
];

fn look() -> Look {
    Look {
        measure: "Balance of power",
        format: Format::Number(NumberFormat::new(2).signed()),
        decimals: 5,
        step: true,
        absent: ABSENT,
    }
}

fn part_of_line(key: &str) -> Option<u32> {
    let rest = key.strip_prefix("part")?;
    let digits = rest.split_once('@').map_or(rest, |(head, _)| head);
    digits.parse().ok()
}

fn head_raw(model: &TimeChartModel, line: &RowKey, hour: i32) -> Option<i64> {
    let value = match model.answer(line, hour)? {
        Answer::At { value, .. } | Answer::Listed { value, .. } => value,
        _ => return None,
    };
    let fixed = value.measured()?;
    let scaled = if fixed.scale() <= 5 {
        fixed.units().checked_mul(10_i128.pow(u32::from(5 - fixed.scale())))?
    } else {
        fixed.units() / 10_i128.pow(u32::from(fixed.scale() - 5))
    };
    i64::try_from(scaled).ok()
}

fn active_range(ranges: &[(i64, i64, String)], raw: i64) -> Option<&str> {
    ranges
        .iter()
        .find(|(min, max, _)| *min <= raw && raw <= *max)
        .map(|(_, _, name)| name.as_str())
}

fn decorate(model: &mut Valid<TimeChartModel>, beside: &Beside<'_>, hour: i32) -> Result<(), String> {
    let Some(Side::Read(labels)) = beside.of(&POWER_BALANCE) else { return Ok(()) };
    let Some((line_key, part)) = model.looks.rows().iter().find_map(|row| Some((row.key.clone(), part_of_line(row.key.as_str())?))) else {
        return Ok(());
    };
    let Some(row) = labels.table.position(&RowKey::new(format!("#{part}"))) else { return Ok(()) };
    let text = |col_key: &str| {
        let col = labels.table.column(col_key)?;
        match labels.table.cell(row, col) {
            Cell::Text(tv) => tv.text().map(|t| t.as_str()),
            _ => None,
        }
    };
    let bound = |col_key: &str| {
        let col = labels.table.column(col_key)?;
        labels.table.cell(row, col).value().and_then(widget_core::Value::measured)
    };
    let mut spec = model.spec().clone();
    if let Some(min) = bound(MIN.key) {
        spec.axis.min = Some(min);
    }
    if let Some(max) = bound(MAX.key) {
        spec.axis.max = Some(max);
    }
    let sides = match (text(LEFT.key), text(RIGHT.key)) {
        (Some(left), Some(right)) => Some(format!("{left} \u{2194} {right}")),
        _ => None,
    };
    let ranges = text(RANGES.key).map(parse_ranges).unwrap_or_default();
    let active = head_raw(model, &line_key, hour).and_then(|raw| active_range(&ranges, raw));
    spec.measure = match (sides, active) {
        (Some(sides), Some(range)) => Arc::from(format!("{sides} \u{b7} {range}")),
        (Some(sides), None) => Arc::from(sides),
        (None, Some(range)) => Arc::from(format!("Balance of power \u{b7} {range}")),
        (None, None) => Arc::from("Balance of power"),
    };
    if spec != *model.spec() {
        model.apply(&TimeChartDelta { spec: Some(spec), ..TimeChartDelta::default() }).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    let mut model = series::chart(&look(), &Lines::parts(options, beside, &PARTS), slice, hour)?;
    decorate(&mut model, beside, hour)?;
    Ok(model)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    series::step(&look(), &Lines::parts(options, beside, &PARTS), slice, model, gains, hour)?;
    decorate(model, beside, hour)
}

pub static DEFAULT: View = View {
    kind: "balance-of-power",
    view: "default",
    title: "Balance of power",
    group: "Politics",
    label: "Lines",
    family: Family::TimeChart,
    reads: READS,
    options: PART_OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: "Choose a country to see its balance of power." }),
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};
