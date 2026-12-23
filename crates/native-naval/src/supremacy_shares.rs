use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::State;
use dataset::rows::{label, reason};
use game_model::naval_supremacy::NEGATIVE_SCORE;
use views::common::COUNTRY;
use views::series::{LABELS, Labels};
use views::{Beside, Choose, Family, OptionKind, OptionSpec, Options, Population, Program, Read, Side, View};
use widget_models::bars::{BarsBuilder, BarsModel, PartSpec, Readout, Who};
use widget_data::model::{Cell, Paint, Valid};
use widget_data::format::{NumberFormat, Percent};
use widget_data::{Fixed, Format, Reason, Text, TextValue, Value};

use crate::sea_regions::{PICKED_SEA_REGIONS, SEA_REGIONS, picked, pin_first, sea_region_label};
use crate::supremacy::{
    ABSENT, COL_CONTROL, COL_ENEMY, COL_ENEMY_SHIPS, COL_FRIENDLY, COL_NAME, COL_OWN_SHIPS, COL_REGION, COL_SHARE, COL_VIEWER, CONTROL_OPERANDS_MISSING, SHARE_OPERANDS_MISSING, SUPREMACY, partial_region_name,
};

pub const TOP_REGIONS: OptionSpec = OptionSpec {
    name: "top",
    label: "Most Active Regions Shown",
    kind: OptionKind::Count { min: 1, max: 1_500, default: Some(7) },
};

pub const READS: &[Read] = &[Read { dataset: &SUPREMACY, params: &[] }, LABELS, Read { dataset: &SEA_REGIONS, params: &[] }];
pub const OPTIONS: &[OptionSpec] = &[COUNTRY, PICKED_SEA_REGIONS, TOP_REGIONS, views::chart::LEGEND, views::chart::HIDDEN];
pub const CHOOSE_PROMPT: &str = "Choose a country to see its naval supremacy";
pub const NO_COUNTRIES_READ: &str = "This view reads no country names (world.countries), so the chosen country cannot be resolved.";
const UNRANKED_WHY: &str = "A region's naval scores are not recorded at this hour.";
const PART_FRIENDLY: &str = "friendly";
const PART_ENEMY: &str = "enemy";
const REGION_NAME_ABSENT: &str = "This recording does not hold this region's name";
const PICKED_NAME_ABSENT: &str = "The recording's sea regions do not name this region at this hour";
pub(crate) const CONTROL_LABEL: &str = "Control";
pub(crate) const FRIENDLY_PAINT: Paint = Paint::Series(0);
pub(crate) const ENEMY_PAINT: Paint = Paint::Series(1);
pub(crate) const FRIENDLY_CONTROL: &str = "Friendly control";
pub(crate) const ENEMY_CONTROL: &str = "Enemy control";
pub(crate) const CONTESTED: &str = "Contested";
pub const NO_ACTIVITY: &str = "No activity";

fn no_activity() -> TextValue {
    TextValue::Known(Text::new(NO_ACTIVITY).expect("a fixed state name is text"))
}

pub(crate) fn control_text(cell: &Cell) -> TextValue {
    let named = match cell.value() {
        Some(value) => match value.measured().filter(|f| f.scale() == 0).map(Fixed::trunc) {
            Some(0) => Ok(CONTESTED),
            Some(1) => Ok(FRIENDLY_CONTROL),
            Some(2) => Ok(ENEMY_CONTROL),
            _ => Err(value.reason().cloned().unwrap_or_else(|| reason(CONTROL_OPERANDS_MISSING))),
        },
        None => Err(reason(CONTROL_OPERANDS_MISSING)),
    };
    match named {
        Ok(name) => TextValue::Known(Text::new(name).expect("a fixed control name is text")),
        Err(why) => TextValue::NotRecorded(why),
    }
}

pub struct Viewer {
    pub slot: u32,
    pub label: String,
    pub paint: Option<Paint>,
}

pub fn resolve_viewer(options: &Options, beside: &Beside<'_>) -> Result<Viewer, views::Blocked> {
    let Some(tag) = options.country(COUNTRY.name) else {
        return Err(views::common::choose_country());
    };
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
    let slots = labels.slots(tag);
    let slot = match slots.as_slice() {
        [] => return Err(views::common::country_absent()),
        [one] => u32::try_from(*one).map_err(|_| format!("world.countries slot {one} does not fit a country slot")).map_err(views::not_recorded)?,
        [_, _, ..] => return Err(views::common::shared_tag()),
    };
    let (name, paint, _) = labels.who(u64::from(slot));
    let label = name.text().map_or_else(|| tag.to_owned(), |t| t.as_str().to_owned());
    let paint = match paint {
        Some(Paint::Role(_)) | None => None,
        Some(other) => Some(other),
    };
    Ok(Viewer { slot, label, paint })
}

