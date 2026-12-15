use std::sync::Arc;

use replay_data::rows::{ArmyGroupTotalRow, ArmyMixRow, ArmyTotalRow, CountryFactoriesRow, LexicalTokenRow, OrdersGroupRow, Recorded, TableId, TagHolderRow};
use crate::testing::Recording;
use widget_data::model::{Cell, Column, RowKey, Table};
use widget_data::{Fixed, Format, Reason, TextValue, Value};

use crate::fold::{self, Facts};
use crate::testing::{holder, recording, snapshot};
use crate::{Dataset, Identities, Identity, State, StateCodec};

fn drive(recording: &Recording, dataset: &'static Dataset, facts: &Facts, params: &[(&str, &str)], hours: u32) -> Vec<State> {
    drive_counted(recording, dataset, facts, params, hours).0
}

fn drive_counted(recording: &Recording, dataset: &'static Dataset, facts: &Facts, params: &[(&str, &str)], hours: u32) -> (Vec<State>, Vec<u64>) {
    drive_gapped(recording, dataset, facts, params, hours, &[])
}

fn drive_gapped(recording: &Recording, dataset: &'static Dataset, facts: &Facts, params: &[(&str, &str)], hours: u32, gaps: &[u32]) -> (Vec<State>, Vec<u64>) {
    let instance = dataset.descriptor.instance(dataset.descriptor.params(params.iter().copied()).unwrap());
    let mut fold = (dataset.open)(&instance, facts);
    let mut cursor = recording.cursor(0, dataset.inputs);
    let mut out = Vec::new();
    let mut visits = Vec::new();
    let mut held = fold.state();
    let mut bytes = Vec::new();
    for hour in 0..hours {
        let at = cursor.at(hour as i32, hour == 0 || gaps.contains(&(hour - 1)));
        let start = fold::VISITS.with(std::cell::Cell::get);
        if gaps.contains(&hour) {
            fold.gap_at(i32::try_from(hour).unwrap(), "no session at this hour");
        } else {
            fold.hour(&at);
        }
        bytes.clear();
        let changed = fold.take(&mut bytes);
        visits.push(fold::VISITS.with(std::cell::Cell::get) - start);
        if changed {
            timeline::Codec::apply_delta(&mut StateCodec::default(), &mut held, &bytes).unwrap();
        }
        assert_eq!(*held, *fold.shown(), "hour {hour}: the fold's own deltas rebuild what it shows");
        out.push(fold.shown().clone());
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
        let totals = |slot: u32, n: i64| ArmyTotalRow { slot, owner_divisions: Recorded::Value(n), ..Default::default() };
        snapshot(synthetic, TableId::ArmyTotals, &[totals(3, 40), totals(7, 90), totals(1, 20)]);
    });
    let mut identities = Identities::default();
    identities.known(0, 5);
    let identity = |name| Identity { name: TextValue::from_option(Some(name), Reason::new("no name").unwrap()), paint: widget_data::model::Paint::Series(4), art: None };
    identities.push_slot("AAA", 3, 0, identity("South"));
    identities.push_slot("AAA", 7, 0, identity("North"));
    identities.vacant_slot("AAA", 3, 1);
    identities.push_slot("AAA", 3, 2, identity("East"));
    let facts = Facts { identities: Arc::new(identities), ..Facts::default() };
    for (dataset, column, three, seven) in [(&crate::factories::DATASET, "military.built", 4, 9), (&crate::army::DATASET, "divisions", 40, 90)] {
        let states = drive(&held, dataset, &facts, &[], 6);
        let name = dataset.descriptor.name;
        assert_eq!(keys(&states[0]), ["AAA#3", "AAA#7", "BBB#1"], "{name}: both holders of AAA are rows, neither total is dropped");
        assert_eq!((cell(&states[0], "AAA#3", column), cell(&states[0], "AAA#7", column)), (&known(three), &known(seven)), "{name}");
        assert_eq!(text(cell(&states[0], "AAA#3", "name")), Some("South"), "{name}");
        assert_eq!(text(cell(&states[0], "AAA#7", "name")), Some("North"), "{name}");
        assert_eq!(keys(&states[1]), ["AAA#7", "BBB#1"], "{name}: the vacant slot has no row");
        assert_eq!(text(cell(&states[1], "AAA#7", "name")), Some("North"), "{name}");
        assert_eq!(text(cell(&states[2], "AAA#3", "name")), Some("East"), "{name}");
        assert_eq!((text(cell(&states[0], "AAA#7", "tag")), text(cell(&states[0], "BBB#1", "tag"))), (Some("AAA#7"), Some("BBB")), "{name}: the display key is qualified only while the tag is shared");
        assert_eq!(keys(&states[5]), ["AAA#7", "BBB#1"], "{name}: the sole holder keeps its slot, so AAA#7 stays resolvable");
        assert_eq!(text(cell(&states[5], "AAA#7", "tag")), Some("AAA"), "{name}");
        assert_eq!(crate::rows::holder(&states[0].table, "AAA").unwrap_err().matches("AAA#").count(), 2, "{name}: an unqualified AAA is refused while two slots hold it");
        assert_eq!(crate::rows::holder(&states[5].table, "AAA").unwrap(), states[5].table.position(&RowKey::from("AAA#7")), "{name}");
    }
}

struct RenamedBuildings;

