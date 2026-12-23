use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::State;
use dataset::rows::reason;
use views::common::COUNTRIES;
use views::series::{LABELS, Labels};
use views::{Beside, Family, OptionKind, OptionSpec, Options, Population, Program, Read, Side, View};
use widget_models::bars::{BarsBuilder, BarsModel, PartSpec, Who, col};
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
pub const OPTIONS: &[OptionSpec] = &[ORDER, COUNTRIES, PICKED_SEA_REGIONS, views::chart::LEGEND, views::chart::HIDDEN];
const NO_COUNTRIES_READ: &str = "This view reads no country names (world.countries), so mine owners cannot be named.";
const UNRANKED_WHY: &str = "One or more sea regions have unrecorded mine totals at this hour.";
const TOTAL_MISSING: &str = "Mine total was not recorded for this sea region";
const PART_MISSING: &str = "Owner mine count was not recorded for this sea region";
const REGION_NAME_ABSENT: &str = "This recording does not hold this region's name";
const PICKED_NAME_ABSENT: &str = "The recording's sea regions do not name this region at this hour";
pub(crate) const NO_MINEFIELDS: &str = "No Minefields";
pub const EVERY_COUNTRY: &str = "Every Country";
pub const CHOSEN_COUNTRIES: &str = "Chosen Countries";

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
    whole: Value,
    parts: Vec<(Arc<str>, Value)>,
}

pub fn project(options: &Options, state: &State, _population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    views::recorded(state)?;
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

        entries.push(MineEntry { region, name, sort_name, whole, parts: row_parts });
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
    }

    let zero_parts: Vec<(Arc<str>, Value)> = part_cols.iter().map(|(_, _, key)| (Arc::clone(key), Value::Zero)).collect();
    let pinned = picked(options);
    pin_first(&mut entries, &pinned, None, |entry| entry.region, |region| {
        let name = sea_region_label(beside, region).unwrap_or_else(|| partial_region_name(region, PICKED_NAME_ABSENT));
        MineEntry { region, sort_name: String::new(), name, whole: Value::Zero, parts: zero_parts.clone() }
    });

    let mut b = BarsBuilder::shares(hour, "Mines", mines_format(), &part_specs);
    b.unit("Mines").legend(views::chart::legend_at(options)).hidden(options.rows(views::chart::HIDDEN.name));
    if entries.is_empty() {
        b.empty(NO_MINEFIELDS);
    }
    let mut regions = BTreeMap::new();
    for entry in entries {
        let key = entry.region.to_string();
        let pin = pinned.iter().position(|&id| id == entry.region).unwrap_or(usize::MAX);
        if regions.insert(key.clone(), (pin, entry.region)).is_none() {
            b.share_row(&key, Who::unpainted(entry.name), entry.whole, entry.parts);
        }
    }
    let mut model = b.finish().map_err(views::not_built)?;
    let rows = &mut model.rows;
    let whole = rows.column(col::WHOLE).expect("shares have totals");
    let readout = rows.column(col::READOUT).expect("shares have readouts");
    let mut unranked = false;
    for i in 0..rows.len() {
        let total = value_cell(rows.cell(i, whole), TOTAL_MISSING);
        unranked |= total.measured().is_none();
        rows.set(i, readout, Cell::Text(mines_readout(&total)));
    }
    if !by_name {
        let rank = |row: &widget_data::model::Row| {
            let (pin, region) = regions[row.key.as_str()];
            let total = row.cells[whole].value().and_then(Value::measured);
            (pin, std::cmp::Reverse(total), region)
        };
        rows.sort_by(|a, b| rank(a).cmp(&rank(b)));
        if unranked {
            model.spec.0.unranked = Some(UNRANKED_WHY.into());
        }
    }
    Valid::new(model).map_err(views::not_built)
}

pub(crate) static MINEFIELDS: View = View {
    kind: "minefields",
    view: "default",
    title: "Minefields",
    label: "Bars",
    family: Family::Bars,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Bars(project)),
};
