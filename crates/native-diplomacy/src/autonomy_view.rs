use std::collections::BTreeSet;

use dataset::State;
use dataset::rows::reason;
use views::common::COUNTRIES;
use views::series::{LABELS, Labels};
use views::{Beside, Family, OptionKind, OptionSpec, Options, Population, Program, Read, View};
use widget_data::format::{FormatOptions, format_value};
use widget_data::model::{Cell, Valid};
use widget_data::{Fixed, Format, NumberFormat, Text, TextValue, Value};
use widget_models::meter::{MeterBuilder, MeterModel, Who};

use crate::autonomy::{
    AUTONOMY_LEVELS, COL_LOWER, COL_OVERLORD_SLOT, COL_PROGRESS, COL_SCORE, COL_SUBJECT_SLOT, COL_TIER, COL_UPPER, NO_AUTONOMY_ROW, NO_HOLDER, NO_TIER,
};

pub static READS: &[Read] = &[Read { dataset: &AUTONOMY_LEVELS, params: &[] }, LABELS];
pub const ROLE: OptionSpec = OptionSpec {
    name: "countriesAre",
    label: "The Countries Chosen Are",
    kind: OptionKind::Choice { choices: &[("overlords", "Overlords"), ("subjects", "Subjects")], default: "overlords" },
};

pub static OPTIONS: &[OptionSpec] = &[COUNTRIES, ROLE];

const SECTION_KEY: &str = "subjects";
const SECTION_TITLE: &str = "Subjects";

fn slot_of_cell(cell: &Cell) -> Result<u32, String> {
    match cell {
        Cell::Value(v) => match v.measured() {
            Some(f) if f.scale() == 0 => u32::try_from(f.trunc()).map_err(|_| NO_HOLDER.to_owned()),
            _ => Err(v.reason().map_or_else(|| NO_HOLDER.to_owned(), |r| r.as_str().to_owned())),
        },
        _ => Err(NO_HOLDER.to_owned()),
    }
}

fn who_of(slot: &Result<u32, String>, labels: &Labels) -> Who {
    match slot {
        Ok(slot) => {
            let (name, _, art) = labels.who(u64::from(*slot));
            let mut who = Who::new(name);
            if let Some(art) = art {
                who = who.art(art);
            }
            who
        }
        Err(why) => Who::new(TextValue::NotRecorded(reason(why))),
    }
}

const BOUNDS_LABEL: &str = "Level Bounds";

fn score_text(value: &Value) -> Option<String> {
    format_value(value, &Format::Number(NumberFormat::new(1)), &FormatOptions::default()).ok().map(|f| f.drawn)
}

fn score_note(score: &Value) -> Option<TextValue> {
    match score.measured() {
        Some(_) => Text::new(score_text(score)?.as_str()).ok().map(TextValue::Known),
        None => score.reason().cloned().map(TextValue::NotRecorded),
    }
}

fn bounds(lower: &Value, upper: &Value) -> Option<TextValue> {
    lower.measured()?;
    upper.measured()?;
    let text = format!("{}\u{2013}{}", score_text(lower)?, score_text(upper)?);
    Text::new(text.as_str()).ok().map(TextValue::Known)
}

fn closeness(progress: &Value) -> Option<Fixed> {
    let value = progress.measured()?;
    let hundred = Fixed::integer(100);
    let clamped = value.max(Fixed::ZERO).min(hundred);
    let to_top = hundred.checked_sub(clamped).unwrap_or(Fixed::ZERO);
    Some(clamped.min(to_top))
}

struct MeterRow {
    key: String,
    overlord: Who,
    subject: Who,
    tier: TextValue,
    progress: Value,
    note: Option<TextValue>,
    bounds: Option<TextValue>,
    closeness: Option<Fixed>,
    sort_name: String,
}

