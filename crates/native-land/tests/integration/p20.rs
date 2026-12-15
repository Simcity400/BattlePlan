use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::definitions::{Decision, DefinitionSource, Definitions, Focus, Goal, Hasher, Idea, LeaderTrait, Operation, State as StateDef, StrategicRegion, TokenOf};
use dataset::log::Filter;
use dataset::log_read::Ask;
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Facts, Names, Registration, State};
use native_land::battles_log::{self, ATTACKER_WON, BATTLES_LOG, DEFENDER_WON, ONGOING};
use native_land::battles_log_view;
use native_land::division_log::{self, CREATED_LABEL, DIVISION_LOG, event_status};
use native_land::division_log_view;
use replay_data::rows::{
    CountryLinkRow, DivisionEventRow, DivisionRow, EquipmentDestructionCause as Cause, LandBattleEndRow, LandBattleRow, LandCombatEdgesRow, LandCombatProgressRow, LandCombatRow, LandCombatSideRow, LandEquipmentLoss, NameOperands,
    ProvinceNameRow, ProvinceRow, Recorded, StateRow, TableId, TagNameRow, VariantStatsRow,
};
use timeline::Span;
use views::{Beside, OptionValue, Program, Side, View};
use widget_data::model::{Cell, Column, Paint, RowKey, Table};
use widget_data::{Bound, Fixed, Reason, Text, TextValue, Value};
use widget_data::date::format_date_time;
use widget_models::table::{FlagList, TableCell, TipFigure};


fn known(text: &str) -> TextValue {
    TextValue::from_option(Some(text), Reason::new("not recorded").unwrap())
}

fn historical_holders() -> Arc<State> {
    let mut table = Table::new(dataset::holders::HOLDERS.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let num = |v: i64| Cell::Value(Value::known(Fixed::from(v)));
    let push = |table: &mut Table, key: &str, name: &str, tag: &str, paint: u8, slot: u32, first: i32, last: Option<i32>| {
        let art = Cell::Art(dataset::art::flag([tag], tag));
        let tag_cell = Cell::Text(TextValue::Known(Text::new(tag).unwrap()));
        let last_cell = last.map_or(Cell::Empty, |h| num(i64::from(h)));
        table
            .push(RowKey::new(key), vec![Cell::Text(known(name)), Cell::Paint(Paint::Series(paint)), art, tag_cell, num(i64::from(slot)), num(i64::from(first)), last_cell])
            .unwrap();
    };
    push(&mut table, "KRR#0@0", "Korr Republic", "KRR", 0, 0, 0, Some(9));
    push(&mut table, "PQQ#0@10", "Peqq Union", "PQQ", 2, 0, 10, None);
    push(&mut table, "MNN#1@0", "Menn Directorate", "MNN", 1, 1, 0, None);
    push(&mut table, "QRR#2@0", "Qorr League", "QRR", 3, 2, 0, None);
    Arc::new(State::new(table))
}

struct TestDefs;

impl DefinitionSource for TestDefs {
    fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
    fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
    fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
    fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
    fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
    fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
    fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
    fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }
    fn state(&self, id: u32) -> Result<Option<StateDef>, String> {
        Ok((id == 3).then(|| StateDef { name_key: Ok("STATE_ZED_3".to_owned()) }))
    }
    fn strategic_region(&self, id: u32) -> Result<Option<StrategicRegion>, String> {
        Ok((id == 7).then(|| StrategicRegion { name_key: "ZZ_SEA_SEVEN".to_owned(), sea: Ok(true), naval_terrain: None }))
    }
    fn province_strategic_region(&self, province: u32) -> Result<Option<u32>, String> {
        Ok((province == 40).then_some(7))
    }
    fn province_state(&self, province: u32) -> Result<Option<u32>, String> {
        Ok((province == 35).then_some(3))
    }
    fn division_name_group(&self, group: &[u8], order: i32, _ordered: bool) -> Result<String, String> {
        match group {
            b"ZZ_LOG_GROUP" => Ok(if order == 2 { "2nd Peqq Vanguard".to_owned() } else { format!("{order}th Peqq Vanguard") }),
            other => Err(format!("Unknown division name group {}", String::from_utf8_lossy(other))),
        }
    }
    fn digest(&self, hash: &mut Hasher) {
        hash.update(b"p20-test-defs");
    }
}

fn p20_facts() -> Facts {
    let mut names = Names::default();
    names.insert("STATE_ZED_3", "Zed Uplands");
    names.insert("ZED_TPL", "Zed Rifles");
    names.insert("ZZ_SEA_SEVEN", "Solvik Sound");
    names.insert("KRR_VICTORY_POINTS_15", "Korr Citadel");
    names.insert("VICTORY_POINTS_16", "Open Harbour");
    names.insert("ZZ_PROV_KEY", "Renamed Bastion");
    Facts {
        names: Arc::new(names),
        definitions: Arc::new(Definitions::with_source(Arc::new(TestDefs))),
        ..Facts::default()
    }
}

fn division_log_campaign() -> Campaign {
    let recording = recording(1, |synthetic, hour| {
        snapshot(
            synthetic,
            TableId::TagNames,
            &[
                TagNameRow { number: 0, tag: b"KRR".to_vec() },
                TagNameRow { number: 1, tag: b"MNN".to_vec() },
                TagNameRow { number: 2, tag: b"PQQ".to_vec() },
            ],
        );
        let slot0 = if hour >= 10 { holder("PQQ", 2, 0, 200) } else { holder("KRR", 0, 0, 100) };
        snapshot(synthetic, TableId::TagHolders, &[slot0, holder("MNN", 1, 1, 101)]);
        snapshot(
            synthetic,
            TableId::CountryLinks,
            &[
                CountryLinkRow { id: 100, canonical_slot: 0 },
                CountryLinkRow { id: 101, canonical_slot: 1 },
                CountryLinkRow { id: 200, canonical_slot: 0 },
            ],
        );
        snapshot(
            synthetic,
            TableId::Provinces,
            &[
                ProvinceRow { id: 10, state: 1, ..ProvinceRow::default() },
                ProvinceRow { id: 20, state: 2, ..ProvinceRow::default() },
                ProvinceRow { id: 30, state: 3, ..ProvinceRow::default() },
            ],
        );
        snapshot(synthetic, TableId::ProvinceNames, &[ProvinceNameRow { province: 10, name: b"Vorn Crossing".to_vec() }]);
        snapshot(synthetic, TableId::States, &[StateRow { id: 2, custom_name: b"Darnel Reach".to_vec(), ..StateRow::default() }]);
        if hour != 16 {
            let mut events = Vec::new();
            if hour == 2 {
                events.push(DivisionEventRow {
                    kind: DivisionEventRow::CREATED,
                    hour: 2,
                    division: 500,
                    slot: 0,
                    native_hour: 2,
                    province: Recorded::Value(10),
                    name: Recorded::Value(Some(b"1st Korr Guard".to_vec())),
                    template_key: Recorded::Value(b"ZED_TPL".to_vec()),
                    template_country: Recorded::Value(100),
                    icon_name: Recorded::Value(b"infantry".to_vec()),
                    icon_custom: Recorded::Value(-1),
                    ..DivisionEventRow::default()
                });
            }
            if hour == 5 {
                events.push(DivisionEventRow {
                    kind: DivisionEventRow::LOST,
                    hour: 5,
                    division: 500,
                    disposition: Some(0),
                    cause: Some(Cause::DivisionDestroyed as u32),
                    slot: 0,
                    native_hour: 5,
                    province: Recorded::Value(20),
                    name: Recorded::Value(None),
                    template_key: Recorded::Value(b"ZED_TPL".to_vec()),
                    template_country: Recorded::Value(100),
                    killer_slot: Some(1),
                    killer_division: Some(0x8000_0003_0000_0043),
                    matched_deaths: Some(1),
                    after: Some(4),
                    ..DivisionEventRow::default()
                });
            }
            if hour == 8 {
                events.push(DivisionEventRow {
                    kind: DivisionEventRow::TRANSFER,
                    hour: 8,
                    division: 501,
                    disposition: Some(4),
                    slot: 1,
                    native_hour: 8,
                    province: Recorded::Value(30),
                    name: Recorded::Value(Some(b"Menn Volunteers".to_vec())),
                    template_literal: Recorded::Value(b"Menn Guard".to_vec()),
                    matched_deaths: Some(2),
                    ..DivisionEventRow::default()
                });
            }
            if hour == 12 {
                events.push(DivisionEventRow {
                    kind: DivisionEventRow::CREATED,
                    hour: 12,
                    division: 502,
                    slot: 0,
                    native_hour: 12,
                    province: Recorded::Value(99),
                    name: Recorded::NotRecorded,
                    naming: Recorded::Value(Some(NameOperands { kind: 0, group: b"ZZ_LOG_GROUP".to_vec(), order: 2, ordered: 1, ..Default::default() })),
                    template_literal: Recorded::Value(b"Peqq Foot".to_vec()),
                    ..DivisionEventRow::default()
                });
            }
            snapshot(synthetic, TableId::DivisionEvents, &events);
        }
    });
    Campaign { facts: p20_facts(), recording, stretches: vec![(0, 0, 19), (0, 23, 30)], span: Span::new(0, 30).unwrap(), witnessed: BTreeMap::new() }
}

