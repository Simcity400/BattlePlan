use dataset::State;
use dataset::rows::{holders, reason};
use game_model::focus::{current_day, format_days_fixed5, progress_figures_fixed5};
use views::common::COUNTRY;
use views::series::LABELS;
use views::{Beside, Choose, Family, OptionSpec, Options, Population, Program, Read, Side, View};
use widget_card::{CardBuilder, CardModel, StateMark};
use widget_core::date::format_day;
use widget_core::model::{Cell, Valid};
use widget_core::{Fixed, Format, NumberFormat, Percent, TextValue, Value};

use crate::focus::{ART_AT, COMPLETED, COMPLETED_AT, CONTINUOUS, DURATION_AT, FOCUS, GAIN_AT, LISTED_AT, NAME_AT, NO_ROW, PAUSED_AT, PROGRESS_AT, ROLE_AT};

pub const CHOOSE: &str = "Choose a country to see its national focus.";
pub const NONE: &str = "No national focus at this date.";
pub const NO_DURATION: &str = game_model::focus::NO_DURATION;
pub const NO_GAIN: &str = game_model::focus::NO_GAIN;
const NOT_A_ROW: &str = "The dataset holds no reading here";

const OPTIONS: &[OptionSpec] = &[COUNTRY];
const READS: &[Read] = &[Read { dataset: &FOCUS, params: &[] }, LABELS];

fn text(cell: &Cell) -> TextValue {
    match cell {
        Cell::Text(text) => text.clone(),
        _ => TextValue::NotRecorded(reason(NOT_A_ROW)),
    }
}

fn value(cell: &Cell) -> Value {
    match cell {
        Cell::Value(value) => value.clone(),
        _ => Value::NotRecorded(reason(NOT_A_ROW)),
    }
}

fn whole(cell: &Cell) -> Option<i64> {
    value(cell).exact().and_then(|fixed| i64::try_from(fixed.trunc()).ok())
}

fn fixed5_raw(cell: &Cell) -> Option<i64> {
    let fixed = value(cell).exact()?;
    if fixed.scale() > 5 {
        return None;
    }
    let scale = 10_i128.pow(u32::from(5 - fixed.scale()));
    i64::try_from(fixed.units().checked_mul(scale)?).ok()
}