fn u32_cell(cell: &Cell) -> Option<u32> {
    cell.value()?.measured().and_then(|f| (f.scale() == 0).then(|| u32::try_from(f.trunc()).ok()).flatten())
}

fn value_cell(cell: &Cell, fallback: Reason) -> Value {
    cell.value().cloned().unwrap_or(Value::NotRecorded(fallback))
}

pub const SHIPS: &str = "Own / Enemy";
const SHIPS_NOT_RECORDED: &str = "Ships not recorded";
const ENEMY_SHIPS_UNREAD: &str = "The enemy's ships here were not recorded";
const OWN_SHIPS_UNREAD: &str = "This side's own ships here were not recorded";

fn ships_readout(own: &Value, enemy: &Value) -> TextValue {
    let own_n = own.measured().filter(|f| f.scale() == 0).map(Fixed::trunc);
    let enemy_n = enemy.measured().filter(|f| f.scale() == 0).map(Fixed::trunc);
    let unread = |side: &Value, said: &str| side.reason().cloned().unwrap_or_else(|| reason(said));
    let (text, missing) = match (own_n, enemy_n) {
        (Some(o), Some(e)) => (Some(format!("{o} / {e}")), None),
        (Some(o), None) => (Some(format!("{o} Own")), Some(unread(enemy, ENEMY_SHIPS_UNREAD))),
        (None, Some(e)) => (Some(format!("{e} Enemy")), Some(unread(own, OWN_SHIPS_UNREAD))),
        (None, None) => (None, None),
    };
    match (text.and_then(|s| Text::new(s).ok()), missing) {
        (Some(text), Some(reason)) => TextValue::Partial { text, reason, bound: widget_data::Bound::Partial },
        (Some(known), None) => TextValue::Known(known),
        (None, _) => TextValue::NotRecorded(
            own.reason()
                .or_else(|| enemy.reason())
                .cloned()
                .unwrap_or_else(|| label(SHIPS_NOT_RECORDED)),
        ),
    }
}

struct ShareEntry {
    region: u32,
    name: TextValue,
    activity: Option<Fixed>,
    whole: Value,
    friendly: Value,
    enemy: Value,
    readout: TextValue,
    control: TextValue,
}

fn share_parts(share: &Value) -> (Value, Value, Value) {
    let hundred = Fixed::from_i64(100_000, 3).expect("100.000% fits Fixed");
    if let Some(s) = share.measured()
        && !s.is_negative()
        && let Ok(rest) = hundred.checked_sub(s)
        && !rest.is_negative()
    {
        return (Value::known(hundred), Value::known(s), Value::known(rest));
    }
    let why = share.reason().cloned().unwrap_or_else(|| reason(SHARE_OPERANDS_MISSING));
    let bad = Value::NotRecorded(why);
    (bad.clone(), bad.clone(), bad)
}

