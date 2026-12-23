use dataset::rows::{holders, reason};
use dataset::{NAME, State};
use views::common::{BANKED_DAYS_NOT_RECORDED, COUNTRY, banked_days};
use views::series::LABELS;
use views::{Beside, Choices, Choose, Family, OptionKind, OptionSpec, Options, Population, Program, Read, Side, Unset, View};
use widget_data::date::format_day;
use widget_data::model::{Cell, Valid};
use widget_data::{Fixed, Ratio, Text, TextValue, Value};
use widget_models::card::{ArtShape, CardBuilder, CardModel, ItemLook};

use crate::slots::{
    COL_ART, COL_BANKED_DAYS, COL_BANK_LIMIT, COL_DAYS_LEFT, COL_FOLDER_KEY, COL_NAME, COL_PROGRESS, COL_READ_HOUR, COL_SLOT, COL_STATUS,
    DAYS_LEFT_NOT_RECORDED, FOLDERS, PROGRESS_NOT_RECORDED, SLOTS, STATUS_IDLE, STATUS_RESEARCHING, progress_percent,
};

pub const CHOOSE: &str = "Choose a country to see its research.";

pub(crate) static FOLDER_CHOICES: Choices = Choices {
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

pub(crate) const FOLDERS_OPTION: OptionSpec = OptionSpec {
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
    bank_limit: usize,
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
            bank_limit: at(COL_BANK_LIMIT)?,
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

fn bank(days: Option<&Value>, limit: Option<&Value>) -> (TextValue, Value) {
    let missing = |value: Option<&Value>, why: &str| Value::NotRecorded(value.and_then(Value::reason).cloned().unwrap_or_else(|| reason(why)));
    let Some(saved) = days.and_then(Value::exact) else {
        return (banked_days(days), missing(days, BANKED_DAYS_NOT_RECORDED));
    };
    let Some(max) = limit.and_then(Value::exact).filter(|&max| max >= saved && !max.is_negative()) else {
        return (banked_days(days), missing(limit, "The research bank limit is unavailable"));
    };
    if max.is_zero() {
        return (banked_days(days), Value::Zero);
    }
    let percent = Ratio::of(saved, max).ok().flatten()
        .and_then(|ratio| progress_percent(i64::try_from(ratio.numerator()).ok()?, ratio.denominator()))
        .map_or_else(|| Value::NotRecorded(reason("Banked days could not be compared to the limit")), Value::known);
    (known(&format!("{saved} / {max} Days Banked")), percent)
}

pub fn project(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<CardModel>, views::Blocked> {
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
    slot_rows.sort_by_key(|(index, key, cells)| {
        let idle = matches!(cells[c.status].text(), Some(TextValue::Known(t)) if t.as_str() == STATUS_IDLE);
        (idle, *index, *key)
    });
    let mut b = CardBuilder::new(hour, "Progress", crate::research_view::PROGRESS_FORMAT);
    b.art_shape(ArtShape::Icon);
    let oldest_read = slot_rows.iter().filter_map(|(_, _, cells)| i32::try_from(whole(&cells[c.read_hour])?).ok()).min();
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
        b.section("read", known(&caption_parts.join(" · ")));
    }

    let hundred = Value::known(Fixed::integer(100));
    for (index, key, cells) in slot_rows {
        let slot = u64::from(index) + 1;
        let banked = cells[c.banked].value();
        match cells[c.status].text() {
            Some(TextValue::Known(t)) if t.as_str() == STATUS_RESEARCHING => {
                let name = cells[c.name].text().cloned().unwrap_or_else(|| TextValue::NotRecorded(reason("Technology name was not recorded")));
                let mut item = b.item(key, name).look(ItemLook::Lead);
                if let Cell::Art(art) = &cells[c.art] {
                    item = item.art(art.clone());
                }
                let progress = cells[c.progress].value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(PROGRESS_NOT_RECORDED)));
                let note = match whole(&cells[c.days_left]) {
                    Some(days) => format!("Slot {slot} · {} Left", widget_data::format::counted(days, "Day", "Days")),
                    None => {
                        let why = cells[c.days_left].value().and_then(Value::reason).cloned().unwrap_or_else(|| reason(DAYS_LEFT_NOT_RECORDED));
                        item = item.tip(TextValue::NotRecorded(why));
                        format!("Slot {slot} · Time Remaining Unknown")
                    }
                };
                item.sub(known(&note)).meter(progress, hundred.clone());
                if banked.and_then(Value::exact).is_some_and(|v| v > Fixed::ZERO) {
                    let (note, progress) = bank(banked, cells[c.bank_limit].value());
                    b.item(&format!("{key}/bank"), known(&format!("Slot {slot} · Research Bank"))).look(ItemLook::Lead).sub(note).meter(progress, hundred.clone());
                }
            }
            Some(TextValue::Known(t)) if t.as_str() == STATUS_IDLE => {
                let (note, progress) = bank(banked, cells[c.bank_limit].value());
                b.item(key, known(&format!("Slot {slot} · Idle"))).look(ItemLook::Lead).sub(note).meter(progress, hundred.clone());
            }
            _ => {
                let status = cells[c.status].text().cloned().unwrap_or_else(|| TextValue::NotRecorded(reason("This research slot's status was not recorded")));
                b.item(key, known(&format!("Slot {slot}"))).sub(status);
            }
        }
    }
    b.build().map_err(views::not_built)
}

pub static DEFAULT: View = View {
    kind: "active-research",
    view: "default",
    title: "Active Research",
    label: "Cards",
    family: Family::Card,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Card(project),
};
