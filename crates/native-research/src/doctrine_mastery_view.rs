use std::collections::BTreeMap;

use dataset::rows::{holders, reason};
use dataset::{ART, NAME, State};
use views::common::COUNTRY;
use views::series::LABELS;
use views::{Beside, Choices, Choose, Family, OptionKind, OptionSpec, Options, Population, Program, Read, Side, Unset, View};
use widget_data::format::{FormatOptions, format_value};
use widget_data::model::{Cell, Valid};
use widget_data::value::Reason;
use widget_data::{Bound, Fixed, Format, NumberFormat, Text, TextValue, Value};
use widget_models::meter::{Figure, MeterBuilder, MeterModel, Who};

use crate::doctrine::{
    COL_ART, COL_BANK, COL_COMPLETED, COL_DAILY, COL_EFFECTIVE_DAILY, COL_FOLDER_ID, COL_FOLDER_NAME, COL_FOLDER_ORDINAL, COL_GRAND_NAME, COL_MASTERY, COL_MAX, COL_NEXT_REWARD,
    COL_REWARD_COUNT, COL_REWARD_ORDINAL, COL_SUB_NAME, COL_TRACK_NAME, COL_TRACK_ORDINAL, COL_UNLOCKED, DOCTRINE, DOCTRINE_FOLDERS,
};

pub const CHOOSE: &str = "Choose a country to see its doctrines.";
pub const UNITS_DAILY: &str = "Units\u{2019} daily gain";
pub const BANKED: &str = "Banked mastery";
pub const UNLOCKED: &str = "Unlocked rewards";
pub const COMPLETED: &str = "Completed subdoctrines";

pub static DOCTRINE_FOLDER_CHOICES: Choices = Choices {
    dataset: &DOCTRINE_FOLDERS,
    key: "",
    label: NAME.key,
    art: Some(ART.key),
    group: None,
    choose: "Choose Doctrine Folders",
    find: "Find A Doctrine Folder",
    every: None,
    unset: Unset::Every,
};

pub const FOLDERS_OPTION: OptionSpec = OptionSpec {
    name: "folders",
    label: "Folders",
    kind: OptionKind::Rows(&DOCTRINE_FOLDER_CHOICES),
};

const READS: &[Read] = &[Read { dataset: &DOCTRINE, params: &[] }, LABELS, Read { dataset: &DOCTRINE_FOLDERS, params: &[] }];
const OPTIONS: &[OptionSpec] = &[COUNTRY, FOLDERS_OPTION];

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
    daily: usize,
    effective: usize,
    completed: Option<usize>,
    track_name: Option<usize>,
    art: Option<usize>,
    max: Option<usize>,
    reward_count: Option<usize>,
    next_reward: Option<usize>,
    reward_ord: Option<usize>,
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
            daily: at(COL_DAILY)?,
            effective: at(COL_EFFECTIVE_DAILY)?,
            completed: state.table.column(COL_COMPLETED),
            track_name: state.table.column(COL_TRACK_NAME),
            art: state.table.column(COL_ART),
            max: state.table.column(COL_MAX),
            reward_count: state.table.column(COL_REWARD_COUNT),
            next_reward: state.table.column(COL_NEXT_REWARD),
            reward_ord: state.table.column(COL_REWARD_ORDINAL),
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
    match (folder.text(), grand.text()) {
        (Some(f_text), Some(g_text)) => {
            let joined = format!("{} \u{00b7} {}", f_text.as_str(), g_text.as_str());
            let Ok(text) = Text::new(joined.as_str()) else {
                return folder;
            };
            match (text_reason(&folder), text_reason(&grand)) {
                (None, None) => TextValue::Known(text),
                (Some(r), _) | (None, Some(r)) => TextValue::Partial { text, reason: r.clone(), bound: Bound::Partial },
            }
        }
        (None, Some(g_text)) => match text_reason(&folder) {
            Some(r) => TextValue::Partial { text: g_text.clone(), reason: r.clone(), bound: Bound::Partial },
            None => grand,
        },
        _ => folder,
    }
}