#[test]
fn division_event_status_maps_created_causes_dispositions_and_unknown() {
    assert_eq!(event_status(DivisionEventRow::CREATED, None, None).text().map(|t| t.as_str()), Some(CREATED_LABEL));
    assert_eq!(event_status(DivisionEventRow::LOST, Some(0), Some(Cause::DivisionDestroyed as i64)).text().map(|t| t.as_str()), Some("Destroyed"));
    assert_eq!(event_status(DivisionEventRow::LOST, Some(0), Some(Cause::DivisionOverrun as i64)).text().map(|t| t.as_str()), Some("Overrun"));
    assert_eq!(event_status(DivisionEventRow::TRANSFER, Some(4), None).text().map(|t| t.as_str()), Some("Volunteer Transferred"), "a status is a Title Case label");
    assert!(matches!(event_status(DivisionEventRow::VANISHED, None, None), TextValue::NotRecorded(_)));
}

#[test]
fn land_division_log_records_events_with_names_places_killers_filtering_blind_and_gap() {
    let campaign = division_log_campaign();
    let reg = Registration::Stream(&division_log::DATASET);
    let instance = DIVISION_LOG.instance(DIVISION_LOG.defaults());
    let mut baked = dataset_fixtures::log(&campaign, reg, &instance);

    let all = baked.page(30, Ask { offset: 0, limit: 20, filter: None, sift: Default::default() });
    assert_eq!(all.total, 4);
    assert!(all.bounded);
    assert_eq!(all.rows.len(), 4);
    assert!(all.gaps.iter().any(|g| g.first == 16 && g.last == 16));
    assert!(all.gaps.iter().any(|g| g.first == 20 && g.last == 22));

    let newest = &all.rows[0].occurrence;
    assert_eq!(newest.born, 12);
    assert_eq!(newest.cells[division_log::DIVISION].text().and_then(TextValue::text).map(|t| t.as_str()), Some("2nd Peqq Vanguard"));
    assert!(matches!(
        &newest.cells[division_log::PLACE],
        Cell::Text(TextValue::Partial { text, bound: Bound::Partial, .. }) if text.as_str() == "Province 99"
    ));

    let third = &all.rows[1].occurrence;
    assert_eq!(third.born, 8);
    assert_eq!(third.cells[division_log::PLACE].text().and_then(TextValue::text).map(|t| t.as_str()), Some("Zed Uplands"));
    assert_eq!(third.cells[division_log::EVENT].text().and_then(TextValue::text).map(|t| t.as_str()), Some("Volunteer Transferred"), "a status is a Title Case label");
    assert!(matches!(&third.cells[division_log::KILLER], Cell::Text(TextValue::NotRecorded(why)) if why.as_str().contains("More than one division's removal")));

    let second = &all.rows[2].occurrence;
    assert_eq!(second.born, 5);
    assert!(matches!(
        &second.cells[division_log::DIVISION],
        Cell::Text(TextValue::Partial { text, bound: Bound::Partial, .. }) if text.as_str() == "Zed Rifles (#500)"
    ));
    assert_eq!(second.cells[division_log::PLACE].text().and_then(TextValue::text).map(|t| t.as_str()), Some("Darnel Reach"));
    assert_eq!(second.cells[division_log::EVENT].text().and_then(TextValue::text).map(|t| t.as_str()), Some("Destroyed"));
    assert_eq!(second.cells[division_log::KILLER], Cell::Int(1));
    assert_eq!(second.cells[division_log::AFTER], Cell::Int(4), "the hour after which the inexact loss happened");
    assert_eq!(second.cells[division_log::KILLER_DIVISION].text().and_then(TextValue::text).map(|t| t.as_str()), Some("9223372049739677763"), "the credited killer division's recorded id");
    assert_eq!(oldest_cells_after_and_killer(&all.rows[3].occurrence.cells), (Cell::Empty, Cell::Empty));

    let oldest = &all.rows[3].occurrence;
    assert_eq!(oldest.born, 2);
    assert_eq!(oldest.cells[division_log::DIVISION].text().and_then(TextValue::text).map(|t| t.as_str()), Some("1st Korr Guard"));
    assert_eq!(oldest.cells[division_log::TEMPLATE].text().and_then(TextValue::text).map(|t| t.as_str()), Some("Zed Rifles"));
    assert_eq!(oldest.cells[division_log::PLACE].text().and_then(TextValue::text).map(|t| t.as_str()), Some("Vorn Crossing"));
    assert_eq!(oldest.cells[division_log::EVENT].text().and_then(TextValue::text).map(|t| t.as_str()), Some(CREATED_LABEL));
    assert!(matches!(oldest.cells[division_log::KILLER], Cell::Value(Value::NotApplicable(_))));

    let filtered = baked.page(30, Ask { offset: 0, limit: 20, filter: Some(Filter::one(division_log::COUNTRY as u8, 1)), sift: Default::default() });
    let hours: Vec<i32> = filtered.rows.iter().map(|r| r.occurrence.born).collect();
    assert_eq!(hours, [8, 5]);

    let mut born = |filter: Filter| -> Vec<i32> { baked.page(30, Ask { offset: 0, limit: 20, filter: Some(filter), sift: Default::default() }).rows.iter().map(|r| r.occurrence.born).collect() };
    assert_eq!(born(Filter::one(division_log::KIND as u8, division_log::CREATED)), [12, 2]);
    assert_eq!(born(Filter::one(division_log::KIND as u8, division_log::REMOVED)), [8, 5]);
    assert_eq!(born(Filter::one(division_log::COUNTRY_KIND as u8, division_log::country_kind(1, division_log::REMOVED))), [8, 5], "a country's removals include those it is credited with");
    assert_eq!(born(Filter::one(division_log::COUNTRY_KIND as u8, division_log::country_kind(1, division_log::CREATED))), Vec::<i32>::new());
    assert_eq!(born(Filter::one(division_log::COUNTRY_KIND as u8, division_log::country_kind(0, division_log::CREATED))), [12, 2]);
}

