use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::State;
use dataset::rows::reason;
use views::common::COUNTRIES;
use views::series::{LABELS, Labels};
use views::{Beside, Family, OptionKind, OptionSpec, Options, Population, Program, Read, Side, View};
use widget_models::bars::{BarsBuilder, BarsModel, PartSpec, Readout, Who};
use widget_data::model::{Cell, Paint, Valid};
use widget_data::{Fixed, Text, TextValue, Value};

use crate::sea_regions::{PICKED_SEA_REGIONS, SEA_REGIONS, picked, pin_first, sea_region_label};
use crate::mines::{COL_NAME, COL_REGION, COL_TOTAL, MINES, NEGATIVE_MINES, OVERFLOW_MINES, PART_PREFIX, mines_format, partial_region_name};

pub const ORDER: OptionSpec = OptionSpec {
    name: "order",
    label: "Sort Regions By",
    kind: OptionKind::Choice {
        choices: &[("mines", "Most Mines"), ("name", "Name")],
        default: "mines",
    },
};

pub const READS: &[Read] = &[Read { dataset: &MINES, params: &[] }, LABELS, Read { dataset: &SEA_REGIONS, params: &[] }];
pub const OPTIONS: &[OptionSpec] = &[ORDER, COUNTRIES, PICKED_SEA_REGIONS];
const NO_COUNTRIES_READ: &str = "This view reads no country names (world.countries), so mine owners cannot be named.";
const UNRANKED_WHY: &str = "One or more sea regions have unrecorded mine totals at this hour.";
const TOTAL_MISSING: &str = "Mine total was not recorded for this sea region";
const PART_MISSING: &str = "Owner mine count was not recorded for this sea region";
const REGION_NAME_ABSENT: &str = "This recording does not hold this region's name";
const PICKED_NAME_ABSENT: &str = "The recording's sea regions do not name this region at this hour";
pub const NO_MINEFIELDS: &str = "No Minefields";
pub const NONE_LAID: &str = "No country has mines in any sea region";
pub const NONE_BY_CHOSEN: &str = "None of the chosen countries has mines in any sea region";

fn u32_cell(cell: &Cell) -> Option<u32> {
    cell.value()?.measured().and_then(|f| (f.scale() == 0).then(|| u32::try_from(f.trunc()).ok()).flatten())
}

fn value_cell(cell: &Cell, fallback: &str) -> Value {
    cell.value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(fallback)))
}

fn mines_readout(whole: &Value) -> TextValue {
    let Some(fixed) = whole.measured() else {
        return TextValue::NotRecorded(whole.reason().cloned().unwrap_or_else(|| reason(TOTAL_MISSING)));
    };
    let text = if fixed == Fixed::integer(1) {
        "1 mine".to_owned()
    } else {
        format!("{fixed} mines")
    };
    match Text::new(text) {
        Ok(known) => TextValue::Known(known),
        Err(_) => TextValue::NotRecorded(reason(TOTAL_MISSING)),
    }
}

struct MineEntry {
    region: u32,
    name: TextValue,
    sort_name: String,
    sort_total: Option<Fixed>,
    whole: Value,
    parts: Vec<(Arc<str>, Value)>,
    readout: TextValue,
}