impl crate::definitions::DefinitionSource for RenamedBuildings {
    fn idea(&self, _: &str) -> Result<Option<crate::definitions::Idea>, String> { Ok(None) }
    fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
    fn decision(&self, _: &str) -> Result<Option<crate::definitions::Decision>, String> { Ok(None) }
    fn focus(&self, _: &str) -> Result<Option<crate::definitions::Focus>, String> { Ok(None) }
    fn faction_template(&self, _: &str, _: &mut crate::definitions::TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
    fn faction_goal(&self, _: &str, _: &mut crate::definitions::TokenOf<'_>) -> Result<Option<crate::definitions::Goal>, String> { Ok(None) }
    fn leader_trait(&self, _: u32) -> Result<Option<crate::definitions::LeaderTrait>, String> { Ok(None) }
    fn operation(&self, _: &str) -> Result<Option<crate::definitions::Operation>, String> { Ok(None) }
    fn factory_buildings(&self) -> Result<Vec<crate::definitions::FactoryBuilding>, String> {
        let building = |name_key: &str, military_production, general_production| crate::definitions::FactoryBuilding { name_key: name_key.to_owned(), military_production, naval_production: false, general_production };
        Ok(vec![building("zz_foundry", true, false), building("zz_works", true, true), building("zz_unnamed_mill", false, true)])
    }
    fn digest(&self, hash: &mut crate::definitions::Hasher) {
        hash.update(b"renamed buildings");
    }
}

#[test]
fn factory_groups_are_labelled_by_the_recorded_buildings_a_building_with_no_entry_by_its_key_even_without_localisation() {
    let held = recording(1, |synthetic, _| {
        snapshot(synthetic, TableId::TagHolders, &[holder("AAA", 1, 7, 70)]);
        snapshot(synthetic, TableId::CountryFactories, &[factories(70, 4)]);
    });
    let label = |state: &State, key: &str| state.table.columns()[state.table.column(key).unwrap()].label.to_string();
    let mut names = crate::Names::default();
    names.insert("zz_foundry", "Foundry");
    names.insert("zz_works", "Works");
    let facts = Facts { names: Arc::new(names), definitions: Arc::new(crate::definitions::Definitions::with_source(Arc::new(RenamedBuildings))), ..Facts::default() };
    let renamed = drive(&held, &crate::factories::DATASET, &facts, &[], 1);
    for mode in ["built", "available", "damaged"] {
        let damaged = if mode == "damaged" { "Damaged " } else { "" };
        assert_eq!(label(&renamed[0], &format!("military.{mode}")), format!("{damaged}Foundry \u{b7} Works"), "every building the recorded content counts in the group names it");
        assert_eq!(label(&renamed[0], &format!("naval.{mode}")), widget_data::missing::BLANK_VALUE, "no recorded building counts as naval, so its label is not recorded");
        assert_eq!(label(&renamed[0], &format!("civilian.{mode}")), format!("{damaged}Works \u{b7} zz_unnamed_mill"), "a building the recording's localisation has no entry for shows its key, as the game does");
    }
    let unnamed = drive(&held, &crate::factories::DATASET, &Facts { names: Arc::new(crate::Names::default()), ..facts.clone() }, &[], 1);
    assert_eq!(label(&unnamed[0], "civilian.built"), "zz_works \u{b7} zz_unnamed_mill", "with no localisation recorded a building shows its key, as the game does");
    let unreadable = drive(&held, &crate::factories::DATASET, &Facts { names: Arc::new(crate::Names::unavailable("localisation withheld")), ..facts }, &[], 1);
    assert_eq!(label(&unreadable[0], "civilian.built"), "zz_works \u{b7} zz_unnamed_mill", "with localisation that cannot be read a building shows its key");
    assert_eq!(cell(&renamed[0], "AAA#7", "military.built"), &known(4), "the group keys and their counts stay");
    let unopened = drive(&held, &crate::factories::DATASET, &Facts::default(), &[], 1);
    for group in crate::factories::FACTORY_GROUPS {
        assert_eq!(label(&unopened[0], &format!("{group}.built")), widget_data::missing::BLANK_VALUE, "{group}: without recorded definitions no English default stands in");
    }
}

use replay_journal::synthetic::stores;

fn taken_up_after(dataset: &'static Dataset, hours: u32, write: fn(&mut replay_journal::synthetic::Synthetic, u32), stop: Option<usize>) -> Vec<State> {
    use crate::source::{Listings, StoreInputs};
    let facts = Facts::default();
    let instance = dataset.descriptor.instance(dataset.descriptor.defaults());
    let tables: Vec<(TableId, Vec<usize>, bool)> = dataset
        .inputs
        .iter()
        .map(|input| {
            let mut columns: Vec<usize> = input.columns.iter().map(|name| fold::column(input.table, name)).collect();
            columns.sort_unstable();
            (input.table, columns, input.keyed)
        })
        .collect();
    let map: Vec<usize> = (0..tables.len()).collect();
    let fields: Vec<Vec<usize>> = tables.iter().map(|(_, columns, _)| columns.clone()).collect();
    let mut folding = (dataset.open)(&instance, &facts);
    let mut inputs: Option<StoreInputs> = None;
    let mut before = Vec::new();
    let mut held: Option<(Listings, Vec<_>)> = None;
    let mut recorded = 0usize;
    let mut shown = Vec::new();
    stores(hours, write, |store, hour| {
        let first = recorded == 0;
        let rebuilt = first || inputs.is_none();
        let mut resumed = false;
        if rebuilt {
            let mut fresh = StoreInputs::new(store, &tables);
            before = vec![None; tables.len()];
            if let Some((listings, statuses)) = held.take() {
                fresh.restore(store, &listings).unwrap();
                before = statuses;
                resumed = true;
            }
            inputs = Some(fresh);
        }
        let held_inputs = inputs.as_mut().expect("inputs for the hour");
        if resumed {
            held_inputs.resumed_hour(store).unwrap();
        } else {
            held_inputs.hour(store, rebuilt).unwrap();
        }
        let at = fold::Hour::stored(hour, first, held_inputs.inputs(), store, &map, &before).projecting(&fields);
        folding.hour(&if resumed { at.resuming() } else { at });
        held_inputs.statuses(store, &mut before);
        folding.take(&mut Vec::new());
        shown.push(folding.shown().clone());
        recorded += 1;
        if stop == Some(recorded) {
            let mut records = Vec::new();
            let handed = folding.export(&mut |key, bytes| records.push((key, bytes.to_vec())));
            folding = (dataset.open)(&instance, &facts);
            if handed {
                folding.import(&records).unwrap_or_else(|why| panic!("hour {hour}: {why}"));
            }
            held = Some((held_inputs.listings(), before.clone()));
            inputs = None;
        }
    });
    shown
}

fn one_number_spelled_twice(synthetic: &mut replay_journal::synthetic::Synthetic, hour: u32) {
    let mut holders = vec![holder("AAA", 1, 7, 70)];
    if hour == 0 {
        holders.push(holder("BBB", 0, 0, 5));
    }
    if hour >= 2 {
        holders.push(holder("ZZZ", 1, 3, 30));
    }
    snapshot(synthetic, TableId::TagHolders, &holders);
    snapshot(synthetic, TableId::CountryFactories, &[factories(70, 9), factories(30, 4), factories(5, 1)]);
}

#[test]
fn a_tag_number_two_holder_rows_spell_differently_is_spelled_by_the_lower_key_whatever_hour_folding_was_taken_up() {
    let unbroken = taken_up_after(&crate::factories::DATASET, 6, one_number_spelled_twice, None);
    for stop in 1..unbroken.len() {
        let resumed = taken_up_after(&crate::factories::DATASET, 6, one_number_spelled_twice, Some(stop));
        for (hour, (kept, continued)) in unbroken.iter().zip(&resumed).enumerate() {
            assert_eq!(keys(kept), keys(continued), "taken up after {stop} recorded hours, hour {hour}: the spelling depends on where folding was taken up");
        }
    }
    assert_eq!(keys(&unbroken[4]), ["ZZZ#3", "ZZZ#7"], "the holder row with the lower recorded key spells the number");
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
    identities.push("AAA", 0, Identity { name: TextValue::from_option(Some("Alpha"), reason), paint: widget_data::model::Paint::Series(1), art: None });
    let states = drive(&held, &crate::factories::DATASET, &Facts { identities: Arc::new(identities), ..Facts::default() }, &[], 6);
    let names: Vec<&Cell> = states.iter().map(|s| cell(s, "AAA#7", "name")).collect();
    assert_eq!(text(names[0]), Some("Alpha"));
    assert!(matches!(names[2], Cell::Text(TextValue::Partial { text, .. }) if text.as_str() == "AAA"), "an unknown hour shows the tag with its reason: {:?}", names[2]);
    assert_eq!(text(names[4]), Some("Alpha"));
}

#[test]
fn holders_stepped_back_across_a_rename_name_the_country_as_it_was_named_at_the_earlier_hour() {
    let held = recording(1, |synthetic, _| snapshot(synthetic, TableId::TagHolders, &[holder("AAA", 1, 7, 70)]));
    let named = |name: &str| Identity { name: TextValue::Known(widget_data::Text::new(name).unwrap()), paint: widget_data::model::Paint::Series(1), art: None };
    let mut identities = Identities::default();
    identities.known(0, 20);
    identities.push("AAA", 0, named("Alpha land"));
    identities.push("AAA", 10, named("Alpha union"));
    let mut cursor = held.cursor(0, &fold::HOLDER_TABLES);
    let mut holders = fold::Holders::default();
    let mut name_at = |ordinal: i32, hour: i32| {
        let at = cursor.at(ordinal, ordinal == 0);
        holders.update(&at.input(0), &at.input(1), hour, &identities);
        holders.country(7).map(|country| country.cells[0].clone())
    };
    assert_eq!(name_at(0, 10).as_ref().and_then(text), Some("Alpha union"));
    assert_eq!(name_at(1, 9).as_ref().and_then(text), Some("Alpha land"), "a reader stepping back an hour over the rename, with no holder changed, names the country as it was then");
}

#[test]
fn why_a_breakdown_is_incomplete_is_kept_per_row_even_with_no_part_column() {
    let held = recording(2, |synthetic, _| {
        snapshot(synthetic, TableId::TagHolders, &[holder("AAA", 1, 7, 70)]);
        snapshot(synthetic, TableId::ArmyTotals, &[ArmyTotalRow { slot: 7, owner_battalions: Recorded::Value(12), ..Default::default() }]);
        snapshot::<ArmyMixRow>(synthetic, TableId::ArmyMix, &[]);
    });
    let state = &drive(&held, &crate::army::DATASET, &Facts::default(), &[("parts", "line")], 2)[1];
    assert!(state.table.columns().iter().all(|c| !c.key.starts_with(crate::army::PART)), "no part column exists");
    assert!(matches!(cell(state, "AAA#7", "battalions"), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("not recorded")), "line battalions are told apart only through the recorded mix: {:?}", cell(state, "AAA#7", "battalions"));
    assert!(matches!(cell(state, "AAA#7", "composition"), Cell::Text(TextValue::NotRecorded(why)) if why.as_str().contains("not recorded")), "{:?}", cell(state, "AAA#7", "composition"));
    assert!(crate::rows::population(state).breakdown.is_some_and(|why| why.as_str().contains("not recorded")), "the view is handed why the breakdown is missing");
    let partless = &drive(&held, &crate::army::DATASET, &Facts::default(), &[("parts", "none")], 2)[1];
    assert!(matches!(cell(partless, "AAA#7", "composition"), Cell::Text(TextValue::NotApplicable(why)) if why.as_str() == crate::army::NO_PARTS), "no split asked for is not applicable, never missing: {:?}", cell(partless, "AAA#7", "composition"));
}

#[test]
fn divisions_manpower_and_strength_split_by_army_group_on_the_chosen_side() {
    let at = |slot: u32, attribution: u8, group: u64, divisions: i64, manpower: Recorded<i64>| ArmyGroupTotalRow { slot, attribution, group, divisions: Recorded::Value(divisions), strength_raw: Recorded::Value(divisions * 900_000 + 12_345), manpower };
    let group = |attribution: u8, group: u64, divisions: i64, manpower: Recorded<i64>| at(7, attribution, group, divisions, manpower);
    let named = |handle: u64, name: &[u8]| OrdersGroupRow { handle, is_army_group: 1, name: Recorded::Value(Some(name.to_vec())), ..Default::default() };
    let held = recording(2, |synthetic, _| {
        snapshot(synthetic, TableId::TagHolders, &[holder("AAA", 1, 7, 70), holder("BBB", 2, 8, 80)]);
        snapshot(synthetic, TableId::ArmyTotals, &[
            ArmyTotalRow { slot: 7, owner_divisions: Recorded::Value(5), host_divisions: Recorded::Value(5), owner_manpower: Recorded::Value(5_000), ..Default::default() },
            ArmyTotalRow { slot: 8, owner_divisions: Recorded::Value(9), owner_manpower: Recorded::Value(9_000), ..Default::default() },
        ]);
        snapshot(synthetic, TableId::ArmyGroupTotals, &[group(0, 0, 1, Recorded::NotRecorded), group(0, 90, 4, Recorded::Value(4_000)), group(1, 91, 5, Recorded::Value(5_000)), at(8, 0, 95, 4, Recorded::Value(4_000)), at(8, 0, 94, 2, Recorded::Value(2_000)), at(8, 0, 96, 1, Recorded::Value(1_000)), at(8, 0, 97, 1, Recorded::Value(1_000)), at(8, 0, 98, 1, Recorded::Value(1_000))]);
        snapshot(synthetic, TableId::OrdersGroups, &[named(90, b"First Army Group"), named(95, b"First Army Group"), named(94, b"First Army Group"), named(96, b"Northern Front"), named(97, b"Army Group 12"), named(98, b"Army Group 2")]);
    });
    let parts = |state: &State| state.table.columns().iter().filter(|c| c.key.starts_with(crate::army::PART)).map(|c| (c.key.to_string(), c.label.to_string())).collect::<Vec<_>>();
    let owner = &drive(&held, &crate::army::DATASET, &Facts::default(), &[("count", "owner"), ("parts", "group-manpower")], 2)[1];
    assert_eq!(
        parts(owner),
        vec![
            ("part::outside".to_owned(), "Outside Any Army Group".to_owned()),
            ("part:n:Army Group 2".to_owned(), "Army Group 2".to_owned()),
            ("part:n:Army Group 12".to_owned(), "Army Group 12".to_owned()),
            ("part:n:First Army Group".to_owned(), "First Army Group".to_owned()),
            ("part:n:Northern Front".to_owned(), "Northern Front".to_owned()),
        ],
        "a group name two countries share is one part, so it has one legend entry and colour; numbered names list in number order"
    );
    let mut names = crate::Names::default();
    names.insert("Northern Front", "Nordfront");
    let localised = &drive(&held, &crate::army::DATASET, &Facts { names: Arc::new(names), ..Facts::default() }, &[("count", "owner"), ("parts", "group-manpower")], 2)[1];
    assert!(
        parts(localised).contains(&("part:n:Northern Front".to_owned(), "Nordfront".to_owned())),
        "a localised name shows translated but keeps the stored name's key, the key the recorder's unlocalised series uses"
    );
    let measured = |state: &State, column: &str| match cell(state, "AAA#7", column) {
        Cell::Value(value) => value.measured(),
        _ => None,
    };
    assert_eq!(measured(owner, "part:n:First Army Group"), Some(Fixed::integer(4_000)));
    let other = match cell(owner, "BBB#8", "part:n:First Army Group") {
        Cell::Value(value) => value.measured(),
        _ => None,
    };
    assert_eq!(other, Some(Fixed::integer(6_000)), "each country's bar reads its own groups of that name, two of them added together");
    assert!(matches!(cell(owner, "AAA#7", "part::outside"), Cell::Value(Value::NotRecorded(_))), "an unknown manpower stays unknown");
    let strength = &drive(&held, &crate::army::DATASET, &Facts::default(), &[("count", "owner"), ("parts", "group-strength")], 2)[1];
    assert_eq!(measured(strength, "part:n:First Army Group"), Fixed::new(3_612_345, 5).ok(), "strength from hundred-thousandths, fractions kept");
    let column = strength.table.columns().iter().find(|c| &*c.key == "part:n:First Army Group").unwrap();
    assert_eq!(column.format, Format::Number(widget_data::NumberFormat::new(2)), "group strength reads with the strength total's decimals, never as a whole number");
    let host = &drive(&held, &crate::army::DATASET, &Facts::default(), &[("count", "host"), ("parts", "group-divisions")], 2)[1];
    assert_eq!(parts(host), vec![("part::unnamed".to_owned(), "Unnamed Army Group".to_owned())], "the hosting side's own groups");

    let older = recording(2, |synthetic, _| {
        snapshot(synthetic, TableId::TagHolders, &[holder("AAA", 1, 7, 70)]);
        snapshot(synthetic, TableId::ArmyTotals, &[ArmyTotalRow { slot: 7, owner_manpower: Recorded::Value(5_000), ..Default::default() }]);
    });
    let state = &drive(&older, &crate::army::DATASET, &Facts::default(), &[("parts", "group-manpower")], 2)[1];
    assert!(parts(state).is_empty(), "a recording made before army groups were totalled holds no parts");
    assert!(matches!(cell(state, "AAA#7", "manpower"), Cell::Value(Value::Known(_))), "and still its totals");
}

#[test]
fn an_army_part_keeps_its_recorded_ordinal_paint_and_one_outside_the_recorded_order_is_neutral() {
    let held = recording(1, |synthetic, _| {
        snapshot(synthetic, TableId::TagHolders, &[holder("AAA", 1, 7, 70)]);
        snapshot(synthetic, TableId::LexicalTokens, &[LexicalTokenRow { token: 10, literal: b"zq_foot".to_vec() }, LexicalTokenRow { token: 11, literal: b"zq_wheels".to_vec() }]);
        snapshot(synthetic, TableId::ArmyTotals, &[ArmyTotalRow { slot: 7, owner_battalions: Recorded::Value(12), ..Default::default() }]);
        snapshot(synthetic, TableId::ArmyMix, &[ArmyMixRow { slot: 7, attribution: 0, token: 10, battalions: 8 }, ArmyMixRow { slot: 7, attribution: 0, token: 11, battalions: 4 }]);
    });
    let part = |key: &str, label: &str| crate::army::Part { key: key.to_owned(), label: label.to_owned(), missing: None, support: Ok(false) };
    let parts = std::collections::BTreeMap::from([("zq_foot".to_owned(), part("zq_g_foot", "Foot")), ("zq_wheels".to_owned(), part("zq_g_wheels", "Wheels"))]);
    let order = std::collections::BTreeMap::from([("zq_g_foot".to_owned(), 3)]);
    let facts = Facts { groups: Arc::new(crate::army::Groups::new(parts, order)), ..Facts::default() };
    let state = &drive(&held, &crate::army::DATASET, &facts, &[("parts", "line")], 1)[0];
    let paint = |key: &str| state.table.columns()[state.table.column(&format!("{}{key}", crate::army::PART)).unwrap_or_else(|| panic!("no part {key}"))].paint;
    assert_eq!(paint("zq_g_foot"), Some(widget_data::model::Paint::Series(3)), "a part in the recorded order keeps its ordinal");
    assert_eq!(paint("zq_g_wheels"), Some(crate::army::UNORDERED), "a part missing from the recorded order is neutral, never a colour picked by its place");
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
        let mut state = table(&rows);
        state.missing = match step % 4 {
            1 => Some(widget_data::missing::Missing::whole("This was not recorded at this hour")),
            2 => Some(widget_data::missing::Missing::part("This was only partly recorded at this hour")),
            3 => Some(widget_data::missing::Missing::part(widget_data::body::Why::sentence("Holders were read in part"))),
            _ => None,
        };
        states.push(Arc::new(state));
    }
    timeline::check_routes(&mut StateCodec::default(), &states).unwrap();
    let mut codec = StateCodec::default();
    let mut bytes = Vec::new();
    for state in &states {
        bytes.clear();
        timeline::Codec::encode_full(&mut codec, state, &mut bytes);
        assert_eq!(timeline::Codec::decode_full(&mut codec, &bytes).unwrap().missing, state.missing, "a refusal keeps whether it was read in part and how its reason ends");
    }
}

#[test]
fn a_table_read_in_part_refuses_in_part_by_its_status_and_never_by_its_words() {
    use replay_columnar::manifest::Status;
    let part = crate::fold::refused_as("Factories are", Status::Truncated { missing: 3 });
    assert!(part.in_part() && part.as_str() == "Factories are only partly recorded at this hour", "{part:?}");
    for status in [Status::NotRecorded, Status::Complete] {
        assert!(!crate::fold::refused_as("Factories are", status).in_part(), "{status:?} is not a read in part");
    }
    assert!(!widget_data::missing::Missing::from(part.as_str()).in_part(), "the same words given as text are whole: only the status makes a refusal in part");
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
    let at = |key: &str| crate::factories::FACTORIES.columns.iter().filter(|column| column.kind == crate::CellKind::Value).position(|column| column.key == key).unwrap_or_else(|| panic!("{key} is a factories column"));
    let mut reading: crate::factories::Reading = [Some(0); 23];
    reading[0] = Some(10 * 100_000);
    reading[1] = None;
    let counts = crate::factories::counts(&reading);
    assert_eq!((counts[at("military.built")], counts[at("all.built")]), (Ok(10), Ok(10)), "built needs no damage, so it stays known");
    for figure in ["military.available", "military.damaged", "all.available"] {
        assert_eq!(counts[at(figure)], Err(crate::factories::Missing::NotRecorded), "{figure} is made from the damage, which was not recorded");
    }
    assert_eq!(counts[at("naval.built")], Ok(0), "naval needs nothing that is missing");
    for figure in ["military.intact", "all.damaged", "all.intact", "military+naval.damaged", "military+naval.intact"] {
        assert_eq!(counts[at(figure)], Err(crate::factories::Missing::NotRecorded), "{figure} is made from the damage, which was not recorded");
    }
    assert_eq!((counts[at("naval.intact")], counts[at("naval+civilian.damaged")], counts[at("naval+civilian.intact")]), (Ok(0), Ok(0), Ok(0)), "naval and civilian damage stay known");
    let mut hurt: crate::factories::Reading = [Some(0); 23];
    hurt[0] = Some(10 * 100_000);
    hurt[1] = Some(3 * 100_000);
    hurt[4] = Some(4 * 100_000);
    hurt[5] = Some(100_000);
    let counts = crate::factories::counts(&hurt);
    assert_eq!((counts[at("military.damaged")], counts[at("military.intact")], counts[at("naval.intact")]), (Ok(3), Ok(7), Ok(3)), "a group's undamaged factories are its built less its damaged");
    assert_eq!((counts[at("all.damaged")], counts[at("all.intact")]), (Ok(4), Ok(10)), "every group's damaged and undamaged together");
    assert_eq!((counts[at("military+naval.damaged")], counts[at("military+naval.intact")], counts[at("military+civilian.damaged")], counts[at("military+civilian.intact")]), (Ok(4), Ok(10), Ok(3), Ok(7)), "each pair's damaged and undamaged");
    hurt[17] = Some(2);
    hurt[18] = Some(1);
    let counts = crate::factories::counts(&hurt);
    assert_eq!((counts[at("military.received")], counts[at("military+naval.received")], counts[at("all.received")]), (Ok(3), Ok(3), Ok(3)), "factories received from subjects and from others are the group's, each pair's and every group's Received part");
    assert_eq!((counts[at("military.available")], counts[at("military.own-available")]), (Ok(7), Ok(4)), "the group's own part is its available count less what it received");
    assert_eq!((counts[at("military.from-subjects")], counts[at("military.from-others")], counts[at("military.to-overlord")], counts[at("civilian.consumer-goods")]), (Ok(2), Ok(1), Ok(0), Ok(0)), "each source and each use is its own figure");
    hurt[17] = None;
    let counts = crate::factories::counts(&hurt);
    assert_eq!((counts[at("military.available")], counts[at("military.received")], counts[at("military.own-available")]), (Ok(7), Err(crate::factories::Missing::NotRecorded), Err(crate::factories::Missing::NotRecorded)), "a received count not recorded leaves the Received part and the own part not recorded, never the count");
    let mut given_away: crate::factories::Reading = [Some(0); 23];
    given_away[2] = Some(i64::MIN);
    let counts = crate::factories::counts(&given_away);
    assert_eq!(counts[at("military.available")], Err(crate::factories::Missing::NotWhole), "a count given away past what the game shows is not a figure");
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
    assert!(campaign.recording.hours(0) >= 730, "a 730-hour session is written whole, not cut at one unit");
}

#[test]
fn a_damaged_cell_delta_changes_nothing() {
    let base = Arc::new(table(&[(1, 10), (2, 20), (3, 30)]));
    let next = Arc::new(table(&[(1, 11), (2, 20), (3, 33)]));
    let mut bytes = Vec::new();
    timeline::Codec::encode_delta(&mut StateCodec::default(), &base, &next, &mut bytes);
    let mut held = Arc::clone(&base);
    timeline::Codec::apply_delta(&mut StateCodec::default(), &mut held, &bytes).unwrap();
    assert_eq!(held, next);
    let mut held = Arc::clone(&base);
    assert!(timeline::Codec::apply_delta(&mut StateCodec::default(), &mut held, &bytes[..bytes.len() - 1]).is_err(), "a cut delta is refused");
    assert_eq!(held, base, "and changes nothing");
}

#[test]
fn a_role_painted_state_stores_each_role_by_name_and_keeps_a_role_it_does_not_know() {
    use widget_data::model::{Paint, UnknownRole};
    let missing = Paint::Role(scene_style::ColourRole::Missing);
    let unknown = Paint::UnknownRole(UnknownRole::named("a-role-from-a-newer-design"));
    let mut table = Table::new(vec![Column::new("paint", "Colour").paint(missing), Column::new("battalions", "Battalions")]);
    table.push(RowKey::new("AAA"), vec![Cell::Paint(missing), known(3)]).unwrap();
    table.push(RowKey::new("BBB"), vec![Cell::Paint(unknown), known(4)]).unwrap();
    let base = Arc::new(State::new(table));
    let mut full = Vec::new();
    timeline::Codec::encode_full(&mut StateCodec::default(), &base, &mut full);
    for name in [scene_style::ColourRole::Missing.name(), "a-role-from-a-newer-design"] {
        assert!(full.windows(name.len()).any(|at| at == name.as_bytes()), "{name} is stored by its name");
    }
    assert_eq!(timeline::Codec::decode_full(&mut StateCodec::default(), &full).unwrap(), base, "the unit decodes whole, the unknown role with it");
    let mut next = (*base).clone();
    next.table.set(0, 0, Cell::Paint(unknown));
    next.table.set(1, 0, Cell::Paint(missing));
    let next = Arc::new(next);
    let mut delta = Vec::new();
    timeline::Codec::encode_delta(&mut StateCodec::default(), &base, &next, &mut delta);
    assert_eq!(applied(&base, &delta), *next);
}

fn shown_rows(ids: &[u32]) -> crate::Shown<u32> {
    let mut shown = crate::Shown::<u32>::new(vec![Column::new("name", "name"), Column::new("battalions", "Battalions")]);
    for &id in ids {
        row(&mut shown, id, "AAA");
    }
    shown.take(&mut Vec::new());
    shown.take_day(&mut Vec::new());
    shown
}

fn applied(before: &State, bytes: &[u8]) -> State {
    let mut held = Arc::new(before.clone());
    timeline::Codec::apply_delta(&mut StateCodec::default(), &mut held, bytes).unwrap();
    (*held).clone()
}

#[test]
fn a_cell_set_back_within_the_hour_writes_nothing() {
    let mut shown = shown_rows(&[1, 2]);
    shown.set_cell(1, 1, known(40));
    shown.set_cell(1, 1, known(1));
    let mut bytes = Vec::new();
    assert!(!shown.take(&mut bytes), "an hour whose only cell went back to its value changed nothing");
    assert!(bytes.is_empty(), "and wrote nothing: {bytes:?}");
    assert!(!shown.take_day(&mut bytes) && bytes.is_empty(), "nor did its day");
}

#[test]
fn a_cell_set_then_its_row_removed_removes_the_row() {
    let mut shown = shown_rows(&[1, 2, 3]);
    let start = shown.shown().clone();
    let (mut hour, mut day) = (Vec::new(), Vec::new());
    shown.set_cell(2, 1, known(40));
    shown.remove(2);
    assert!(shown.take(&mut hour));
    assert_eq!(keys_in_order(shown.shown()), ["AAA#1", "AAA#3"]);
    assert_eq!(applied(&start, &hour), *shown.shown(), "the hour's delta is the removal");
    assert!(shown.take_day(&mut day));
    assert_eq!(applied(&start, &day), *shown.shown(), "and so is the day's");
}

#[test]
fn a_row_that_appears_and_changes_in_one_hour_is_inserted_changed() {
    let mut shown = shown_rows(&[1, 3]);
    let start = shown.shown().clone();
    let (mut hour, mut day) = (Vec::new(), Vec::new());
    row(&mut shown, 2, "BBB");
    shown.set_cell(2, 1, known(77));
    shown.set_cell(3, 1, known(33));
    assert!(shown.take(&mut hour));
    assert_eq!(keys_in_order(shown.shown()), ["AAA#1", "BBB#2", "AAA#3"]);
    assert_eq!(cell(shown.shown(), "BBB#2", "battalions"), &known(77), "the row appears with the cell set after it");
    assert_eq!(cell(shown.shown(), "AAA#3", "battalions"), &known(33));
    assert_eq!(applied(&start, &hour), *shown.shown());
    assert!(shown.take_day(&mut day));
    assert_eq!(applied(&start, &day), *shown.shown());
}

#[test]
fn a_day_whose_only_change_is_undone_within_the_day_writes_no_day_delta() {
    let mut shown = shown_rows(&[1, 2, 3]);
    let steps: [&dyn Fn(&mut crate::Shown<u32>); 4] = [
        &|s| {
            s.set_cell(1, 1, known(50));
            row(s, 4, "DDD");
            s.remove(3);
        },
        &|s| {
            s.set_cell(1, 1, known(1));
            s.remove(4);
            row(s, 3, "AAA");
        },
        &|s| s.set_cell(2, 1, known(9)),
        &|s| s.set_cell(2, 1, known(2)),
    ];
    for step in steps {
        step(&mut shown);
        assert!(shown.take(&mut Vec::new()), "every hour changes something");
    }
    let mut bytes = Vec::new();
    assert!(!shown.take_day(&mut bytes), "the day ends as it began");
    assert!(bytes.is_empty(), "and writes nothing: {bytes:?}");
}

#[derive(Clone, Debug)]
enum Edit {
    Row { id: u32, tag: u8, value: i8 },
    Cell { id: u32, value: i8, far: bool },
    Remove(u32),
    Clear,
    Refuse(bool),
    Reset(bool),
    Take,
    Day,
}

fn edits() -> impl proptest::strategy::Strategy<Value = Vec<Edit>> {
    use proptest::prelude::*;
    let edit = prop_oneof![
        3 => (0..6u32, 0..2u8, any::<i8>()).prop_map(|(id, tag, value)| Edit::Row { id, tag, value }),
        6 => (0..6u32, any::<i8>(), any::<bool>()).prop_map(|(id, value, far)| Edit::Cell { id, value, far }),
        2 => (0..6u32).prop_map(Edit::Remove),
        1 => Just(Edit::Clear),
        1 => any::<bool>().prop_map(Edit::Refuse),
        1 => any::<bool>().prop_map(Edit::Reset),
        5 => Just(Edit::Take),
        2 => Just(Edit::Day),
    ];
    proptest::collection::vec(edit, 0..80)
}

fn width_columns(wide: bool) -> Vec<Column> {
    let mut columns = vec![Column::new("name", "name"), Column::new("battalions", "Battalions")];
    if wide {
        columns.extend((2..70).map(|at| Column::new(format!("extra{at}"), "Extra")));
    }
    columns
}

proptest::proptest! {
    #[test]
    fn single_cells_write_what_whole_rows_write_and_every_delta_rebuilds_its_state(edits in edits()) {
        let (mut cells, mut rows, mut direct) = (crate::Shown::<u32>::new(width_columns(false)), crate::Shown::<u32>::new(width_columns(false)), crate::Shown::<u32>::new(width_columns(false)));
        let mut model: std::collections::BTreeMap<u32, (RowKey, Vec<Cell>)> = std::collections::BTreeMap::new();
        let mut wide = false;
        let (mut hour_state, mut day_state) = (cells.shown().clone(), cells.shown().clone());
        let mut summary = crate::Changed::default();
        for edit in edits {
            match edit {
                Edit::Row { id, tag, value } => {
                    let mut row = vec![Cell::Empty, known(i64::from(value))];
                    row.resize(width_columns(wide).len(), known(i64::from(id)));
                    let key = RowKey::new(format!("{}#{id}", ["AAA", "BBB"][usize::from(tag)]));
                    cells.set(id, key.clone(), row.clone());
                    rows.set(id, key.clone(), row.clone());
                    direct.set(id, key.clone(), row.clone());
                    model.insert(id, (key, row));
                }
                Edit::Cell { id, value, far } => {
                    proptest::prop_assert_eq!(cells.has(id), model.contains_key(&id));
                    if let Some((key, row)) = model.get_mut(&id) {
                        let column = if far && wide { 69 } else { 1 };
                        row[column] = known(i64::from(value));
                        cells.set_cell(id, column, known(i64::from(value)));
                        rows.set(id, key.clone(), row.clone());
                        direct.set_cell(id, column, known(i64::from(value)));
                    }
                }
                Edit::Remove(id) => {
                    cells.remove(id);
                    rows.remove(id);
                    direct.remove(id);
                    model.remove(&id);
                }
                Edit::Clear => {
                    cells.clear();
                    rows.clear();
                    direct.clear();
                    model.clear();
                }
                Edit::Refuse(on) => {
                    let why: Option<widget_data::missing::Missing> = on.then(|| widget_data::missing::Missing::from("refused"));
                    cells.refuse(why.clone());
                    rows.refuse(why.clone());
                    direct.refuse(why);
                }
                Edit::Reset(to) => {
                    wide = to;
                    cells.reset(width_columns(wide));
                    rows.reset(width_columns(wide));
                    direct.reset(width_columns(wide));
                    for (&id, (key, row)) in &mut model {
                        row.resize(width_columns(wide).len(), known(i64::from(id)));
                        cells.set(id, key.clone(), row.clone());
                        rows.set(id, key.clone(), row.clone());
                        direct.set(id, key.clone(), row.clone());
                    }
                }
                Edit::Take => {
                    let (mut a, mut b) = (Vec::new(), Vec::new());
                    let changed = cells.take(&mut a);
                    let direct_changed = direct.take_changed(&mut summary);
                    proptest::prop_assert_eq!((changed, &a), (rows.take(&mut b), &b), "an hour of single cells writes what whole rows write");
                    proptest::prop_assert_eq!(direct_changed, changed, "take_changed reports the same change flag as take");
                    proptest::prop_assert_eq!(direct.shown(), cells.shown(), "take_changed leaves the same shown state as take");
                    proptest::prop_assert_eq!(changed, hour_state != *cells.shown());
                    if changed {
                        let decoded = crate::changed(&a, cells.shown().table.columns().len()).unwrap();
                        let expected_removed_ids: Vec<u128> = summary.removed.iter().map(|&at| crate::chain_row_id(hour_state.table.rows()[at].key.as_str())).collect();
                        proptest::prop_assert_eq!(&summary.removed_row_ids, &expected_removed_ids, "take_changed reports removed row ids");
                        let without_ids = crate::Changed { removed_row_ids: Vec::new(), ..summary.clone() };
                        proptest::prop_assert_eq!(&without_ids, &decoded, "take_changed matches decoding the delta bytes");
                        proptest::prop_assert_eq!(&applied(&hour_state, &a), cells.shown(), "the hour's delta rebuilds the hour");
                    }
                    hour_state = cells.shown().clone();
                }
                Edit::Day => {
                    for shown in [&mut cells, &mut rows] {
                        shown.take(&mut Vec::new());
                    }
                    direct.take_changed(&mut summary);
                    hour_state = cells.shown().clone();
                    let (mut a, mut b) = (Vec::new(), Vec::new());
                    let changed = cells.take_day(&mut a);
                    proptest::prop_assert_eq!((changed, &a), (rows.take_day(&mut b), &b), "a day of single cells writes what whole rows write");
                    proptest::prop_assert_eq!(changed, day_state != *cells.shown(), "a day says it changed exactly when it did");
                    if changed {
                        proptest::prop_assert_eq!(&applied(&day_state, &a), cells.shown(), "the day's delta rebuilds the day from where it began");
                    }
                    day_state = cells.shown().clone();
                }
            }
        }
        proptest::prop_assert_eq!(cells.fault(), None);
        proptest::prop_assert_eq!(rows.fault(), None);
        proptest::prop_assert_eq!(direct.fault(), None);
    }
}

#[test]
fn a_cell_shown_cannot_place_is_named_not_dropped() {
    let cases: [(&str, &dyn Fn(&mut crate::Shown<u32>)); 7] = [
        ("row 9 is not shown", &|s| s.set_cell(9, 1, known(5))),
        ("row 1 was removed or cleared earlier in the hour", &|s| {
            s.remove(1);
            s.set_cell(1, 1, known(5));
        }),
        ("row 1 has 2 columns, so column 7 is past its end", &|s| s.set_cell(1, 7, known(5))),
        ("row 4 has 2 cells, so column 7 is past its end", &|s| {
            row(s, 4, "DDD");
            s.set_cell(4, 7, known(5));
        }),
        ("row 5 was set with 1 cells for 2 columns", &|s| s.set(5, RowKey::new("EEE#5"), vec![Cell::Empty])),
        ("row 6 was set with a key another row already shows", &|s| s.set(6, RowKey::new("AAA#1"), vec![Cell::Empty, known(6)])),
        ("the columns changed this hour and row 1 was not set whole", &|s| {
            s.reset(vec![Column::new("name", "name"), Column::new("battalions", "Battalions"), Column::new("extra", "Extra")]);
            s.set_cell(1, 1, known(5));
        }),
    ];
    for (named, mistake) in cases {
        let mut shown = shown_rows(&[1, 2]);
        mistake(&mut shown);
        shown.take(&mut Vec::new());
        shown.take_day(&mut Vec::new());
        let fault = shown.fault().unwrap_or_else(|| panic!("{named}: the mistake is named, not dropped"));
        assert!(fault.starts_with(crate::MISPLACED) && fault.contains(named), "{named}: {fault}");
    }
    let mut shown = shown_rows(&[1, 2]);
    shown.set_cell(1, 1, known(9));
    row(&mut shown, 3, "CCC");
    shown.remove(2);
    shown.take(&mut Vec::new());
    shown.take_day(&mut Vec::new());
    assert_eq!(shown.fault(), None, "a fold that places every cell has no fault");
}

#[test]
fn a_rejected_cell_delta_preserves_its_missing_reason_and_population() {
    let mut base = table(&[(1, 10), (2, 20)]);
    base.missing = Some(widget_data::missing::Missing::from("not recorded at this hour"));
    let mut next = table(&[(1, 11), (2, 20)]);
    next.population = crate::rows::Population { unplaced: 2, ..crate::rows::Population::default() };
    let (base, next) = (Arc::new(base), Arc::new(next));
    let mut bytes = Vec::new();
    timeline::Codec::encode_delta(&mut StateCodec::default(), &base, &next, &mut bytes);
    let mut held = Arc::clone(&base);
    timeline::Codec::apply_delta(&mut StateCodec::default(), &mut held, &bytes).unwrap();
    assert_eq!(held, next, "the whole delta applies");
    let mut held = Arc::clone(&base);
    assert!(timeline::Codec::apply_delta(&mut StateCodec::default(), &mut held, &bytes[..bytes.len() - 1]).is_err(), "a delta cut in its last cell is refused");
    assert_eq!(held, base, "and leaves the reason, the population and the cells as they were");
}

#[test]
fn duplicate_row_keys_refuse_the_hour_before_any_delta_is_published() {
    let wide = || vec![Column::new("name", "name"), Column::new("battalions", "Battalions"), Column::new("extra", "Extra")];
    let cases: [(&str, &dyn Fn(&mut crate::Shown<u32>)); 3] = [
        ("a column change", &|s| {
            s.reset(wide());
            s.set(1, RowKey::new("AAA#1"), vec![Cell::Empty, known(1), known(1)]);
            s.set(2, RowKey::new("AAA#1"), vec![Cell::Empty, known(2), known(2)]);
        }),
        ("a key another shown row holds", &|s| s.set(3, RowKey::new("AAA#1"), vec![Cell::Empty, known(3)])),
        ("two new rows with one key", &|s| {
            s.set(3, RowKey::new("ZZZ"), vec![Cell::Empty, known(3)]);
            s.set(4, RowKey::new("ZZZ"), vec![Cell::Empty, known(4)]);
        }),
    ];
    for (named, mistake) in cases {
        let mut shown = shown_rows(&[1, 2]);
        let before = shown.shown().clone();
        mistake(&mut shown);
        let mut bytes = Vec::new();
        assert!(!shown.take(&mut bytes), "{named}: the hour is refused");
        assert!(bytes.is_empty(), "{named}: and writes nothing: {bytes:?}");
        assert_eq!(shown.shown(), &before, "{named}: the shown state does not advance");
        assert!(shown.fault().is_some_and(|why| why.starts_with(crate::MISPLACED) && why.contains("key another row")), "{named}: {:?}", shown.fault());
    }
}

#[test]
fn refusing_a_changed_table_visits_each_saved_cell_once() {
    const ROWS: u32 = 1_500;
    const WIDTH: usize = 15;
    let mut shown = crate::Shown::<u32>::new((0..WIDTH).map(|at| Column::new(format!("c{at}"), "c")).collect());
    for id in 0..ROWS {
        shown.set(id, RowKey::new(format!("T{id}#{id}")), vec![known(i64::from(id)); WIDTH]);
    }
    shown.take(&mut Vec::new());
    shown.take_day(&mut Vec::new());
    for id in 0..ROWS {
        for column in 0..WIDTH {
            shown.set_cell(id, column, known(i64::from(id) + 1 + column as i64));
        }
    }
    shown.take(&mut Vec::new());
    let start = fold::VISITS.with(std::cell::Cell::get);
    shown.clear();
    shown.take(&mut Vec::new());
    let spent = fold::VISITS.with(std::cell::Cell::get) - start;
    let saved = u64::from(ROWS) * WIDTH as u64;
    assert!(spent <= 4 * (u64::from(ROWS) + saved), "a refusal after a day that changed every figure visited {spent} entries for {saved} saved cells");
    assert!(shown.take_day(&mut Vec::new()), "and the day still ends with every row gone");
    assert!(shown.shown().table.is_empty());
}

#[test]
fn a_complete_table_does_not_witness_a_deleted_slot() {
    let held = recording(2, |synthetic, hour| {
        let mut holders = vec![holder("AAA", 1, 7, 70)];
        if hour == 0 {
            holders.push(holder("BBB", 2, 3, 30));
        }
        snapshot(synthetic, TableId::TagHolders, &holders);
    });
    let mut cursor = held.cursor(0, &[fold::Input { table: TableId::TagHolders, columns: &[], keyed: true }]);
    cursor.at(0, true);
    let at = cursor.at(1, false);
    let tags = at.input(0);
    assert!(tags.complete(), "the table is complete at hour 1");
    let &[(gone, _)] = tags.deleted() else { panic!("one row left the table: {:?}", tags.deleted()) };
    assert!(!tags.witnessed(gone), "a complete table witnessed the slot of a row it no longer holds");
    assert!((0..64).any(|slot| slot != gone && tags.witnessed(slot)), "a complete table witnesses the slot of a row it holds");
}

#[test]
fn the_countries_table_keys_each_holder_by_slot_follows_a_holder_change_refuses_unknown_holders_and_clears_on_a_gap() {
    let held = recording(8, |synthetic, hour| {
        if hour == 7 {
            synthetic.table::<TagHolderRow>(TableId::TagHolders, replay_journal::synthetic::Input::Snapshot { rows: &[holder("AAA", 1, 3, 70)], partial: Some(1), read: true, sample: replay_journal::synthetic::Sample::FromReadBit }).expect("a holders read in part is written");
            return;
        }
        if hour == 3 {
            synthetic.table::<TagHolderRow>(TableId::TagHolders, replay_journal::synthetic::Input::Unavailable { reason: "withheld for the test", read: false, sample: replay_journal::synthetic::Sample::FromReadBit }).unwrap();
            return;
        }
        let aaa = if hour < 2 { 7 } else { 3 };
        snapshot(synthetic, TableId::TagHolders, &[holder("AAA", 1, aaa, 70), holder("BBB", 2, 1, 10), holder("D01", 3, 9, 9)]);
    });
    let mut identities = Identities::default();
    identities.known(0, 7);
    identities.push("AAA", 0, Identity { name: TextValue::from_option(Some("Alpha"), Reason::new("no name").unwrap()), paint: widget_data::model::Paint::Series(4), art: None });
    identities.vacant("D01", 0);
    identities.push("D01", 1, Identity { name: TextValue::from_option(Some("Delta Republic"), Reason::new("no name").unwrap()), paint: widget_data::model::Paint::Series(5), art: None });
    identities.vacant("D01", 2);
    let facts = Facts { identities: Arc::new(identities), ..Facts::default() };
    let (states, _) = drive_gapped(&held, &crate::countries::DATASET, &facts, &[], 8, &[5]);
    assert_eq!(keys(&states[0]), ["AAA#7", "BBB#1"], "one row per slot holding a country, keyed TAG#slot; a dynamic slot the game has not given a country is no row");
    assert_eq!(text(cell(&states[1], "D01#9", "name")), Some("Delta Republic"), "the dynamic slot is a row while the game's country holds it");
    assert!(!keys(&states[2]).contains(&"D01#9"), "and no row once the slot is vacant again");
    assert_eq!((text(cell(&states[0], "AAA#7", "name")), cell(&states[0], "AAA#7", "paint"), text(cell(&states[0], "AAA#7", "tag"))), (Some("Alpha"), &Cell::Paint(widget_data::model::Paint::Series(4)), Some("AAA")));
    assert!(matches!(cell(&states[0], "BBB#1", "name"), Cell::Text(TextValue::Partial { text, .. }) if text.as_str() == "BBB"), "a name the recording does not hold is the tag with the reason: {:?}", cell(&states[0], "BBB#1", "name"));
    assert_eq!(keys(&states[2]), ["AAA#3", "BBB#1"], "a holder change re-keys the row to the new slot");
    assert!(states[3].missing.as_deref().is_some_and(|why| why.contains("Countries are")) && states[3].table.is_empty(), "unknown holders refuse the hour by name: {:?}", states[3].missing);
    assert_eq!((keys(&states[4]), states[4].missing.is_none()), (vec!["AAA#3", "BBB#1"], true), "the rows come back when the holders do");
    assert!(states[5].missing.as_deref() == Some("no session at this hour") && states[5].table.is_empty(), "a gap clears the table and says why");
    assert_eq!((keys(&states[6]), states[6].missing.is_none()), (vec!["AAA#3", "BBB#1"], true));
    assert!(states[3].missing.as_ref().is_some_and(|why| !why.in_part()), "holders not read at all refuse the hour whole");
    assert!(states[7].missing.as_ref().is_some_and(widget_data::missing::Missing::in_part) && states[7].table.is_empty(), "holders read only in part refuse the hour in part, so the diagnostics and agent reads can say so: {:?}", states[7].missing);
}

fn army_facts() -> Facts {
    let part = |key: &str, label: &str, support: bool| crate::army::Part { key: key.to_owned(), label: label.to_owned(), missing: None, support: Ok(support) };
    let parts = std::collections::BTreeMap::from([("zq_foot".to_owned(), part("group:zq_foot", "Foot", false)), ("zq_eng".to_owned(), part("group:zq_support", "Support", true))]);
    let order = std::collections::BTreeMap::from([("group:zq_foot".to_owned(), 0), ("group:zq_support".to_owned(), 1)]);
    Facts { groups: Arc::new(crate::army::Groups::new(parts, order)), ..Facts::default() }
}

fn tokens(synthetic: &mut replay_journal::synthetic::Synthetic, spelled: &[(u32, &str)]) {
    snapshot(synthetic, TableId::LexicalTokens, &spelled.iter().map(|&(token, literal)| LexicalTokenRow { token, literal: literal.as_bytes().to_vec() }).collect::<Vec<_>>());
}

#[test]
fn army_equipment_value_is_each_held_design_at_its_cost_at_the_hour_and_not_recorded_by_name_while_a_reading_is_missing() {
    use replay_data::rows::{COMBAT_LOG_VARIANT_TYPE, DivisionEquipmentCountRow, DivisionEquipmentDesignRow, VariantStatsRow};
    let cost = |variant: u32, raw: i64| {
        let mut values = [None; 10];
        values[VariantStatsRow::BUILD_COST_IC] = Some(raw);
        VariantStatsRow { variant: (u64::from(variant) << 32) | u64::from(COMBAT_LOG_VARIANT_TYPE), values, ..Default::default() }
    };
    let design = |side: u8, variant: Option<u32>, items: i64| DivisionEquipmentDesignRow { slot: 7, side, archetype: Some(30), variant, held: Recorded::Value(items * 100_000) };
    let held = recording(6, |synthetic, hour| {
        snapshot(synthetic, TableId::TagHolders, &[holder("AAA", 1, 7, 70)]);
        tokens(synthetic, &[(30, "zq_rifles")]);
        snapshot(synthetic, TableId::ArmyTotals, &[ArmyTotalRow { slot: 7, owner_divisions: Recorded::Value(2), host_divisions: Recorded::Value(1), ..Default::default() }]);
        snapshot(synthetic, TableId::DivisionEquipmentCounts, &[DivisionEquipmentCountRow { slot: 7, side: 0, divisions: Recorded::Value(2), unpooled: Recorded::Value(i64::from(hour == 4)), ..Default::default() }]);
        let mut designs = vec![design(0, Some(5), 100), design(0, Some(6), 50), design(1, Some(6), 1_000)];
        if hour == 5 {
            designs.push(design(0, None, 1));
        }
        snapshot(synthetic, TableId::DivisionEquipmentByDesign, &designs);
        let mut stats = vec![cost(5, 50_000)];
        match hour {
            0 => stats.push(cost(6, 100_000)),
            2 => {}
            _ => stats.push(cost(6, 80_000)),
        }
        snapshot(synthetic, TableId::VariantStats, &stats);
    });
    let ic = |whole: i128| Cell::Value(Value::known(Fixed::new(whole * 100_000, crate::army::EQUIPMENT_DECIMALS).unwrap()));
    let not_recorded = |state: &State, column: &str, says: &str| matches!(cell(state, "AAA#7", column), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains(says));
    let owner = drive(&held, &crate::army::DATASET, &Facts::default(), &[], 6);
    assert_eq!(cell(&owner[0], "AAA#7", "equipment"), &ic(100), "100 items at 0.5 IC and 50 at 1 IC: items and costs are both hundred-thousandths, so the product drops one scale");
    assert_eq!(cell(&owner[1], "AAA#7", "equipment"), &ic(90), "a design's cost is read at the hour, so a cheaper design lowers the value");
    assert!(not_recorded(&owner[2], "equipment", "design 6"), "a held design whose cost is not recorded leaves the value not recorded, naming it: {:?}", cell(&owner[2], "AAA#7", "equipment"));
    assert_eq!(cell(&owner[3], "AAA#7", "equipment"), &ic(90));
    assert!(not_recorded(&owner[4], "equipment", "1 division's equipment was not read"), "{:?}", cell(&owner[4], "AAA#7", "equipment"));
    assert!(not_recorded(&owner[5], "equipment", "design is not recorded"), "{:?}", cell(&owner[5], "AAA#7", "equipment"));
    let host = drive(&held, &crate::army::DATASET, &Facts::default(), &[("count", "host")], 1);
    assert_eq!(cell(&host[0], "AAA#7", "equipment"), &ic(1_000), "expeditionary forces count for the host when asked");
    let by_type = drive(&held, &crate::army::DATASET, &Facts::default(), &[("parts", "equipment")], 3);
    assert_eq!(cell(&by_type[0], "AAA#7", "part:zq_rifles"), &ic(100), "the value splits by equipment type");
    assert!(not_recorded(&by_type[2], "part:zq_rifles", "design 6"), "and its parts are not recorded with it");
}

#[test]
fn army_folds_line_battalions_support_companies_divisions_manpower_and_strength_in_table_and_series_and_factories_emits_all_three_modes() {
    let held = recording(2, |synthetic, hour| {
        snapshot(synthetic, TableId::TagHolders, &[holder("AAA", 1, 7, 70)]);
        tokens(synthetic, &[(10, "zq_foot"), (11, "zq_eng")]);
        snapshot(synthetic, TableId::ArmyMix, &[ArmyMixRow { slot: 7, attribution: 0, token: 10, battalions: 20 + i64::from(hour) }, ArmyMixRow { slot: 7, attribution: 0, token: 11, battalions: 4 }]);
        snapshot(
            synthetic,
            TableId::ArmyTotals,
            &[ArmyTotalRow {
                slot: 7,
                owner_battalions: Recorded::Value(24 + i64::from(hour)),
                owner_divisions: Recorded::Value(3),
                owner_manpower: Recorded::Value(25_000),
                owner_strength_raw: Recorded::Value(1_250_000),
                host_battalions: Recorded::Value(18),
                host_divisions: Recorded::Value(2),
                host_manpower: Recorded::Value(19_000),
                host_strength_raw: Recorded::NotRecorded,
            }],
        );
        snapshot(
            synthetic,
            TableId::CountryFactories,
            &[CountryFactoriesRow {
                country: 70,
                military_total_raw: 10 * 100_000,
                military_damaged_raw: 2 * 100_000,
                civilian_total_raw: 8 * 100_000,
                consumer_goods: 3,
                ..Default::default()
            }],
        );
    });
    let owner_states = drive(&held, &crate::army::DATASET, &army_facts(), &[("parts", "line")], 2);
    assert_eq!((cell(&owner_states[0], "AAA#7", "battalions"), cell(&owner_states[0], "AAA#7", "support")), (&known(20), &known(4)), "battalions are line battalions; support companies are their own measure");
    assert_eq!(cell(&owner_states[1], "AAA#7", "battalions"), &known(21));
    assert_eq!(cell(&owner_states[0], "AAA#7", "part:group:zq_foot"), &known(20), "the unit-group parts of line battalions leave support companies out");
    assert!(owner_states[0].table.column("part:group:zq_support").is_none());
    let unclassed = drive(&held, &crate::army::DATASET, &Facts::default(), &[], 1);
    for column in ["battalions", "support"] {
        assert!(matches!(cell(&unclassed[0], "AAA#7", column), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("cannot be told apart")), "a sub-unit the content does not class leaves both not recorded, naming it: {:?}", cell(&unclassed[0], "AAA#7", column));
    }
    let support_states = drive(&held, &crate::army::DATASET, &army_facts(), &[("parts", "support")], 1);
    assert_eq!(cell(&support_states[0], "AAA#7", "part:group:zq_support"), &known(4));
    assert!(support_states[0].table.column("part:group:zq_foot").is_none(), "support companies split into their own groups");
    let manpower_states = drive(&held, &crate::army::DATASET, &army_facts(), &[], 1);
    assert!(manpower_states[0].table.columns().iter().all(|c| !c.key.starts_with(crate::army::PART)), "no part is made when no split is asked for");
    assert!(crate::rows::population(&manpower_states[0]).breakdown.is_some_and(|why| why.as_str() == crate::army::NO_PARTS), "and the view is told why by name");
    assert_eq!(cell(&owner_states[0], "AAA#7", "divisions"), &known(3));
    assert_eq!(cell(&owner_states[0], "AAA#7", "manpower"), &known(25_000));
    assert_eq!(cell(&owner_states[0], "AAA#7", "strength"), &Cell::Value(Value::known(Fixed::new(1_250_000, 5).unwrap())));
    let host_states = drive(&held, &crate::army::DATASET, &Facts::default(), &[("count", "host")], 2);
    assert_eq!(cell(&host_states[0], "AAA#7", "divisions"), &known(2));
    assert_eq!(cell(&host_states[0], "AAA#7", "manpower"), &known(19_000));
    assert!(matches!(cell(&host_states[0], "AAA#7", "strength"), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("strength")));

    let mut army_fold = (crate::army::DATASET.open)(&crate::army::ARMY.instance(crate::army::ARMY.params([("parts", "line")]).unwrap()), &army_facts());
    let mut cursor = held.cursor(0, crate::army::DATASET.inputs);
    army_fold.hour(&cursor.at(0, true));
    let mut seed = Vec::new();
    army_fold.series().unwrap().take(&mut Vec::new());
    army_fold.series().unwrap().seed(&mut seed);
    let records = crate::stream::Decoder::default().hour(0, &seed).unwrap();
    let mut state = crate::stream_replay::SeriesReplay::default();
    state.hour(0, &records, |_| {});
    let part = |p: u32| ((7u64) << 32) | u64::from(p);
    assert_eq!(state.lines.get(&part(crate::army::PART_BATTALIONS)).map(|(r, _)| r), Some(&crate::stream::Reading::Value(20)));
    assert_eq!(state.lines.get(&part(crate::army::PART_SUPPORT)).map(|(r, _)| r), Some(&crate::stream::Reading::Value(4)));
    assert_eq!(state.lines.get(&part(crate::army::PART_DIVISIONS)).map(|(r, _)| r), Some(&crate::stream::Reading::Value(3)));
    assert_eq!(state.lines.get(&part(crate::army::PART_MANPOWER)).map(|(r, _)| r), Some(&crate::stream::Reading::Value(25_000)));
    assert_eq!(state.lines.get(&part(crate::army::PART_STRENGTH)).map(|(r, _)| r), Some(&crate::stream::Reading::Value(1_250_000)));
    let group = |key: &str| part(crate::parts::series_id(key));
    assert_eq!(state.lines.get(&group("group:zq_foot")).map(|(r, _)| r), Some(&crate::stream::Reading::Value(20)), "each unit group of line battalions is a series beside the totals, keyed by its part column's key");
    assert!(!state.lines.contains_key(&group("group:zq_support")), "support companies are no part of line battalions");
    assert_eq!(state.lines.keys().filter(|&&key| crate::parts::is_series_part(key as u32)).count(), 1);

    let mut fac_fold = (crate::factories::DATASET.open)(&crate::factories::FACTORIES.instance(crate::factories::FACTORIES.defaults()), &Facts::default());
    let mut cursor = held.cursor(0, crate::factories::DATASET.inputs);
    fac_fold.hour(&cursor.at(0, true));
    let mut fseed = Vec::new();
    fac_fold.series().unwrap().take(&mut Vec::new());
    fac_fold.series().unwrap().seed(&mut fseed);
    let frecords = crate::stream::Decoder::default().hour(0, &fseed).unwrap();
    let mut fstate = crate::stream_replay::SeriesReplay::default();
    fstate.hour(0, &frecords, |_| {});
    assert_eq!(fstate.lines.get(&part(crate::factories::series_part("all", crate::factories::PART_BUILT).unwrap())).map(|(r, _)| r), Some(&crate::stream::Reading::Value(18)));
    assert_eq!(fstate.lines.get(&part(crate::factories::series_part("all", crate::factories::PART_AVAILABLE).unwrap())).map(|(r, _)| r), Some(&crate::stream::Reading::Value(13)));
    for (types, mode, expected) in [("military+civilian", crate::factories::PART_BUILT, 18), ("military+naval", crate::factories::PART_AVAILABLE, 8), ("civilian", crate::factories::PART_AVAILABLE, 5), ("all", crate::factories::PART_BUILT, 18)] {
        let key = part(crate::factories::series_part(types, mode).unwrap());
        assert_eq!(fstate.lines.get(&key).map(|(r, _)| r), Some(&crate::stream::Reading::Value(expected)), "{types} part {mode}: the series holds each set of types' own count");
    }
    use crate::factories::{damaged_part, flow_part, own_built_part, use_part};
    for (column, id, expected) in [("military.own-built", own_built_part(0), 10), ("military.damaged", damaged_part(0), 2), ("military.from-subjects", flow_part(0, 0), 0), ("civilian.consumer-goods", use_part(0), 3)] {
        assert_eq!(fstate.lines.get(&part(id)).map(|(r, _)| r), Some(&crate::stream::Reading::Value(expected)), "{column}: each source and use of a group's factories has its own series");
        assert_eq!(crate::factories::FACTORIES.columns.get(id as usize).map(|spec| spec.key), Some(column), "a series part is its count's column, which names it");
    }
    let parts: std::collections::BTreeSet<u32> = crate::factories::FACTORY_TYPES.iter().flat_map(|(types, _)| (0..2).map(|mode| crate::factories::series_part(types, mode).unwrap())).collect();
    assert_eq!(parts.len(), 14, "every set of types and count has its own series part");
}

mod lists {
    use std::io;

