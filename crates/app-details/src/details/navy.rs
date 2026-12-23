use native_naval::detail::management::{self as m, NAVAL_MANAGEMENT};
use widget_data::format::format_value;
use widget_data::model::Table;
use widget_data::tooltip::{TipRow, TipValue, Tooltip};
use widget_data::{Format, NumberFormat, TextValue, Value};

use super::drill::{SHOWN, country_name, int_at, label_text, slot_of, text_at, value_at};
use super::reader::{Source, labels_of};

pub const TITLE: &str = "Navy";
pub(crate) const REPAIR_RATE: &str = "navy: the exact naval repair rate is not recorded";
pub const NO_ROW: &str = "the country holds no fleet, task force, repair port or repair budget at this hour";

pub const ALLOCATION: &str = "Repair Allocation";
pub(crate) const USED_LABEL: &str = "Repair Dockyards Used";
pub(crate) const LIMIT_LABEL: &str = "Repair Dockyard Limit";
pub(crate) const FACTORIES_LABEL: &str = "Building Repair Factory Limit";
pub(crate) const FLEETS_LABEL: &str = "Fleets";
pub(crate) const TASK_FORCES_LABEL: &str = "Task Forces";
pub(crate) const PORTS_LABEL: &str = "Repair Ports";
pub(crate) const HOME_LABEL: &str = "Home Base";
pub(crate) const AUTOMATIC_LABEL: &str = "Automatic Home Base";
pub(crate) const SHIPS_LABEL: &str = "Current Strength";
pub const PRIORITY_LABEL: &str = "Repair Priority";
pub(crate) const SPLIT_LABEL: &str = "Split For Repair";
pub(crate) const REINFORCE_LABEL: &str = "Automatic Reinforcement";
pub(crate) const REFIT_LABEL: &str = "Refit Design";
pub(crate) const AFTER_LABEL: &str = "Refit Design After Repair";
pub(crate) const TEMPLATE_LABEL: &str = "AI Composition";
pub(crate) const TARGET_LABEL: &str = "Repair Target";
pub(crate) const REJOIN_LABEL: &str = "Rejoin After Repair";
pub(crate) const DETACHMENT_LABEL: &str = "Repair Detachment";
pub(crate) const INTENDED_LABEL: &str = "Intended";
pub(crate) const COUNTED_LABEL: &str = "Composition Count";
pub(crate) const PROGRESS_LABEL: &str = "refit progress";
pub(crate) const LINE_TARGET_LABEL: &str = "Last Recorded Target";
pub(crate) const COST_LABEL: &str = "Refit Cost";
pub(crate) const COST_READ_LABEL: &str = "Cost Read";
pub(crate) const DOCKYARDS_LABEL: &str = "Dockyard Allocation";
pub(crate) const PORT_PREFIX: &str = "Repair Port";
pub(crate) const ASSIGNED_LABEL: &str = "Assigned Dockyards";
pub(crate) const ETA_LABEL: &str = "Repair ETA";
pub const ON: &str = "On";
pub const OFF: &str = "Off";

fn heading(label: impl Into<String>) -> TipRow {
    TipRow::new(label, TipValue::Text(String::new())).strong()
}

fn indented(label: impl Into<String>, value: TipValue) -> TipRow {
    TipRow { indent: true, ..TipRow::new(label, value) }
}

fn read_hour(value: &Value) -> TipValue {
    match value.measured().and_then(|hour| i32::try_from(hour.trunc()).ok()) {
        Some(hour) => TipValue::Text(widget_data::date::format_date_time(hour)),
        None => shown(value, Format::Date, None),
    }
}

fn shown(value: &Value, format: Format, unit: Option<&str>) -> TipValue {
    format_value(value, &format, &SHOWN).map_or_else(|_| TipValue::NotRecorded, |formatted| TipValue::of(&formatted).unit(unit))
}

pub fn count(value: &Value) -> TipValue {
    shown(value, Format::Integer, None)
}

pub fn fixed(value: &Value, unit: &str) -> TipValue {
    shown(value, Format::Number(NumberFormat::new(2)), Some(unit))
}