fn oldest_cells_after_and_killer(cells: &[Cell]) -> (Cell, Cell) {
    (cells[division_log::AFTER].clone(), cells[division_log::KILLER_DIVISION].clone())
}

#[test]
fn land_division_log_stored_bytes_and_version_pin() {
    let ordinary = division_log_campaign();
    let reg = Registration::Stream(&division_log::DATASET);
    let instance = DIVISION_LOG.instance(DIVISION_LOG.defaults());
    dataset_fixtures::shapes::property(&ordinary, reg, &instance, 16).unwrap();
}

#[test]
fn division_log_view_projects_newest_first_historical_flags_gaps_and_empty() {
    let view: &View = &division_log_view::DEFAULT;
    assert_eq!((view.kind, view.view, view.title, view.group, view.label), ("division-log", "default", "Division Log", "Army", "Log"));
    let Program::Stamped(views::Stamped::Log(program)) = view.program else { panic!("division log is a log view") };

    let chosen = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("MNN#1"))))]).unwrap();
    assert_eq!((program.filter)(&chosen), Some(Filter::one(division_log::COUNTRY as u8, 1)));
    let lost = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("MNN#1")))), ("events".to_owned(), OptionValue::Choice(Arc::from("lost")))]).unwrap();
    assert_eq!((program.filter)(&lost), Some(Filter::one(division_log::COUNTRY_KIND as u8, division_log::country_kind(1, division_log::REMOVED))));
    let created = view.options([("events".to_owned(), OptionValue::Choice(Arc::from("created")))]).unwrap();
    assert_eq!((program.filter)(&created), Some(Filter::one(division_log::KIND as u8, division_log::CREATED)));
    assert_eq!((program.filter)(&view.options(Vec::new()).unwrap()), None, "created and lost is the default, with no filter");

    let campaign = division_log_campaign();
    let reg = Registration::Stream(&division_log::DATASET);
    let instance = DIVISION_LOG.instance(DIVISION_LOG.defaults());
    let mut baked = dataset_fixtures::log(&campaign, reg, &instance);
    let page = baked.page(30, Ask { offset: 0, limit: 20, filter: None, sift: Default::default() });

    let sides = [Side::Read(historical_holders())];
    let beside = Beside::new(view.beside(), &sides);
    let none = view.options(Vec::new()).unwrap();
    let model = (program.project)(&none, &page, &beside, 30).unwrap();
    assert_eq!(model.len(), 4);
    assert_eq!(model.spec().gaps.len(), 1, "only the gap in the recording is drawn; a stretch the reads missed is not");
    assert!(model.spec().end_note.as_deref().is_some_and(|n| n == "4 Division Events"));

    let country_col = model.column("country").unwrap();
    assert_eq!(model.rows().key(0).as_str(), "2-0");
    assert_eq!(model.rows().key(3).as_str(), "12-0");
    let flag_name = |cell: &TableCell| match cell {
        TableCell::Flags(FlagList::Listed(list, _)) => list.first().and_then(|w| w.name.text()).map(|t| t.as_str().to_owned()),
        _ => None,
    };
    assert_eq!(flag_name(model.rows().cell(0, country_col)).as_deref(), Some("Korr Republic"));
    assert_eq!(flag_name(model.rows().cell(3, country_col)).as_deref(), Some("Peqq Union"));
    let killer_col = model.column("killer").unwrap();
    assert!(matches!(model.rows().cell(0, killer_col), TableCell::Flags(FlagList::Absent(Value::NotApplicable(_)))), "a division raised has no removal, which does not apply rather than reading None, so the column hides when nothing applies: {:?}", model.rows().cell(0, killer_col));
    assert!(!model.look(model.column("event").unwrap()).hideable, "what happened stays in sight when the table narrows");
    let tips = |row: usize| -> Vec<(String, TipFigure)> { model.rows().info(row).tips.iter().map(|t| (t.label.to_string(), t.figure.clone())).collect() };
    let date = |hour: i32| TipFigure::Text(known(&format_date_time(hour)));
    assert!(tips(0).is_empty(), "an event observed the day it happened adds nothing to its row's date");
    assert_eq!(
        tips(1),
        [(division_log_view::AFTER.to_owned(), date(4))],
        "the hover gives the inexact event's lower bound, and never a recorded id"
    );

    let empty_page = baked.page(30, Ask { offset: 0, limit: 20, filter: Some(Filter::one(division_log::COUNTRY as u8, 99)), sift: Default::default() });
    let empty_model = (program.project)(&none, &empty_page, &beside, 30).unwrap();
    assert_eq!(empty_model.len(), 0);
    assert_eq!(empty_model.spec().empty.as_ref().map(|e| e.message.as_ref()), Some(division_log_view::EMPTY));
}

