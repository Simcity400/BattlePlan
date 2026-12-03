use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::fold::Facts;
use dataset::testing::{Campaign, recording, snapshot};
use dataset::{Registration, State};
use replay_data::rows::{AirForceTotalRow, ArmyTotalRow, CountryFactoriesRow, NavyTotalRow, Recorded, TableId, TerritoryTotalRow};
use timeline::Span;
use views::{OptionValue, Program, Side, View};
use widget_core::model::{Cell, RowKey};
use widget_core::{Fixed, Value};
use widget_table::TableCell;

use crate::casualties_tests::{COUNT, CUTS, HOURS, MISSING, ORDINARY, Variant, cell, country_rows, dealt, defaults, id, key, known, not_recorded, taken, totals};

const SHIPS_MISSING: std::ops::Range<u32> = 90..96;

fn manpower(slot: u32, h: u32) -> i64 {
    100_000 * i64::from(slot + 1) + i64::from(h)
}

fn owned(slot: u32) -> i64 {
    3 + i64::from(slot)
}

fn planes(slot: u32) -> i64 {
    40 * i64::from(slot)
}

fn ships(slot: u32) -> i64 {
    5 * i64::from(slot)
}

fn built(slot: u32) -> i64 {
    10 * i64::from(slot + 1)
}

fn campaign(variant: Variant) -> Campaign {
    let recording = recording(1, |synthetic, h| {
        let (holders, tags, links) = country_rows(variant, h);
        snapshot(synthetic, TableId::TagHolders, &holders);
        snapshot(synthetic, TableId::TagNames, &tags);
        snapshot(synthetic, TableId::CountryLinks, &links);
        let factories: Vec<CountryFactoriesRow> = (0..COUNT).map(|slot| CountryFactoriesRow { country: id(variant, slot, h), military_total_raw: built(slot) * 100_000 + 99_999, ..Default::default() }).collect();
        snapshot(synthetic, TableId::CountryFactories, &factories);
        snapshot(synthetic, TableId::CasualtyTotals, &totals(variant, h));
        if MISSING.contains(&h) {
            return;
        }
        let soldiers = (0..COUNT - 1).map(|slot| ArmyTotalRow { slot, owner_manpower: Recorded::Value(manpower(slot, h)), ..Default::default() });
        snapshot(synthetic, TableId::ArmyTotals, &soldiers.collect::<Vec<_>>());
        let mut land: Vec<TerritoryTotalRow> = (0..COUNT - 1).map(|slot| TerritoryTotalRow { slot, owned_states: Recorded::Value(owned(slot)), ..Default::default() }).collect();
        land.push(TerritoryTotalRow { slot: TerritoryTotalRow::WORLD, owned_states: Recorded::Value(999), ..Default::default() });
        snapshot(synthetic, TableId::TerritoryTotals, &land);
        let air = (0..COUNT - 1).map(|slot| AirForceTotalRow { slot, roster_planes: if slot == 1 && (20..26).contains(&h) { Recorded::NotRecorded } else { Recorded::Value(planes(slot)) }, ..Default::default() });
        snapshot(synthetic, TableId::AirForceTotals, &air.collect::<Vec<_>>());
        if !SHIPS_MISSING.contains(&h) {
            let navy = (0..COUNT - 1).filter(|&slot| slot != 2).map(|slot| NavyTotalRow { slot, roster_ships: Recorded::Value(ships(slot)), ..Default::default() });
            snapshot(synthetic, TableId::NavyTotals, &navy.collect::<Vec<_>>());
        }
    });
    let last = i32::try_from(HOURS).unwrap() - 1;
    Campaign { facts: Facts::default(), recording, stretches: vec![(0, 0, 44), (0, 50, last)], span: Span::new(0, last).unwrap(), witnessed: BTreeMap::new() }
}

fn states(registration: Registration) -> BTreeMap<i32, State> {
    bake::testing::states(&campaign(ORDINARY), registration, &defaults(registration))
}

#[test]
fn the_scoreboard_holds_each_countrys_measures_hour_by_hour() {
    let hours = states(Registration::Chain(&crate::scoreboard::DATASET));
    let at = |h: i32| hours.get(&h).unwrap_or_else(|| panic!("no state at hour {h}"));
    let ten = at(10);
    assert_eq!(ten.missing, None);
    assert_eq!(cell(ten, &key(0), "manpower"), Some(&known(manpower(0, 10))));
    assert_eq!(cell(ten, &key(4), "states"), Some(&known(owned(4))));
    assert_eq!(cell(ten, &key(3), "planes"), Some(&known(planes(3))));
    assert_eq!(cell(ten, &key(3), "ships"), Some(&known(ships(3))));
    assert_eq!(cell(ten, &key(0), "planes"), Some(&known(0)), "a recorded zero is zero");
    assert_eq!(cell(ten, &key(2), "ships"), Some(&Cell::Empty), "a country with no navy row has no figure, never zero");
    assert_eq!(ten.table.len(), 7, "every country with a row, never the whole-world territory row");
    assert!(ten.table.position(&RowKey::from(key(7).as_str())).is_none(), "a country in none of the tables is not listed");
    assert_eq!(not_recorded(cell(at(22), &key(1), "planes")).as_deref(), Some("The count of aircraft was not recorded at this hour"));
    let ships_gone = not_recorded(cell(at(92), &key(3), "ships")).expect("the ships column says why it is missing");
    assert!(ships_gone.contains("not recorded"), "the table's own refusal: {ships_gone}");
    assert_eq!(cell(at(92), &key(3), "planes"), Some(&known(planes(3))), "one missing table leaves the others");
    assert!(at(101).missing.as_deref().is_some_and(|why| why.starts_with("No scoreboard measure is known at this hour")), "got {:?}", at(101).missing);
    assert_eq!(cell(at(104), &key(0), "manpower"), Some(&known(manpower(0, 104))), "the hour after a refusal is whole again");
    assert_eq!(cell(at(65), &key(3), "manpower"), Some(&known(manpower(3, 65))), "rows follow the slot through a change of country id");
}

