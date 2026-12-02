use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::fold::{Dataset, Facts};
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Instance, Registration, State};
use replay_data::rows::{CasualtyLifetimeRow, CasualtyTotalRow, CountryLinkRow, Recorded, TableId, TagHolderRow, TagNameRow};
use timeline::Span;
use views::{OptionValue, Program, Side, View};
use widget_core::model::{Cell, RowKey};
use widget_core::{Bound, Fixed, Value};
use widget_heat::Entry;

use crate::casualty_pairs::{self, NOT_AT_WAR};
use crate::casualty_totals::{self, NOT_SUMMED, PARTIAL, UNKNOWN_NOT_RECORDED};

#[derive(Clone, Copy)]
pub struct Variant {
    pub ids: u32,
}

pub const ORDINARY: Variant = Variant { ids: 7000 };
pub const COUNT: u32 = 8;
pub const HOURS: u32 = 120;
pub const CUTS: [i32; 2] = [33, 70];
pub const MISSING: std::ops::Range<u32> = 100..104;

pub fn tag(slot: u32) -> String {
    format!("W{slot:02}")
}

pub fn key(slot: u32) -> String {
    format!("{}#{slot}", tag(slot))
}

pub fn id(variant: Variant, slot: u32, h: u32) -> u32 {
    variant.ids + if slot == 3 && h >= 60 { 100 + slot } else { slot }
}

fn old_three(variant: Variant) -> u32 {
    variant.ids + 3
}

pub fn taken(slot: u32, h: u32) -> i64 {
    500 * i64::from(slot + 1) + 2 * i64::from(h)
}

pub fn dealt(slot: u32, h: u32) -> i64 {
    1000 * i64::from(slot + 1) + i64::from(h)
}

pub fn partial(slot: u32, h: u32) -> bool {
    slot == 5 && h >= 80
}

pub fn totals(variant: Variant, h: u32) -> Vec<CasualtyTotalRow> {
    let mut rows: Vec<CasualtyTotalRow> = (0..COUNT - 1)
        .map(|slot| CasualtyTotalRow {
            slot,
            id: id(variant, slot, h),
            dealt: if slot == 6 && (90..96).contains(&h) { Recorded::NotRecorded } else { Recorded::Value(dealt(slot, h)) },
            taken: Recorded::Value(taken(slot, h)),
            unknown: if slot == 1 && (20..26).contains(&h) { Recorded::NotRecorded } else { Recorded::Value(i64::from(slot) * 10) },
            partial: u8::from(partial(slot, h)),
        })
        .collect();
    if h >= 60 {
        rows.push(CasualtyTotalRow { slot: 3, id: old_three(variant), dealt: Recorded::Value(1), taken: Recorded::Value(1), unknown: Recorded::Value(1), partial: 0 });
    }
    rows
}

fn life(a: (u32, u32), b: (u32, u32), start: i32, taken_a: i64, taken_b: i64) -> CasualtyLifetimeRow {
    CasualtyLifetimeRow { slot_a: a.0, id_a: a.1, slot_b: b.0, id_b: b.1, start_hour: start, taken_a, taken_b, unknown_a: 0, unknown_b: 0 }
}

pub fn lifetimes(variant: Variant, h: u32) -> Vec<CasualtyLifetimeRow> {
    let at = |slot: u32| (slot, id(variant, slot, h));
    let n = i64::from(h);
    let mut rows = vec![life(at(0), at(1), 0, 10 * n, 20 * n), life(at(2), (3, old_three(variant)), 0, n, 2 * n), life(at(4), at(5), 0, 7 * n, 8 * n)];
    if (5..=30).contains(&h) {
        rows.push(life(at(0), at(2), 5, 3 * n, 4 * n));
    }
    if h >= 70 {
        rows.push(life(at(1), at(3), 70, 5 * (n - 70), 6 * (n - 70)));
    }
    rows
}

pub fn country_rows(variant: Variant, h: u32) -> (Vec<TagHolderRow>, Vec<TagNameRow>, Vec<CountryLinkRow>) {
    let holders = (0..COUNT).map(|slot| holder(&tag(slot), slot, slot, id(variant, slot, h))).collect();
    let tags = (0..COUNT).map(|number| TagNameRow { number, tag: tag(number).into_bytes() }).collect();
    let links = (0..COUNT).map(|slot| CountryLinkRow { id: id(variant, slot, h), canonical_slot: slot }).collect();
    (holders, tags, links)
}

