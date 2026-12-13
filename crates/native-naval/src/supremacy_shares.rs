use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::State;
use dataset::rows::reason;
use game_model::naval_supremacy::NEGATIVE_SCORE;
use views::common::COUNTRY;
use views::series::{LABELS, Labels};
use views::{Beside, Choose, Family, OptionKind, OptionSpec, Options, Population, Program, Read, Side, View};
use widget_models::bars::{BarsBuilder, BarsModel, PartSpec, Readout, Who};
use widget_data::model::{Cell, Paint, Valid};
use widget_data::format::{NumberFormat, Percent};
use widget_data::{Fixed, Format, Text, TextValue, Value};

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
pub const OPTIONS: &[OptionSpec] = &[COUNTRY, PICKED_SEA_REGIONS, TOP_REGIONS];
pub const CHOOSE_PROMPT: &str = "Choose a country to see its naval supremacy";
pub const NO_COUNTRIES_READ: &str = "This view reads no country names (world.countries), so the chosen country cannot be resolved.";
const UNRANKED_WHY: &str = "A region's naval scores are not recorded at this hour.";
const MEASURED: &str = "Measured";
const MEASURED_TEXT: &str = "Each side's naval dominance, with the enemy's counted at no less than the sea terrain's minimum, as the game counts control";
const PART_FRIENDLY: &str = "friendly";
const PART_ENEMY: &str = "enemy";
const REGION_NAME_ABSENT: &str = "This recording does not hold this region's name";
const PICKED_NAME_ABSENT: &str = "The recording's sea regions do not name this region at this hour";
pub const CONTROL_LABEL: &str = "Control";
pub const FRIENDLY_CONTROL: &str = "Friendly control";
pub const ENEMY_CONTROL: &str = "Enemy control";
pub const CONTESTED: &str = "Contested";
pub const NO_ACTIVITY: &str = "No activity";

fn no_activity() -> TextValue {
    TextValue::Known(Text::new(NO_ACTIVITY).expect("a fixed state name is text"))
}

pub fn control_text(cell: &Cell) -> TextValue {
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

fn value_cell(cell: &Cell, fallback: &str) -> Value {
    cell.value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(fallback)))
}

pub const SHIPS: &str = "Ships";
const ENEMY_SHIPS_UNREAD: &str = "The enemy's ships here were not recorded";
const OWN_SHIPS_UNREAD: &str = "This side's own ships here were not recorded";

fn ships_readout(own: &Value, enemy: &Value) -> TextValue {
    let own_n = own.measured().filter(|f| f.scale() == 0).map(Fixed::trunc);
    let enemy_n = enemy.measured().filter(|f| f.scale() == 0).map(Fixed::trunc);
    let unread = |side: &Value, said: &str| side.reason().cloned().unwrap_or_else(|| reason(said));
    let (text, missing) = match (own_n, enemy_n) {
        (Some(o), Some(e)) => (Some(format!("{o} \u{2013} {e}")), None),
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
                .unwrap_or_else(|| reason("Ships not recorded")),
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
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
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
        let friendly = value_cell(state.table.cell(row_idx, friendly_col), CONTROL_OPERANDS_MISSING);
        let enemy = value_cell(state.table.cell(row_idx, enemy_col), CONTROL_OPERANDS_MISSING);
        let share = value_cell(state.table.cell(row_idx, share_col), SHARE_OPERANDS_MISSING);
        let own_ships = value_cell(state.table.cell(row_idx, own_ships_col), "Ships not recorded");
        let enemy_ships = value_cell(state.table.cell(row_idx, enemy_ships_col), "Ships not recorded");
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

    let friendly_paint = viewer.paint.unwrap_or(Paint::Series(0));
    let enemy_paint = if friendly_paint == Paint::Series(1) { Paint::Series(2) } else { Paint::Series(1) };
    let parts = [
        PartSpec::new(PART_FRIENDLY, format!("{} And Friends", viewer.label), friendly_paint),
        PartSpec::new(PART_ENEMY, format!("Enemies Of {}", viewer.label), enemy_paint),
    ];

    let share = Format::Number(NumberFormat::new(widget_data::format::DEFAULT_PERCENT_DECIMALS).fixed().percent(Percent::Points));
    let mut b = BarsBuilder::shares(hour, "Dominance Share", share, &parts);
    b.unit("Naval Dominance").readout_header(SHIPS).empty_because("No Active Sea Regions", &format!("{} and its enemies contest no sea region at this date", viewer.label)).status(CONTROL_LABEL);
    let measured = TextValue::Known(Text::new(MEASURED_TEXT).expect("a fixed sentence is text"));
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
        .status(entry.control)
        .fact(MEASURED, measured.clone());
    }
    b.build().map_err(views::not_built)
}