fn battles_log_campaign() -> Campaign {
    let recording = recording(1, |synthetic, hour| {
        snapshot(
            synthetic,
            TableId::TagNames,
            &[
                TagNameRow { number: 0, tag: b"KRR".to_vec() },
                TagNameRow { number: 1, tag: b"MNN".to_vec() },
                TagNameRow { number: 2, tag: b"QRR".to_vec() },
            ],
        );
        snapshot(
            synthetic,
            TableId::TagHolders,
            &[holder("KRR", 0, 0, 100), holder("MNN", 1, 1, 101), holder("QRR", 2, 2, 102)],
        );
        snapshot(
            synthetic,
            TableId::CountryLinks,
            &[
                CountryLinkRow { id: 100, canonical_slot: 0 },
                CountryLinkRow { id: 101, canonical_slot: 1 },
                CountryLinkRow { id: 102, canonical_slot: 2 },
            ],
        );
        snapshot(
            synthetic,
            TableId::Provinces,
            &[
                ProvinceRow { id: 10, state: 1, ..ProvinceRow::default() },
                ProvinceRow { id: 20, state: 2, ..ProvinceRow::default() },
            ],
        );
        snapshot(
            synthetic,
            TableId::ProvinceNames,
            &[
                ProvinceNameRow { province: 10, name: if hour == 3 { b"Vorn Ford".to_vec() } else { b"Vorn Crossing".to_vec() } },
                ProvinceNameRow { province: 20, name: b"Brel Ridge".to_vec() },
            ],
        );
        snapshot(
            synthetic,
            TableId::States,
            &[
                StateRow { id: 1, custom_name: b"Vorn Lowlands".to_vec(), ..StateRow::default() },
                StateRow { id: 2, custom_name: b"Brel Highlands".to_vec(), ..StateRow::default() },
            ],
        );
        let mut stats = VariantStatsRow { variant: 700, ..VariantStatsRow::default() };
        stats.values[VariantStatsRow::BUILD_COST_IC] = Some(250_000);
        snapshot(synthetic, TableId::VariantStats, &[stats]);

        if hour != 15 {
            let mut battles = Vec::new();
            let mut combats = Vec::new();
            let mut sides = Vec::new();
            let mut progress = Vec::new();
            if (2..=3).contains(&hour) {
                battles.push(LandBattleRow { combat: 1, start_hour: 2, peak_attackers: Recorded::Value(3), peak_defenders: Recorded::Value(2), ..LandBattleRow::default() });
                combats.push(LandCombatRow { id: 1, province: 10, attackers: vec![1, 2, 3], defenders: vec![4, 5], ..LandCombatRow::default() });
                sides.push(LandCombatSideRow { combat: 1, attacker_primary: vec![100], defender_primary: vec![101], ..LandCombatSideRow::default() });
                let (ma, md, amt) = if hour == 2 { (120, 80, 100_000) } else { (260, 150, 200_000) };
                progress.push(LandCombatProgressRow {
                    combat: 1,
                    attacker_manpower_loss: Recorded::Value(ma),
                    defender_manpower_loss: Recorded::Value(md),
                    attacker_equipment_losses: Recorded::Value(vec![LandEquipmentLoss { variant: 700, amount_raw: amt }]),
                    defender_equipment_losses: Recorded::Value(Vec::new()),
                    ..LandCombatProgressRow::default()
                });
            }
            if (6..=7).contains(&hour) {
                battles.push(LandBattleRow { combat: 2, start_hour: 6, peak_attackers: Recorded::Value(2), peak_defenders: Recorded::Value(1), ..LandBattleRow::default() });
                combats.push(LandCombatRow { id: 2, province: 20, attackers: vec![10, 11], defenders: vec![12], ..LandCombatRow::default() });
                sides.push(LandCombatSideRow { combat: 2, attacker_primary: vec![100], defender_primary: vec![101], ..LandCombatSideRow::default() });
            }
            if hour >= 22 {
                battles.push(LandBattleRow { combat: 4, start_hour: 22, peak_attackers: Recorded::Value(5), peak_defenders: Recorded::Value(4), ..LandBattleRow::default() });
                combats.push(LandCombatRow { id: 4, province: 10, attackers: vec![20, 21, 22, 23, 24], defenders: vec![30, 31, 32, 33], ..LandCombatRow::default() });
                sides.push(LandCombatSideRow { combat: 4, attacker_primary: vec![101], defender_primary: vec![100], ..LandCombatSideRow::default() });
                progress.push(LandCombatProgressRow {
                    combat: 4,
                    attacker_manpower_loss: Recorded::Value(50),
                    defender_manpower_loss: Recorded::Value(30),
                    attacker_equipment_losses: Recorded::Value(Vec::new()),
                    defender_equipment_losses: Recorded::Value(Vec::new()),
                    ..LandCombatProgressRow::default()
                });
            }
            snapshot(synthetic, TableId::LandBattles, &battles);
            snapshot(synthetic, TableId::LandCombats, &combats);
            snapshot(synthetic, TableId::LandCombatSides, &sides);
            snapshot(synthetic, TableId::LandCombatProgress, &progress);
        }

        let mut ends = Vec::new();
        if (4..=17).contains(&hour) {
            ends.push(LandBattleEndRow {
                combat: 1,
                start_hour: 2,
                result_only: false,
                kind: LandBattleEndRow::FINALIZED,
                end_hour: 4,
                province: 10,
                peak_attackers: Recorded::Value(4),
                peak_defenders: Recorded::Value(2),
                attackers: Recorded::Value(vec![0]),
                defenders: Recorded::Value(vec![1]),
                result_read: true,
                winners: Recorded::Value(1),
                attacker_terminal: Recorded::Value(340),
                defender_terminal: Recorded::Value(510),
                result_attackers: Recorded::Value(vec![0]),
                result_defenders: Recorded::Value(vec![1]),
                attacker_terminal_equipment: Recorded::Value(vec![LandEquipmentLoss { variant: 700, amount_raw: 400_000 }]),
                defender_terminal_equipment: Recorded::Value(Vec::new()),
                ..LandBattleEndRow::default()
            });
        }
        if (10..=17).contains(&hour) {
            ends.push(LandBattleEndRow {
                combat: 3,
                start_hour: 10,
                result_only: true,
                kind: LandBattleEndRow::RESULT_ONLY,
                end_hour: 10,
                province: 20,
                peak_attackers: Recorded::NotRecorded,
                peak_defenders: Recorded::NotRecorded,
                result_read: true,
                winners: Recorded::Value(2),
                attacker_terminal: Recorded::Value(90),
                defender_terminal: Recorded::Value(40),
                result_attackers: Recorded::Value(vec![0]),
                result_defenders: Recorded::Value(vec![2]),
                attacker_terminal_equipment: Recorded::NotRecorded,
                defender_terminal_equipment: Recorded::NotRecorded,
                ..LandBattleEndRow::default()
            });
        }
        snapshot(synthetic, TableId::LandBattleEnds, &ends);
    });
    Campaign { facts: Facts::default(), recording, stretches: vec![(0, 0, 17), (0, 21, 26)], span: Span::new(0, 26).unwrap(), witnessed: BTreeMap::new() }
}

