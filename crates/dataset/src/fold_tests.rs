use std::sync::Arc;

use replay_data::rows::{ArmyMixRow, ArmyTotalRow, CountryFactoriesRow, Recorded, TableId, TagHolderRow};
use replay_recording::cells::TableReader;
use replay_recording::columnar_frames::Recording;
use widget_core::model::{Cell, Column, RowKey, Table};
use widget_core::{Fixed, Reason, TextValue, Value};

use crate::fold::{self, Facts};
use crate::testing::{holder, recording, snapshot};
use crate::{Dataset, Identities, Identity, State, StateCodec};

fn drive(recording: &Recording, dataset: &'static Dataset, facts: &Facts, params: &[(&str, &str)], hours: u32) -> Vec<State> {
    drive_counted(recording, dataset, facts, params, hours).0
}

fn drive_counted(recording: &Recording, dataset: &'static Dataset, facts: &Facts, params: &[(&str, &str)], hours: u32) -> (Vec<State>, Vec<u64>) {
    let instance = dataset.descriptor.instance(dataset.descriptor.params(params.iter().copied()).unwrap());
    let mut fold = (dataset.open)(&instance, facts);
    let mut readers: Vec<TableReader> = dataset
        .inputs
        .iter()
        .map(|input| {
            let columns: Vec<usize> = input.columns.iter().map(|name| fold::column(input.table, name)).collect();
            let mut reader = TableReader::new(recording, 0, input.table, Some(&columns)).unwrap();
            if input.keyed {
                reader.index_keys();
            }
            reader.seek(recording, 0).unwrap();
            reader
        })
        .collect();
    let map: Vec<usize> = (0..readers.len()).collect();
    let mut before = vec![None; readers.len()];
    let mut out = Vec::new();
    let mut visits = Vec::new();
    let mut held = fold.state();
    let mut bytes = Vec::new();
    for hour in 0..hours {
        if hour > 0 {
            for reader in &mut readers {
                assert!(reader.step(recording).unwrap());
            }
        }
        let start = fold::VISITS.with(std::cell::Cell::get);
        fold.hour(&fold::Hour::new(i32::try_from(hour).unwrap(), hour == 0, &readers, &map, &before));
        bytes.clear();
        let changed = fold.take(&mut bytes);
        visits.push(fold::VISITS.with(std::cell::Cell::get) - start);
        if changed {
            timeline::Codec::apply_delta(&mut StateCodec, &mut held, &bytes).unwrap();
        }
        assert_eq!(*held, *fold.shown(), "hour {hour}: the fold's own deltas rebuild what it shows");
        out.push(fold.shown().clone());
        for (b, r) in before.iter_mut().zip(&readers) {
            *b = Some(r.status());
        }
    }
    (out, visits)
}

fn keys(state: &State) -> Vec<&str> {
    let mut keys: Vec<&str> = state.table.rows().iter().map(|r| r.key.as_str()).collect();
    keys.sort_unstable();
    keys
}

fn cell<'a>(state: &'a State, key: &str, column: &str) -> &'a Cell {
    let row = state.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("no row {key}: {:?}", keys(state)));
    state.table.cell(row, state.table.column(column).unwrap())
}

fn known(n: i64) -> Cell {
    Cell::Value(Value::known(Fixed::from(n)))
}

fn text(cell: &Cell) -> Option<&str> {
    match cell {
        Cell::Text(TextValue::Known(t)) | Cell::Text(TextValue::Partial { text: t, .. }) => Some(t.as_str()),
        _ => None,
    }
}

fn factories(id: u32, military: i64) -> CountryFactoriesRow {
    CountryFactoriesRow { country: id, military_total_raw: military * 100_000, ..Default::default() }
}

