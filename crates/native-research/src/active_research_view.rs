use dataset::rows::{holders, label, reason};
use dataset::{NAME, State};
use views::common::{COUNTRY, banked_days};
use views::series::LABELS;
use views::{Beside, Choices, Choose, Family, OptionKind, OptionSpec, Options, Population, Program, Read, Side, Unset, View};
use widget_data::date::format_day;
use widget_data::model::{Cell, Valid};
use widget_data::{Fixed, Format, Text, TextValue, Value};
use widget_models::meter::{MeterBuilder, MeterModel, Who};

use crate::slots::{
    COL_ART, COL_BANKED_DAYS, COL_DAYS_LEFT, COL_FOLDER_KEY, COL_NAME, COL_PROGRESS, COL_READ_HOUR, COL_SLOT, COL_STATUS,
    DAYS_LEFT_NOT_RECORDED, FOLDERS, IDLE_NOT_APPLICABLE, PROGRESS_NOT_RECORDED, SLOTS, STATUS_IDLE, STATUS_RESEARCHING,
};

pub const CHOOSE: &str = "Choose a country to see its research.";

pub static FOLDER_CHOICES: Choices = Choices {
    dataset: &FOLDERS,
    key: "",
    label: NAME.key,
    art: None,
    group: None,
    choose: "Choose Folders",
    find: "Find A Research Folder",
    every: None,
    unset: Unset::Every,
};

pub const FOLDERS_OPTION: OptionSpec = OptionSpec {
    name: "folders",
    label: "Folders",
    kind: OptionKind::Rows(&FOLDER_CHOICES),
};

const READS: &[Read] = &[Read { dataset: &SLOTS, params: &[] }, LABELS, Read { dataset: &FOLDERS, params: &[] }];
const OPTIONS: &[OptionSpec] = &[COUNTRY, FOLDERS_OPTION];

struct Columns {
    slot: usize,
    status: usize,
    name: usize,
    art: usize,
    progress: usize,
    days_left: usize,
    banked: usize,
    read_hour: usize,
    folder_key: Option<usize>,
}

impl Columns {
    fn of(state: &State) -> Result<Self, String> {
        let at = |key: &str| state.table.column(key).ok_or_else(|| format!("research.slots is missing column {key}"));
        Ok(Self {
            slot: at(COL_SLOT)?,
            status: at(COL_STATUS)?,
            name: at(COL_NAME)?,
            art: at(COL_ART)?,
            progress: at(COL_PROGRESS)?,
            days_left: at(COL_DAYS_LEFT)?,
            banked: at(COL_BANKED_DAYS)?,
            read_hour: at(COL_READ_HOUR)?,
            folder_key: state.table.column(COL_FOLDER_KEY),
        })
    }
}

pub(crate) fn known(words: &str) -> TextValue {
    Text::new(words).map_or_else(|_| TextValue::NotRecorded(reason("Text could not be formatted")), TextValue::Known)
}

fn whole(cell: &Cell) -> Option<i64> {
    cell.value().and_then(Value::measured).and_then(|f| i64::try_from(f.trunc()).ok())
}

fn days_note(days: &Value) -> TextValue {
    match days.measured().and_then(|f| i64::try_from(f.trunc()).ok()) {
        Some(n) => known(&format!("{} Left", widget_data::format::counted(n, "Day", "Days"))),
        None => TextValue::NotRecorded(days.reason().cloned().unwrap_or_else(|| reason(DAYS_LEFT_NOT_RECORDED))),
    }
}

