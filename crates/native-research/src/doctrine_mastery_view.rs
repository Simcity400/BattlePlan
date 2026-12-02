use std::collections::BTreeMap;

use dataset::State;
use dataset::rows::{holders, reason};
use views::common::COUNTRY;
use views::series::LABELS;
use views::{Beside, Choose, Family, OptionSpec, Options, Population, Program, Read, Side, View};
use widget_core::format::{FormatOptions, format_value};
use widget_core::model::{Cell, Valid};
use widget_core::value::Reason;
use widget_core::{Bound, Fixed, Format, NumberFormat, Text, TextValue, Value};
use widget_meter::{MeterBuilder, MeterModel, Who};

use crate::doctrine::{
    COL_BANK, COL_EFFECTIVE_DAILY, COL_FOLDER_ID, COL_FOLDER_NAME, COL_FOLDER_ORDINAL, COL_GRAND_NAME, COL_MASTERY, COL_SUB_NAME, COL_TRACK_ORDINAL,
    COL_UNLOCKED, DOCTRINE,
};

pub const CHOOSE: &str = "Choose a country to see its doctrines.";
pub const NO_REWARD_THRESHOLDS: &str = "Doctrine reward thresholds come from doctrine definitions, which the bake definitions do not read yet";
pub const NO_TRACK_DEFINITIONS: &str = "Doctrine track names come from doctrine definitions, which the bake definitions do not read yet";

const READS: &[Read] = &[Read { dataset: &DOCTRINE, params: &[] }, LABELS];
const OPTIONS: &[OptionSpec] = &[COUNTRY];

struct Columns {
    folder_ord: usize,
    folder_id: usize,
    folder_name: usize,
    grand_name: usize,
    track_ord: usize,
    sub_name: usize,
    unlocked: usize,
    mastery: usize,
    bank: usize,
    effective: usize,
}

impl Columns {
    fn of(state: &State) -> Result<Self, String> {
        let at = |key: &str| state.table.column(key).ok_or_else(|| format!("research.doctrine is missing column {key}"));
        Ok(Self {
            folder_ord: at(COL_FOLDER_ORDINAL)?,
            folder_id: at(COL_FOLDER_ID)?,
            folder_name: at(COL_FOLDER_NAME)?,
            grand_name: at(COL_GRAND_NAME)?,
            track_ord: at(COL_TRACK_ORDINAL)?,
            sub_name: at(COL_SUB_NAME)?,
            unlocked: at(COL_UNLOCKED)?,
            mastery: at(COL_MASTERY)?,
            bank: at(COL_BANK)?,
            effective: at(COL_EFFECTIVE_DAILY)?,
        })
    }
}

fn known(words: &str) -> TextValue {
    Text::new(words).map_or_else(|_| TextValue::NotRecorded(reason("Text could not be formatted")), TextValue::Known)
}

fn whole(cell: &Cell) -> Option<i64> {
    cell.value().and_then(Value::measured).and_then(|f| i64::try_from(f.trunc()).ok())
}

fn text_reason(value: &TextValue) -> Option<&Reason> {
    match value {
        TextValue::Known(_) => None,
        TextValue::Partial { reason, .. }
        | TextValue::NotRecorded(reason)
        | TextValue::NotApplicable(reason)
        | TextValue::Pending(reason) => Some(reason),
    }
}

fn combine_section_title(folder: TextValue, grand: Option<TextValue>) -> TextValue {
    let Some(grand) = grand else {
        return folder;
    };
    let (Some(f_text), Some(g_text)) = (folder.text(), grand.text()) else {
        return folder;
    };
    let joined = format!("{} \u{00b7} {}", f_text.as_str(), g_text.as_str());
    let Ok(text) = Text::new(joined.as_str()) else {
        return folder;
    };
    match (text_reason(&folder), text_reason(&grand)) {
        (None, None) => TextValue::Known(text),
        (Some(r), _) | (None, Some(r)) => TextValue::Partial { text, reason: r.clone(), bound: Bound::Partial },
    }
}

