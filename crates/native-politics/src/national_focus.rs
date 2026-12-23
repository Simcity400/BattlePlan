use dataset::State;
use dataset::rows::{holders, reason};
use game_model::focus::{current_day, format_days_fixed5, progress_figures_fixed5};
use views::common::COUNTRY;
use views::series::LABELS;
use views::{Beside, Choose, Family, OptionSpec, Options, Population, Program, Read, Side, View};
use widget_models::card::{ArtShape, CardBuilder, CardModel, ItemLook, StateMark};
use widget_data::date::{HOURS_PER_DAY, format_day};
use widget_data::model::{Cell, Valid};
use widget_data::{Fixed, Format, NumberFormat, Percent, TextValue, Value};

use crate::focus::{ART_AT, COMPLETED, COMPLETED_AT, CONTINUOUS, DURATION_AT, FOCUS, GAIN_AT, LISTED_AT, NAME_AT, NO_ROW, PAUSED_AT, PROGRESS_AT, ROLE_AT};

pub const CHOOSE: &str = "Choose a country to see its national focus.";
pub const NONE: &str = "No National Focus";
pub const NO_DURATION: &str = game_model::focus::NO_DURATION;
pub const NO_GAIN: &str = game_model::focus::NO_GAIN;
const NOT_A_ROW: &str = "Not recorded at this hour";
pub(crate) const COMPLETED_SECTION: &str = "completed";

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

fn saved_days(progress: i64, limit: Option<i64>) -> String {
    match limit {
        Some(0) => "0 days".to_owned(),
        Some(max) => format!("{} / {} days", format_days_fixed5(progress.min(max)), format_days_fixed5(max)),
        None => {
            let days = format_days_fixed5(progress);
            if days == "1" { "1 day".to_owned() } else { format!("{days} days") }
        }
    }
}

fn card(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<CardModel>, views::Blocked> {
    let tag = options.country(COUNTRY.name).ok_or_else(views::common::choose_country)?;
    views::recorded(state)?;
    if let Some(Side::Read(labels)) = beside.of(LABELS.dataset)
        && labels.missing.is_none()
        && holders(&labels.table, tag).next().is_none()
    {
        return Err(views::common::country_absent());
    }
    let table = &state.table;
    let rows: Vec<(&str, &[Cell])> = holders(table, tag).filter_map(|key| table.position(key)).map(|at| (table.rows()[at].key.as_str(), table.rows()[at].cells.as_slice())).collect();
    let mut builder = CardBuilder::new(hour, "Done", Format::Number(NumberFormat::new(0).percent(Percent::Fraction)));
    builder.art_shape(ArtShape::Icon);
    let Some(&(current_key, current)) = rows.iter().find(|(key, _)| key.ends_with("/current")) else {
        builder.list("none", None, Vec::new(), TextValue::NotRecorded(reason(NO_ROW)));
        return builder.build().map_err(views::not_built);
    };
    let name = text(&current[NAME_AT]);
    let idle = matches!(name, TextValue::NotApplicable(_));
    let title = if idle { widget_models::card::named(NONE) } else { name };
    let placeholder = dataset::art::sprite(dataset::art::GOAL_UNKNOWN, "National Focus");
    builder.lead_placeholder(placeholder.clone());
    let art = current[ART_AT].art().cloned().unwrap_or(placeholder);
    let mut item = builder.item(current_key, title).look(ItemLook::Lead).art(art);
    let paused = whole(&current[PAUSED_AT]);
    if whole(&current[ROLE_AT]) == Some(CONTINUOUS) {
        match paused {
            Some(0) => item.state(StateMark::Running, widget_models::card::named("Continuous Focus")),
            Some(_) => item.state(StateMark::Waiting, widget_models::card::named("Paused")),
            None => item,
        };
    } else {
        let progress = fixed5_raw(&current[PROGRESS_AT]);
        let target = fixed5_raw(&current[DURATION_AT]);
        let gain = fixed5_raw(&current[GAIN_AT]);
        let paused = paused.is_some_and(|p| p != 0);
        let figures = progress_figures_fixed5(progress.map(|raw| (raw, gain)), target, paused);
        let missing_progress = || value(&current[PROGRESS_AT]).reason().cloned().unwrap_or_else(|| reason(NO_GAIN));
        if idle {
            item = item.sub(match progress {
                Some(days) => widget_models::card::named(&saved_days(days, target)),
                None => TextValue::NotRecorded(missing_progress()),
            });
        } else if let (Some(elapsed), Some(duration)) = (figures.elapsed_days, target) {
            let day = current_day(elapsed, duration);
            let of = format_days_fixed5(duration);
            let sub = if paused {
                format!("Day {day} Of {of} · Paused")
            } else if let Some(days_left) = figures.days_left
                && let Ok(due_hour) = i32::try_from(i64::from(hour) + i64::from(days_left) * i64::from(HOURS_PER_DAY))
            {
                format!("Day {day} Of {of} · Due {}", format_day(due_hour))
            } else {
                format!("Day {day} Of {of}")
            };
            item = item.sub(widget_models::card::named(&sub));
        } else if let Some(days) = whole(&current[PROGRESS_AT]) {
            item = item.sub(widget_models::card::named(&format!("Day {}", days.saturating_add(1))));
        }
        let meter = match figures.permyriad {
            Some(permyriad) => Value::known(Fixed::new(i128::from(permyriad), 4).unwrap_or(Fixed::ZERO)),
            None if progress.is_none() => Value::NotRecorded(missing_progress()),
            None if idle && target == Some(0) => Value::Zero,
            None => Value::NotRecorded(value(&current[DURATION_AT]).reason().cloned().unwrap_or_else(|| reason(NO_DURATION))),
        };
        item.meter(meter, Value::known(Fixed::integer(1)));
    }
    if let Some(why) = value(&current[LISTED_AT]).reason().filter(|_| value(&current[LISTED_AT]).exact().is_none()) {
        builder.section(COMPLETED_SECTION, widget_models::card::named("Completed"));
        builder.list("completed-unread", None, Vec::new(), TextValue::NotRecorded(why.clone()));
        return builder.build().map_err(views::not_built);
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
    if !done.is_empty() {
        builder.section(COMPLETED_SECTION, widget_models::card::named("Completed")).tally(widget_models::card::named(&done.len().to_string()));
    }
    for (at, _, key, row) in &done {
        let mut item = builder.item(key, text(&row[NAME_AT]));
        if let Cell::Art(art) = &row[ART_AT] {
            item = item.art(art.clone());
        }
        match at.and_then(|hour| i32::try_from(hour).ok()) {
            Some(hour) => item.date(hour),
            None => item.date_not_recorded(value(&row[COMPLETED_AT]).reason().cloned().unwrap_or_else(|| reason(NOT_A_ROW))),
        };
    }
    builder.build().map_err(views::not_built)
}

pub static DEFAULT: View = View {
    kind: "national-focus",
    view: "default",
    title: "National Focus",
    label: "Cards",
    family: Family::Card,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: "country", prompt: CHOOSE }),
    program: Program::Card(card),
};