pub fn project(options: &Options, state: &State, _population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    views::recorded(state)?;
    let viewer = resolve_viewer(options, beside)?;
    let col = |name: &str| state.table.column(name).ok_or_else(|| format!("naval.supremacy is missing column {name}"));
    let viewer_col = col(COL_VIEWER).map_err(views::not_recorded)?;
    let region_col = col(COL_REGION).map_err(views::not_recorded)?;
    let name_col = col(COL_NAME).map_err(views::not_recorded)?;
    let friendly_col = col(COL_FRIENDLY).map_err(views::not_recorded)?;
    let enemy_col = col(COL_ENEMY).map_err(views::not_recorded)?;
    let share_col = col(COL_SHARE).map_err(views::not_recorded)?;
    let own_ships_col = col(COL_OWN_SHIPS).map_err(views::not_recorded)?;
    let enemy_ships_col = col(COL_ENEMY_SHIPS).map_err(views::not_recorded)?;
    let control_col = col(COL_CONTROL).map_err(views::not_recorded)?;

    let mut own_rows: BTreeMap<u32, usize> = BTreeMap::new();
    let mut every_rows: BTreeMap<u32, usize> = BTreeMap::new();
    for row_idx in 0..state.table.len() {
        let Some(region) = u32_cell(state.table.cell(row_idx, region_col)) else { continue };
        match state.table.cell(row_idx, viewer_col) {
            Cell::Empty => {
                every_rows.insert(region, row_idx);
            }
            cell => {
                if u32_cell(cell) == Some(viewer.slot) {
                    own_rows.insert(region, row_idx);
                }
            }
        }
    }

    let picked = picked(options);
    let regions: BTreeSet<u32> = own_rows.keys().chain(every_rows.keys()).copied().collect();
    let mut entries: Vec<ShareEntry> = Vec::with_capacity(regions.len());
    let mut unranked = false;
    for region in regions {
        let row_idx = own_rows.get(&region).copied().or_else(|| every_rows.get(&region).copied()).expect("region from union");
        let name = match state.table.cell(row_idx, name_col) {
            Cell::Text(text) => text.clone(),
            _ => partial_region_name(region, REGION_NAME_ABSENT),
        };
        let friendly = value_cell(state.table.cell(row_idx, friendly_col), reason(CONTROL_OPERANDS_MISSING));
        let enemy = value_cell(state.table.cell(row_idx, enemy_col), reason(CONTROL_OPERANDS_MISSING));
        let share = value_cell(state.table.cell(row_idx, share_col), reason(SHARE_OPERANDS_MISSING));
        let own_ships = value_cell(state.table.cell(row_idx, own_ships_col), label(SHIPS_NOT_RECORDED));
        let enemy_ships = value_cell(state.table.cell(row_idx, enemy_ships_col), label(SHIPS_NOT_RECORDED));
        let readout = ships_readout(&own_ships, &enemy_ships);
        let control = control_text(state.table.cell(row_idx, control_col));

        match (friendly.measured(), enemy.measured()) {
            (Some(f), Some(e)) => {
                if f <= Fixed::ZERO && e <= Fixed::ZERO {
                    if picked.contains(&region) {
                        entries.push(ShareEntry { region, name, activity: None, whole: Value::Zero, friendly: Value::Zero, enemy: Value::Zero, readout, control: no_activity() });
                    }
                    continue;
                }
                if f.is_negative() || e.is_negative() {
                    unranked = true;
                    let (whole, part_f, part_e) = if share.measured().is_some() {
                        share_parts(&share)
                    } else {
                        let bad = Value::NotRecorded(share.reason().cloned().unwrap_or_else(|| reason(NEGATIVE_SCORE)));
                        (bad.clone(), bad.clone(), bad)
                    };
                    entries.push(ShareEntry { region, name, activity: None, whole, friendly: part_f, enemy: part_e, readout, control });
                    continue;
                }
                let activity = match f.checked_add(e) {
                    Ok(total) => Some(total),
                    Err(_) => {
                        unranked = true;
                        None
                    }
                };
                let (whole, part_f, part_e) = share_parts(&share);
                entries.push(ShareEntry { region, name, activity, whole, friendly: part_f, enemy: part_e, readout, control });
            }
            _ => {
                unranked = true;
                let why = share
                    .reason()
                    .or_else(|| friendly.reason())
                    .or_else(|| enemy.reason())
                    .cloned()
                    .unwrap_or_else(|| reason(CONTROL_OPERANDS_MISSING));
                let bad = Value::NotRecorded(why);
                entries.push(ShareEntry {
                    region,
                    name,
                    activity: None,
                    whole: bad.clone(),
                    friendly: bad.clone(),
                    enemy: bad,
                    readout,
                    control,
                });
            }
        }
    }

    entries.sort_by(|a, b| {
        a.activity
            .is_none()
            .cmp(&b.activity.is_none())
            .then_with(|| b.activity.cmp(&a.activity))
            .then_with(|| a.region.cmp(&b.region))
    });
    pin_first(&mut entries, &picked, options.count(TOP_REGIONS.name), |entry| entry.region, |region| ShareEntry {
        region,
        name: sea_region_label(beside, region).unwrap_or_else(|| partial_region_name(region, PICKED_NAME_ABSENT)),
        activity: None,
        whole: Value::Zero,
        friendly: Value::Zero,
        enemy: Value::Zero,
        readout: TextValue::NotRecorded(reason(ABSENT)),
        control: no_activity(),
    });

    let parts = [
        PartSpec::new(PART_FRIENDLY, format!("{} And Friends", viewer.label), FRIENDLY_PAINT),
        PartSpec::new(PART_ENEMY, format!("Enemies Of {}", viewer.label), ENEMY_PAINT),
    ];

    let share = Format::Number(NumberFormat::new(widget_data::format::DEFAULT_PERCENT_DECIMALS).fixed().percent(Percent::Points));
    let mut b = BarsBuilder::shares(hour, "Dominance Share", share, &parts);
    b.unit("Naval Dominance").readout_header(SHIPS).empty("No Active Sea Regions").status(CONTROL_LABEL).legend(views::chart::legend_at(options)).hidden(options.rows(views::chart::HIDDEN.name));
    if unranked {
        b.unranked(UNRANKED_WHY);
    }
    for entry in entries {
        let key = entry.region.to_string();
        b.share_row(
            &key,
            Who::unpainted(entry.name),
            entry.whole,
            [(Arc::from(PART_FRIENDLY), entry.friendly), (Arc::from(PART_ENEMY), entry.enemy)],
        )
        .readout(Readout::of(entry.readout))
        .status(entry.control);
    }
    b.build().map_err(views::not_built)
}

pub(crate) static SHARES: View = View {
    kind: "naval-supremacy",
    view: "shares",
    title: "Naval Supremacy",
    label: "Shares",
    family: Family::Bars,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE_PROMPT }),
    program: Program::Stamped(views::Stamped::Bars(project)),
};
