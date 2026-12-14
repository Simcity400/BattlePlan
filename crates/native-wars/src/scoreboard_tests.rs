use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::fold::Facts;
use dataset::testing::{Campaign, recording, snapshot};
use dataset::{Registration, State};
use replay_data::rows::{
    AirForceTotalRow, ArmyTotalRow, CountryFactoriesRow, CountryNukeTotalRow, CountryRow, CountryStabilityRow, NavyTotalRow, ProducedValueRow, Recorded, TableId, TerritoryTotalRow,
};
use timeline::Span;
use views::{OptionValue, Program, Side, View};
use widget_data::model::{Cell, RowKey};
use widget_data::{Fixed, Value};
use widget_models::table::TableCell;

use crate::casualties_tests::{COUNT, HOURS, MISSING, ORDINARY, Variant, cell, country_rows, dealt, defaults, id, key, known, lifetimes, not_recorded, tag, taken, totals};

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

fn power(slot: u32) -> i64 {
    1_234_567 * i64::from(slot + 1)
}

fn stability(slot: u32) -> i64 {
    40_000 + 1_250 * i64::from(slot)
}

fn produced(slot: u32, h: u32) -> i64 {
    500 * i64::from(slot) + i64::from(h)
}

fn decimal(raw: i64, scale: u8) -> Cell {
    Cell::Value(Value::known(Fixed::new(i128::from(raw), scale).unwrap()))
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
        snapshot(synthetic, TableId::CasualtyLifetimes, &lifetimes(variant, h));
        let countries: Vec<CountryRow> = (0..COUNT)
            .map(|slot| CountryRow { id: id(variant, slot, h), canonical_slot: slot, political_power_raw: (slot != 4).then(|| power(slot)), command_power_raw: 2 * power(slot), ..Default::default() })
            .collect();
        snapshot(synthetic, TableId::Countries, &countries);
        let steady: Vec<CountryStabilityRow> = (0..COUNT - 1)
            .map(|slot| CountryStabilityRow { country: id(variant, slot, h), stability: Recorded::Value(stability(slot)), war_support: Recorded::Value(stability(slot) + 7), max_command_power: Recorded::NotRecorded })
            .collect();
        snapshot(synthetic, TableId::CountryStability, &steady);
        let nukes: Vec<CountryNukeTotalRow> = (0..COUNT - 1).filter(|&slot| slot != 2).map(|slot| CountryNukeTotalRow { country: id(variant, slot, h), total: Recorded::Value(i64::from(slot)), ready: Recorded::Value(0) }).collect();
        snapshot(synthetic, TableId::CountryNukeTotals, &nukes);
        let mut output: Vec<ProducedValueRow> = (0..COUNT - 1)
            .flat_map(|slot| {
                let whole = ProducedValueRow { country: id(variant, slot, h), archetype: ProducedValueRow::WHOLE, units_without_refits: if slot == 6 { Recorded::NotRecorded } else { Recorded::Value(produced(slot, h)) }, ..Default::default() };
                [ProducedValueRow { archetype: 7, units_without_refits: Recorded::Value(1), ..whole.clone() }, whole]
            })
            .collect();
        output.push(ProducedValueRow { country: ProducedValueRow::CLOCK, archetype: 0, units_without_refits: Recorded::Value(99), ..Default::default() });
        snapshot(synthetic, TableId::ProducedValues, &output);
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
    dataset_fixtures::states(&campaign(ORDINARY), registration, &defaults(registration))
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
    assert_eq!(cell(ten, &key(3), "political-power"), Some(&decimal(power(3), 5)), "political power in points, from hundred-thousandths");
    assert_eq!(cell(ten, &key(3), "command-power"), Some(&decimal(2 * power(3), 5)));
    assert_eq!(cell(ten, &key(3), "stability"), Some(&decimal(stability(3), 3)), "stability in percent, from thousandths of a percent");
    assert_eq!(cell(ten, &key(3), "war-support"), Some(&decimal(stability(3) + 7, 3)));
    assert_eq!(cell(ten, &key(3), "nukes"), Some(&known(3)));
    assert_eq!(cell(ten, &key(0), "nukes"), Some(&known(0)), "a recorded zero is zero");
    assert_eq!(cell(ten, &key(2), "nukes"), Some(&Cell::Empty), "a country with no nuclear row has no figure, never zero");
    assert_eq!(cell(ten, &key(3), "produced"), Some(&known(produced(3, 10))), "the country's whole total, never one type's");
    assert_eq!(not_recorded(cell(ten, &key(6), "produced")).as_deref(), Some("The count of equipment produced was not recorded at this hour"));
    assert_eq!(not_recorded(cell(ten, &key(4), "political-power")).as_deref(), Some("Political power was not recorded at this hour"));
    assert_eq!(cell(at(65), &key(3), "political-power"), Some(&decimal(power(3), 5)), "a reading keyed by country id follows the slot through a change of id");
    assert_eq!(cell(at(65), &key(3), "produced"), Some(&known(produced(3, 65))));
    assert_eq!(ten.table.len(), 7, "the id-keyed tables fill cells and never list a country of their own");
}