pub fn project(options: &Options, state: &State, _population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    match beside.of(&dataset::countries::COUNTRIES) {
        None => return Err(views::not_recorded(NO_COUNTRIES_READ)),
        Some(Side::Without(why)) => return Err(views::not_recorded(why)),
        Some(Side::Read(countries)) => {
            if let Some(why) = &countries.missing {
                return Err(views::not_recorded(why));
            }
        }
    }

    let labels = Labels::of(beside);
    let col = |name: &str| state.table.column(name).ok_or_else(|| format!("naval.mines is missing column {name}"));
    let region_col = col(COL_REGION).map_err(views::not_recorded)?;
    let name_col = col(COL_NAME).map_err(views::not_recorded)?;
    let total_col = col(COL_TOTAL).map_err(views::not_recorded)?;

    let chosen_tags = options.countries(COUNTRIES.name);
    let wanted_slots: Option<BTreeSet<u32>> = (!chosen_tags.is_empty()).then(|| {
        let mut slots = BTreeSet::new();
        for tag in chosen_tags {
            for slot in labels.slots(tag) {
                if let Ok(slot) = u32::try_from(slot) {
                    slots.insert(slot);
                }
            }
        }
        slots
    });

    let mut part_cols: Vec<(u32, usize, Arc<str>)> = Vec::new();
    for (idx, column) in state.table.columns().iter().enumerate() {
        let Some(rest) = column.key.strip_prefix(PART_PREFIX) else { continue };
        let Ok(slot) = rest.parse::<u32>() else { continue };
        if wanted_slots.as_ref().is_some_and(|wanted| !wanted.contains(&slot)) {
            continue;
        }
        part_cols.push((slot, idx, Arc::from(slot.to_string())));
    }

    let mut part_specs: Vec<PartSpec> = Vec::with_capacity(part_cols.len());
    for (i, (slot, _, key)) in part_cols.iter().enumerate() {
        let slot = *slot;
        let (name, paint, _) = labels.who(u64::from(slot));
        let label = name.text().map_or_else(|| format!("#{slot}"), |t| t.as_str().to_owned());
        let paint = match paint {
            Some(Paint::Role(_)) | None => Paint::Series((i % 256) as u8),
            Some(other) => other,
        };
        part_specs.push(PartSpec::new(Arc::clone(key), label, paint));
    }

    let mut entries: Vec<MineEntry> = Vec::with_capacity(state.table.len());
    let mut unranked = false;
    let filtered = wanted_slots.is_some();

    for row_idx in 0..state.table.len() {
        let Some(region) = u32_cell(state.table.cell(row_idx, region_col)) else { continue };
        let name = match state.table.cell(row_idx, name_col) {
            Cell::Text(text) => text.clone(),
            _ => partial_region_name(region, REGION_NAME_ABSENT),
        };
        let sort_name = name.text().map_or_else(|| format!("Region {region}"), |t| t.as_str().to_owned());

        let mut row_parts: Vec<(Arc<str>, Value)> = Vec::with_capacity(part_cols.len());
        let mut any_chosen_activity = false;
        let mut filtered_sum = Fixed::ZERO;
        let mut filtered_reason: Option<widget_data::Reason> = None;

        for (_, col_idx, key) in &part_cols {
            let value = value_cell(state.table.cell(row_idx, *col_idx), PART_MISSING);
            let guarded = match value.measured() {
                Some(f) if f.is_negative() => {
                    any_chosen_activity = true;
                    if filtered_reason.is_none() {
                        filtered_reason = Some(reason(NEGATIVE_MINES));
                    }
                    Value::NotRecorded(reason(NEGATIVE_MINES))
                }
                Some(f) => {
                    if f > Fixed::ZERO {
                        any_chosen_activity = true;
                    }
                    match filtered_sum.checked_add(f) {
                        Ok(next) => filtered_sum = next,
                        Err(_) if filtered_reason.is_none() => {
                            filtered_reason = Some(reason(OVERFLOW_MINES));
                        }
                        Err(_) => {}
                    }
                    value
                }
                None => {
                    any_chosen_activity = true;
                    if filtered_reason.is_none() {
                        filtered_reason = Some(value.reason().cloned().unwrap_or_else(|| reason(PART_MISSING)));
                    }
                    value
                }
            };
            row_parts.push((Arc::clone(key), guarded));
        }

        if filtered && !any_chosen_activity {
            continue;
        }

        let whole = if filtered {
            match filtered_reason {
                Some(why) => Value::NotRecorded(why),
                None if filtered_sum.is_zero() => Value::Zero,
                None => Value::known(filtered_sum),
            }
        } else {
            let raw_whole = value_cell(state.table.cell(row_idx, total_col), TOTAL_MISSING);
            match raw_whole.measured() {
                Some(f) if f.is_negative() => Value::NotRecorded(reason(NEGATIVE_MINES)),
                _ => raw_whole,
            }
        };

        let sort_total = whole.measured();
        if sort_total.is_none() {
            unranked = true;
        }
        let readout = mines_readout(&whole);
        entries.push(MineEntry { region, name, sort_name, sort_total, whole, parts: row_parts, readout });
    }

    let by_name = options.choice(ORDER.name) == "name";
    if by_name {
        entries.sort_by(|a, b| {
            a.sort_name
                .to_lowercase()
                .cmp(&b.sort_name.to_lowercase())
                .then_with(|| a.sort_name.cmp(&b.sort_name))
                .then_with(|| a.region.cmp(&b.region))
        });
    } else {
        entries.sort_by(|a, b| {
            a.sort_total
                .is_none()
                .cmp(&b.sort_total.is_none())
                .then_with(|| b.sort_total.cmp(&a.sort_total))
                .then_with(|| a.region.cmp(&b.region))
        });
    }

    let zero_parts: Vec<(Arc<str>, Value)> = part_cols.iter().map(|(_, _, key)| (Arc::clone(key), Value::Zero)).collect();
    pin_first(&mut entries, &picked(options), None, |entry| entry.region, |region| {
        let name = sea_region_label(beside, region).unwrap_or_else(|| partial_region_name(region, PICKED_NAME_ABSENT));
        MineEntry { region, sort_name: String::new(), name, sort_total: Some(Fixed::ZERO), whole: Value::Zero, parts: zero_parts.clone(), readout: mines_readout(&Value::Zero) }
    });

    let mut b = BarsBuilder::shares(hour, "Mines", mines_format(), &part_specs);
    b.unit("Mines");
    if entries.is_empty() {
        let why = match labels.names_of(chosen_tags).filter(|_| filtered) {
            Some(names) => format!("{names} {} no mines in any sea region", if chosen_tags.len() == 1 { "has" } else { "have" }),
            None if filtered => NONE_BY_CHOSEN.to_owned(),
            None => NONE_LAID.to_owned(),
        };
        b.empty_because(NO_MINEFIELDS, &why);
    }
    if unranked && !by_name {
        b.unranked(UNRANKED_WHY);
    }

    let mut seen_keys = BTreeMap::new();
    for entry in entries {
        let key = entry.region.to_string();
        if seen_keys.insert(entry.region, ()).is_some() {
            continue;
        }
        b.share_row(&key, Who::unpainted(entry.name), entry.whole, entry.parts)
            .readout(Readout::of(entry.readout));
    }
    b.build().map_err(views::not_built)
}