fn daily_note(effective: &Value) -> Option<TextValue> {
    effective.measured()?;
    let fmt = Format::Number(NumberFormat::new(2).signed());
    let drawn = format_value(effective, &fmt, &FormatOptions::default()).ok()?.drawn;
    Some(known(&format!("{drawn} A Day")))
}

fn figure_fact(value: Option<&Value>, format: &Format, suffix: &str) -> TextValue {
    let Some(value) = value else {
        return TextValue::NotRecorded(reason("This figure was not recorded"));
    };
    match (value.reason(), format_value(value, format, &FormatOptions::default())) {
        (None, Ok(f)) => known(&format!("{}{suffix}", f.drawn)),
        (Some(why), _) => TextValue::NotRecorded(why.clone()),
        (None, Err(_)) => TextValue::NotRecorded(reason("This figure could not be formatted")),
    }
}

fn named_list(names: &[TextValue]) -> Option<TextValue> {
    let said: Vec<&str> = names.iter().filter_map(TextValue::text).map(|t| t.as_str()).collect();
    (!said.is_empty()).then(|| known(&said.join(", ")))
}

fn bank_note(bank: &Value) -> Option<TextValue> {
    let fixed = bank.measured()?;
    if fixed <= Fixed::ZERO {
        return None;
    }
    let fmt = Format::Number(NumberFormat::new(2));
    let drawn = format_value(bank, &fmt, &FormatOptions::default()).ok()?.drawn;
    Some(known(&format!("{drawn} Banked")))
}

struct FolderGroup<'a> {
    key: String,
    id: Option<String>,
    title: TextValue,
    has_grand: bool,
    tracks: Vec<(u32, &'a str, &'a [Cell])>,
    rewards: BTreeMap<u32, Vec<(u32, Value, Option<TextValue>)>>,
}