#[test]
fn the_scoreboard_is_keyed_by_slot_a_function_of_the_recording_and_pinned() {
    let registration = Registration::Chain(&crate::scoreboard::DATASET);
    let instance = defaults(registration);
    let stored = |variant| dataset_fixtures::folded(&campaign(variant), registration, &instance);
    assert_eq!(stored(Variant { ids: 9000, ..ORDINARY }), stored(ORDINARY), "the measures are keyed by slot, so other ids on the same slots store the same bytes");
}

fn figure(model: &widget_models::table::TableModel, row: &str, column: &str) -> Option<Value> {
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
    assert_eq!(model.spec().sort, Some((u16::try_from(sorted).unwrap(), widget_data::Direction::Descending)), "most factories first");
    assert_eq!(model.len(), 8, "a country with factories but no other measure is listed too");
    assert_eq!(figure(&model, &key(5), "factories"), Some(Value::known(Fixed::from(built(5)))), "available factories, whole factories only");
    assert_eq!(figure(&model, &key(5), "dealt"), Some(Value::known(Fixed::from(dealt(5, 10)))));
    assert_eq!(figure(&model, &key(5), "taken"), Some(Value::known(Fixed::from(taken(5, 10)))));
    assert_eq!(figure(&model, &key(5), "manpower"), Some(Value::known(Fixed::from(manpower(5, 10)))));
    assert!(figure(&model, &key(7), "manpower").is_none_or(|value| !matches!(value, Value::Known(_) | Value::Zero)), "no measure for a country without a row");
    let without = [Side::Read(Arc::new(states(Registration::Chain(&dataset::factories::DATASET)).remove(&10).unwrap())), Side::Without(Arc::from("Casualties were not read"))];
    let model = program(&options, &board, &population, &views::Beside::new(view.beside(), &without), 10).unwrap();
    assert!(matches!(figure(&model, &key(5), "dealt"), Some(Value::NotRecorded(why)) if why.as_str() == "Casualties were not read"), "a table not read beside is not recorded, with its reason");

    let six = ["showEquipmentProduced", "showPoliticalPower", "showCommandPower", "showStability", "showWarSupport", "showNukes"].map(|name| (name.to_owned(), OptionValue::Toggle(true)));
    let options = view.options(six.into_iter().chain([("rankBy".to_owned(), OptionValue::Choice(Arc::from("political-power")))])).unwrap();
    let factories = states(Registration::Chain(&dataset::factories::DATASET)).remove(&10).unwrap();
    let sides = [Side::Read(Arc::new(factories)), Side::Read(Arc::new(states(Registration::Chain(&crate::casualty_totals::DATASET)).remove(&10).unwrap()))];
    let model = program(&options, &board, &population, &views::Beside::new(view.beside(), &sides), 10).unwrap();
    let columns: Vec<&str> = model.columns().iter().map(|c| &*c.key).collect();
    assert!(columns.ends_with(&["ships", "produced", "political-power", "command-power", "stability", "war-support", "nukes"]), "the old optional columns after the defaults, in the old order: {columns:?}");
    let ranked = model.column("political-power").unwrap();
    assert_eq!(model.spec().sort, Some((u16::try_from(ranked).unwrap(), widget_data::Direction::Descending)), "ranked by political power");
    assert_eq!(model.columns()[ranked].format, widget_data::Format::Decimal1);
    assert_eq!(model.columns()[model.column("stability").unwrap()].format, widget_data::Format::RecordedPercent(0), "stability shows the whole percent the game shows");
    assert_eq!(figure(&model, &key(5), "political-power"), Some(Value::known(Fixed::new(i128::from(power(5)), 5).unwrap())));
    assert_eq!(figure(&model, &key(5), "war-support"), Some(Value::known(Fixed::new(i128::from(stability(5) + 7), 3).unwrap())));
    assert_eq!(figure(&model, &key(5), "produced"), Some(Value::known(Fixed::from(produced(5, 10)))));
    assert_eq!(figure(&model, &key(5), "nukes"), Some(Value::known(Fixed::from(5))));
    let default = view.options(std::iter::empty()).unwrap();
    let model = program(&default, &board, &population, &views::Beside::new(view.beside(), &sides), 10).unwrap();
    assert!(model.column("nukes").is_none(), "the six are off until chosen, as in the old scoreboard");
    let follow = view.options([("follow".to_owned(), OptionValue::Country(Some(Arc::from(tag(5).as_str()))))]).unwrap();
    let model = program(&follow, &board, &population, &views::Beside::new(view.beside(), &sides), 10).unwrap();
    assert_eq!(model.spec().followed, Some(RowKey::from(key(5).as_str())), "the followed tag names the row its slot holds, so that row is tinted and pinned");
}