#[test]
fn land_battles_log_tracks_ongoing_amendments_terminal_ends_result_only_disappearance_and_gaps() {
    let campaign = battles_log_campaign();
    let reg = Registration::Stream(&battles_log::DATASET);
    let instance = BATTLES_LOG.instance(BATTLES_LOG.defaults());
    let mut baked = dataset_fixtures::log(&campaign, reg, &instance);

    let at2 = baked.page(2, Ask { offset: 0, limit: 20, filter: None, sift: Default::default() });
    assert_eq!(at2.total, 1);
    let b1_live = &at2.rows[0].occurrence;
    assert_eq!(b1_live.cells[battles_log::RESULT].text().and_then(TextValue::text).map(|t| t.as_str()), Some(ONGOING));
    assert!(matches!(
        &b1_live.cells[battles_log::ATTACKER_CASUALTIES],
        Cell::Value(Value::Partial { value, bound: Bound::AtLeast, .. }) if *value == Fixed::integer(120)
    ));
    assert!(matches!(
        &b1_live.cells[battles_log::ATTACKER_IC],
        Cell::Value(Value::Partial { value, bound: Bound::AtLeast, .. }) if *value == Fixed::from_i64(250_000, 5).unwrap()
    ));

    let place = |o: &dataset::log::Occurrence| o.cells[battles_log::PLACE].text().and_then(TextValue::text).map(|t| t.as_str().to_owned());
    let province = |o: &dataset::log::Occurrence| o.cells[battles_log::PROVINCE].text().and_then(TextValue::text).map(|t| t.as_str().to_owned());
    let number = |o: &dataset::log::Occurrence| o.cells[battles_log::NUMBER].clone();
    assert_eq!((place(b1_live).as_deref(), province(b1_live).as_deref()), (Some("Vorn Crossing"), Some("Vorn Lowlands")));
    assert_eq!(number(b1_live), Cell::Value(Value::known(Fixed::integer(1))), "the first battle at a place is its first");

    let at3 = baked.page(3, Ask { offset: 0, limit: 20, filter: None, sift: Default::default() });
    assert_eq!(at3.total, 1);
    assert_eq!(place(&at3.rows[0].occurrence).as_deref(), Some("Vorn Crossing"), "a numbered battle keeps the place name it was numbered under");
    assert!(matches!(
        &at3.rows[0].occurrence.cells[battles_log::ATTACKER_CASUALTIES],
        Cell::Value(Value::Partial { value, bound: Bound::AtLeast, .. }) if *value == Fixed::integer(260)
    ));

    let at26 = baked.page(26, Ask { offset: 0, limit: 20, filter: None, sift: Default::default() });
    assert_eq!(at26.total, 4);
    assert!(at26.bounded);
    assert!(at26.gaps.iter().any(|g| g.first == 15 && g.last == 15));
    assert!(at26.gaps.iter().any(|g| g.first == 18 && g.last == 20));

    let b4 = &at26.rows[0].occurrence;
    assert_eq!(b4.cells[battles_log::RESULT].text().and_then(TextValue::text).map(|t| t.as_str()), Some(ONGOING));

    let b3 = &at26.rows[1].occurrence;
    assert_eq!(b3.cells[battles_log::RESULT].text().and_then(TextValue::text).map(|t| t.as_str()), Some(DEFENDER_WON));
    assert_eq!(b3.cells[battles_log::ATTACKER_CASUALTIES], Cell::Value(Value::known(Fixed::integer(90))));
    assert!(matches!(b3.cells[battles_log::ATTACKER_IC], Cell::Value(Value::NotRecorded(_))));

    let b2 = &at26.rows[2].occurrence;
    assert!(matches!(&b2.cells[battles_log::RESULT], Cell::Text(TextValue::NotRecorded(why)) if why.as_str().contains("without a recorded result")));

    let b1 = &at26.rows[3].occurrence;
    let numbered: Vec<(Option<String>, Option<String>, Cell)> = [b1, b2, b3, b4].into_iter().map(|o| (place(o), province(o), number(o))).collect();
    let n = |n: i128| Cell::Value(Value::known(Fixed::integer(n)));
    assert_eq!(
        numbered,
        [
            (Some("Vorn Crossing".to_owned()), Some("Vorn Lowlands".to_owned()), n(1)),
            (Some("Brel Ridge".to_owned()), Some("Brel Highlands".to_owned()), n(1)),
            (Some("Brel Ridge".to_owned()), Some("Brel Highlands".to_owned()), n(2)),
            (Some("Vorn Crossing".to_owned()), Some("Vorn Lowlands".to_owned()), n(2)),
        ],
        "battles are numbered by place as they begin, across the gap, and a first battle is never renumbered"
    );
    assert_eq!(b1.cells[battles_log::RESULT].text().and_then(TextValue::text).map(|t| t.as_str()), Some(ATTACKER_WON));
    assert_eq!(b1.cells[battles_log::ATTACKER_CASUALTIES], Cell::Value(Value::known(Fixed::integer(340))));
    assert_eq!(b1.cells[battles_log::DEFENDER_CASUALTIES], Cell::Value(Value::known(Fixed::integer(510))));
    assert_eq!(b1.cells[battles_log::ATTACKER_IC], Cell::Value(Value::known(Fixed::from_i64(1_000_000, 5).unwrap())));
    assert_eq!(b1.cells[battles_log::DEFENDER_IC], Cell::Value(Value::known(Fixed::from_i64(0, 5).unwrap())));
    assert_eq!(b1.cells[battles_log::ATTACKER_DIVISIONS], Cell::Value(Value::known(Fixed::integer(4))));

    let only_qrr = baked.page(26, Ask { offset: 0, limit: 20, filter: Some(Filter::one(battles_log::COUNTRY as u8, 2)), sift: Default::default() });
    assert_eq!(only_qrr.total, 1);
    assert_eq!(only_qrr.rows[0].occurrence.born, 10);
}

#[test]
fn land_battles_log_refreshes_live_battles_after_a_dark_hour() {
    let rec = recording(1, |synthetic, hour| {
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        if hour != 1 {
            snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, 100), holder("MNN", 1, 1, 101)]);
        }
        snapshot(synthetic, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 0 }, CountryLinkRow { id: 101, canonical_slot: 1 }]);
        snapshot(synthetic, TableId::Provinces, &[ProvinceRow { id: 10, state: 1, ..ProvinceRow::default() }]);
        snapshot(synthetic, TableId::ProvinceNames, &[ProvinceNameRow { province: 10, name: b"Vorn Crossing".to_vec() }]);
        snapshot(synthetic, TableId::States, &[StateRow { id: 1, custom_name: b"Vorn Lowlands".to_vec(), ..StateRow::default() }]);
        snapshot(synthetic, TableId::VariantStats, &[] as &[VariantStatsRow]);
        snapshot(synthetic, TableId::LandBattles, &[LandBattleRow { combat: 1, start_hour: 0, peak_attackers: Recorded::Value(40), peak_defenders: Recorded::Value(25), ..LandBattleRow::default() }]);
        if hour == 0 {
            snapshot(synthetic, TableId::LandCombats, &[LandCombatRow { id: 1, province: 10, attackers: vec![1, 2], defenders: vec![3], ..LandCombatRow::default() }]);
        }
        snapshot(synthetic, TableId::LandCombatSides, &[LandCombatSideRow { combat: 1, attacker_primary: vec![100], defender_primary: vec![101], ..LandCombatSideRow::default() }]);
        snapshot(synthetic, TableId::LandCombatProgress, &[] as &[LandCombatProgressRow]);
        snapshot(synthetic, TableId::LandBattleEnds, &[] as &[LandBattleEndRow]);
    });
    let campaign = Campaign { facts: Facts::default(), recording: rec, stretches: vec![(0, 0, 2)], span: Span::new(0, 2).unwrap(), witnessed: BTreeMap::new() };
    let reg = Registration::Stream(&battles_log::DATASET);
    let instance = BATTLES_LOG.instance(BATTLES_LOG.defaults());
    let mut baked = dataset_fixtures::log(&campaign, reg, &instance);
    let at0 = baked.page(0, Ask { offset: 0, limit: 10, filter: None, sift: Default::default() });
    assert_eq!(at0.rows[0].occurrence.cells[battles_log::ATTACKER_DIVISIONS], Cell::Value(Value::known(Fixed::integer(2))));
    let at2 = baked.page(2, Ask { offset: 0, limit: 10, filter: None, sift: Default::default() });
    assert_eq!(at2.rows[0].occurrence.cells[battles_log::ATTACKER_DIVISIONS], Cell::Value(Value::known(Fixed::integer(40))));
}