fn daily_note(effective: &Value) -> Option<TextValue> {
    effective.measured()?;
    let fmt = Format::Number(NumberFormat::new(2).signed());
    let drawn = format_value(effective, &fmt, &FormatOptions::default()).ok()?.drawn;
    Some(known(&format!("{drawn} a day")))
}

fn bank_note(bank: &Value) -> Option<TextValue> {
    let fixed = bank.measured()?;
    if fixed <= Fixed::ZERO {
        return None;
    }
    let fmt = Format::Number(NumberFormat::new(2));
    let drawn = format_value(bank, &fmt, &FormatOptions::default()).ok()?.drawn;
    Some(known(&format!("{drawn} banked")))
}

struct FolderGroup<'a> {
    key: String,
    title: TextValue,
    has_grand: bool,
    tracks: Vec<(u32, &'a str, &'a [Cell])>,
}

pub fn project(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<MeterModel>, String> {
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
    let c = Columns::of(state)?;
    let table = &state.table;
    let mut folders: BTreeMap<u32, FolderGroup<'_>> = BTreeMap::new();
    for key in holders(table, tag) {
        let Some(at) = table.position(key) else { continue };
        let cells = table.rows()[at].cells.as_slice();
        let Some(f_ord) = whole(&cells[c.folder_ord]).and_then(|v| u32::try_from(v).ok()) else {
            continue;
        };
        let entry = folders.entry(f_ord).or_insert_with(|| {
            let f_name = cells[c.folder_name].text().cloned().unwrap_or_else(|| TextValue::NotRecorded(reason("Doctrine folder name was not recorded")));
            let grand = cells[c.grand_name].text().cloned();
            let has_grand = grand.is_some();
            let f_key = cells[c.folder_id]
                .text()
                .and_then(TextValue::text)
                .map(|t| format!("folder:{f_ord}:{}", t.as_str()))
                .unwrap_or_else(|| format!("folder:{f_ord}"));
            FolderGroup { key: f_key, title: combine_section_title(f_name, grand), has_grand, tracks: Vec::new() }
        });
        if let Some(t_ord) = whole(&cells[c.track_ord]).and_then(|v| u32::try_from(v).ok()) {
            entry.tracks.push((t_ord, key.as_str(), cells));
        }
    }

    let mut b = MeterBuilder::new(hour, "Mastery", Format::Amount);
    b.max_label("Full track").note_label("Daily gain");

    if folders.is_empty() {
        b.section("doctrines", known("Doctrine mastery")).count(known("0 tracks active")).caption(known("No doctrine chosen yet."));
        return b.build().map_err(|e| e.to_string());
    }

    for (_, mut folder) in folders {
        folder.tracks.sort_by_key(|(ord, key, _)| (*ord, *key));
        let active = folder.tracks.iter().filter(|(_, _, cells)| cells[c.sub_name].text().is_some()).count();
        let section = b.section(&folder.key, folder.title);
        if !folder.tracks.is_empty() {
            let count_text = format!("{active} of {} active", folder.tracks.len());
            let _ = section.count(known(&count_text));
        }
        if folder.tracks.is_empty() && !folder.has_grand {
            let na = Value::NotApplicable(reason("No doctrine chosen"));
            b.meter(&format!("{}:none", folder.key), Who::new(known("No doctrine chosen")), na.clone(), na);
            continue;
        }
        for (t_ord, key, cells) in folder.tracks {
            if let Some(sub_name) = cells[c.sub_name].text().cloned() {
                let mastery = cells[c.mastery].value().cloned().unwrap_or_else(|| Value::NotRecorded(reason("Mastery was not recorded")));
                let max = Value::NotRecorded(reason(NO_REWARD_THRESHOLDS));
                let unlocked = whole(&cells[c.unlocked]).unwrap_or(0);
                let step_word = if unlocked == 1 { "step" } else { "steps" };
                let sub = known(&format!("{unlocked} {step_word} unlocked"));
                let meter = b.meter(key, Who::new(sub_name), mastery, max).sub(sub);
                if let Some(eff) = cells[c.effective].value()
                    && let Some(note) = daily_note(eff)
                {
                    meter.note(note);
                }
            } else {
                let na = Value::NotApplicable(reason("No subdoctrine chosen"));
                let track_label = TextValue::Partial {
                    text: Text::new(format!("Track {}", t_ord + 1)).expect("non-empty track label"),
                    reason: reason(NO_TRACK_DEFINITIONS),
                    bound: Bound::Partial,
                };
                let meter = b.meter(key, Who::new(known("No subdoctrine chosen")), na.clone(), na).sub(track_label);
                if let Some(bank) = cells[c.bank].value()
                    && let Some(note) = bank_note(bank)
                {
                    meter.note(note);
                }
            }
        }
    }

    b.build().map_err(|e| e.to_string())
}

pub static DEFAULT: View = View {
    kind: "doctrine-mastery",
    view: "default",
    title: "Doctrine mastery",
    group: "Research",
    label: "Meters",
    family: Family::Meter,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Meter(project)),
};

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use views::{OptionValue, Side};
    use widget_core::model::RowKey;
    use widget_meter::col;

    use super::*;
    use crate::doctrine::DATASET;
    use crate::doctrine::tests::doctrine_campaign;

    #[test]
    fn doctrine_mastery_view_groups_folders_marks_unknown_thresholds_and_shows_banked_mastery() {
        assert_eq!(DEFAULT.hosted(), Ok(()));
        let campaign = doctrine_campaign();
        let states = bake::testing::states(&campaign, dataset::Registration::Chain(&DATASET), &DOCTRINE.instance(DOCTRINE.defaults()));
        let countries = bake::testing::states(
            &campaign,
            dataset::Registration::Chain(&dataset::countries::DATASET),
            &dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults()),
        );

        let project_at = |tag: Option<&str>, hour: i32| {
            let options = DEFAULT.options(tag.map(|t| ("country".to_owned(), OptionValue::Country(Some(Arc::from(t)))))).unwrap();
            let sides = [Side::Read(Arc::new(countries[&hour].clone()))];
            let beside = Beside::new(DEFAULT.beside(), &sides);
            project(&options, &states[&hour], &Population::default(), &beside, hour)
        };

        assert_eq!(project_at(None, 0).unwrap_err(), CHOOSE);
        assert!(project_at(Some("KZZ"), 0).unwrap_err().contains("No country holds KZZ"));

        let empty_kqb = project_at(Some("KQB"), 0).unwrap();
        assert_eq!(empty_kqb.rows.len(), 1);

        let m = project_at(Some("KQA"), 0).unwrap();
        let name_col = m.rows.column(col::NAME).unwrap();
        let sub_col = m.rows.column(col::SUB).unwrap();
        let max_col = m.rows.column(col::MAX).unwrap();
        let note_col = m.rows.column(col::NOTE).unwrap();

        assert_eq!(m.rows.cell(0, name_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Field Manual \u{00b7} Spearhead Line"));

        let t0 = m.rows.position(&RowKey::from("KQA#0/f/0/t/0")).unwrap();
        assert_eq!(m.rows.cell(t0, name_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Flank Drill"));
        assert_eq!(m.rows.cell(t0, sub_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("2 steps unlocked"));
        assert!(matches!(m.rows.cell(t0, max_col), Cell::Value(Value::NotRecorded(r)) if r.as_str() == NO_REWARD_THRESHOLDS));
        assert_eq!(m.rows.cell(t0, note_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("+0.55 a day"));

        let t1 = m.rows.position(&RowKey::from("KQA#0/f/0/t/1")).unwrap();
        assert_eq!(m.rows.cell(t1, name_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("No subdoctrine chosen"));
        assert!(matches!(m.rows.cell(t1, sub_col), Cell::Text(TextValue::Partial { text, .. }) if text.as_str() == "Track 2"));
        assert_eq!(m.rows.cell(t1, note_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("34 banked"));

        let f1_none = m.rows.position(&RowKey::from("folder:1:zz_air_manual:none")).expect("empty folder row");
        assert_eq!(m.rows.cell(f1_none, name_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("No doctrine chosen"));
    }
}