#[test]
fn the_scoreboard_is_keyed_by_slot_a_function_of_the_recording_and_pinned() {
    let registration = Registration::Chain(&crate::scoreboard::DATASET);
    let instance = defaults(registration);
    let stored = |variant| bake::testing::stored_digest(&campaign(variant), registration, &instance, &CUTS);
    assert_eq!(stored(Variant { ids: 9000, ..ORDINARY }), stored(ORDINARY), "the measures are keyed by slot, so other ids on the same slots store the same bytes");
    let ordinary = campaign(ORDINARY);
    bake::testing::check_dataset(&ordinary, registration, &instance, &CUTS).unwrap();
    bake::testing::check_dataset(&bake::testing::fixed_campaign(), registration, &instance, &[50, 120]).unwrap();
    bake::testing::assert_pin(&ordinary, registration, &instance, &CUTS, 1, "11901 bytes 0a0b8510a49964aefc1fbe19378df25896df7f8d3d3de34eb69feabbd219ca01");
}

fn figure(model: &widget_table::TableModel, row: &str, column: &str) -> Option<Value> {
    let at = model.rows().position(&RowKey::from(row))?;
    match model.rows().cell(at, model.column(column)?) {
        TableCell::Figure(figure) => Some(figure.value.clone()),
        _ => None,
    }
}

#[test]
fn the_scoreboard_table_joins_factories_and_casualties_and_sorts_by_factories() {
    let view: &View = &crate::scoreboard_table::TABLE;
    assert_eq!((view.kind, view.view, view.title, view.label, view.group), ("scoreboard", "default", "Scoreboard", "Table", "Overview"));
    assert_eq!(view.hosted(), Ok(()));
    let Program::Stamped(views::Stamped::Table(program)) = view.program else { panic!("the scoreboard is a table") };
    let board = states(Registration::Chain(&crate::scoreboard::DATASET)).remove(&10).unwrap();
    let factories = states(Registration::Chain(&dataset::factories::DATASET)).remove(&10).unwrap();
    let casualties = states(Registration::Chain(&crate::casualty_totals::DATASET)).remove(&10).unwrap();
    let sides = [Side::Read(Arc::new(factories)), Side::Read(Arc::new(casualties))];
    let beside = views::Beside::new(view.beside(), &sides);
    let population = dataset::rows::population(&board);
    let options = view.options([("top".to_owned(), OptionValue::Count(Some(10)))]).unwrap();
    let model = program(&options, &board, &population, &beside, 10).unwrap();
    let columns: Vec<&str> = model.columns().iter().map(|c| &*c.key).collect();
    assert!(columns.ends_with(&["factories", "manpower", "states", "dealt", "taken", "planes", "ships"]), "the old default columns in their order: {columns:?}");
    let sorted = model.column("factories").unwrap();
    assert_eq!(model.spec().sort, Some((u16::try_from(sorted).unwrap(), widget_core::Direction::Descending)), "most factories first");
    assert_eq!(model.len(), 8, "a country with factories but no other measure is listed too");
    assert_eq!(figure(&model, &key(5), "factories"), Some(Value::known(Fixed::from(built(5)))), "available factories, whole factories only");
    assert_eq!(figure(&model, &key(5), "dealt"), Some(Value::known(Fixed::from(dealt(5, 10)))));
    assert_eq!(figure(&model, &key(5), "taken"), Some(Value::known(Fixed::from(taken(5, 10)))));
    assert_eq!(figure(&model, &key(5), "manpower"), Some(Value::known(Fixed::from(manpower(5, 10)))));
    assert!(figure(&model, &key(7), "manpower").is_none_or(|value| !matches!(value, Value::Known(_) | Value::Zero)), "no measure for a country without a row");
    let without = [Side::Read(Arc::new(states(Registration::Chain(&dataset::factories::DATASET)).remove(&10).unwrap())), Side::Without(Arc::from("Casualties were not read"))];
    let model = program(&options, &board, &population, &views::Beside::new(view.beside(), &without), 10).unwrap();
    assert!(matches!(figure(&model, &key(5), "dealt"), Some(Value::NotRecorded(why)) if why.as_str() == "Casualties were not read"), "a table not read beside is not recorded, with its reason");
}