    use replay_data::rows::{CountryMarketRow, Field, MarketEquipment, MarketPool, NativeValue, Opaque, ProductionLicenseRecordRow, RailwayConstructionRow, SharedMarketPool, TableId};
    use replay_journal::synthetic::{Input, Sample};
    use crate::testing::Recording;

    use crate::fold::{self, column};
    use crate::testing::{recording, snapshot};

    #[derive(Debug, PartialEq)]
    struct Formatted {
        format: u16,
        pool: MarketPool,
    }

    impl NativeValue for Formatted {
        fn try_clone(&self) -> io::Result<Self> {
            Ok(Self { format: self.format, pool: self.pool.clone() })
        }
        fn heap_bytes(&self) -> usize {
            0
        }
        fn field(&self) -> Field<'_> {
            Field::NotRecorded
        }
        fn from_field(field: Field<'_>) -> io::Result<Self> {
            let Field::Opaque(Opaque::Encoded(bytes, format)) = field else { return Err(io::Error::other("not an encoded opaque field")) };
            let pool: SharedMarketPool = NativeValue::from_field(Field::Opaque(Opaque::Encoded(bytes, format)))?;
            Ok(Self { format, pool: (*pool).clone() })
        }
    }

    fn pool(items: &[(u64, i64)]) -> MarketPool {
        MarketPool { allow_zero: false, items: items.iter().map(|&(variant, amount_raw)| MarketEquipment { variant, amount_raw }).collect() }
    }

