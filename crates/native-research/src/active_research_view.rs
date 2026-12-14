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
    COL_ART, COL_BANKED_DAYS, COL_DAYS_LEFT, COL_FOLDER_KEY, COL_FOLDER_NAME, COL_NAME, COL_PROGRESS, COL_READ_HOUR, COL_SLOT, COL_STATUS,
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
    folder_name: Option<usize>,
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
            folder_name: state.table.column(COL_FOLDER_NAME),
        })
    }
}

fn known(words: &str) -> TextValue {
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
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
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
    for (index, key, cells) in slot_rows {
        let slot = format!("Slot {}", index + 1);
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
                let folder = c.folder_name.and_then(|col| cells[col].text());
                let saved = banked_days(banked);
                if let Some(amount) = saved.text().filter(|_| banked.and_then(Value::exact).is_some_and(|v| v > Fixed::ZERO)) {
                    let meter = meter.sub(known(&format!("{slot} · {}", amount.as_str())));
                    if let Some(folder) = folder {
                        meter.fact("Folder", folder.clone());
                    }
                } else {
                    let sub = match folder.and_then(TextValue::text) {
                        Some(folder) => known(&format!("{slot} · {}", folder.as_str())),
                        None => known(&slot),
                    };
                    meter.sub(sub).fact("Reserve", saved);
                }
            }
            Some(TextValue::Known(t)) if t.as_str() == STATUS_IDLE => {
                let who = Who::new(known(STATUS_IDLE));
                let na = Value::NotApplicable(label(IDLE_NOT_APPLICABLE));
                b.meter(key, who, na.clone(), na).sub(known(&slot)).note(banked_days(banked));
            }
            Some(TextValue::NotRecorded(why)) => {
                let who = Who::new(TextValue::NotRecorded(why.clone()));
                b.meter(key, who, Value::NotRecorded(why.clone()), Value::NotRecorded(why.clone())).sub(known(&slot));
            }
            _ => {
                let why = reason("This research slot's status was not recorded");
                b.meter(key, Who::new(TextValue::NotRecorded(why.clone())), Value::NotRecorded(why.clone()), Value::NotRecorded(why)).sub(known(&slot));
            }
        }
    }
    b.build().map_err(views::not_built)
}

pub static DEFAULT: View = View {
    kind: "active-research",
    view: "default",
    title: "Active Research",
    group: "Research",
    label: "Meters",
    family: Family::Meter,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Meter(project),
};

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use views::{OptionValue, Side};
    use widget_data::model::RowKey;
    use widget_models::meter::col;

    use super::*;
    use crate::slots::tests::slots_campaign;
    use crate::slots::{DATASET, FOLDERS_DATASET, NO_COVERAGE};

    #[test]
    fn active_research_view_shows_progress_days_left_idle_saved_days_and_stale_caption() {
        assert_eq!(DEFAULT.hosted(), Ok(()));
        let campaign = slots_campaign();
        let start = campaign.span.first();
        let slots = dataset_fixtures::states(&campaign, dataset::Registration::Chain(&DATASET), &SLOTS.instance(SLOTS.defaults()));
        let countries = dataset_fixtures::states(
            &campaign,
            dataset::Registration::Chain(&dataset::countries::DATASET),
            &dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults()),
        );
        let folders = dataset_fixtures::states(&campaign, dataset::Registration::Chain(&FOLDERS_DATASET), &FOLDERS.instance(FOLDERS.defaults()));

        let project_with = |tag: Option<&str>, chosen: Vec<&str>, hour: i32| {
            let mut entries = Vec::new();
            if let Some(t) = tag {
                entries.push(("country".to_owned(), OptionValue::Country(Some(Arc::from(t)))));
            }
            if !chosen.is_empty() {
                entries.push(("folders".to_owned(), OptionValue::Rows(chosen.into_iter().map(Arc::from).collect())));
            }
            let options = DEFAULT.options(entries).unwrap();
            let sides = [Side::Read(Arc::new(countries[&hour].clone())), Side::Read(Arc::new(folders[&hour].clone()))];
            let beside = Beside::new(DEFAULT.beside(), &sides);
            project(&options, &slots[&hour], &Population::default(), &beside, hour)
        };
        let project_at = |tag: Option<&str>, hour: i32| project_with(tag, Vec::new(), hour);

        assert_eq!(project_at(None, start).unwrap_err(), views::common::choose_country());
        assert!(project_at(Some("KZZ"), start).unwrap_err() == views::common::country_absent());
        assert_eq!(project_at(Some("KQB"), start).unwrap_err(), views::not_recorded(NO_COVERAGE));

        let m0 = project_at(Some("KQA"), start).unwrap();
        let keys: Vec<&str> = m0.rows.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(keys, ["researching", "KQA#0/s/0", "KQA#0/s/1"]);
        let name_col = m0.rows.column(col::NAME).unwrap();
        let sub_col = m0.rows.column(col::SUB).unwrap();
        let note_col = m0.rows.column(col::NOTE).unwrap();
        let action_col = m0.rows.column(col::ACTION).unwrap();
        let caption_col = m0.rows.column(col::CAPTION).unwrap();
        let count_col = m0.rows.column(col::COUNT).unwrap();
        assert_eq!(m0.rows.cell(0, count_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("1 Of 2 Slots"));
        assert_eq!(m0.rows.cell(0, caption_col), &Cell::Empty);
        assert_eq!(m0.rows.cell(1, name_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Optic Relay Mk I"));
        assert_eq!(m0.rows.cell(1, sub_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Slot 1 \u{00b7} Optics"));
        assert_eq!(m0.rows.cell(1, note_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("2 Days Left"));
        assert_eq!(m0.rows.cell(2, name_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Idle"));
        assert_eq!(m0.rows.cell(2, note_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("12.5 Days Banked"));
        assert_eq!(m0.rows.cell(2, action_col), &Cell::Empty);

        let filtered = project_with(Some("KQA"), vec!["zz_optics_folder"], start).unwrap();
        let f_keys: Vec<&str> = filtered.rows.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(f_keys, ["researching", "KQA#0/s/0"]);
        assert_eq!(filtered.rows.cell(0, caption_col).text().and_then(TextValue::text).map(Text::as_str), Some("0 Days Banked"), "the common zero reserve is visible once for a busy set of slots");
        let filtered_other = project_with(Some("KQA"), vec!["zz_chassis_folder"], start).unwrap();
        assert_eq!(filtered_other.rows.len(), 1);
        assert!(project_with(Some("KQA"), vec!["zz_nonexistent"], start).unwrap_err() == views::choices::chosen_gone(&FOLDERS_OPTION, true), "folders the recording lacks are gone, with the folder chooser");

        let m24 = project_at(Some("KQA"), start + 24).unwrap();
        let row0 = m24.rows.position(&RowKey::from("KQA#0/s/0")).unwrap();
        assert_eq!(m24.rows.cell(row0, note_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("2 Days Left"), "a read the collector carried unchanged past a day still stands, so its days left have not moved");
        assert!(m24.rows.cell(0, caption_col).text().and_then(TextValue::text).is_some_and(|t| t.as_str().starts_with("As of ")));

        let m25 = project_at(Some("KQA"), start + 25).unwrap();
        assert_eq!(m25.rows.cell(row0, sub_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Slot 1 · 2.5 Days Banked"));
        assert_eq!(m25.rows.cell(row0, note_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("1 Day Left"));
    }
}