pub fn project(options: &Options, state: &State, _population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<MeterModel>, views::Blocked> {
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let col = |name: &str| state.table.column(name).ok_or_else(|| format!("diplomacy.autonomy-levels is missing column {name}"));
    let subject_col = col(COL_SUBJECT_SLOT).map_err(views::not_recorded)?;
    let overlord_col = col(COL_OVERLORD_SLOT).map_err(views::not_recorded)?;
    let tier_col = col(COL_TIER).map_err(views::not_recorded)?;
    let score_col = col(COL_SCORE).map_err(views::not_recorded)?;
    let lower_col = col(COL_LOWER).map_err(views::not_recorded)?;
    let upper_col = col(COL_UPPER).map_err(views::not_recorded)?;
    let progress_col = col(COL_PROGRESS).map_err(views::not_recorded)?;

    let labels = Labels::of(beside);
    let chosen = options.countries(COUNTRIES.name);
    let subjects_chosen = options.choice(ROLE.name) == "subjects";
    let filter_slots: BTreeSet<u32> = chosen
        .iter()
        .flat_map(|tag| labels.slots(tag))
        .filter_map(|slot| u32::try_from(slot).ok())
        .collect();

    let mut rows: Vec<MeterRow> = Vec::with_capacity(state.table.len());
    for (row_idx, row) in state.table.rows().iter().enumerate() {
        let subject_slot = slot_of_cell(state.table.cell(row_idx, subject_col));
        let overlord_slot = slot_of_cell(state.table.cell(row_idx, overlord_col));
        let role_slot = if subjects_chosen { &subject_slot } else { &overlord_slot };
        if !chosen.is_empty() && !role_slot.as_ref().is_ok_and(|s| filter_slots.contains(s)) {
            continue;
        }
        let overlord = who_of(&overlord_slot, &labels);
        let subject = who_of(&subject_slot, &labels);
        let sort_name = subject.name.text().map(|t| t.as_str().to_owned()).unwrap_or_else(|| row.key.as_str().to_owned());
        let tier = state.table.cell(row_idx, tier_col).text().cloned().unwrap_or_else(|| TextValue::NotRecorded(reason(NO_TIER)));
        let score = state.table.cell(row_idx, score_col).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(NO_AUTONOMY_ROW)));
        let lower = state.table.cell(row_idx, lower_col).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(NO_AUTONOMY_ROW)));
        let upper = state.table.cell(row_idx, upper_col).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(NO_AUTONOMY_ROW)));
        let progress = state.table.cell(row_idx, progress_col).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(NO_AUTONOMY_ROW)));
        let note = score_note(&score);
        let bounds = bounds(&lower, &upper);
        let closeness = closeness(&progress);
        rows.push(MeterRow { key: row.key.as_str().to_owned(), overlord, subject, tier, progress, note, bounds, closeness, sort_name });
    }

    rows.sort_by(|a, b| {
        a.closeness
            .is_none()
            .cmp(&b.closeness.is_none())
            .then_with(|| a.closeness.cmp(&b.closeness))
            .then_with(|| a.sort_name.cmp(&b.sort_name))
            .then_with(|| a.key.cmp(&b.key))
    });

    let mut b = MeterBuilder::new(hour, "Within Level", Format::RecordedPercent(widget_data::format::DEFAULT_PERCENT_DECIMALS));
    b.max_label("Level ceiling").note_label("Score").ends();
    let count_text = rows.len().to_string();
    b.section(SECTION_KEY, TextValue::Known(Text::new(SECTION_TITLE).expect("fixed section title"))).count(TextValue::Known(Text::new(count_text.as_str()).expect("non-empty count")));

    let max = Value::known(Fixed::integer(100));
    for row in rows {
        let mut meter = b.pair(&row.key, row.overlord, row.subject, row.progress, max.clone()).sub(row.tier);
        if let Some(note) = row.note {
            meter = meter.note(note);
        }
        if let Some(bounds) = row.bounds {
            meter.fact(BOUNDS_LABEL, bounds);
        }
    }
    b.build().map_err(views::not_built)
}