#[test]
fn a_battle_read_live_keeps_the_side_its_end_no_longer_lists() {
    let rec = recording(1, |synthetic, hour| {
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, 100), holder("MNN", 1, 1, 101)]);
        snapshot(synthetic, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 0 }, CountryLinkRow { id: 101, canonical_slot: 1 }]);
        snapshot(synthetic, TableId::Provinces, &[ProvinceRow { id: 10, state: 1, ..ProvinceRow::default() }]);
        snapshot(synthetic, TableId::ProvinceNames, &[ProvinceNameRow { province: 10, name: b"Vorn Crossing".to_vec() }]);
        snapshot(synthetic, TableId::States, &[StateRow { id: 1, custom_name: b"Vorn Lowlands".to_vec(), ..StateRow::default() }]);
        snapshot(synthetic, TableId::VariantStats, &[] as &[VariantStatsRow]);
        let live = hour < 2;
        snapshot(synthetic, TableId::LandBattles, &if live { vec![LandBattleRow { combat: 1, start_hour: 0, peak_attackers: Recorded::Value(1), peak_defenders: Recorded::Value(2), ..LandBattleRow::default() }] } else { Vec::new() });
        snapshot(synthetic, TableId::LandCombats, &if live { vec![LandCombatRow { id: 1, province: 10, attackers: vec![1], defenders: vec![3, 4], ..LandCombatRow::default() }] } else { Vec::new() });
        let attackers = if hour == 0 { vec![100] } else { Vec::new() };
        snapshot(synthetic, TableId::LandCombatSides, &if live { vec![LandCombatSideRow { combat: 1, attacker_primary: attackers, defender_primary: vec![101], ..LandCombatSideRow::default() }] } else { Vec::new() });
        snapshot(synthetic, TableId::LandCombatProgress, &[] as &[LandCombatProgressRow]);
        let end = LandBattleEndRow {
            combat: 1,
            start_hour: 0,
            result_only: false,
            kind: LandBattleEndRow::FINALIZED,
            end_hour: 2,
            province: 10,
            peak_attackers: Recorded::Value(1),
            peak_defenders: Recorded::Value(2),
            attackers: Recorded::Value(Vec::new()),
            defenders: Recorded::Value(vec![1]),
            result_read: true,
            winners: Recorded::Value(2),
            result_attackers: Recorded::Value(Vec::new()),
            result_defenders: Recorded::Value(vec![1]),
            ..LandBattleEndRow::default()
        };
        snapshot(synthetic, TableId::LandBattleEnds, &if live { Vec::new() } else { vec![end] });
    });
    let campaign = Campaign { facts: Facts::default(), recording: rec, stretches: vec![(0, 0, 3)], span: Span::new(0, 3).unwrap(), witnessed: BTreeMap::new() };
    let mut baked = dataset_fixtures::log(&campaign, Registration::Stream(&battles_log::DATASET), &BATTLES_LOG.instance(BATTLES_LOG.defaults()));
    let mut side = |hour: i32, column: usize| baked.page(hour, Ask { offset: 0, limit: 10, filter: None, sift: Default::default() }).rows[0].occurrence.cells[column].clone();
    let known = |text: &str| Cell::Text(TextValue::Known(Text::new(text).unwrap()));
    assert_eq!(side(0, battles_log::ATTACKERS), known("0"), "read live, the attacker is known");
    assert_eq!(side(1, battles_log::ATTACKERS), known("0"), "a later read that lists no attacker, its divisions gone, keeps the one read before");
    assert_eq!(side(3, battles_log::ATTACKERS), known("0"), "an end that lists no attacker leaves the one read while the battle was live");
    assert_eq!(side(3, battles_log::DEFENDERS), known("1"), "a side the end lists is the end's");
}

fn result_only_end(combat: u64, hour: i32) -> LandBattleEndRow {
    LandBattleEndRow {
        combat,
        start_hour: hour,
        result_only: true,
        kind: LandBattleEndRow::RESULT_ONLY,
        end_hour: hour,
        province: 10,
        peak_attackers: Recorded::NotRecorded,
        peak_defenders: Recorded::NotRecorded,
        countries_unknown: 3,
        result_read: true,
        winners: Recorded::Value(1),
        attacker_terminal: Recorded::Value(30),
        defender_terminal: Recorded::Value(20),
        result_attackers: Recorded::Value(Vec::new()),
        result_defenders: Recorded::Value(Vec::new()),
        result_unknown: 3,
        ..LandBattleEndRow::default()
    }
}

fn edge(combat: u64, id: u64, kind: u8, division: u64, side: u8) -> LandCombatEdgesRow {
    LandCombatEdgesRow { id, kind, hour: 0, combat, division: Some(division), side, ..LandCombatEdgesRow::default() }
}

#[test]
fn land_battles_log_names_who_fought_a_battle_seen_only_by_its_result_from_its_opening_and_exits() {
    let (opened, exited) = (LandCombatEdgesRow::OPENED, LandCombatEdgesRow::EXITED);
    let rec = recording(1, |synthetic, hour| {
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }, TagNameRow { number: 2, tag: b"QRR".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, 100), holder("MNN", 1, 1, 101), holder("QRR", 2, 2, 102)]);
        snapshot(
            synthetic,
            TableId::CountryLinks,
            &[CountryLinkRow { id: 100, canonical_slot: 0 }, CountryLinkRow { id: 101, canonical_slot: 1 }, CountryLinkRow { id: 102, canonical_slot: 2 }],
        );
        snapshot(synthetic, TableId::Provinces, &[ProvinceRow { id: 10, state: 1, ..ProvinceRow::default() }]);
        snapshot(synthetic, TableId::ProvinceNames, &[ProvinceNameRow { province: 10, name: b"Vorn Crossing".to_vec() }]);
        snapshot(synthetic, TableId::States, &[StateRow { id: 1, custom_name: b"Vorn Lowlands".to_vec(), ..StateRow::default() }]);
        snapshot(synthetic, TableId::VariantStats, &[] as &[VariantStatsRow]);
        snapshot(synthetic, TableId::LandBattles, &[] as &[LandBattleRow]);
        snapshot(synthetic, TableId::LandCombats, &[] as &[LandCombatRow]);
        snapshot(synthetic, TableId::LandCombatSides, &[] as &[LandCombatSideRow]);
        snapshot(synthetic, TableId::LandCombatProgress, &[] as &[LandCombatProgressRow]);
        let division = |id: u64, owner: u32| DivisionRow { id, roster_owner: owner, ..DivisionRow::default() };
        let lent = DivisionRow { id: 52, roster_owner: 101, expeditionary_owner: 102, ..DivisionRow::default() };
        snapshot(synthetic, TableId::Divisions, &[division(40, 100), division(41, 100), division(42, 102), division(50, 100), division(51, 101), lent, division(60, 100), division(61, 101)]);
        let (edges, ends) = match hour {
            1 => (
                vec![edge(7, 1, opened, 40, 0), edge(7, 2, opened, 41, 0), edge(7, 3, opened, 42, 1), edge(7, 4, exited, 41, 0), edge(7, 5, exited, 42, 1), edge(7, 6, exited, 40, 0)],
                vec![result_only_end(7, 1)],
            ),
            2 => (
                vec![edge(8, 1, opened, 50, 0), edge(8, 2, opened, 51, 1), edge(8, 3, exited, 52, 1), edge(8, 4, exited, 51, 1), edge(8, 5, exited, 50, 0), edge(10, 1, exited, 60, 0), edge(10, 2, exited, 61, 1)],
                vec![result_only_end(8, 2), result_only_end(9, 2), result_only_end(10, 2)],
            ),
            _ => (Vec::new(), Vec::new()),
        };
        snapshot(synthetic, TableId::LandCombatEdges, &edges);
        snapshot(synthetic, TableId::LandBattleEnds, &ends);
    });
    let campaign = Campaign { facts: Facts::default(), recording: rec, stretches: vec![(0, 0, 3)], span: Span::new(0, 3).unwrap(), witnessed: BTreeMap::new() };
    let reg = Registration::Stream(&battles_log::DATASET);
    let instance = BATTLES_LOG.instance(BATTLES_LOG.defaults());
    let mut baked = dataset_fixtures::log(&campaign, reg, &instance);
    let page = baked.page(3, Ask { offset: 0, limit: 10, filter: None, sift: Default::default() });
    let battle = |combat: u64| {
        let key = format!("land:{combat}:");
        &page.rows.iter().find(|row| row.occurrence.cells[battles_log::BATTLE_KEY].key().is_some_and(|k| k.as_str().starts_with(&key))).unwrap_or_else(|| panic!("battle {combat} is logged")).occurrence
    };
    let side = |o: &dataset::log::Occurrence, at: usize| o.cells[at].text().and_then(TextValue::text).map(|t| t.as_str().to_owned());
    let count = |n: i128| Cell::Value(Value::known(Fixed::integer(n)));

    let whole = battle(7);
    assert_eq!((side(whole, battles_log::ATTACKERS).as_deref(), side(whole, battles_log::DEFENDERS).as_deref()), (Some("0"), Some("2")), "each side is named by its divisions' owners");
    assert_eq!((&whole.cells[battles_log::ATTACKER_DIVISIONS], &whole.cells[battles_log::DEFENDER_DIVISIONS]), (&count(2), &count(1)), "no division joined after the start, so the start is the most present at once");
    assert_eq!(whole.cells[battles_log::DIVISIONS_AT], Cell::Empty, "an exact count says nothing about when it was taken");
    assert_eq!(baked.page(3, Ask { offset: 0, limit: 10, filter: Some(Filter::one(battles_log::COUNTRY as u8, 2)), sift: Default::default() }).total, 2, "a country named from the edges finds its battles");

    let joined = battle(8);
    assert_eq!(side(joined, battles_log::DEFENDERS).as_deref(), Some("1,2"), "a division that joined after the start names its country, a lent one the country that sent it");
    assert_eq!((&joined.cells[battles_log::ATTACKER_DIVISIONS], &joined.cells[battles_log::DEFENDER_DIVISIONS]), (&count(1), &count(1)), "a division joined after the start, so each side shows its count at the start");
    assert!(matches!(&joined.cells[battles_log::DIVISIONS_AT], Cell::Text(TextValue::Known(text)) if text.as_str() == battles_log::AT_START));

    let unseen = battle(9);
    assert!(matches!(&unseen.cells[battles_log::ATTACKERS], Cell::Text(TextValue::NotRecorded(_))), "a battle with no edges names no side");
    assert!(matches!(&unseen.cells[battles_log::ATTACKER_DIVISIONS], Cell::Value(Value::NotRecorded(_))));

    let late = battle(10);
    assert_eq!((side(late, battles_log::ATTACKERS).as_deref(), side(late, battles_log::DEFENDERS).as_deref()), (Some("0"), Some("1")), "exits alone still name who fought");
    assert!(matches!(&late.cells[battles_log::ATTACKER_DIVISIONS], Cell::Value(Value::NotRecorded(_))), "without its start no count at once is known");

    let view: &View = &battles_log_view::DEFAULT;
    let Program::Stamped(views::Stamped::Log(program)) = view.program else { panic!("land battles is a log view") };
    let sides = [Side::Read(historical_holders())];
    let beside = Beside::new(view.beside(), &sides);
    let model = (program.project)(&view.options(Vec::new()).unwrap(), &page, &beside, 3).unwrap();
    let counted: Vec<Option<String>> = (0..model.len())
        .map(|row| {
            model.rows().info(row).tips.iter().find(|tip| &*tip.label == battles_log_view::DIVISIONS).map(|tip| match &tip.figure {
                TipFigure::Text(text) => text.text().map_or_else(String::new, |t| t.as_str().to_owned()),
                TipFigure::Value(..) => String::new(),
            })
        })
        .collect();
    let at_start = Some(battles_log_view::AT_START.to_owned());
    assert_eq!(counted.iter().filter(|tip| **tip == at_start).count(), 1, "only the battle a division joined after its start says its counts are from the start: {counted:?}");
}