fn loaded(missed: bool) -> Campaign {
    let recording = dataset::testing::recording_runs(&[(0, 5), (5, 5)], |synthetic, _, ordinal| {
        snapshot(synthetic, TableId::TagNames, &[replay_data::rows::TagNameRow { number: 0, tag: b"KQA".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[dataset::testing::holder("KQA", 0, 0, 300)]);
        snapshot(synthetic, TableId::ArmyTotals, &[ArmyTotalRow { slot: 0, owner_manpower: Recorded::Value(1_000), ..Default::default() }]);
        let made = Recorded::Value(i64::from(ordinal + 1) * 10);
        snapshot(synthetic, TableId::ProducedValues, &[ProducedValueRow { country: 300, archetype: ProducedValueRow::WHOLE, units_without_refits: made, ..Default::default() }]);
    });
    let mut identities = dataset::Identities::default();
    identities.known(0, 100);
    identities.push("KQA", 0, dataset::Identity { name: widget_data::TextValue::Known(widget_data::Text::new("Keqqa Federation").unwrap()), paint: widget_data::model::Paint::Series(0), art: None });
    let facts = Facts { identities: Arc::new(identities), ..Facts::default() };
    Campaign { facts, recording, stretches: vec![(0, 0, if missed { 3 } else { 4 }), (1, 5, 9)], span: Span::new(0, 9).unwrap(), witnessed: BTreeMap::new() }
}

#[test]
fn the_scoreboard_s_equipment_produced_carries_across_a_load() {
    let registration = Registration::Chain(&crate::scoreboard::DATASET);
    let produced = |campaign: Campaign, hour: i32| cell(&dataset_fixtures::states(&campaign, registration, &defaults(registration))[&hour], "KQA#0", "produced").cloned();
    let at_least = |total: i64, why: &str| Some(Cell::Value(Value::partial(Fixed::from(total), dataset::rows::reason(why), widget_data::Bound::AtLeast)));
    let day = widget_data::date::format_day;
    let first_hour = format!("An hour on {} was only partly recorded, so anything in it may not be counted", day(5));
    assert_eq!(
        [4, 9].map(|hour| produced(loaded(false), hour)),
        [Some(known(50)), at_least(100, &first_hour)],
        "the branch's total so far is carried on, and a run that starts the hour after its parent's last misses the update its first read follows"
    );
    let missed = format!("An hour on {} was not recorded, so anything in it is not counted. {first_hour}", day(4));
    assert_eq!(produced(loaded(true), 9), at_least(90, &missed), "hours missed at the load make the carried total a lower bound naming them");
    assert_eq!(produced(loaded(false), 7), at_least(80, &first_hour), "each hour of the new run adds to the carried total");
}

#[test]
fn the_scoreboard_handed_the_parents_reading_of_the_load_hour_counts_it() {
    let recording = dataset::testing::recording_runs(&[(0, 5), (4, 6)], |synthetic, run, ordinal| {
        snapshot(synthetic, TableId::TagNames, &[replay_data::rows::TagNameRow { number: 0, tag: b"KQA".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[dataset::testing::holder("KQA", 0, 0, 300)]);
        snapshot(synthetic, TableId::ArmyTotals, &[ArmyTotalRow { slot: 0, owner_manpower: Recorded::Value(1_000), ..Default::default() }]);
        let made = Recorded::Value((i64::from(ordinal) + i64::from(run == 0)) * 10);
        snapshot(synthetic, TableId::ProducedValues, &[ProducedValueRow { country: 300, archetype: ProducedValueRow::WHOLE, units_without_refits: made, ..Default::default() }]);
    });
    let campaign = Campaign { recording, stretches: vec![(0, 0, 4), (1, 4, 9)], ..loaded(false) };
    let registration = Registration::Chain(&crate::scoreboard::DATASET);
    let produced = |handed: i32| {
        let state = dataset_fixtures::across_a_load(&campaign, registration, &defaults(registration), (0, 0), (1, 4, 9), handed).state.expect("a table");
        cell(&state, "KQA#0", "produced").cloned()
    };
    assert_eq!(produced(4), Some(known(100)), "handed the parent's reading of the hour of the load, the branch counts every hour an unbroken run would");
    let load_hour = format!("Anything in the hour of the load on {}, or done while the game was paused there, was not recorded", widget_data::date::format_day(4));
    assert_eq!(
        produced(3),
        Some(Cell::Value(Value::partial(Fixed::from(90), dataset::rows::reason(&load_hour), widget_data::Bound::AtLeast))),
        "handed the hour before, the run counts again from zero and misses what the parent counted in the hour of the load, so the total is a lower bound naming that load"
    );
}