    const COUNTRY: u32 = 70;

    fn campaign() -> Recording {
        recording(3, |synthetic, hour| {
            let inventory = if hour == 0 { pool(&[(11, 300_000)]) } else { pool(&[(11, 100_000), (12, 500_000)]) };
            if hour == 2 {
                synthetic.table::<CountryMarketRow>(TableId::CountryMarket, Input::NotRecorded { read: false, sample: Sample::FromReadBit }).unwrap();
            } else {
                snapshot(synthetic, TableId::CountryMarket, &[CountryMarketRow { country: COUNTRY, inventory: inventory.into(), ..Default::default() }]);
            }
            let route = if hour == 0 { Vec::new() } else { vec![4, 5, 6] };
            snapshot(synthetic, TableId::RailwayConstruction, &[RailwayConstructionRow { id: 9, country: COUNTRY, route, ..Default::default() }]);
            let equipment = if hour == 0 { Vec::new() } else { vec![u64::MAX, 3] };
            snapshot(synthetic, TableId::ProductionLicenseRecords, &[ProductionLicenseRecordRow { owner: COUNTRY, ordinal: 0, equipment, ..Default::default() }]);
        })
    }

    const READ: [(TableId, &[&str]); 3] = [(TableId::CountryMarket, &["inventory", "prices"]), (TableId::RailwayConstruction, &["route"]), (TableId::ProductionLicenseRecords, &["equipment"])];