pub static SHARES: View = View {
    kind: "naval-supremacy",
    view: "shares",
    title: "Naval Supremacy",
    group: "Navy",
    label: "Shares",
    family: Family::Bars,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE_PROMPT }),
    program: Program::Stamped(views::Stamped::Bars(project)),
};

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::supremacy::{EVERY_VIEWER_SHIPS, table_columns};
    use dataset::State;
    use dataset::rows::{count, reason};
    use views::OptionValue;
    use widget_models::bars::col;
    use widget_data::model::{Cell, Column, RowKey, Table};
    use widget_data::{Fixed, Text, TextValue, Value};

    fn missing_role_paint() -> Paint {
        use std::collections::BTreeMap;
        use dataset::testing::{Campaign, holder, recording, snapshot};
        use replay_data::rows::{TableId, TagNameRow};
        use timeline::Span;

        let rec = recording(1, |s, _| {
            snapshot(s, TableId::TagNames, &[
                TagNameRow { number: 1, tag: b"KQA".to_vec() },
                TagNameRow { number: 2, tag: b"KQB".to_vec() },
            ]);
            snapshot(s, TableId::TagHolders, &[holder("KQA", 1, 1, 100), holder("KQB", 2, 1, 100)]);
        });
        let campaign = Campaign {
            facts: dataset::Facts::default(),
            recording: rec,
            stretches: vec![(0, 0, 0)],
            span: Span::new(0, 0).unwrap(),
            witnessed: BTreeMap::new(),
        };
        let instance = dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults());
        let states = dataset_fixtures::states(&campaign, dataset::Registration::Chain(&dataset::countries::DATASET), &instance);
        let col = states[&0].table.column(dataset::PAINT.key).unwrap();
        states[&0].table.cell(0, col).paint().expect("dual-tag slot carries Paint::Role")
    }

    fn known(s: &str) -> Cell {
        Cell::Text(TextValue::Known(Text::new(s).unwrap()))
    }

    fn countries_state(entries: &[(u32, &str, &str, Paint)]) -> Arc<State> {
        let mut table = Table::new(dataset::countries::COUNTRIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
        for &(slot, tag, name, paint) in entries {
            let art = Cell::Art(dataset::art::flag([tag], tag));
            table.push(RowKey::new(format!("{tag}#{slot}")), vec![known(name), Cell::Paint(paint), art, known(tag)]).unwrap();
        }
        Arc::new(State::new(table))
    }

    #[expect(clippy::too_many_arguments, reason = "synthetic table row builder for tests")]
    fn supremacy_row(
        table: &mut Table,
        viewer: Option<u32>,
        region: u32,
        name: TextValue,
        friendly: Value,
        enemy: Value,
        share: Value,
        own_ships: Value,
        enemy_ships: Value,
    ) {
        let key = match viewer {
            Some(v) => RowKey::new(format!("{v}>{region}")),
            None => RowKey::new(format!("*>{region}")),
        };
        let viewer_cell = match viewer {
            Some(v) => count(Some(i64::from(v)), None, None),
            None => Cell::Empty,
        };
        let zero = Cell::Value(Value::known(Fixed::ZERO));
        table
            .push(
                key,
                vec![
                    viewer_cell,
                    count(Some(i64::from(region)), None, None),
                    Cell::Text(name),
                    Cell::Value(friendly),
                    Cell::Value(enemy),
                    zero.clone(),
                    zero.clone(),
                    zero.clone(),
                    Cell::Value(share),
                    zero,
                    Cell::Value(own_ships),
                    Cell::Value(enemy_ships),
                ],
            )
            .unwrap();
    }

    fn fixed5(raw: i64) -> Value {
        Value::known(Fixed::from_i64(raw, 5).unwrap())
    }

    fn share_pct(raw: i64) -> Value {
        Value::known(Fixed::from_i64(raw, 3).unwrap())
    }

    fn ships(n: i64) -> Value {
        Value::known(Fixed::integer(i128::from(n)))
    }

    fn text(s: &str) -> TextValue {
        TextValue::Known(Text::new(s).unwrap())
    }

    #[test]
    fn shares_ranks_active_regions_prefers_viewer_row_over_fallback_skips_idle_and_shows_ships_readout() {
        let countries = countries_state(&[
            (4, "KQA", "Zedland", missing_role_paint()),
            (5, "KQB", "Bexmark", Paint::Series(2)),
        ]);
        let mut table = Table::new(table_columns());
        supremacy_row(&mut table, Some(4), 7, text("Outer Reef"), fixed5(300_000), fixed5(100_000), share_pct(75_000), ships(5), ships(1));
        supremacy_row(&mut table, None, 7, text("Outer Reef"), fixed5(10_000), fixed5(10_000), share_pct(50_000), Value::NotRecorded(reason(EVERY_VIEWER_SHIPS)), Value::NotRecorded(reason(EVERY_VIEWER_SHIPS)));
        supremacy_row(&mut table, None, 9, text("Glass Bight"), fixed5(0), fixed5(500_000), share_pct(0), Value::NotRecorded(reason(EVERY_VIEWER_SHIPS)), Value::NotRecorded(reason(EVERY_VIEWER_SHIPS)));
        supremacy_row(&mut table, Some(4), 11, text("Quiet Sound"), fixed5(0), fixed5(0), Value::NotApplicable(reason("No naval activity")), ships(0), ships(0));
        supremacy_row(&mut table, Some(4), 13, partial_region_name(13, "Strategic region 13 is absent"), fixed5(200_000), fixed5(200_000), share_pct(42_500), ships(3), Value::NotRecorded(reason("enemy missing")));
        supremacy_row(&mut table, Some(5), 20, text("Far Bay"), fixed5(900_000), fixed5(900_000), share_pct(50_000), ships(9), ships(9));
        let control = table.column(COL_CONTROL).unwrap();
        table.set(0, control, Cell::Value(ships(1)));
        table.set(2, control, Cell::Value(ships(2)));
        table.set(4, control, Cell::Value(Value::NotRecorded(reason("control withheld"))));

        let state = State::new(table);
        let sides = [Side::Read(countries)];
        let beside = Beside::new(SHARES.beside(), &sides);
        let options = SHARES.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA"))))]).unwrap();
        let model = project(&options, &state, &Population::default(), &beside, 100).unwrap();

        let keys: Vec<&str> = model.rows.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(keys, ["9", "7", "13"], "ranked by activity desc, tie-broken by region id asc, idle and other viewers excluded");

        let name_col = model.rows.column(col::NAME).unwrap();
        assert_eq!(model.rows.cell(1, name_col), &known("Outer Reef"));
        assert!(matches!(model.rows.cell(2, name_col), Cell::Text(TextValue::Partial { text, reason, .. }) if text.as_str() == "Region 13" && reason.as_str().contains("absent")));

        let whole_col = model.rows.column(col::WHOLE).unwrap();
        let friendly_col = model.rows.column("part:friendly").unwrap();
        let enemy_col = model.rows.column("part:enemy").unwrap();
        let readout_col = model.rows.column(col::READOUT).unwrap();

        assert_eq!(model.rows.cell(0, whole_col), &Cell::Value(share_pct(100_000)));
        assert_eq!(model.rows.cell(0, friendly_col), &Cell::Value(share_pct(0)));
        assert_eq!(model.rows.cell(0, enemy_col), &Cell::Value(share_pct(100_000)));
        assert!(matches!(model.rows.cell(0, readout_col), Cell::Text(TextValue::NotRecorded(r)) if r.as_str() == EVERY_VIEWER_SHIPS));

        assert_eq!(model.rows.cell(1, friendly_col), &Cell::Value(share_pct(75_000)));
        assert_eq!(model.rows.cell(1, enemy_col), &Cell::Value(share_pct(25_000)));
        assert_eq!(model.rows.cell(1, readout_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("5 \u{2013} 1"), "own ships then the enemy's, under their own head");
        assert_eq!(model.spec.0.readout_header.as_deref(), Some(SHIPS));

        assert_eq!(model.rows.cell(2, friendly_col), &Cell::Value(share_pct(42_500)));
        assert_eq!(model.rows.cell(2, enemy_col), &Cell::Value(share_pct(57_500)));
        assert!(matches!(model.rows.cell(2, readout_col), Cell::Text(TextValue::Partial { text, .. }) if text.as_str() == "3 Own"), "a side whose ships were not recorded is left out of the readout, which says it is partial: {:?}", model.rows.cell(2, readout_col));

        let status_col = model.rows.column(col::STATUS).unwrap();
        assert_eq!(&*model.rows.columns()[status_col].label, CONTROL_LABEL);
        assert_eq!(model.rows.cell(0, status_col), &known(ENEMY_CONTROL), "the fallback row's recorded control state");
        assert_eq!(model.rows.cell(1, status_col), &known(FRIENDLY_CONTROL), "the viewer's own row's control state, beside its shares");
        assert!(matches!(model.rows.cell(2, status_col), Cell::Text(TextValue::NotRecorded(r)) if r.as_str() == "control withheld"));

        let top2 = SHARES
            .options([
                ("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA")))),
                ("top".to_owned(), OptionValue::Count(Some(2))),
            ])
            .unwrap();
        let capped = project(&top2, &state, &Population::default(), &beside, 100).unwrap();
        let capped_keys: Vec<&str> = capped.rows.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(capped_keys, ["9", "7"]);

        let seas = sea_regions_state(&[(30, "Abyss Gate")]);
        let sides = [Side::Read(countries_state(&[(4, "KQA", "Zedland", Paint::Series(0))])), Side::Read(seas)];
        let beside = Beside::new(SHARES.beside(), &sides);
        let pinned = SHARES
            .options([
                ("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA")))),
                ("regions".to_owned(), OptionValue::Rows(vec![Arc::from("11"), Arc::from("30"), Arc::from("7")])),
                ("top".to_owned(), OptionValue::Count(Some(1))),
            ])
            .unwrap();
        let model = project(&pinned, &state, &Population::default(), &beside, 100).unwrap();
        let keys: Vec<&str> = model.rows.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(keys, ["11", "30", "7", "9"], "picked regions first in their order, idle ones kept, then the most active of the rest up to the count");
        let name_col = model.rows.column(col::NAME).unwrap();
        let whole_col = model.rows.column(col::WHOLE).unwrap();
        let status_col = model.rows.column(col::STATUS).unwrap();
        let readout_col = model.rows.column(col::READOUT).unwrap();
        assert_eq!(model.rows.cell(0, name_col), &known("Quiet Sound"));
        assert_eq!(model.rows.cell(0, whole_col), &Cell::Value(Value::Zero));
        assert_eq!(model.rows.cell(0, status_col), &known(NO_ACTIVITY));
        assert_eq!(model.rows.cell(0, readout_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("0 \u{2013} 0"));
        assert_eq!(model.rows.cell(1, name_col), &known("Abyss Gate"), "a picked region with no reading is named from the recording's sea regions");
        assert_eq!(model.rows.cell(1, whole_col), &Cell::Value(Value::Zero));
        assert_eq!(model.rows.cell(1, status_col), &known(NO_ACTIVITY));
        assert_eq!(model.rows.cell(2, status_col), &known(FRIENDLY_CONTROL));
    }

    fn sea_regions_state(entries: &[(u32, &str)]) -> Arc<State> {
        let mut table = Table::new(vec![Column::new("name", "Sea Region")]);
        for &(region, name) in entries {
            table.push(RowKey::new(region.to_string()), vec![known(name)]).unwrap();
        }
        Arc::new(State::new(table))
    }

    #[test]
    fn shares_preserves_not_recorded_regions_marks_unranked_and_refuses_missing_country_or_state() {
        let countries = countries_state(&[
            (4, "KQA", "Zedland", Paint::Series(0)),
            (6, "KQD", "DupOne", Paint::Series(1)),
            (7, "KQD", "DupTwo", Paint::Series(2)),
        ]);
        let mut table = Table::new(table_columns());
        supremacy_row(&mut table, Some(4), 7, text("Outer Reef"), fixed5(200_000), fixed5(100_000), share_pct(66_666), ships(2), ships(1));
        supremacy_row(&mut table, Some(4), 12, text("Silt Channel"), Value::NotRecorded(reason("owner unresolved")), Value::NotRecorded(reason("owner unresolved")), Value::NotRecorded(reason("owner unresolved")), ships(0), ships(0));
        supremacy_row(&mut table, Some(4), 15, partial_region_name(15, "absent"), fixed5(-50_000), fixed5(100_000), Value::NotRecorded(reason("negative dominance")), ships(1), ships(1));
        let state = State::new(table);
        let sides = [Side::Read(Arc::clone(&countries))];
        let beside = Beside::new(SHARES.beside(), &sides);

        let no_country = SHARES.options([]).unwrap();
        assert!(project(&no_country, &state, &Population::default(), &beside, 10).unwrap_err() == views::common::choose_country());

        let unknown = SHARES.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KZZ"))))]).unwrap();
        assert!(project(&unknown, &state, &Population::default(), &beside, 10).unwrap_err() == views::common::country_absent());

        let dup = SHARES.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KQD"))))]).unwrap();
        assert!(project(&dup, &state, &Population::default(), &beside, 10).unwrap_err() == views::common::shared_tag());

        let refused = State::with_missing(Table::default(), "NavalRegionControl not recorded");
        let chosen = SHARES.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA"))))]).unwrap();
        assert!(project(&chosen, &refused, &Population::default(), &beside, 10).unwrap_err().to_string().contains("NavalRegionControl"));

        let no_countries = Beside::NONE;
        assert!(project(&chosen, &state, &Population::default(), &no_countries, 10).unwrap_err().to_string().contains("world.countries"));

        let model = project(&chosen, &state, &Population::default(), &beside, 10).unwrap();
        assert!(model.spec.0.unranked.is_some());
        let keys: Vec<&str> = model.rows.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(keys, ["7", "12", "15"]);
        let whole_col = model.rows.column(col::WHOLE).unwrap();
        assert!(matches!(model.rows.cell(1, whole_col), Cell::Value(Value::NotRecorded(r)) if r.as_str().contains("owner unresolved")));
        assert!(matches!(model.rows.cell(2, whole_col), Cell::Value(Value::NotRecorded(r)) if r.as_str().contains("negative")));
    }
}