#[test]
fn every_holder_of_a_tag_is_its_own_row_keyed_by_its_slot() {
    let held = recording(6, |synthetic, hour| {
        let mut holders = vec![holder("AAA", 1, 7, 70), holder("BBB", 2, 1, 10)];
        if hour < 3 {
            holders.push(holder("AAA", 1, 3, 30));
        }
        snapshot(synthetic, TableId::TagHolders, &holders);
        snapshot(synthetic, TableId::CountryFactories, &[factories(30, 4), factories(70, 9), factories(10, 2)]);
        let totals = |slot: u32, n: i64| ArmyTotalRow { slot, owner_battalions: Recorded::Value(n), ..Default::default() };
        snapshot(synthetic, TableId::ArmyTotals, &[totals(3, 40), totals(7, 90), totals(1, 20)]);
    });
    for (dataset, column, three, seven) in [(&crate::factories::DATASET, "military.built", 4, 9), (&crate::army::DATASET, "battalions", 40, 90)] {
        let states = drive(&held, dataset, &Facts::default(), &[], 6);
        let name = dataset.descriptor.name;
        assert_eq!(keys(&states[0]), ["AAA#3", "AAA#7", "BBB#1"], "{name}: both holders of AAA are rows, neither total is dropped");
        assert_eq!((cell(&states[0], "AAA#3", column), cell(&states[0], "AAA#7", column)), (&known(three), &known(seven)), "{name}");
        assert_eq!((text(cell(&states[0], "AAA#7", "tag")), text(cell(&states[0], "BBB#1", "tag"))), (Some("AAA#7"), Some("BBB")), "{name}: the display key is qualified only while the tag is shared");
        assert_eq!(keys(&states[5]), ["AAA#7", "BBB#1"], "{name}: the sole holder keeps its slot, so AAA#7 stays resolvable");
        assert_eq!(text(cell(&states[5], "AAA#7", "tag")), Some("AAA"), "{name}");
        assert_eq!(crate::rows::holder(&states[0].table, "AAA").unwrap_err().matches("AAA#").count(), 2, "{name}: an unqualified AAA is refused while two slots hold it");
        assert_eq!(crate::rows::holder(&states[5].table, "AAA").unwrap(), states[5].table.position(&RowKey::from("AAA#7")), "{name}");
    }
}

#[test]
fn identity_is_never_carried_across_hours_where_it_was_unknown_through_the_fold() {
    let held = recording(6, |synthetic, _| {
        snapshot(synthetic, TableId::TagHolders, &[holder("AAA", 1, 7, 70)]);
        snapshot(synthetic, TableId::CountryFactories, &[factories(70, 1)]);
    });
    let mut identities = Identities::default();
    identities.known(0, 1);
    identities.known(4, 5);
    let reason = Reason::new("no name").unwrap();
    identities.push("AAA", 0, Identity { name: TextValue::from_option(Some("Alpha"), reason), paint: widget_core::model::Paint::Series(1), art: None });
    let states = drive(&held, &crate::factories::DATASET, &Facts { identities: Arc::new(identities), ..Facts::default() }, &[], 6);
    let names: Vec<&Cell> = states.iter().map(|s| cell(s, "AAA#7", "name")).collect();
    assert_eq!(text(names[0]), Some("Alpha"));
    assert!(matches!(names[2], Cell::Text(TextValue::Partial { text, .. }) if text.as_str() == "AAA"), "an unknown hour shows the tag with its reason: {:?}", names[2]);
    assert_eq!(text(names[4]), Some("Alpha"));
}

#[test]
fn why_a_breakdown_is_incomplete_is_kept_per_row_even_with_no_part_column() {
    let held = recording(2, |synthetic, _| {
        snapshot(synthetic, TableId::TagHolders, &[holder("AAA", 1, 7, 70)]);
        snapshot(synthetic, TableId::ArmyTotals, &[ArmyTotalRow { slot: 7, owner_battalions: Recorded::Value(12), ..Default::default() }]);
        snapshot::<ArmyMixRow>(synthetic, TableId::ArmyMix, &[]);
    });
    let state = &drive(&held, &crate::army::DATASET, &Facts::default(), &[], 2)[1];
    assert!(state.table.columns().iter().all(|c| !c.key.starts_with(crate::army::PART)), "no part column exists");
    assert_eq!(cell(state, "AAA#7", "battalions"), &known(12), "the total stays known");
    assert!(matches!(cell(state, "AAA#7", "composition"), Cell::Text(TextValue::NotRecorded(why)) if why.as_str().contains("not recorded")), "{:?}", cell(state, "AAA#7", "composition"));
    assert!(crate::rows::population(state).breakdown.is_some_and(|why| why.as_str().contains("not recorded")), "the view is handed why the breakdown is missing");
}