pub fn campaign(variant: Variant) -> Campaign {
    let recording = recording(1, |synthetic, h| {
        let (holders, tags, links) = country_rows(variant, h);
        snapshot(synthetic, TableId::TagHolders, &holders);
        snapshot(synthetic, TableId::TagNames, &tags);
        snapshot(synthetic, TableId::CountryLinks, &links);
        if !MISSING.contains(&h) {
            snapshot(synthetic, TableId::CasualtyTotals, &totals(variant, h));
            snapshot(synthetic, TableId::CasualtyLifetimes, &lifetimes(variant, h));
        }
    });
    let last = i32::try_from(HOURS).unwrap() - 1;
    Campaign { facts: Facts::default(), recording, stretches: vec![(0, 0, 44), (0, 50, last)], span: Span::new(0, last).unwrap(), witnessed: BTreeMap::new() }
}

pub fn defaults(registration: Registration) -> Instance {
    let descriptor = registration.descriptor();
    descriptor.instance(descriptor.defaults())
}

fn stored(registration: Registration, variant: Variant) -> String {
    bake::testing::stored_digest(&campaign(variant), registration, &defaults(registration), &CUTS)
}

fn pinned(registration: Registration, version: u32, digest: &str) {
    let instance = defaults(registration);
    let ordinary = campaign(ORDINARY);
    bake::testing::check_dataset(&ordinary, registration, &instance, &CUTS).unwrap();
    bake::testing::check_dataset(&bake::testing::fixed_campaign(), registration, &instance, &[50, 120]).unwrap();
    bake::testing::assert_pin(&ordinary, registration, &instance, &CUTS, version, digest);
}

pub fn states(dataset: &'static Dataset) -> BTreeMap<i32, State> {
    let registration = Registration::Chain(dataset);
    bake::testing::states(&campaign(ORDINARY), registration, &defaults(registration))
}

pub fn cell<'s>(state: &'s State, row: &str, column: &str) -> Option<&'s Cell> {
    let t = &state.table;
    Some(t.cell(t.position(&RowKey::from(row))?, t.column(column)?))
}

pub fn known(n: i64) -> Cell {
    Cell::Value(Value::known(Fixed::from(n)))
}

pub fn at_least(cell: Option<&Cell>) -> Option<(Fixed, String)> {
    match cell? {
        Cell::Value(Value::Partial { value, reason, bound: Bound::AtLeast }) => Some((*value, reason.as_str().to_owned())),
        _ => None,
    }
}

pub fn not_recorded(cell: Option<&Cell>) -> Option<String> {
    match cell? {
        Cell::Value(Value::NotRecorded(why) | Value::NotApplicable(why)) => Some(why.as_str().to_owned()),
        _ => None,
    }
}