pub fn project(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<MeterModel>, views::Blocked> {
    let tag = options.country(COUNTRY.name).ok_or_else(views::common::choose_country)?;
    views::recorded(state)?;
    if let Some(Side::Read(labels)) = beside.of(LABELS.dataset)
        && labels.missing.is_none()
        && holders(&labels.table, tag).next().is_none()
    {
        return Err(views::common::country_absent());
    }
    let c = Columns::of(state).map_err(views::not_recorded)?;
    let chosen_folders = if options.rows(FOLDERS_OPTION.name).is_empty() {
        None
    } else {
        Some(views::choices::any(options, beside, &FOLDERS_OPTION)?)
    };
    let table = &state.table;
    let mut slot_rows: Vec<(u32, &str, &[Cell])> = Vec::new();
    for key in holders(table, tag) {
        let Some(at) = table.position(key) else { continue };
        let cells = table.rows()[at].cells.as_slice();
        match whole(&cells[c.slot]).and_then(|n| u32::try_from(n).ok()) {
            Some(index) => {
                if let Some(picks) = &chosen_folders {
                    let folder = c.folder_key.and_then(|col| cells[col].text()).and_then(TextValue::text).map(|t| t.as_str());
                    if !folder.is_some_and(|f| picks.holds(f)) {
                        continue;
                    }
                }
                slot_rows.push((index, key.as_str(), cells));
            }
            None => {
                if let Some(TextValue::NotRecorded(why)) = cells[c.status].text() {
                    return Err(views::not_recorded(why.as_str().to_owned()));
                }
            }
        }
    }
    slot_rows.sort_by_key(|(index, key, _)| (*index, *key));

    let mut b = MeterBuilder::new(hour, "Progress", Format::RecordedPercent(crate::slots::PROGRESS_GAME_DECIMALS));
    b.pictures().max_label("Complete").note_label("Time");

    let mut researching = 0usize;
    let mut oldest_read: Option<i32> = None;
    for &(_, _, cells) in &slot_rows {
        if let Some(r) = whole(&cells[c.read_hour]).and_then(|v| i32::try_from(v).ok()) {
            oldest_read = Some(oldest_read.map_or(r, |held| held.min(r)));
        }
        match cells[c.status].text() {
            Some(TextValue::Known(t)) if t.as_str() == STATUS_RESEARCHING => researching += 1,
            _ => {}
        }
    }
    let total = slot_rows.len();
    let slots_text = format!("{researching} Of {}", widget_data::format::counted(total, "Slot", "Slots"));
    let mut section = b.section("researching", known("Researching")).count(known(&slots_text));
    let mut caption_parts: Vec<String> = Vec::new();
    if let Some(oldest) = oldest_read
        && hour - oldest >= 24
    {
        caption_parts.push(format!("As of {}", format_day(oldest)));
    }
    if let Some(gone) = chosen_folders.as_ref().and_then(|picks| picks.gone.as_ref()) {
        caption_parts.push(gone.clone());
    }
    if !caption_parts.is_empty() {
        section = section.caption(known(&caption_parts.join(" \u{00b7} ")));
    } else if total > 0 && researching == total && slot_rows.iter().all(|(_, _, cells)| cells[c.banked].value().is_some_and(Value::is_zero)) {
        section = section.caption(banked_days(Some(&Value::Zero)));
    }
    let _ = section;

    let hundred = Value::known(Fixed::integer(100));
    // Only combine idle slots whose banked time is known and identical.
    let mut idle = std::collections::BTreeMap::new();
    for (index, key, cells) in slot_rows {
        let banked = cells[c.banked].value();
        match cells[c.status].text() {
            Some(TextValue::Known(t)) if t.as_str() == STATUS_RESEARCHING => {
                let name = cells[c.name].text().cloned().unwrap_or_else(|| TextValue::NotRecorded(reason("Technology name was not recorded")));
                let mut who = Who::new(name);
                if let Cell::Art(art) = &cells[c.art] {
                    who = who.art(art.clone());
                }
                let progress = cells[c.progress].value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(PROGRESS_NOT_RECORDED)));
                let days = cells[c.days_left].value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(DAYS_LEFT_NOT_RECORDED)));
                let meter = b.meter(key, who, progress, hundred.clone()).note(days_note(&days));
                let saved = banked_days(banked);
                if saved.text().is_some() && banked.and_then(Value::exact).is_some_and(|v| v > Fixed::ZERO) {
                    meter.sub(saved);
                }
            }
            Some(TextValue::Known(t)) if t.as_str() == STATUS_IDLE => {
                if let Some(days) = banked.and_then(Value::exact) {
                    idle.entry(days).or_insert_with(Vec::new).push((index, key, banked));
                    continue;
                }
                let who = Who::new(known(STATUS_IDLE));
                let na = Value::NotApplicable(label(IDLE_NOT_APPLICABLE));
                b.meter(key, who, na.clone(), na).note(banked_days(banked));
            }
            Some(TextValue::NotRecorded(why)) => {
                let who = Who::new(TextValue::NotRecorded(why.clone()));
                b.meter(key, who, Value::NotRecorded(why.clone()), Value::NotRecorded(why.clone()));
            }
            _ => {
                let why = reason("This research slot's status was not recorded");
                b.meter(key, Who::new(TextValue::NotRecorded(why.clone())), Value::NotRecorded(why.clone()), Value::NotRecorded(why));
            }
        }
    }
    // A section owns every row until the next heading. Keep single idle
    // slots outside the collapsible groups, even with more time banked.
    let mut idle: Vec<_> = idle.into_iter().collect();
    idle.sort_by_key(|(_, slots)| slots.len() > 1);
    for (days, slots) in idle {
        let grouped = slots.len() > 1;
        if grouped {
            let title = format!("{} Idle Slots", slots.len());
            b.collapsed_section(&format!("idle:{days}"), known(&title)).caption(banked_days(slots[0].2));
        }
        for (index, key, banked) in slots {
            let label_text = if grouped { known(&format!("Slot {}", u64::from(index) + 1)) } else { known(STATUS_IDLE) };
            let na = Value::NotApplicable(label(IDLE_NOT_APPLICABLE));
            b.meter(key, Who::new(label_text), na.clone(), na).note(banked_days(banked));
        }
    }
    b.build().map_err(views::not_built)
}

pub static DEFAULT: View = View {
    kind: "active-research",
    view: "default",
    title: "Active Research",
    label: "Meters",
    family: Family::Meter,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Meter(project),
};