pub fn switch(value: &Value) -> TipValue {
    match value {
        Value::Zero => TipValue::Text(OFF.to_owned()),
        Value::Known(known) if known.get().is_zero() => TipValue::Text(OFF.to_owned()),
        Value::Known(_) => TipValue::Text(ON.to_owned()),
        other => unread(other.reason()),
    }
}

pub fn text(value: Option<&TextValue>) -> TipValue {
    match value {
        Some(TextValue::Known(text) | TextValue::Partial { text, .. }) => TipValue::Text(text.as_str().to_owned()),
        Some(TextValue::NotRecorded(why) | TextValue::NotApplicable(why) | TextValue::Pending(why)) => unread(Some(why)),
        None => TipValue::NotRecorded,
    }
}

fn unread(why: Option<&widget_data::Reason>) -> TipValue {
    if let Some(why) = why {
        widget_data::missing::met_reason(why, None);
    }
    TipValue::NotRecorded
}

fn written(value: Option<&TextValue>) -> bool {
    value.is_some_and(|value| !matches!(value, TextValue::NotApplicable(_)))
}

fn hull(table: &Table, row: usize) -> TipValue {
    let figure = |key: &str| match shown(&value_at(table, row, key), Format::Number(NumberFormat::new(2)), None) {
        TipValue::Figure(figure) => Some(figure),
        _ => None,
    };
    match (figure(m::HULL), figure(m::MAXIMUM)) {
        (Some(hull), Some(maximum)) => TipValue::Figure(format!("{hull} / {maximum} HP")),
        (Some(hull), None) => TipValue::Figure(format!("{hull} HP")),
        (None, _) => TipValue::NotRecorded,
    }
}

fn collection(table: &Table, country: usize, key: &str, label: &str, rows: &mut Vec<TipRow>) -> bool {
    match value_at(table, country, key) {
        Value::Known(_) | Value::Zero => true,
        other => {
            if let Some(why) = other.reason() {
                crate::missing::met(label, why.as_str(), None);
            }
            rows.push(TipRow::new(label, TipValue::NotRecorded));
            false
        }
    }
}

fn name(table: &Table, row: usize) -> String {
    label_text(text_at(table, row, dataset::NAME.key).as_ref(), crate::missing::BLANK_VALUE)
}