fn card(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<CardModel>, String> {
    let tag = options.country(COUNTRY.name).ok_or_else(|| CHOOSE.to_owned())?;
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    if let Some(Side::Read(labels)) = beside.of(LABELS.dataset)
        && labels.missing.is_none()
        && holders(&labels.table, tag).next().is_none()
    {
        return Err(format!("No country holds {tag} at this hour."));
    }
    let table = &state.table;
    let rows: Vec<(&str, &[Cell])> = holders(table, tag).filter_map(|key| table.position(key)).map(|at| (table.rows()[at].key.as_str(), table.rows()[at].cells.as_slice())).collect();
    let mut builder = CardBuilder::new(hour, "Done", Format::Number(NumberFormat::new(0).percent(Percent::Fraction)));
    let Some(&(current_key, current)) = rows.iter().find(|(key, _)| key.ends_with("/current")) else {
        builder.list("none", None, Vec::new(), TextValue::NotRecorded(reason(NO_ROW)));
        return builder.build().map_err(|refusal| refusal.to_string());
    };
    let name = text(&current[NAME_AT]);
    let paused = whole(&current[PAUSED_AT]);
    if !matches!(name, TextValue::NotApplicable(_)) {
        let mut item = builder.item(current_key, name);
        if let Cell::Art(art) = &current[ART_AT] {
            item = item.art(art.clone());
        }
        if whole(&current[ROLE_AT]) == Some(CONTINUOUS) {
            match paused {
                Some(0) => item.state(StateMark::Running, widget_card::named("Continuous focus")),
                Some(_) => item.state(StateMark::Waiting, widget_card::named("Paused")),
                None => item,
            };
        } else {
            let progress_raw = fixed5_raw(&current[PROGRESS_AT]);
            let duration_raw = fixed5_raw(&current[DURATION_AT]);
            let gain_raw = fixed5_raw(&current[GAIN_AT]);
            let paused_bool = paused.is_some_and(|p| p != 0);
            if let (Some(progress_raw), Some(duration_raw)) = (progress_raw, duration_raw) {
                let figures = progress_figures_fixed5(Some((progress_raw, gain_raw)), Some(duration_raw), paused_bool);
                let elapsed = figures.elapsed_days.unwrap_or(0);
                let day = current_day(elapsed, duration_raw);
                let of = format_days_fixed5(duration_raw);
                let sub = if !paused_bool
                    && let Some(days_left) = figures.days_left
                    && let Ok(due_hour) = i32::try_from(i64::from(hour).saturating_add(i64::from(days_left).saturating_mul(24)))
                {
                    format!("Day {day} of {of} · due {}", format_day(due_hour))
                } else {
                    format!("Day {day} of {of}")
                };
                let meter_value = match figures.permyriad {
                    Some(permyriad) => Value::known(Fixed::new(i128::from(permyriad), 4).unwrap_or(Fixed::ZERO)),
                    None => Value::NotRecorded(value(&current[DURATION_AT]).reason().cloned().unwrap_or_else(|| reason(NO_DURATION))),
                };
                item = item.sub(widget_card::named(&sub)).meter(meter_value, Value::known(Fixed::integer(1)));
                item = match paused {
                    Some(0) => match figures.days_left {
                        Some(days_left) => {
                            let label = if days_left == 1 { "Day left" } else { "Days left" };
                            item.figure(label, widget_card::named(&days_left.to_string()))
                        }
                        None => {
                            let why = value(&current[GAIN_AT]).reason().cloned().unwrap_or_else(|| reason(figures.missing.unwrap_or(NO_GAIN)));
                            item.figure("Days left", TextValue::NotRecorded(why))
                        }
                    },
                    Some(_) => item.figure("Days left", TextValue::NotApplicable(reason("The focus is paused"))),
                    None => item,
                };
            } else {
                let why_missing = if progress_raw.is_none() {
                    value(&current[PROGRESS_AT]).reason().cloned().unwrap_or_else(|| reason(NO_GAIN))
                } else {
                    value(&current[DURATION_AT]).reason().cloned().unwrap_or_else(|| reason(NO_DURATION))
                };
                if let Some(days) = value(&current[PROGRESS_AT]).exact().and_then(|days| i64::try_from(days.trunc()).ok()) {
                    item = item.sub(widget_card::named(&format!("Day {}", days.saturating_add(1))));
                }
                item = item.meter(Value::NotRecorded(why_missing.clone()), Value::known(Fixed::integer(1)));
                item = match paused {
                    Some(0) => item.figure("Days left", TextValue::NotRecorded(why_missing)),
                    Some(_) => item.figure("Days left", TextValue::NotApplicable(reason("The focus is paused"))),
                    None => item,
                };
            }
            match paused {
                Some(0) => item.state(StateMark::Running, widget_card::named("In progress")),
                Some(_) => item.state(StateMark::Waiting, widget_card::named("Paused")),
                None => item,
            };
        }
    }
    if let Some(why) = value(&current[LISTED_AT]).reason().filter(|_| value(&current[LISTED_AT]).exact().is_none()) {
        builder.list("completed", Some(widget_card::named("Completed")), Vec::new(), TextValue::NotRecorded(why.clone()));
        return builder.build().map_err(|refusal| refusal.to_string());
    }
    let mut done: Vec<(Option<i64>, usize, &str, &[Cell])> = rows
        .iter()
        .filter(|(_, row)| whole(&row[ROLE_AT]) == Some(COMPLETED))
        .enumerate()
        .map(|(n, &(key, row))| (whole(&row[COMPLETED_AT]), n, key, row))
        .collect();
    done.sort_by(|a, b| match (a.0, b.0) {
        (Some(x), Some(y)) => y.cmp(&x).then(b.1.cmp(&a.1)),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => b.1.cmp(&a.1),
    });
    let undated = done.iter().filter(|(at, ..)| at.is_none()).count();
    let mut sectioned = false;
    for (at, _, key, row) in &done {
        if at.is_none() && !sectioned {
            builder.section("undated", widget_card::named(widget_core::missing::DASH)).tally(widget_card::named(&undated.to_string()));
            sectioned = true;
        }
        let mut item = builder.item(key, text(&row[NAME_AT]));
        if let Cell::Art(art) = &row[ART_AT] {
            item = item.art(art.clone());
        }
        match at.and_then(|hour| i32::try_from(hour).ok()) {
            Some(hour) => item.date(hour),
            None => item.date_not_recorded(value(&row[COMPLETED_AT]).reason().cloned().unwrap_or_else(|| reason(NOT_A_ROW))),
        };
    }
    if done.is_empty() && matches!(text(&current[NAME_AT]), TextValue::NotApplicable(_)) {
        builder.list("none", None, Vec::new(), widget_card::named(NONE));
    }
    builder.build().map_err(|refusal| refusal.to_string())
}

pub static DEFAULT: View = View {
    kind: "national-focus",
    view: "default",
    title: "National focus",
    group: "Politics",
    label: "Cards",
    family: Family::Card,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: "country", prompt: CHOOSE }),
    program: Program::Card(card),
};
