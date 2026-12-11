use std::sync::Arc;

use views::common::COUNTRY;
use views::series::{self, Axis, HOLDERS, Lines, Look, MarkerSet, Names, PART_OPTIONS, Parts};
use views::{Beside, Choose, Family, Gain, Options, Program, Read, Side, Slice, Stepping, View};
use widget_data::model::{Cell, Paint, RowKey, Valid};
use widget_data::{ColourRole, Fixed, Format, NumberFormat, TextValue};
use widget_models::time_chart::{Answer, RangeBand, Threshold, TimeChartDelta, TimeChartModel};

use crate::power_balance::{ABSENT, LEFT, MAX, MIN, POWER_BALANCE, RANGES, RIGHT, parse_ranges};

const DEFAULT_MIN_RAW: i64 = -100_000;
const DEFAULT_MAX_RAW: i64 = 100_000;
const DECIMALS: u8 = 5;

const PARTS: Parts = Parts::lines(Names::Labels(&POWER_BALANCE));

const READS: &[Read] = &[
    Read { dataset: &POWER_BALANCE, params: &[] },
    HOLDERS,
    Read { dataset: &POWER_BALANCE, params: &[] },
];

fn look() -> Look {
    Look {
        measure: "Balance Of Power",
        format: Format::Number(NumberFormat::new(2).signed()),
        decimals: DECIMALS,
        step: true,
        absent: ABSENT,
    }
}

fn part_of_line(key: &str) -> Option<u32> {
    let rest = key.strip_prefix("part")?;
    let digits = rest.split_once('@').map_or(rest, |(head, _)| head);
    digits.parse().ok()
}

fn fixed_to_raw(fixed: Fixed) -> Option<i64> {
    let scaled = if fixed.scale() <= DECIMALS {
        fixed.units().checked_mul(10_i128.pow(u32::from(DECIMALS - fixed.scale())))?
    } else {
        fixed.units() / 10_i128.pow(u32::from(fixed.scale() - DECIMALS))
    };
    i64::try_from(scaled).ok()
}

fn head_raw(model: &TimeChartModel, line: &RowKey, hour: i32) -> Option<i64> {
    let value = match model.answer(line, hour)? {
        Answer::At { value, .. } | Answer::Listed { value, .. } => value,
        _ => return None,
    };
    fixed_to_raw(value.measured()?)
}

fn active_range(ranges: &[(i64, i64, String)], raw: i64) -> Option<&str> {
    ranges
        .iter()
        .find(|(min, max, _)| *min <= raw && raw <= *max)
        .map(|(_, _, name)| name.as_str())
}

fn ranges_missing(model: &TimeChartModel, beside: &Beside<'_>, first: i32, hour: i32) -> MarkerSet {
    match beside.of(&POWER_BALANCE) {
        Some(Side::Without(why)) => series::without_marker_gap(first, hour, why),
        Some(Side::Read(labels)) => {
            let Some((_, part)) = model.looks.rows().iter().find_map(|row| Some((row.key.clone(), part_of_line(row.key.as_str())?))) else {
                return MarkerSet::default();
            };
            let Some(row) = labels.table.position(&RowKey::new(format!("#{part}"))) else {
                return MarkerSet::default();
            };
            let Some(col) = labels.table.column(RANGES.key) else {
                return MarkerSet::default();
            };
            match labels.table.cell(row, col) {
                Cell::Text(TextValue::NotRecorded(why)) => series::without_marker_gap(first, hour, &Arc::from(why.as_str())),
                _ => MarkerSet::default(),
            }
        }
        None => MarkerSet::default(),
    }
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
        labels.table.cell(row, col).value().and_then(widget_data::Value::measured)
    };
    let mut spec = model.spec().clone();
    let min_fixed = bound(MIN.key).or_else(|| Fixed::from_i64(DEFAULT_MIN_RAW, DECIMALS).ok());
    let max_fixed = bound(MAX.key).or_else(|| Fixed::from_i64(DEFAULT_MAX_RAW, DECIMALS).ok());
    if let Some(min) = min_fixed {
        spec.axis.min = Some(min);
    }
    if let Some(max) = max_fixed {
        spec.axis.max = Some(max);
    }
    let min_raw = min_fixed.and_then(fixed_to_raw).unwrap_or(DEFAULT_MIN_RAW);
    let max_raw = max_fixed.and_then(fixed_to_raw).unwrap_or(DEFAULT_MAX_RAW);
    let left_name = text(LEFT.key);
    let right_name = text(RIGHT.key);
    let sides = match (left_name, right_name) {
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
    spec.bands = ranges
        .iter()
        .filter_map(|(lo, hi, name)| {
            let min = Fixed::from_i64(*lo, DECIMALS).ok()?;
            let max = Fixed::from_i64(*hi, DECIMALS).ok()?;
            let paint = match game_model::chart_markers::bop_range_side(*lo, *hi) {
                -1 => Some(Paint::Role(ColourRole::AccentInk)),
                1 => Some(Paint::Role(ColourRole::Warning)),
                _ => None,
            };
            let label = (!name.is_empty()).then(|| Arc::from(name.as_str()));
            Some(RangeBand { min, max, label, paint })
        })
        .collect();
    let bounds: Vec<(i64, i64)> = ranges.iter().map(|&(lo, hi, _)| (lo, hi)).collect();
    let mut thresholds: Vec<Threshold> = game_model::chart_markers::bop_interior_thresholds(&bounds, min_raw, max_raw)
        .into_iter()
        .filter_map(|v| {
            let value = Fixed::from_i64(v, DECIMALS).ok()?;
            let paint = (v == 0).then_some(Paint::Role(ColourRole::Axis));
            Some(Threshold { value, label: None, paint })
        })
        .collect();
    if let (Some(label), Some(value)) = (left_name, min_fixed) {
        thresholds.push(Threshold { value, label: Some(Arc::from(label)), paint: Some(Paint::Role(ColourRole::AccentInk)) });
    }
    if let (Some(label), Some(value)) = (right_name, max_fixed) {
        thresholds.push(Threshold { value, label: Some(Arc::from(label)), paint: Some(Paint::Role(ColourRole::Warning)) });
    }
    spec.thresholds = thresholds;
    if spec != *model.spec() {
        model.apply(&TimeChartDelta { spec: Some(spec), ..TimeChartDelta::default() }).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    let lines = Lines::parts(options, beside, &PARTS);
    let axis = Axis::Fixed { min: DEFAULT_MIN_RAW, max: DEFAULT_MAX_RAW };
    let mut model = series::chart_with(&look(), axis, &lines, slice, hour)?;
    let missing = ranges_missing(&model, beside, slice.window.first, hour);
    if !missing.gaps.is_empty() {
        model = series::chart_with_marked(&look(), axis, &lines, slice, hour, &missing)?;
    }
    decorate(&mut model, beside, hour).map_err(views::not_recorded)?;
    Ok(model)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    series::step(&look(), &Lines::parts(options, beside, &PARTS), slice, model, gains, hour)?;
    decorate(model, beside, hour).map_err(views::not_recorded)
}

pub static DEFAULT: View = View {
    kind: "balance-of-power",
    view: "default",
    title: "Balance Of Power",
    group: "Politics",
    label: "Lines",
    family: Family::TimeChart,
    reads: READS,
    options: PART_OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: "Choose a country to see its balance of power." }),
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};