pub static METERS: View = View {
    kind: "autonomy",
    view: "meters",
    title: "Autonomy",
    group: "Diplomacy",
    label: "Meters",
    family: Family::Meter,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Meter(project)),
};

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::autonomy::{NO_AUTONOMY_ROW, table_columns};
    use dataset::rows::{count, reason};
    use views::{OptionValue, Side};
    use widget_data::model::{Cell, Column, Paint, RowKey, Table};
    use widget_data::{Fixed, Text, TextValue, Value};
    use widget_models::meter::col;

    fn known(s: &str) -> Cell {
        Cell::Text(TextValue::Known(Text::new(s).unwrap()))
    }

    fn countries_state(entries: &[(u32, &str, &str)]) -> Arc<State> {
        let mut table = Table::new(dataset::countries::COUNTRIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
        for &(slot, tag, name) in entries {
            let art = Cell::Art(dataset::art::flag([tag], tag));
            table.push(RowKey::new(format!("{tag}#{slot}")), vec![known(name), Cell::Paint(Paint::Series(slot as u8)), art, known(tag)]).unwrap();
        }
        Arc::new(State::new(table))
    }

    fn autonomy_row(
        table: &mut Table,
        key: &str,
        subject_slot: Option<u32>,
        overlord_slot: Option<u32>,
        tier: TextValue,
        progress: Value,
        score_bounds: Option<(i64, i64, i64)>,
    ) {
        let slot_cell = |s: Option<u32>| match s {
            Some(v) => count(Some(i64::from(v)), None, None),
            None => Cell::Value(Value::NotRecorded(reason("unheld"))),
        };
        let (sc, lo, hi) = match score_bounds {
            Some((s, l, u)) => (
                Cell::Value(Value::known(Fixed::from_i64(s, 5).unwrap())),
                Cell::Value(Value::known(Fixed::from_i64(l, 5).unwrap())),
                Cell::Value(Value::known(Fixed::from_i64(u, 5).unwrap())),
            ),
            None => (
                Cell::Value(Value::NotRecorded(reason(NO_AUTONOMY_ROW))),
                Cell::Value(Value::NotRecorded(reason(NO_AUTONOMY_ROW))),
                Cell::Value(Value::NotRecorded(reason(NO_AUTONOMY_ROW))),
            ),
        };
        table
            .push(
                RowKey::new(key),
                vec![slot_cell(subject_slot), slot_cell(overlord_slot), Cell::Text(tier.clone()), Cell::Text(tier), sc, lo, hi, Cell::Value(progress)],
            )
            .unwrap();
    }

    #[test]
    fn meters_orders_closest_to_change_first_puts_missing_last_and_shows_pair_identities() {
        let countries = countries_state(&[
            (0, "KQA", "Zedland"),
            (1, "KQB", "Midmark"),
            (2, "KQC", "Unreadia"),
            (3, "KQD", "Neartop"),
            (4, "KQE", "Nearlow"),
            (5, "KQF", "Overtop"),
        ]);
        let mut table = Table::new(table_columns());
        let tier = TextValue::Known(Text::new("Vassal Band").unwrap());
        autonomy_row(&mut table, "10>11", Some(1), Some(0), tier.clone(), Value::known(Fixed::from_i64(50_000, 3).unwrap()), Some((500_000, 0, 1_000_000)));
        autonomy_row(&mut table, "10>12", Some(2), Some(0), TextValue::NotRecorded(reason(NO_AUTONOMY_ROW)), Value::NotRecorded(reason(NO_AUTONOMY_ROW)), None);
        autonomy_row(&mut table, "10>13", Some(3), Some(0), tier.clone(), Value::known(Fixed::from_i64(97_000, 3).unwrap()), Some((970_000, 0, 1_000_000)));
        autonomy_row(&mut table, "10>14", Some(4), Some(0), tier.clone(), Value::known(Fixed::from_i64(1_000, 3).unwrap()), Some((10_000, 0, 1_000_000)));
        autonomy_row(&mut table, "10>15", Some(5), Some(0), tier, Value::known(Fixed::from_i64(150_000, 3).unwrap()), Some((1_500_000, 0, 1_000_000)));

        let state = State::new(table);
        let sides = [Side::Read(countries)];
        let beside = Beside::new(METERS.beside(), &sides);
        let options = METERS.options([]).unwrap();
        let model = project(&options, &state, &Population::default(), &beside, 100).unwrap();

        let keys: Vec<&str> = model.rows.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(keys, ["subjects", "10>15", "10>14", "10>13", "10>11", "10>12"]);
        let val_col = model.rows.column(col::VALUE).unwrap();
        assert!(matches!(model.rows.cell(5, val_col), Cell::Value(Value::NotRecorded(r)) if r.as_str() == NO_AUTONOMY_ROW));
        let pair_col = model.rows.column(col::PAIR).unwrap();
        assert_eq!(model.rows.cell(1, pair_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Overtop"));
        assert!(model.spec.0.ends);
    }

    #[test]
    fn meters_filters_by_chosen_country_and_handles_empty_or_refused() {
        let countries = countries_state(&[(0, "KQA", "Zedland"), (1, "KQB", "Bexmark"), (2, "KQC", "Qorval"), (3, "KQD", "Trelisk")]);
        let mut table = Table::new(table_columns());
        let tier = TextValue::Known(Text::new("Vassal Band").unwrap());
        autonomy_row(&mut table, "10>11", Some(1), Some(0), tier.clone(), Value::known(Fixed::from_i64(40_000, 3).unwrap()), Some((400_000, 0, 1_000_000)));
        autonomy_row(&mut table, "20>21", Some(3), Some(2), tier, Value::known(Fixed::from_i64(80_000, 3).unwrap()), Some((800_000, 0, 1_000_000)));

        let state = State::new(table);
        let sides = [Side::Read(Arc::clone(&countries))];
        let beside = Beside::new(METERS.beside(), &sides);
        let options = METERS.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("KQA")]))]).unwrap();
        let model = project(&options, &state, &Population::default(), &beside, 100).unwrap();
        let keys: Vec<&str> = model.rows.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(keys, ["subjects", "10>11"]);
        let subject_kqb = |role: &str| {
            let options = METERS.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("KQB")])), ("countriesAre".to_owned(), OptionValue::Choice(Arc::from(role)))]).unwrap();
            project(&options, &state, &Population::default(), &beside, 100).unwrap().rows.rows().iter().map(|r| r.key.as_str().to_owned()).collect::<Vec<_>>()
        };
        assert_eq!(subject_kqb("overlords"), ["subjects"], "a chosen country is an overlord unless subjects are chosen");
        assert_eq!(subject_kqb("subjects"), ["subjects", "10>11"], "chosen as a subject, its own relation shows");

        let empty_state = State::new(Table::new(table_columns()));
        let all_options = METERS.options([]).unwrap();
        let empty_model = project(&all_options, &empty_state, &Population::default(), &beside, 100).unwrap();
        assert_eq!(empty_model.rows.len(), 1, "section heading with zero subjects");

        let refused = State::with_missing(Table::default(), "Subjects not recorded at this hour");
        assert!(project(&all_options, &refused, &Population::default(), &beside, 100).unwrap_err().to_string().contains("Subjects not recorded"));
    }
}