pub fn read(source: &dyn Source, subject: &str, hour: i32) -> Result<Tooltip, String> {
    let ask: [&dataset::Descriptor; 2] = [&NAVAL_MANAGEMENT, &dataset::countries::COUNTRIES];
    let mut read = source.tables(&ask, hour).into_iter();
    let state = read.next().unwrap_or_else(|| Err(NO_ROW.to_owned()))?;
    if let Some(why_not) = &state.missing {
        return Err(why_not.to_string());
    }
    let countries = read.next().unwrap_or_else(|| Err(NO_ROW.to_owned()));
    let slot = slot_of(subject, countries.as_deref().ok()).ok_or_else(|| super::drill::BAD_SUBJECT.to_owned())?;
    let labels = labels_of(countries);
    let table = &state.table;
    let country = table.position(&m::country_key(slot)).ok_or_else(|| NO_ROW.to_owned())?;
    let mut rows = vec![
        heading(ALLOCATION),
        indented(USED_LABEL, count(&value_at(table, country, m::USED))),
        indented(LIMIT_LABEL, count(&value_at(table, country, m::LIMIT))),
        indented(FACTORIES_LABEL, count(&value_at(table, country, m::FACTORIES))),
    ];
    let prefix = m::prefix(slot);
    let owned: Vec<usize> = table.rows().iter().enumerate().filter(|(_, row)| row.key.as_str().starts_with(&prefix)).map(|(at, _)| at).collect();
    let of = |kind: i64| owned.iter().copied().filter(move |&at| int_at(table, at, m::KIND) == Some(kind));
    let under = |parent: usize, kind: i64| {
        let parent_key = format!("{}/", table.rows()[parent].key.as_str());
        of(kind).filter(move |&at| table.rows()[at].key.as_str().starts_with(&parent_key))
    };
    if collection(table, country, m::FLEETS, FLEETS_LABEL, &mut rows) {
        for fleet in of(m::FLEET) {
            rows.push(heading(name(table, fleet)));
            rows.push(indented(HOME_LABEL, text(text_at(table, fleet, m::PLACE).as_ref())));
            rows.push(indented(AUTOMATIC_LABEL, switch(&value_at(table, fleet, m::AUTOMATIC))));
        }
    }
    if collection(table, country, m::TASK_FORCES, TASK_FORCES_LABEL, &mut rows) {
        for task in of(m::TASK_FORCE) {
            rows.push(heading(name(table, task)));
            rows.push(indented(SHIPS_LABEL, shown(&value_at(table, task, m::SHIPS), Format::Integer, Some("ships"))));
            rows.push(indented(PRIORITY_LABEL, text(text_at(table, task, m::POLICY).as_ref())));
            rows.push(indented(SPLIT_LABEL, switch(&value_at(table, task, m::SPLIT))));
            rows.push(indented(REINFORCE_LABEL, switch(&value_at(table, task, m::REINFORCE))));
            rows.push(indented(REFIT_LABEL, text(text_at(table, task, m::DESIGN).as_ref())));
            rows.push(indented(AFTER_LABEL, text(text_at(table, task, m::AFTER).as_ref())));
            for (key, label) in [(m::TEMPLATE, TEMPLATE_LABEL), (m::PLACE, TARGET_LABEL), (m::REJOIN, REJOIN_LABEL)] {
                let held = text_at(table, task, key);
                if written(held.as_ref()) {
                    rows.push(indented(label, text(held.as_ref())));
                }
            }
            for detachment in under(task, m::DETACHMENT) {
                let position = int_at(table, detachment, m::POSITION).map_or_else(|| crate::missing::BLANK_VALUE.to_owned(), |n| n.to_string());
                rows.push(indented(format!("{DETACHMENT_LABEL} {position}"), TipValue::Text(name(table, detachment))));
            }
            for (kind, label) in [(m::INTENDED, INTENDED_LABEL), (m::COUNTED, COUNTED_LABEL)] {
                for entry in under(task, kind) {
                    let figure = |key: &str| match count(&value_at(table, entry, key)) {
                        TipValue::Figure(figure) => figure,
                        _ => crate::missing::BLANK_VALUE.to_owned(),
                    };
                    let value = format!("{} (role preference {}; design preference {})", figure(m::SHIPS), figure(m::ROLE), figure(m::PREFERENCE));
                    rows.push(indented(format!("{label}: {}", name(table, entry)), TipValue::Figure(value)));
                }
            }
            for ship in under(task, m::REFIT) {
                rows.push(indented(format!("{} {PROGRESS_LABEL}", name(table, ship)), fixed(&value_at(table, ship, m::PROGRESS), "IC")));
                rows.push(indented(LINE_TARGET_LABEL, text(text_at(table, ship, m::DESIGN).as_ref())));
                rows.push(indented(COST_LABEL, fixed(&value_at(table, ship, m::COST), "IC")));
                rows.push(indented(COST_READ_LABEL, read_hour(&value_at(table, ship, m::COST_READ))));
                rows.push(indented(DOCKYARDS_LABEL, shown(&value_at(table, ship, m::USED), Format::Integer, Some("dockyards"))));
            }
        }
    }
    if collection(table, country, m::PORTS, PORTS_LABEL, &mut rows) {
        for port in of(m::PORT) {
            rows.push(heading(format!("{PORT_PREFIX}: {}", name(table, port))));
            rows.push(indented(PRIORITY_LABEL, text(text_at(table, port, m::POLICY).as_ref())));
            rows.push(indented(ASSIGNED_LABEL, count(&value_at(table, port, m::USED))));
            let queued: Vec<usize> = under(port, m::QUEUED).collect();
            for &ship in &queued {
                let position = int_at(table, ship, m::POSITION).map_or_else(|| crate::missing::BLANK_VALUE.to_owned(), |n| n.to_string());
                rows.push(indented(format!("{position}. {}", name(table, ship)), hull(table, ship)));
            }
            if !queued.is_empty() {
                crate::missing::met(ETA_LABEL, REPAIR_RATE, Some(hour));
                rows.push(indented(ETA_LABEL, TipValue::NotRecorded));
            }
        }
    }
    Ok(Tooltip::new(format!("{} navy", country_name(&labels, slot)), Some(hour), rows, scene_marks::Rect::new(0.0, 0.0, 0.0, 0.0)))
}