#[test]
fn land_battles_log_stored_bytes_and_version_pin() {
    let ordinary = battles_log_campaign();
    let reg = Registration::Stream(&battles_log::DATASET);
    let instance = BATTLES_LOG.instance(BATTLES_LOG.defaults());
    dataset_fixtures::shapes::property(&ordinary, reg, &instance, 16).unwrap();
}

#[test]
fn land_battles_view_projects_pair_columns_live_marker_flags_gaps_and_empty() {
    let view: &View = &battles_log_view::DEFAULT;
    assert_eq!((view.kind, view.view, view.title, view.group, view.label), ("land-battles", "default", "Land Battles", "Army", "Log"));
    let Program::Stamped(views::Stamped::Log(program)) = view.program else { panic!("land battles is a log view") };

    let chosen = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("QRR#2"))))]).unwrap();
    assert_eq!((program.filter)(&chosen), Some(Filter::one(battles_log::COUNTRY as u8, 2)));

    let campaign = battles_log_campaign();
    let reg = Registration::Stream(&battles_log::DATASET);
    let instance = BATTLES_LOG.instance(BATTLES_LOG.defaults());
    let mut baked = dataset_fixtures::log(&campaign, reg, &instance);
    let page = baked.page(26, Ask { offset: 0, limit: 20, filter: None, sift: Default::default() });

    let sides = [Side::Read(historical_holders())];
    let beside = Beside::new(view.beside(), &sides);
    let none = view.options(Vec::new()).unwrap();
    let model = (program.project)(&none, &page, &beside, 26).unwrap();
    assert_eq!(model.len(), 4);
    assert_eq!(model.spec().gaps.len(), 1, "only the gap in the recording is drawn; a stretch the reads missed is not");
    assert!(model.spec().end_note.as_deref().is_some_and(|n| n == "4 Land Battles"));
    assert!(model.column("casualties").is_some());
    assert!(model.column("ic").is_some());
    assert!(model.column("divisions").is_some());
    let (battle_col, province_col) = (model.column("battle").unwrap(), model.column("province").unwrap());
    let shown: Vec<(Option<String>, Option<String>)> = (0..4)
        .map(|row| {
            let battle = match model.rows().cell(row, battle_col) {
                TableCell::Who(who) => who.name.text().map(|t| t.as_str().to_owned()),
                _ => None,
            };
            let province = match model.rows().cell(row, province_col) {
                TableCell::Text(text, _) => text.text().map(|t| t.as_str().to_owned()),
                _ => None,
            };
            (battle, province)
        })
        .collect();
    let row = |battle: &str, province: &str| (Some(battle.to_owned()), Some(province.to_owned()));
    assert_eq!(
        shown,
        [
            row("Battle of Vorn Crossing", "Vorn Lowlands"),
            row("Battle of Brel Ridge", "Brel Highlands"),
            row("2nd Battle of Brel Ridge", "Brel Highlands"),
            row("2nd Battle of Vorn Crossing", "Vorn Lowlands"),
        ],
        "each battle is named for its place and numbered as it began, with the province beside it"
    );
    assert_eq!(
        [1, 2, 3, 4, 11, 12, 13, 21, 22, 23, 101, 111].map(battles_log_view::ordinal),
        ["1st", "2nd", "3rd", "4th", "11th", "12th", "13th", "21st", "22nd", "23rd", "101st", "111th"].map(str::to_owned)
    );

    assert_eq!(model.rows().key(0).as_str(), "2-0");
    assert_eq!(model.rows().key(3).as_str(), "22-3", "a battle after the gap keeps counting ids on the same line");
    assert!(!model.rows().info(0).live);
    assert!(model.rows().info(3).live);
    let flagged = |key: &str| -> Vec<String> {
        match model.rows().cell(0, model.column(key).unwrap()) {
            TableCell::Flags(widget_models::table::FlagList::Listed(flags, _)) => flags.iter().filter_map(|who| who.name.text().map(|n| n.as_str().to_owned())).collect(),
            other => panic!("a side is a flag list: {other:?}"),
        }
    };
    assert_eq!((flagged("attackers"), flagged("defenders")), (vec!["Korr Republic".to_owned()], vec!["Menn Directorate".to_owned()]), "each side has its own column, named as it was at the battle");
    assert!(model.column("sides").is_none(), "no column mixes the two sides' flags");
    assert!(model.rows().info(0).tips.iter().all(|tip| &*tip.label != battles_log_view::ATTACKERS && &*tip.label != battles_log_view::DEFENDERS), "the hover does not repeat the side columns");
    for (at, row) in page.rows.iter().rev().enumerate() {
        let key = battles_log::battle_key(&row.occurrence).expect("every tracked battle carries its key");
        let detail = model.rows().info(at).detail.clone().expect("a battle row opens the battle window");
        assert_eq!(&*detail.detail, battles_log_view::DETAIL);
        assert_eq!(&*detail.subject, format!("{}@{}.{}", key.encode(), row.occurrence.born, row.occurrence.id));
    }

    assert!(matches!(model.rows().cell(0, battle_col), TableCell::Who(who) if who.art.is_none()), "no battle icon repeated on every row");
    let result_col = model.column("result").unwrap();
    assert!(!model.look(result_col).hideable, "who won is kept when the table narrows");
    let outcome = |options: &views::Options| match (program.project)(options, &page, &beside, 26).unwrap().rows().cell(0, result_col) {
        TableCell::Status(status) => (status.word.text().map(|w| w.as_str().to_owned()), status.mark, status.tone),
        other => panic!("a result is a status: {other:?}"),
    };
    let follow = |tag: &str| view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from(tag))))]).unwrap();
    use widget_models::table::{StatusMark, Tone};
    let word = |w: &str| Some(w.to_owned());
    assert_eq!(outcome(&follow("KRR#0")), (word(battles_log_view::WON), StatusMark::Won, Tone::Positive), "Korr attacked and won");
    assert_eq!(outcome(&follow("MNN#1")), (word(battles_log_view::LOST), StatusMark::Lost, Tone::Negative), "Menn defended and lost");
    assert_eq!(outcome(&none), (word(battles_log::ATTACKER_WON), StatusMark::Fill, Tone::Plain), "with no country chosen a result names the winning side");

    let empty_page = baked.page(26, Ask { offset: 0, limit: 20, filter: Some(Filter::one(battles_log::COUNTRY as u8, 99)), sift: Default::default() });
    let empty_model = (program.project)(&none, &empty_page, &beside, 26).unwrap();
    assert_eq!(empty_model.len(), 0);
    assert_eq!(empty_model.spec().empty.as_ref().map(|e| e.message.as_ref()), Some(battles_log_view::EMPTY));
}