#[test]
fn casualty_totals_show_each_countrys_current_identity_hour_by_hour() {
    let hours = states(&casualty_totals::DATASET);
    let at = |h: i32| hours.get(&h).unwrap_or_else(|| panic!("no state at hour {h}"));
    let ten = at(10);
    assert_eq!(ten.missing, None);
    assert_eq!(cell(ten, &key(0), "taken"), Some(&known(taken(0, 10))), "taken is the recorded total");
    assert_eq!(cell(ten, &key(0), "dealt"), Some(&known(dealt(0, 10))));
    assert_eq!(cell(ten, &key(0), "unknown"), Some(&known(0)), "a recorded zero is zero");
    assert_eq!(cell(ten, &key(0), "total"), Some(&known(taken(0, 10) + dealt(0, 10))), "dealt and taken together rank the countries");
    assert!(ten.table.position(&RowKey::from(key(7).as_str())).is_none(), "a country with no casualty total is absent, never zero");
    assert_eq!(not_recorded(cell(at(22), &key(1), "unknown")).as_deref(), Some(UNKNOWN_NOT_RECORDED));
    assert_eq!(cell(at(22), &key(1), "taken"), Some(&known(taken(1, 22))), "an unrecorded unknown share leaves the known totals");
    assert_eq!(cell(at(65), &key(3), "taken"), Some(&known(taken(3, 65))), "a slot shows the totals of the country that holds it now, not of its former holder");
    assert_eq!(at_least(cell(at(85), &key(5), "taken")), Some((Fixed::from(taken(5, 85)), PARTIAL.to_owned())), "history lost in a gap makes the totals lower bounds");
    assert_eq!(at_least(cell(at(85), &key(5), "total")).map(|(v, _)| v), Some(Fixed::from(taken(5, 85) + dealt(5, 85))));
    assert_eq!(cell(at(85), &key(5), "unknown"), Some(&known(50)), "the unknown share is not a sum over relations, so it stays exact");
    assert_eq!(not_recorded(cell(at(92), &key(6), "dealt")).as_deref(), Some(NOT_SUMMED));
    assert_eq!(not_recorded(cell(at(92), &key(6), "total")).as_deref(), Some(NOT_SUMMED), "a total over a missing part is missing");
    assert!(at(101).missing.as_deref().is_some_and(|why| why.starts_with("Casualties are not known at this hour")), "got {:?}", at(101).missing);
    assert!(hours.get(&47).is_none_or(|state| state.missing.is_some()), "the gap shows nothing");
    assert_eq!(cell(at(104), &key(0), "taken"), Some(&known(taken(0, 104))), "the hour after a refusal is whole again");
}

#[test]
fn casualty_totals_are_keyed_by_slot_a_function_of_the_recording_and_pinned() {
    let registration = Registration::Chain(&casualty_totals::DATASET);
    assert_eq!(stored(registration, Variant { ids: 9000 }), stored(registration, ORDINARY), "totals are named through their slots, so other ids on the same slots store the same bytes");
    pinned(registration, 1, "32469 bytes 6e869698a663f42f0710746debfe6f75d9b7097ba6b4347fc6100fa54426e6d0");
}

#[test]
fn casualty_pairs_sum_each_direction_over_the_stretch_hour_by_hour() {
    let hours = states(&casualty_pairs::DATASET);
    let at = |h: i32| hours.get(&h).unwrap_or_else(|| panic!("no state at hour {h}"));
    let ten = at(10);
    assert_eq!(ten.missing, None);
    assert_eq!(cell(ten, "0>1", "dealt"), Some(&known(200)), "the first country dealt what the second took");
    assert_eq!(cell(ten, "1>0", "dealt"), Some(&known(100)));
    assert_eq!(cell(ten, "0>2", "dealt"), Some(&known(40)));
    assert_eq!(cell(ten, "2>3", "dealt"), Some(&known(20)), "a relation with the slot's holder of the hour counts");
    assert_eq!(not_recorded(cell(ten, "7", "dealt")).as_deref(), Some(NOT_AT_WAR), "every country holding a slot has its own row: not at war");
    assert!(ten.table.position(&RowKey::from("7>0")).is_none(), "no pair without a war relation");
    assert_eq!(cell(at(40), "0>2", "dealt"), Some(&known(120)), "an ended relation keeps its last count until the stretch ends");
    assert_eq!(cell(at(40), "2>0", "dealt"), Some(&known(90)));
    assert!(at(55).table.position(&RowKey::from("0>2")).is_none(), "a relation that ended before the stretch is not counted");
    assert_eq!(cell(at(55), "0>1", "dealt"), Some(&known(1100)), "a living relation's counter runs from the war's start");
    assert!(at(65).table.position(&RowKey::from("2>3")).is_none(), "a former holder's relations are not given to the slot's new country");
    assert_eq!(cell(at(75), "1>3", "dealt"), Some(&known(30)), "the slot's new country has its own relations");
    assert_eq!(cell(at(75), "3>1", "dealt"), Some(&known(25)));
    assert_eq!(at_least(cell(at(85), "4>5", "dealt")), Some((Fixed::from(680), PARTIAL.to_owned())), "a pair with a country whose history fell in a gap is a lower bound");
    assert_eq!(at_least(cell(at(85), "5>4", "dealt")).map(|(v, _)| v), Some(Fixed::from(595)));
    assert!(at(101).missing.as_deref().is_some_and(|why| why.starts_with("Casualties between countries are not known at this hour")), "got {:?}", at(101).missing);
    assert_eq!(cell(at(104), "0>1", "dealt"), Some(&known(2080)), "the hour after a refusal reads the relations again");
    assert_eq!(cell(at(104), "1>3", "dealt"), Some(&known(204)));
}

