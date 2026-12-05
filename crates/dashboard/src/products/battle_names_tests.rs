use std::sync::{Arc, atomic::AtomicBool};

use dashboard_base::products::Product;
use dashboard_battles::{BattleNames, BattleNamesParams, hold_titles};

#[test]
fn named_battle_rows_match_the_brokers_at_the_recorded_hours() {
    use dashboard_base::{presentation::Presentation, source::Work, test_fixtures::{source, source_with_content, visual_mods}};
    use dashboard_land::registrations::LAND_BATTLES_TAIL;
    use dashboard_world::products::place_name_runs::{PlaceNameRuns, PlaceNameRunsParams};
    use replay_data::rows::{LandCombatRow, ProvinceRow, StateRow, TableId, TableRows};
    use replay_frame::frame::TableView;
    use serde_json::json;

    let game = visual_mods::Machine::new("named_land_rows");
    let frames = (100..=103).map(|hour| {
        let mut frame = source(1, hour, Some(1));
        for (table, rows) in [
            (TableId::LandCombats, TableRows::LandCombats(vec![LandCombatRow { id: hour as u64, province: 3, ..Default::default() }])),
            (TableId::Provinces, TableRows::Provinces(vec![ProvinceRow { id: 3, state: 7, ..Default::default() }])),
            (TableId::States, TableRows::States(vec![StateRow {
                id: 7, custom_name: if hour == 100 { b"Copper Hollow".to_vec() } else { b"Glass Shore".to_vec() }, ..Default::default()
            }])),
        ] {
            frame.metrics.table_ns[table.index()] = 1;
            *frame.tables[table.index()] = TableView::Complete(rows);
        }
        frame
    }).collect();
    let (source, load) = source_with_content(frames, &game.root);
    let source = Arc::new(source);
    let content = load.content.as_ref().unwrap();
    source.bind(Some((&content.options, content.allow_unverified)), Presentation::default());
    source.content(&content.options).unwrap();
    let load = dashboard_base::products::LoadContext { content: source.admit(Work::Content(Arc::new(AtomicBool::new(false)))) };
    let cancel = AtomicBool::new(false);
    hold_titles(&source, 1, &load, &[
        (102, 102, Err("Province names were truncated")), (100, 100, Ok("Battle of Copper Hollow")), (101, 101, Ok("Battle of Glass Shore")),
    ], &[]);
    let product = crate::products::find("land-battles-tail").unwrap();
    if let Some(ready) = dashboard_world::products::place_name_runs::prepare(&source, &load).unwrap() { ready.wait().unwrap(); }
    let panel = crate::panel::open(&source, &load, &json!({"panel": "land-battles-tail", "branchId": "1", "rowNames": true, "limit": 1})).unwrap();
    let advance = &panel.exact().unwrap().advance;
    let places = source.in_scope(|| PlaceNameRuns::load(&source, &PlaceNameRunsParams {
        branch_id: "1".into(), land: false, from: 100, to: 103, states: vec![7], provinces: vec![],
    }, &load, &cancel)).unwrap();
    for hour in 100..=103 {
        let plain = json!({"branchId": "1", "limit": 1, "hour": hour});
        assert_eq!((product.load)(&source, "test", plain.clone(), &load, &cancel).unwrap(),
            (LAND_BATTLES_TAIL.load)(&source, "test", plain.clone(), &load, &cancel).unwrap());
        let mut request = plain;
        request["rowNames"] = true.into();
        let named = source.in_scope(|| product.answer(&source, request, &load, &cancel)).unwrap();
        let followed = advance(hour, false, &cancel, None);
        assert_eq!(followed.value.as_ref().as_ref().unwrap(), &named);
        let row = &named["rows"][0];
        assert_eq!(row["hour"], hour);
        let id = format!("battle:{hour}:{hour}");
        let title = BattleNames::load(&source, &BattleNamesParams::new("1".into(), vec![id.clone()]), &load, &cancel).unwrap();
        let title = &title.titles()[&id];
        assert_eq!(row["title"].as_str(), title.name.as_deref());
        assert_eq!(row["titleMissing"].as_str(), title.missing.as_deref());
        let state = places.states[0].runs.iter().find(|run| run.first_hour <= hour && hour <= run.last_hour).unwrap();
        assert_eq!(row["placeName"].as_str(), state.name.as_deref());
        assert_eq!(row["placeMissing"].as_str(), state.missing.as_deref());
    }
}

#[test]
fn named_ship_sinkings_match_the_battle_broker_in_followed_and_exact_pages() {
    use dashboard_base::test_fixtures::{source, source_with_content, visual_mods};
    use dashboard_naval::registrations::NAVAL_SUNK_TAIL;
    use replay_data::rows::{NavalCombatRow, SunkShipEntry, SunkShipsRow, TableId, TableRows};
    use replay_frame::frame::TableView;
    use serde_json::json;

    let game = visual_mods::Machine::new("named_sinking_rows");
    let frames = (100..=103).map(|hour| {
        let mut frame = source(1, hour, Some(1));
        let combat = if hour < 102 { 20 } else { 22 };
        let entries = match hour {
            101 | 102 => vec![SunkShipEntry { battle: combat, sink_hour: hour, ship_name: b"Meridian".to_vec(), ..Default::default() }],
            _ => Vec::new(),
        };
        for (table, rows) in [
            (TableId::NavalCombats, TableRows::NavalCombats(vec![NavalCombatRow { id: combat, province: 3, ..Default::default() }])),
            (TableId::SunkShips, TableRows::SunkShips(vec![SunkShipsRow { entries }])),
        ] {
            frame.metrics.table_ns[table.index()] = 1;
            *frame.tables[table.index()] = TableView::Complete(rows);
        }
        frame
    }).collect();
    let (source, load) = source_with_content(frames, &game.root);
    let source = Arc::new(source);
    let cancel = AtomicBool::new(false);
    hold_titles(&source, 1, &load, &[], &[(22, 102, Err("Battle province not recorded")), (20, 100, Ok("Battle of Copper Hollow"))]);

    let product = crate::products::find("ships-sunk-tail").unwrap();
    let panel = crate::panel::open(&source, &load, &json!({"panel":"ships-sunk-tail","branchId":"1","rowNames":true,"limit":1})).unwrap();
    let advance = &panel.exact().unwrap().advance;
    for hour in 100..=103 {
        let plain = json!({"branchId":"1","limit":1,"hour":hour});
        assert_eq!((product.load)(&source, "plain", plain.clone(), &load, &cancel).unwrap(),
            (NAVAL_SUNK_TAIL.load)(&source, "plain", plain.clone(), &load, &cancel).unwrap());
        let mut request = plain;
        request["rowNames"] = true.into();
        let exact = source.in_scope(|| product.answer(&source, request, &load, &cancel)).unwrap();
        let followed = advance(hour, false, &cancel, None);
        assert_eq!(followed.value.as_ref().as_ref().unwrap(), &exact);
        let rows = exact["rows"].as_array().unwrap();
        if hour == 100 {
            assert!(rows.is_empty());
            continue;
        }
        let row = &rows[0];
        let key = if hour == 101 { "combat:20:100" } else { "combat:22:102" };
        assert_eq!(row["battle"]["id"], key);
        let titles = BattleNames::load(&source, &BattleNamesParams::new("1".into(), vec![key.into()]), &load, &cancel).unwrap();
        assert_eq!(row["title"].as_str(), titles.titles()[key].name.as_deref());
        assert_eq!(row["titleMissing"].as_str(), titles.titles()[key].missing.as_deref());
        if hour == 103 { assert!(!followed.fresh, "a quiet step holds the named reply"); }
    }
}