fn fallback_track_name(t_ord: u32) -> TextValue {
    TextValue::Partial {
        text: Text::new(format!("Track {}", t_ord + 1)).expect("non-empty track label"),
        reason: reason("Doctrine track name was not recorded"),
        bound: Bound::Partial,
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
    let chosen_folders = if options.rows(FOLDERS_OPTION.name).is_empty() {
        None
    } else {
        Some(views::choices::any(options, beside, &FOLDERS_OPTION)?)
    };
    let c = Columns::of(state).map_err(views::not_recorded)?;
    let table = &state.table;
    let mut folders: BTreeMap<u32, FolderGroup<'_>> = BTreeMap::new();
    let mut pending_rewards: Vec<(u32, u32, u32, Value, Option<TextValue>)> = Vec::new();
    for key in holders(table, tag) {
        let Some(at) = table.position(key) else { continue };
        let cells = table.rows()[at].cells.as_slice();
        let Some(f_ord) = whole(&cells[c.folder_ord]).and_then(|v| u32::try_from(v).ok()) else {
            continue;
        };
        if key.as_str().contains("/r/")
            && let Some(r_col) = c.reward_ord
            && let Some(r_ord) = whole(&cells[r_col]).and_then(|v| u32::try_from(v).ok())
        {
            if let Some(t_ord) = whole(&cells[c.track_ord]).and_then(|v| u32::try_from(v).ok()) {
                let threshold = cells[c.mastery].value().cloned().unwrap_or_else(|| Value::NotRecorded(reason("Reward threshold was not recorded")));
                let label = cells[c.sub_name].text().cloned();
                pending_rewards.push((f_ord, t_ord, r_ord, threshold, label));
            }
            continue;
        }
        let entry = folders.entry(f_ord).or_insert_with(|| {
            let f_name = cells[c.folder_name].text().cloned().unwrap_or_else(|| TextValue::NotRecorded(reason("Doctrine folder name was not recorded")));
            let grand = cells[c.grand_name].text().cloned();
            let has_grand = grand.is_some();
            let f_id = cells[c.folder_id].text().and_then(TextValue::text).map(|t| t.as_str().to_owned());
            let f_key = match &f_id {
                Some(id) => format!("folder:{f_ord}:{id}"),
                None => format!("folder:{f_ord}"),
            };
            FolderGroup { key: f_key, id: f_id, title: combine_section_title(f_name, grand), has_grand, tracks: Vec::new(), rewards: BTreeMap::new() }
        });
        if let Some(t_ord) = whole(&cells[c.track_ord]).and_then(|v| u32::try_from(v).ok()) {
            entry.tracks.push((t_ord, key.as_str(), cells));
        }
    }
    for (f_ord, t_ord, r_ord, threshold, label) in pending_rewards {
        if let Some(folder) = folders.get_mut(&f_ord) {
            folder.rewards.entry(t_ord).or_default().push((r_ord, threshold, label));
        }
    }

    let mut b = MeterBuilder::new(hour, "Mastery", Format::Amount);
    b.pictures().figure(Figure::OfMax).max_label("Full track").note_label("Daily gain");

    if folders.is_empty() {
        b.section("doctrines", known("Doctrine Mastery")).count(known("0 Tracks Active")).caption(known("No doctrine chosen yet."));
        return b.build().map_err(views::not_built);
    }

    let shown_folders: Vec<FolderGroup<'_>> = folders
        .into_values()
        .filter(|folder| match &chosen_folders {
            None => true,
            Some(picks) => folder.id.as_deref().is_some_and(|id| picks.holds(id)),
        })
        .collect();

    if shown_folders.is_empty() {
        let mut sec = b.section("doctrines", known("Doctrine Mastery")).caption(known("No doctrine folders selected."));
        if let Some(gone) = chosen_folders.as_ref().and_then(|picks| picks.gone.as_ref()) {
            sec = sec.count(known(gone));
        }
        let _ = sec;
        return b.build().map_err(views::not_built);
    }

    let gone_caption = chosen_folders.as_ref().and_then(|picks| picks.gone.as_deref());
    for (idx, mut folder) in shown_folders.into_iter().enumerate() {
        folder.tracks.sort_by_key(|(ord, key, _)| (*ord, *key));
        let active = folder.tracks.iter().filter(|(_, _, cells)| cells[c.sub_name].text().is_some()).count();
        let mut section = b.section(&folder.key, folder.title);
        if !folder.tracks.is_empty() {
            let count_text = format!("{active} Of {} Active", folder.tracks.len());
            section = section.count(known(&count_text));
        }
        if idx == 0
            && let Some(gone) = gone_caption
        {
            section = section.caption(known(gone));
        }
        let _ = section;
        if folder.tracks.is_empty() && !folder.has_grand {
            let na = Value::NotApplicable(reason("No doctrine chosen"));
            b.meter(&format!("{}:none", folder.key), Who::new(known("No Doctrine Chosen")), na.clone(), na);
            continue;
        }
        for (t_ord, key, cells) in folder.tracks {
            let track_label = c
                .track_name
                .and_then(|col| cells[col].text().cloned())
                .unwrap_or_else(|| fallback_track_name(t_ord));
            if let Some(sub_name) = cells[c.sub_name].text().cloned() {
                let mut who = Who::new(sub_name);
                if let Some(art_col) = c.art
                    && let Cell::Art(art) = &cells[art_col]
                {
                    who = who.art(art.clone());
                }
                let mastery = cells[c.mastery].value().cloned().unwrap_or_else(|| Value::NotRecorded(reason("Mastery was not recorded")));
                let max = c
                    .max
                    .and_then(|col| cells[col].value().cloned())
                    .unwrap_or_else(|| Value::NotRecorded(reason("Doctrine reward thresholds were not recorded")));
                let unlocked = whole(&cells[c.unlocked]).unwrap_or(0);
                let total_steps = c.reward_count.and_then(|col| whole(&cells[col]));
                let next_name = c.next_reward.and_then(|col| cells[col].text()).and_then(TextValue::text);
                let sub = match total_steps {
                    Some(0) => track_label,
                    Some(total) if unlocked >= total => {
                        let step_word = if total == 1 { "step" } else { "steps" };
                        known(&format!("All {total} {step_word} unlocked"))
                    }
                    Some(total) => match next_name {
                        Some(next) => known(&format!("Step {} Of {total} \u{00b7} {}", unlocked + 1, next.as_str())),
                        None => known(&format!("Step {} Of {total}", unlocked + 1)),
                    },
                    None => {
                        let step_word = if unlocked == 1 { "step" } else { "steps" };
                        known(&format!("{unlocked} {step_word} unlocked"))
                    }
                };
                let mut meter = b.meter(key, who, mastery, max).sub(sub).detail(crate::detail::doctrine::DETAIL);
                if let Some(eff) = cells[c.effective].value()
                    && let Some(note) = daily_note(eff)
                {
                    meter = meter.note(note);
                }
                let mut unlocked_names = Vec::new();
                if let Some(mut ticks) = folder.rewards.remove(&t_ord) {
                    ticks.sort_by_key(|(ord, _, _)| *ord);
                    for (ord, at, label) in ticks {
                        if i64::from(ord) < unlocked
                            && let Some(name) = &label
                        {
                            unlocked_names.push(name.clone());
                        }
                        meter = meter.threshold(at, label);
                    }
                }
                meter = meter
                    .fact(UNITS_DAILY, figure_fact(cells[c.daily].value(), &Format::Number(NumberFormat::new(2).signed()), " A Day"))
                    .fact(BANKED, figure_fact(cells[c.bank].value(), &Format::Number(NumberFormat::new(2)), ""));
                if let Some(names) = named_list(&unlocked_names) {
                    meter = meter.fact(UNLOCKED, names);
                }
                if let Some(done) = c.completed.and_then(|col| cells[col].text()) {
                    meter = meter.fact(COMPLETED, done.clone());
                }
                let _ = meter;
            } else {
                let na = Value::NotApplicable(reason("No subdoctrine chosen"));
                let mut meter = b.meter(key, Who::new(known("No Subdoctrine Chosen")), na.clone(), na).sub(track_label);
                if let Some(bank) = cells[c.bank].value()
                    && let Some(note) = bank_note(bank)
                {
                    meter = meter.note(note);
                }
                if let Some(done) = c.completed.and_then(|col| cells[col].text()) {
                    meter.fact(COMPLETED, done.clone());
                }
            }
        }
    }

    b.build().map_err(views::not_built)
}

pub static DEFAULT: View = View {
    kind: "doctrine-mastery",
    view: "default",
    title: "Doctrine Mastery",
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
    use widget_data::model::RowKey;
    use widget_models::meter::col;

    use super::*;
    use crate::doctrine::tests::doctrine_campaign;
    use crate::doctrine::{DATASET, DOCTRINE_FOLDERS_DATASET};

    #[test]
    fn doctrine_mastery_view_groups_folders_marks_unknown_thresholds_and_shows_banked_mastery() {
        assert_eq!(DEFAULT.hosted(), Ok(()));
        let campaign = doctrine_campaign();
        let states = dataset_fixtures::states(&campaign, dataset::Registration::Chain(&DATASET), &DOCTRINE.instance(DOCTRINE.defaults()));
        let countries = dataset_fixtures::states(
            &campaign,
            dataset::Registration::Chain(&dataset::countries::DATASET),
            &dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults()),
        );
        let folders = dataset_fixtures::states(
            &campaign,
            dataset::Registration::Chain(&DOCTRINE_FOLDERS_DATASET),
            &DOCTRINE_FOLDERS.instance(DOCTRINE_FOLDERS.defaults()),
        );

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
            project(&options, &states[&hour], &Population::default(), &beside, hour)
        };
        let project_at = |tag: Option<&str>, hour: i32| project_with(tag, Vec::new(), hour);

        assert_eq!(project_at(None, 0).unwrap_err(), views::common::choose_country());
        assert!(project_at(Some("KZZ"), 0).unwrap_err() == views::common::country_absent());

        let empty_kqb = project_at(Some("KQB"), 0).unwrap();
        assert_eq!(empty_kqb.rows.len(), 1);

        let m = project_at(Some("KQA"), 0).unwrap();
        let name_col = m.rows.column(col::NAME).unwrap();
        let art_col = m.rows.column(col::ART).unwrap();
        let sub_col = m.rows.column(col::SUB).unwrap();
        let max_col = m.rows.column(col::MAX).unwrap();
        let note_col = m.rows.column(col::NOTE).unwrap();
        let action_col = m.rows.column(col::ACTION).unwrap();
        let tick0_col = m.rows.column(&col::tick(0)).unwrap();
        let tick2_col = m.rows.column(&col::tick(2)).unwrap();
        let tick2_label = m.rows.column(&col::tick_label(2)).unwrap();

        assert_eq!(m.rows.cell(0, name_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Field Manual \u{00b7} Spearhead Line"));

        let t0 = m.rows.position(&RowKey::from("KQA#0/f/0/t/0")).unwrap();
        assert_eq!(m.rows.cell(t0, name_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Flank Drill"));
        assert!(matches!(m.rows.cell(t0, art_col), Cell::Art(a) if a.handle.contains("GFX_zz_sub_flank")));
        assert_eq!(m.rows.cell(t0, sub_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Step 3 Of 3 \u{00b7} Deep Pursuit"));
        assert_eq!(m.rows.cell(t0, max_col).value().and_then(Value::measured), Fixed::from_i64(35_000_000, 5).ok());
        assert_eq!(m.rows.cell(t0, tick0_col).value().and_then(Value::measured), Fixed::from_i64(10_000_000, 5).ok());
        assert_eq!(m.rows.cell(t0, tick2_col).value().and_then(Value::measured), Fixed::from_i64(35_000_000, 5).ok());
        assert_eq!(m.rows.cell(t0, tick2_label).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Deep Pursuit"));
        assert_eq!(m.rows.cell(t0, note_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("+0.55 A Day"));
        assert_eq!(m.rows.cell(t0, action_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some(crate::detail::doctrine::DETAIL));
        let fact = |row: usize, label: &str| {
            let at = m.rows.columns().iter().position(|c| c.key.starts_with(col::FACT) && &*c.label == label)?;
            m.rows.cell(row, at).text().and_then(TextValue::text).map(|t| t.as_str().to_owned())
        };
        assert_eq!(fact(t0, UNITS_DAILY).as_deref(), Some("+0.45 A Day"), "the units' own gain beside the effective gain");
        assert_eq!(fact(t0, BANKED).as_deref(), Some("0"), "banked mastery on an active track");
        assert_eq!(fact(t0, UNLOCKED).as_deref(), Some("Rapid Advance, Encirclement"), "the two unlocked steps, by name");
        assert_eq!(fact(t0, COMPLETED).as_deref(), Some("Flank Drill, zz_mod_sub"));

        let t1 = m.rows.position(&RowKey::from("KQA#0/f/0/t/1")).unwrap();
        assert_eq!(m.rows.cell(t1, name_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("No Subdoctrine Chosen"));
        assert_eq!(m.rows.cell(t1, sub_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Flank Wing"));
        assert_eq!(m.rows.cell(t1, note_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("34 Banked"));
        assert_eq!(m.rows.cell(t1, action_col), &Cell::Empty);
        assert_eq!(fact(t1, COMPLETED).as_deref(), Some("Flank Drill, zz_mod_sub"), "an idle track names the folder's completed subdoctrines too");
        assert_eq!(fact(t1, UNLOCKED), None);

        let t2 = m.rows.position(&RowKey::from("KQA#0/f/0/t/2")).unwrap();
        assert!(matches!(m.rows.cell(t2, max_col), Cell::Value(Value::NotRecorded(r)) if r.as_str().contains("game content")));
        assert_eq!(m.rows.cell(t2, sub_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("1 step unlocked"));

        let f1_none = m.rows.position(&RowKey::from("folder:1:zz_air_manual:none")).expect("empty folder row");
        assert_eq!(m.rows.cell(f1_none, name_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("No Doctrine Chosen"));

        let only_air = project_with(Some("KQA"), vec!["zz_air_manual"], 0).unwrap();
        assert!(only_air.rows.position(&RowKey::from("KQA#0/f/0/t/0")).is_none());
        assert!(only_air.rows.position(&RowKey::from("folder:1:zz_air_manual:none")).is_some());
        assert!(project_with(Some("KQA"), vec!["zz_missing_folder"], 0).unwrap_err() == views::choices::chosen_gone(&FOLDERS_OPTION, true), "folders the recording lacks are gone, with the folder chooser");
    }
}