#[test]
fn casualty_pairs_are_a_running_total_a_function_of_the_recording_and_pinned() {
    let registration = Registration::Chain(&casualty_pairs::DATASET);
    assert_eq!(stored(registration, Variant { ids: 9000 }), stored(registration, ORDINARY), "pairs are keyed by slot, so other ids on the same slots store the same bytes");
    let ordinary = campaign(ORDINARY);
    bake::carried::check_dataset(&ordinary, registration, &defaults(registration), &CUTS).unwrap();
    pinned(registration, 1, "15226 bytes bf47ffb60ac33f52f5cca10e44c22db1e1a8ed5422b2185087789f78ccd67a22");
}

fn countries(h: i32) -> Arc<State> {
    let registration = Registration::Chain(&dataset::countries::DATASET);
    Arc::new(bake::testing::states(&campaign(ORDINARY), registration, &defaults(registration)).remove(&h).unwrap())
}

fn keys<C>(rows: &widget_core::model::Table<C>) -> Vec<&str> {
    rows.rows().iter().map(|row| row.key.as_str()).collect()
}

#[test]
fn the_butterfly_and_the_race_show_casualties_taken_and_dealt_per_country() {
    let totals = states(&casualty_totals::DATASET);
    let state = &totals[&10];
    for view in [&crate::casualties::BUTTERFLY, &crate::casualties::RACE] {
        assert_eq!((view.kind, view.title, view.group), ("casualties", "Casualties", "Army"), "the old app's kind, title and page");
        assert_eq!(view.hosted(), Ok(()), "{}", view.view);
    }
    assert_eq!((crate::casualties::BUTTERFLY.view, crate::casualties::BUTTERFLY.label, crate::casualties::RACE.view, crate::casualties::RACE.label), ("butterfly", "Butterfly", "race", "Race"));
    let top = |view: &'static View| view.options([("top".to_owned(), OptionValue::Count(Some(3)))]).unwrap();
    let Program::Bars(butterfly) = crate::casualties::BUTTERFLY.program else { panic!("the butterfly is bars") };
    let model = widget_bars::project_population(&butterfly(&top(&crate::casualties::BUTTERFLY)), &state.table, &widget_bars::Population::default(), 10).unwrap();
    assert_eq!(keys(&model.rows), [key(6), key(5), key(4)], "the countries that took the most, first");
    let (left, right) = (model.rows.column(widget_bars::col::LEFT).unwrap(), model.rows.column(widget_bars::col::RIGHT).unwrap());
    assert_eq!(model.rows.cell(0, left).value().and_then(Value::measured), Some(Fixed::from(taken(6, 10))), "casualties taken on the left");
    assert_eq!(model.rows.cell(0, right).value().and_then(Value::measured), Some(Fixed::from(dealt(6, 10))), "casualties dealt on the right");
    let Program::Bars(race) = crate::casualties::RACE.program else { panic!("the race is bars") };
    let model = widget_bars::project_population(&race(&top(&crate::casualties::RACE)), &state.table, &widget_bars::Population::default(), 10).unwrap();
    assert_eq!(keys(&model.rows), [key(6), key(5), key(4)]);
    let value = model.rows.column(widget_bars::col::VALUE).unwrap();
    assert_eq!(model.rows.cell(2, value).value().and_then(Value::measured), Some(Fixed::from(taken(4, 10))), "the race ranks casualties taken");
}

fn entry<'m>(model: &'m widget_heat::MatrixModel, row: &str, column: &str) -> &'m Entry {
    let at = model.rows.position(&RowKey::from(row)).unwrap_or_else(|| panic!("no matrix row {row}"));
    let entries = model.rows.get(at, model.rows.column("cells").unwrap()).unwrap().entries();
    match entries.binary_search_by(|(k, _)| (**k).cmp(column)) {
        Ok(i) => &entries[i].1,
        Err(_) => model.rows.get(at, model.rows.column("absent").unwrap()).unwrap().entry().unwrap(),
    }
}