pub static MINEFIELDS: View = View {
    kind: "minefields",
    view: "default",
    title: "Minefields",
    group: "Navy",
    label: "Bars",
    family: Family::Bars,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Bars(project)),
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mines::{FIXED5, OWNER_EXTENT_SHORT, table_columns};
    use dataset::rows::count;
    use views::OptionValue;
    use widget_models::bars::col;
    use widget_data::model::{Column, RowKey, Table};

    fn countries_state() -> State {
        let mut table = Table::new(vec![
            Column::new("name", "Country"),
            Column::new("paint", "Paint"),
            Column::new("art", "Flag"),
            Column::new("tag", "Tag"),
        ]);
        table
            .push(
                RowKey::from("KQA#1"),
                vec![
                    Cell::Text(TextValue::Known(Text::new("Aldenmark").unwrap())),
                    Cell::Paint(Paint::Series(3)),
                    Cell::Empty,
                    Cell::Text(TextValue::Known(Text::new("KQA").unwrap())),
                ],
            )
            .unwrap();
        table
            .push(
                RowKey::from("KQB#2"),
                vec![
                    Cell::Text(TextValue::Known(Text::new("Bexholm").unwrap())),
                    Cell::Paint(Paint::Series(5)),
                    Cell::Empty,
                    Cell::Text(TextValue::Known(Text::new("KQB").unwrap())),
                ],
            )
            .unwrap();
        State::new(table)
    }

    fn sample_mines_state() -> State {
        let mut table = Table::new(table_columns(&[1, 2]));
        table
            .push(
                RowKey::from("10"),
                vec![
                    count(Some(10), None, None),
                    Cell::Text(TextValue::Known(Text::new("Zorvik Bay").unwrap())),
                    Cell::Value(Value::known(Fixed::from_i64(400_000, FIXED5).unwrap())),
                    count(Some(0), None, None),
                    Cell::Value(Value::known(Fixed::from_i64(250_000, FIXED5).unwrap())),
                    Cell::Value(Value::known(Fixed::from_i64(150_000, FIXED5).unwrap())),
                ],
            )
            .unwrap();
        table
            .push(
                RowKey::from("12"),
                vec![
                    count(Some(12), None, None),
                    Cell::Text(TextValue::Known(Text::new("Alden Strait").unwrap())),
                    Cell::Value(Value::NotRecorded(reason("1 country had unrecorded minefields here"))),
                    count(Some(1), None, None),
                    Cell::Value(Value::known(Fixed::from_i64(600_000, FIXED5).unwrap())),
                    Cell::Value(Value::NotRecorded(reason(OWNER_EXTENT_SHORT))),
                ],
            )
            .unwrap();
        State::new(table)
    }

    #[test]
    fn minefields_view_sorts_by_mines_or_name_filters_owners_and_marks_unranked() {
        assert_eq!(MINEFIELDS.hosted(), Ok(()));
        let state = sample_mines_state();
        let countries = Arc::new(countries_state());
        let sides = [Side::Read(countries)];
        let beside = Beside::new(MINEFIELDS.beside(), &sides);
        let options = MINEFIELDS.options([]).unwrap();
        let model = project(&options, &state, &Population::default(), &beside, 10).unwrap();

        assert_eq!(model.rows.len(), 2);
        assert_eq!(model.rows.rows()[0].key.as_str(), "10");
        assert_eq!(model.rows.rows()[1].key.as_str(), "12");
        assert!(model.spec.0.unranked.is_some());
        let readout_col = model.rows.column(col::READOUT).unwrap();
        assert_eq!(model.rows.cell(0, readout_col), &Cell::Text(TextValue::Known(Text::new("4 mines").unwrap())));
        assert!(matches!(model.rows.cell(1, readout_col), Cell::Text(TextValue::NotRecorded(_))));

        let by_name_opts = MINEFIELDS.options([("order".to_owned(), OptionValue::Choice(Arc::from("name")))]).unwrap();
        let by_name = project(&by_name_opts, &state, &Population::default(), &beside, 10).unwrap();
        assert_eq!(by_name.rows.rows()[0].key.as_str(), "12");
        assert_eq!(by_name.rows.rows()[1].key.as_str(), "10");

        let only_kqa_opts = MINEFIELDS.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("KQA")]))]).unwrap();
        let only_kqa = project(&only_kqa_opts, &state, &Population::default(), &beside, 10).unwrap();
        assert_eq!(only_kqa.rows.len(), 2);
        assert_eq!(only_kqa.rows.rows()[0].key.as_str(), "12");
        assert_eq!(only_kqa.rows.rows()[1].key.as_str(), "10");
        assert!(only_kqa.spec.0.unranked.is_none());
        let readout_col = only_kqa.rows.column(col::READOUT).unwrap();
        assert_eq!(only_kqa.rows.cell(0, readout_col), &Cell::Text(TextValue::Known(Text::new("6 mines").unwrap())));

        let mut seas = Table::new(vec![Column::new("name", "Sea Region")]);
        seas.push(RowKey::from("15"), vec![Cell::Text(TextValue::Known(Text::new("Quiet Reach").unwrap()))]).unwrap();
        let sides = [Side::Read(Arc::new(countries_state())), Side::Read(Arc::new(State::new(seas)))];
        let beside = Beside::new(MINEFIELDS.beside(), &sides);
        let picked_opts = MINEFIELDS.options([("regions".to_owned(), OptionValue::Rows(vec![Arc::from("15"), Arc::from("10")]))]).unwrap();
        let picked = project(&picked_opts, &state, &Population::default(), &beside, 10).unwrap();
        let keys: Vec<&str> = picked.rows.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(keys, ["15", "10", "12"], "chosen regions first in their order, an idle one kept, then the other mined regions");
        let name_col = picked.rows.column(col::NAME).unwrap();
        let whole_col = picked.rows.column(col::WHOLE).unwrap();
        assert_eq!(picked.rows.cell(0, name_col), &Cell::Text(TextValue::Known(Text::new("Quiet Reach").unwrap())));
        assert_eq!(picked.rows.cell(0, whole_col), &Cell::Value(Value::Zero), "an idle chosen region holds a known zero");
        assert_eq!(picked.rows.cell(0, picked.rows.column(col::READOUT).unwrap()), &Cell::Text(TextValue::Known(Text::new("0 mines").unwrap())));

        let said = |model: &Valid<BarsModel>| model.spec.0.empty.as_ref().map(|e| (e.label().to_owned(), e.why().map(str::to_owned)));
        let none_laid = project(&options, &State::new(Table::new(table_columns(&[1, 2]))), &Population::default(), &beside, 10).unwrap();
        assert_eq!(said(&none_laid), Some((NO_MINEFIELDS.to_owned(), Some(NONE_LAID.to_owned()))), "a complete reading with no mines says what there is none of and for whom, and nothing of the hour: a stamped model holds for every hour");
        let unchosen_opts = MINEFIELDS.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("KQC")]))]).unwrap();
        let unchosen = project(&unchosen_opts, &state, &Population::default(), &beside, 10).unwrap();
        assert_eq!((unchosen.rows.len(), said(&unchosen)), (0, Some((NO_MINEFIELDS.to_owned(), Some(NONE_BY_CHOSEN.to_owned())))), "mines outside the chosen countries are out of scope, said as such");
        assert_eq!(said(&model), None, "a view with mines has no empty state");

        let empty_beside = Beside::NONE;
        assert!(project(&options, &state, &Population::default(), &empty_beside, 10).is_err());
    }
}