    fn hours(held: &Recording, hours: u32, mut read: impl FnMut(u32, &fold::Hour<'_>)) {
        let inputs = READ.map(|(table, columns)| fold::Input { table, columns, keyed: true });
        let mut cursor = held.cursor(0, &inputs);
        for hour in 0..hours {
            read(hour, &cursor.at(hour as i32, hour == 0));
        }
    }

    fn only_slot(input: &fold::In<'_>) -> u32 {
        let &[(slot, _)] = input.rows().as_slice() else { panic!("one row: {:?}", input.rows()) };
        slot
    }

    #[test]
    fn a_fold_reads_opaque_and_list_columns_at_each_hour_with_the_recordings_format() {
        let held = campaign();
        let format = replay_data::FORMAT_VERSION;
        let inventory = column(TableId::CountryMarket, "inventory");
        let prices = column(TableId::CountryMarket, "prices");
        let route = column(TableId::RailwayConstruction, "route");
        let equipment = column(TableId::ProductionLicenseRecords, "equipment");
        let mut seen = Vec::new();
        hours(&held, 3, |hour, at| {
            let (market, railway, licences) = (at.input(0), at.input(1), at.input(2));
            let (rail, licence) = (only_slot(&railway), only_slot(&licences));
            let lists = (railway.u32s(route, rail).map(Result::unwrap), licences.u64s(equipment, licence).map(Result::unwrap));
            if hour == 2 {
                assert!(!market.complete() && market.refusal().as_str() == "This was not recorded at this hour", "the market was not recorded at hour 2");
                let slot = market.find(u128::from(COUNTRY)).expect("the last recorded row is still held");
                assert_eq!(market.opaque::<SharedMarketPool>(inventory, slot).map(Result::unwrap).as_deref(), Some(&pool(&[(11, 100_000), (12, 500_000)])), "a cell read does not say the table was not recorded: only complete() and refusal() do");
                seen.push((None, lists));
                return;
            }
            assert!(market.complete());
            let slot = market.find(u128::from(COUNTRY)).expect("the country's market row");
            assert!(market.list(inventory, slot).is_some_and(|bytes| !bytes.is_empty()));
            let read = market.opaque::<Formatted>(inventory, slot).expect("a recorded cell").expect("a pool that decodes");
            assert_eq!(read.format, format, "hour {hour}: the decode is told the recording's format");
            assert!(market.list(prices, slot).is_some_and(|bytes| bytes.len() == 4), "an empty price list is its count alone");
            assert!(matches!(market.opaque::<SharedMarketPool>(prices, slot), Some(Err(e)) if e.kind() == io::ErrorKind::InvalidData), "bytes too short for the type are an error, not a panic");
            seen.push((Some(read.pool), lists));
        });
        assert_eq!(
            seen,
            [
                (Some(pool(&[(11, 300_000)])), (Some(Vec::new()), Some(Vec::new()))),
                (Some(pool(&[(11, 100_000), (12, 500_000)])), (Some(vec![4, 5, 6]), Some(vec![u64::MAX, 3]))),
                (None, (Some(vec![4, 5, 6]), Some(vec![u64::MAX, 3]))),
            ],
            "a recorded empty list is Some(empty), and the change between the hours is read"
        );
    }

    #[test]
    #[should_panic(expected = "which its dataset does not declare")]
    fn an_undeclared_opaque_column_is_refused_like_an_undeclared_number() {
        let held = campaign();
        hours(&held, 1, |_, at| {
            let market = at.input(0);
            let slot = only_slot(&market);
            let _ = market.opaque::<SharedMarketPool>(column(TableId::CountryMarket, "subsidies"), slot);
        });
    }

    #[test]
    #[should_panic(expected = "as a list of u32, but it is Opaque")]
    fn reading_an_opaque_column_as_a_number_list_is_refused() {
        let held = campaign();
        hours(&held, 1, |_, at| {
            let market = at.input(0);
            let slot = only_slot(&market);
            let _ = market.u32s(column(TableId::CountryMarket, "inventory"), slot);
        });
    }

    #[test]
    fn a_market_pool_reads_through_the_fold_as_its_recorded_equipment() {
        let held = campaign();
        let inventory = column(TableId::CountryMarket, "inventory");
        let mut totals = Vec::new();
        hours(&held, 2, |_, at| {
            let market = at.input(0);
            let slot = market.find(u128::from(COUNTRY)).unwrap();
            let pool: SharedMarketPool = market.opaque(inventory, slot).unwrap().unwrap();
            totals.push(pool.items.iter().map(|item| (item.variant, item.amount_raw / 100_000)).collect::<Vec<_>>());
        });
        assert_eq!(totals, [vec![(11, 3)], vec![(11, 1), (12, 5)]]);
    }
}

#[test]
fn the_holders_table_lists_every_stretch_a_tag_held_a_slot_with_its_hours_and_keeps_ended_ones() {
    let held = recording(1, |synthetic, hour| {
        if hour == 5 {
            synthetic.table::<TagHolderRow>(TableId::TagHolders, replay_journal::synthetic::Input::Unavailable { reason: "withheld for the test", read: false, sample: replay_journal::synthetic::Sample::FromReadBit }).unwrap();
            return;
        }
        let mut rows = vec![holder("AAA", 1, if hour < 2 { 7 } else { 3 }, 70), holder("D01", 4, 9, 9)];
        if hour < 2 {
            rows.push(holder("BBB", 2, 3, 20));
        } else {
            rows.push(holder("CCC", 3, 7, 30));
        }
        snapshot(synthetic, TableId::TagHolders, &rows);
    });
    let stretches = [(0, 0, 9)];
    let tenures = crate::tenures::Tenures::read(&held, &stretches);
    let spans: Vec<(&str, u32, i32, i32)> = tenures.list().iter().map(|t| (&*t.tag, t.slot, t.first, t.last)).collect();
    assert_eq!(spans, [("BBB", 3, 0, 1), ("AAA", 7, 0, 1), ("D01", 9, 0, 4), ("AAA", 3, 2, 4), ("CCC", 7, 2, 4), ("AAA", 3, 6, 9), ("CCC", 7, 6, 9), ("D01", 9, 6, 9)], "each stretch a tag held a slot, broken where the holders were not known");
    let mut identities = Identities::default();
    identities.known(0, 9);
    identities.push("AAA", 0, Identity { name: TextValue::from_option(Some("Alpha"), Reason::new("no name").unwrap()), paint: widget_data::model::Paint::Series(4), art: None });
    identities.vacant("D01", 0);
    identities.push("D01", 3, Identity { name: TextValue::from_option(Some("Delta Republic"), Reason::new("no name").unwrap()), paint: widget_data::model::Paint::Series(5), art: None });
    identities.vacant("D01", 8);
    identities.push("D01", 9, Identity { name: TextValue::from_option(Some("New Delta"), Reason::new("no name").unwrap()), paint: widget_data::model::Paint::Series(6), art: None });
    let facts = Facts { identities: Arc::new(identities), tenures: Arc::new(tenures), ..Facts::default() };
    let (states, _) = drive_gapped(&held, &crate::holders::DATASET, &facts, &[], 10, &[]);
    assert_eq!(keys(&states[1]), ["AAA#7@0", "BBB#3@0"], "a dynamic slot the game has not given a country is no stretch");
    assert_eq!(keys(&states[3]), ["AAA#3@2", "AAA#7@0", "BBB#3@0", "CCC#7@2", "D01#9@0"], "an ended stretch stays listed beside the new ones");
    let first = |state: &State, key: &str| cell(state, key, "first").value().and_then(Value::measured).map(Fixed::trunc);
    assert_eq!(first(&states[3], "D01#9@0"), Some(3), "the dynamic country's stretch begins when the game created it, not when its slot was kept");
    let last = |state: &State, key: &str| cell(state, key, "last").value().and_then(Value::measured).map(Fixed::trunc);
    assert_eq!((last(&states[3], "AAA#7@0"), last(&states[3], "AAA#3@2")), (Some(1), None), "an ended stretch has its last hour, a held one none");
    assert_eq!(text(cell(&states[3], "AAA#7@0", "name")), Some("Alpha"));
    assert_eq!(keys(&states[7]).len(), 8, "a hour the holders were not known breaks the stretch, and the stretch after it is a row of its own");
    assert_eq!(last(&states[8], "D01#9@6"), Some(7), "a vacancy ends the country's stretch and keeps its history");
    assert_eq!(text(cell(&states[9], "D01#9@6", "name")), Some("Delta Republic"));
    assert_eq!(last(&states[9], "D01#9@6"), Some(7));
    assert_eq!(first(&states[9], "D01#9@9"), Some(9), "a country reusing the slot starts a new stretch");
    assert_eq!(text(cell(&states[9], "D01#9@9", "name")), Some("New Delta"));
    let unread = Facts { identities: facts.identities, ..Facts::default() };
    let (states, _) = drive_gapped(&held, &crate::holders::DATASET, &unread, &[], 2, &[]);
    assert!(states[1].missing.as_deref().is_some_and(|why| why.contains("held this over time was not recorded")), "with no holder history every hour is refused by name: {:?}", states[1].missing);
}

#[test]
fn tenures_from_spans_cross_blocks_and_break_where_the_holders_were_not_recorded() {
    let held = recording(3, |synthetic, hour| {
        if (1000..1003).contains(&hour) {
            synthetic.table::<TagHolderRow>(TableId::TagHolders, replay_journal::synthetic::Input::Unavailable { reason: "withheld for the test", read: false, sample: replay_journal::synthetic::Sample::FromReadBit }).unwrap();
            return;
        }
        let mut rows = vec![holder("AAA", 1, if hour < 700 { 7 } else { 3 }, 70)];
        if hour % 900 < 450 {
            rows.push(holder("BBB", 2, 4, 20));
        }
        snapshot(synthetic, TableId::TagHolders, &rows);
    });
    let stretches = [(0, 0, 1500), (0, 1600, 2159)];
    let tenures = crate::tenures::Tenures::read(&held, &stretches);
    let spans: Vec<(&str, u32, i32, i32)> = tenures.list().iter().map(|t| (&*t.tag, t.slot, t.first, t.last)).collect();
    assert_eq!(
        spans,
        [("BBB", 4, 0, 449), ("AAA", 7, 0, 699), ("AAA", 3, 700, 999), ("BBB", 4, 900, 999), ("AAA", 3, 1003, 1500), ("BBB", 4, 1003, 1349), ("AAA", 3, 1600, 2159), ("BBB", 4, 1800, 2159)],
        "a tenure runs across blocks, breaks at the hours its holders were not recorded and at a gap between stretches"
    );
}