#[test]
fn readings_that_could_not_be_placed_on_a_country_reach_the_view() {
    let held = recording(2, |synthetic, hour| {
        let mut holders = vec![holder("AAA", 1, 7, 70)];
        if hour == 1 {
            holders.push(TagHolderRow { number: u32::MAX, epoch: 0, slot: 0, id: 0, tag: Vec::new() });
        }
        snapshot(synthetic, TableId::TagHolders, &holders);
        let totals = |slot: u32| ArmyTotalRow { slot, owner_battalions: Recorded::Value(5), ..Default::default() };
        snapshot(synthetic, TableId::ArmyTotals, &[totals(7), totals(8), totals(9)]);
    });
    let states = drive(&held, &crate::army::DATASET, &Facts::default(), &[], 2);
    assert!(states.iter().all(|state| state.table.column("unplaced").is_none()), "the population is held by the state, not repeated in a column");
    assert_eq!(keys(&states[0]), ["AAA#7"]);
    let (placed, unknown) = (crate::rows::population(&states[0]), crate::rows::population(&states[1]));
    assert_eq!((placed.unplaced, placed.refused.is_some()), (2, false), "the view is handed the unplaced count");
    assert_eq!((unknown.unplaced, unknown.refused.is_some()), (2, true), "and the population's refusal while a holder is unknown");
}

fn table(rows: &[(u32, i64)]) -> State {
    let mut t = Table::new(vec![Column::new("name", "name"), Column::new("battalions", "Battalions")]);
    for &(slot, n) in rows {
        t.push(RowKey::new(format!("T{slot}#{slot}")), vec![Cell::Empty, known(n)]).unwrap();
    }
    State::new(t)
}

#[test]
fn the_dataset_codec_reaches_every_state_alike_by_any_route() {
    let mut rows: Vec<(u32, i64)> = (0..40).map(|s| (s, i64::from(s) * 3)).collect();
    let mut states = vec![Arc::new(table(&rows))];
    for step in 0..30i64 {
        rows.retain(|&(slot, _)| i64::from(slot) % 7 != step % 7 || step % 3 != 0);
        for row in rows.iter_mut().filter(|r| i64::from(r.0) % 4 == step % 4) {
            row.1 += step - 13;
        }
        rows.push((100 + u32::try_from(step).unwrap(), step));
        states.push(Arc::new(table(&rows)));
    }
    timeline::check_routes(&mut StateCodec, &states).unwrap();
}

#[test]
fn a_changed_count_costs_a_few_bytes_in_a_delta() {
    let mut shown = crate::Shown::<u32>::new(vec![Column::new("name", "name"), Column::new("battalions", "Battalions")]);
    for slot in 0..200u32 {
        shown.set(slot, RowKey::new(format!("T{slot}#{slot}")), vec![Cell::Empty, known(i64::from(slot) * 50)]);
    }
    shown.take(&mut Vec::new());
    for slot in (0..200u32).step_by(4) {
        shown.set(slot, RowKey::new(format!("T{slot}#{slot}")), vec![Cell::Empty, known(i64::from(slot) * 50 + 7)]);
    }
    let mut bytes = Vec::new();
    assert!(shown.take(&mut bytes));
    let per_cell = bytes.len() as f64 / 50.0;
    assert!(per_cell <= 4.0, "{per_cell} bytes per changed cell");
}

fn row(shown: &mut crate::Shown<u32>, id: u32, tag: &str) {
    shown.set(id, RowKey::new(format!("{tag}#{id}")), vec![Cell::Empty, known(i64::from(id))]);
}

#[test]
fn readded_row_has_one_day_end_order() {
    let columns = || vec![Column::new("name", "name"), Column::new("battalions", "Battalions")];
    let (mut hourly, mut daily, mut fresh) = (crate::Shown::<u32>::new(columns()), crate::Shown::<u32>::new(columns()), crate::Shown::<u32>::new(columns()));
    for shown in [&mut hourly, &mut daily] {
        row(shown, 1, "AAA");
        row(shown, 2, "BBB");
        shown.take(&mut Vec::new());
    }
    for hour in 1..=23 {
        for shown in [&mut hourly, &mut daily] {
            match hour {
                1 => shown.remove(1),
                2 => row(shown, 1, "AAA"),
                _ => {}
            }
        }
        hourly.take(&mut Vec::new());
    }
    daily.take(&mut Vec::new());
    row(&mut fresh, 2, "BBB");
    row(&mut fresh, 1, "AAA");
    fresh.take(&mut Vec::new());
    let order = |shown: &crate::Shown<u32>| keys_in_order(shown.shown());
    assert_eq!(order(&fresh), ["AAA#1", "BBB#2"], "a fresh seed shows rows in slot order");
    assert_eq!(order(&hourly), order(&fresh), "the hourly pass shows the same order as a fresh seed");
    assert_eq!(order(&daily), order(&fresh), "the daily pass shows the same order as a fresh seed");
}

fn keys_in_order(state: &State) -> Vec<String> {
    state.table.rows().iter().map(|r| r.key.as_str().to_owned()).collect()
}