#[test]
fn the_matrix_shows_casualties_dealt_from_each_country_to_each_enemy() {
    let view = &crate::casualties_between::MATRIX;
    assert_eq!((view.kind, view.view, view.title, view.label, view.group), ("casualties-between", "matrix", "Casualties between countries", "Matrix", "Army"));
    assert_eq!(view.hosted(), Ok(()));
    let Program::HeatMatrix(project) = view.program else { panic!("the matrix is a heat matrix") };
    let pairs = states(&casualty_pairs::DATASET);
    let totals = states(&casualty_totals::DATASET);
    let sides = [Side::Read(countries(10)), Side::Read(Arc::new(totals[&10].clone()))];
    let beside = views::Beside::new(view.beside(), &sides);
    let options = view.options([("top".to_owned(), OptionValue::Count(Some(3)))]).unwrap();
    let model = project(&options, &pairs[&10], &dataset::rows::population(&pairs[&10]), &beside, 10).unwrap();
    let mut shown = keys(&model.rows);
    shown.sort_unstable();
    assert_eq!(shown, [key(4), key(5), key(6)], "the three countries with the most casualties dealt and taken");
    assert_eq!(entry(&model, &key(4), &key(5)), &Entry::Value(Value::known(Fixed::from(80))), "row dealt to column");
    assert_eq!(entry(&model, &key(5), &key(4)), &Entry::Value(Value::known(Fixed::from(70))));
    assert!(matches!(entry(&model, &key(4), &key(6)), Entry::Value(Value::NotApplicable(why)) if why.as_str() == NOT_AT_WAR), "two countries never at war: not at war, never zero");
    let chosen = view.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from(tag(0).as_str()), Arc::from(tag(1).as_str())]))]).unwrap();
    let model = project(&chosen, &pairs[&10], &dataset::rows::population(&pairs[&10]), &beside, 10).unwrap();
    assert_eq!(entry(&model, &key(0), &key(1)), &Entry::Value(Value::known(Fixed::from(200))));
    let refused = &pairs[&101];
    assert!(project(&options, refused, &dataset::rows::population(refused), &beside, 101).unwrap_err().starts_with("Casualties between countries are not known"));
}

#[test]
fn by_opponent_shows_the_chosen_countrys_casualties_with_each_enemy() {
    let view = &crate::casualties_between::OPPONENTS;
    assert_eq!((view.kind, view.view, view.label, view.family), ("casualties-between", "opponents", "By opponent", views::Family::Bars));
    assert_eq!(view.hosted(), Ok(()));
    assert!(view.unbound(&view.options(Vec::new()).unwrap()).is_some(), "the view asks for a country first");
    let Program::BarsAt(project) = view.program else { panic!("by opponent is bars") };
    let pairs = states(&casualty_pairs::DATASET);
    let sides = [Side::Read(countries(10))];
    let beside = views::Beside::new(view.beside(), &sides);
    let chosen = |slot: u32| view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from(tag(slot).as_str()))))]).unwrap();
    let state = &pairs[&10];
    let model = project(&chosen(0), state, &dataset::rows::population(state), &beside, 10).unwrap();
    assert_eq!(keys(&model.rows), [key(1), key(2)], "the opponent with the most casualties both ways first");
    let (left, right) = (model.rows.column(widget_bars::col::LEFT).unwrap(), model.rows.column(widget_bars::col::RIGHT).unwrap());
    assert_eq!(model.rows.cell(0, left).value().and_then(Value::measured), Some(Fixed::from(100)), "taken from them on the left");
    assert_eq!(model.rows.cell(0, right).value().and_then(Value::measured), Some(Fixed::from(200)), "dealt to them on the right");
    assert_eq!(project(&chosen(7), state, &dataset::rows::population(state), &beside, 10).unwrap_err(), crate::casualties_between::NO_OPPONENT, "a country never at war says so");
    let refused = &pairs[&101];
    assert!(project(&chosen(0), refused, &dataset::rows::population(refused), &beside, 101).unwrap_err().starts_with("Casualties between countries are not known"));
}