#[test]
fn division_and_land_battle_logs_resolve_vp_renamed_content_state_and_region_places() {
    let rec = recording(1, |synthetic, hour| {
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, 100), holder("MNN", 1, 1, 101)]);
        snapshot(synthetic, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 0 }, CountryLinkRow { id: 101, canonical_slot: 1 }]);
        snapshot(
            synthetic,
            TableId::Provinces,
            &[
                ProvinceRow { id: 14, state: 2, ..ProvinceRow::default() },
                ProvinceRow { id: 15, state: 2, ..ProvinceRow::default() },
                ProvinceRow { id: 16, state: 0, ..ProvinceRow::default() },
                ProvinceRow { id: 40, state: 0, ..ProvinceRow::default() },
            ],
        );
        snapshot(synthetic, TableId::ProvinceNames, &[ProvinceNameRow { province: 14, name: b"ZZ_PROV_KEY".to_vec() }]);
        snapshot(synthetic, TableId::States, &[StateRow { id: 2, owner: 100, ..StateRow::default() }]);
        let mut events = Vec::new();
        if hour == 1 {
            for (division, province) in [(1, 14), (2, 15), (3, 16), (4, 35), (5, 40), (6, 99)] {
                events.push(DivisionEventRow {
                    kind: DivisionEventRow::CREATED,
                    hour: 1,
                    division,
                    slot: 0,
                    native_hour: 1,
                    province: Recorded::Value(province),
                    name: Recorded::Value(Some(format!("Unit {division}").into_bytes())),
                    template_literal: Recorded::Value(b"Line".to_vec()),
                    ..DivisionEventRow::default()
                });
            }
        }
        snapshot(synthetic, TableId::DivisionEvents, &events);
        let mut battles = Vec::new();
        let mut combats = Vec::new();
        let mut sides = Vec::new();
        if hour == 2 {
            battles.push(LandBattleRow { combat: 10, start_hour: 2, peak_attackers: Recorded::Value(1), peak_defenders: Recorded::Value(1), ..LandBattleRow::default() });
            combats.push(LandCombatRow { id: 10, province: 15, attackers: vec![1], defenders: vec![2], ..LandCombatRow::default() });
            sides.push(LandCombatSideRow { combat: 10, attacker_primary: vec![100], defender_primary: vec![101], ..LandCombatSideRow::default() });
            battles.push(LandBattleRow { combat: 11, start_hour: 2, peak_attackers: Recorded::Value(1), peak_defenders: Recorded::Value(1), ..LandBattleRow::default() });
            combats.push(LandCombatRow { id: 11, province: 40, attackers: vec![1], defenders: vec![2], ..LandCombatRow::default() });
            sides.push(LandCombatSideRow { combat: 11, attacker_primary: vec![100], defender_primary: vec![101], ..LandCombatSideRow::default() });
        }
        snapshot(synthetic, TableId::LandBattles, &battles);
        snapshot(synthetic, TableId::LandCombats, &combats);
        snapshot(synthetic, TableId::LandCombatSides, &sides);
        snapshot::<LandBattleEndRow>(synthetic, TableId::LandBattleEnds, &[]);
    });
    let campaign = Campaign { facts: p20_facts(), recording: rec, stretches: vec![(0, 0, 3)], span: Span::new(0, 3).unwrap(), witnessed: BTreeMap::new() };
    let mut div_log = dataset_fixtures::log(&campaign, Registration::Stream(&division_log::DATASET), &DIVISION_LOG.instance(DIVISION_LOG.defaults()));
    let page = div_log.page(3, Ask { offset: 0, limit: 20, filter: None, sift: Default::default() });
    let place_of = |idx: usize| &page.rows[idx].occurrence.cells[division_log::PLACE];
    assert!(matches!(place_of(0), Cell::Text(TextValue::Partial { text, reason, .. }) if text.as_str() == "Province 99" && reason.as_str().contains("game content")));
    assert_eq!(place_of(1), &Cell::Text(TextValue::Known(Text::new("Solvik Sound").unwrap())));
    assert_eq!(place_of(2), &Cell::Text(TextValue::Known(Text::new("Zed Uplands").unwrap())));
    assert_eq!(place_of(3), &Cell::Text(TextValue::Known(Text::new("Open Harbour").unwrap())));
    assert_eq!(place_of(4), &Cell::Text(TextValue::Known(Text::new("Korr Citadel").unwrap())));
    assert_eq!(place_of(5), &Cell::Text(TextValue::Known(Text::new("Renamed Bastion").unwrap())));

    let mut bat_log = dataset_fixtures::log(&campaign, Registration::Stream(&battles_log::DATASET), &BATTLES_LOG.instance(BATTLES_LOG.defaults()));
    let bpage = bat_log.page(3, Ask { offset: 0, limit: 20, filter: None, sift: Default::default() });
    assert_eq!(bpage.rows[0].occurrence.cells[battles_log::PLACE], Cell::Text(TextValue::Known(Text::new("Solvik Sound").unwrap())));
    assert_eq!(bpage.rows[1].occurrence.cells[battles_log::PLACE], Cell::Text(TextValue::Known(Text::new("Korr Citadel").unwrap())));
}