#[test]
fn missing_operands_stay_missing() {
    let mut reading: crate::factories::Reading = [Some(0); 17];
    reading[0] = Some(10 * 100_000);
    reading[1] = None;
    let counts = crate::factories::counts(&reading);
    assert_eq!((counts[0], counts[12]), (Ok(10), Ok(10)), "built needs no damage, so it stays known");
    for (at, figure) in [(1, "military.available"), (2, "military.top-bar"), (3, "military.damaged"), (13, "all.available"), (14, "all.top-bar")] {
        assert_eq!(counts[at], Err(crate::factories::Missing::NotRecorded), "{figure} is made from the damage, which was not recorded");
    }
    assert_eq!(counts[4], Ok(0), "naval needs nothing that is missing");
    let (parts, why) = crate::army::split(Some(6), &[(0, None), (1, Some(2))], 2);
    assert_eq!(parts, [None, Some(2)], "a part whose battalions were not recorded is not recorded; the others stay known");
    assert!(why.is_some(), "and the row's composition says why");
}

#[test]
fn single_change_visits_single_row() {
    use replay_journal::synthetic::{Input, Sample};
    const COUNTRIES: u32 = 1_500;
    let same = |synthetic: &mut replay_journal::synthetic::Synthetic, table| synthetic.table::<TagHolderRow>(table, Input::Same { read: true, sample: Sample::FromReadBit }).unwrap();
    let held = recording(1, |synthetic, hour| {
        let tables = [TableId::TagHolders, TableId::CountryFactories, TableId::ArmyTotals, TableId::ArmyMix];
        if hour != 0 && hour != 3 {
            tables.into_iter().for_each(|table| same(synthetic, table));
            return;
        }
        let changed = |slot: u32| i64::from(hour == 3 && slot == 700);
        let holders: Vec<TagHolderRow> = (0..COUNTRIES).map(|slot| holder(&format!("T{slot:04}"), slot, slot, 10_000 + slot)).collect();
        snapshot(synthetic, TableId::TagHolders, &holders);
        snapshot(synthetic, TableId::CountryFactories, &(0..COUNTRIES).map(|slot| factories(10_000 + slot, 5 + changed(slot))).collect::<Vec<_>>());
        snapshot(synthetic, TableId::ArmyTotals, &(0..COUNTRIES).map(|slot| ArmyTotalRow { slot, owner_battalions: Recorded::Value(9 + changed(slot)), ..Default::default() }).collect::<Vec<_>>());
        snapshot(synthetic, TableId::ArmyMix, &(0..COUNTRIES).map(|slot| ArmyMixRow { slot, attribution: 0, token: 0, battalions: 9 + changed(slot) }).collect::<Vec<_>>());
    });
    for dataset in [&crate::factories::DATASET, &crate::army::DATASET] {
        let (states, visits) = drive_counted(&held, dataset, &Facts::default(), &[], 5);
        let name = dataset.descriptor.name;
        assert_eq!(states[3].table.len(), COUNTRIES as usize, "{name}");
        assert_eq!(visits[2], 0, "{name}: a quiet hour visits no row");
        assert!(visits[3] <= 2, "{name}: one changed reading visited {} rows", visits[3]);
    }
}

#[test]
fn a_session_longer_than_one_unit_is_written_whole() {
    let mut hours = vec![crate::testing::HourPlan::recorded(Vec::new()); 730];
    hours[729] = crate::testing::HourPlan::recorded(vec![crate::testing::Op::Factories { slot: 0, military: Some(17) }]);
    let campaign = crate::testing::Plan::new(vec![crate::testing::RunPlan::new(hours)]).write();
    assert_eq!(campaign.span.last() - campaign.span.first(), 729);
    assert!(campaign.recording.run(0).unwrap().ordinals >= 730, "a 730-hour session is written whole, not cut at one unit");
}

#[test]
fn a_damaged_cell_delta_changes_nothing() {
    let base = Arc::new(table(&[(1, 10), (2, 20), (3, 30)]));
    let next = Arc::new(table(&[(1, 11), (2, 20), (3, 33)]));
    let mut bytes = Vec::new();
    timeline::Codec::encode_delta(&mut StateCodec, &base, &next, &mut bytes);
    let mut held = Arc::clone(&base);
    timeline::Codec::apply_delta(&mut StateCodec, &mut held, &bytes).unwrap();
    assert_eq!(held, next);
    let mut held = Arc::clone(&base);
    assert!(timeline::Codec::apply_delta(&mut StateCodec, &mut held, &bytes[..bytes.len() - 1]).is_err(), "a cut delta is refused");
    assert_eq!(held, base, "and changes nothing");
}
