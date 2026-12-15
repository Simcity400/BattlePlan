use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::definitions::{Decision, DefinitionSource, Definitions, Focus, Goal, Hasher, Idea, LeaderTrait, Medal, Operation, State as StateDef, TokenOf};
use dataset::log::Filter;
use dataset::log_read::Ask;
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Facts, Names, Registration, State};
use game_model::battle_link::LandBattleKey;
use game_model::division_career::HISTORY_OPERATION;
use native_land::division_choices::{self, DIVISION_CHOICES_DESC, DIVISION_OPTION};
use native_land::service_record::{self, KIND_AWARD, KIND_BATTLE, KIND_CAREER, KIND_CREATED, KIND_REMOVED, SERVICE_RECORD};
use native_land::service_record_view::{self, CHOOSE, SHOW_OPTION};
use replay_data::rows::{
    CountryLinkRow, DivisionEventRow, DivisionHistoryRow, DivisionKillsRow, DivisionLandInputsRow, DivisionManpowerContributor, DivisionRow, DivisionStatusRow, DivisionTemplateIconRow,
    DivisionTemplateRow, EquipmentDestructionCause as Cause, LandBattleRow, LandCombatRow, LandCombatSideRow, LexicalTokenRow, NameOperands, ProvinceNameRow, ProvinceRow, Recorded, StateRow,
    TableId, TagNameRow,
};
use timeline::Span;
use views::{Beside, OptionValue, Program, Side, View};
use widget_data::model::{Cell, Column, Paint, RowKey, Table};
use widget_data::{Fixed, Text, TextValue, Value};
use widget_models::table::TableCell;

const BLIND_HOUR: u32 = 15;
const KRR: u32 = 100;
const MNN: u32 = 101;

struct ServiceRecordDefs;

impl DefinitionSource for ServiceRecordDefs {
    fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
    fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
    fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
    fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
    fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
    fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
    fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
    fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }
    fn state(&self, id: u32) -> Result<Option<StateDef>, String> {
        Ok((id == 2).then(|| StateDef { name_key: Ok("STATE_ZED_2".to_owned()) }))
    }
    fn division_name_group(&self, group: &[u8], order: i32, _ordered: bool) -> Result<String, String> {
        match group {
            b"ZZ_GUARD_GROUP" => Ok(if order == 1 { "1st Zorr Guard".to_owned() } else { format!("{order}th Zorr Guard") }),
            other => Err(format!("Unknown division name group {}", String::from_utf8_lossy(other))),
        }
    }
    fn medal(&self, ordinal: i32, token: &str) -> Result<Option<Medal>, String> {
        Ok((ordinal == 1 && token == "zz_iron_quill").then(|| Medal { icon: Some("GFX_zz_iron_quill".to_owned()), frame: 3 }))
    }
    fn define_fixed5_array(&self, namespace: &str, name: &str) -> Result<Vec<i64>, String> {
        if namespace == "NMilitary" && name == "UNIT_EXP_LEVELS" {
            return Ok(vec![10_000, 30_000, 75_000, 90_000]);
        }
        Err(format!("Unknown define array {namespace}.{name}"))
    }
    fn digest(&self, hash: &mut Hasher) {
        hash.update(b"k12-service-record-defs");
    }
}

fn k12_facts() -> Facts {
    let mut names = Names::default();
    names.insert("STATE_ZED_2", "Darnel Reach");
    names.insert("zz_iron_quill", "Zorr Iron Quill");
    names.insert("UNIT_LEVEL_2", "Regular");
    names.insert("ZZ_OP_CROSSING", "Operation River Crossing");
    names.insert("WAS_ON_OPERATION_HISTORY", "Took part in $NAME$");
    Facts {
        names: Arc::new(names),
        definitions: Arc::new(Definitions::with_source(Arc::new(ServiceRecordDefs))),
        ..Facts::default()
    }
}

fn holders_table() -> Arc<State> {
    let mut table = Table::new(dataset::holders::HOLDERS.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let num = |v: i64| Cell::Value(Value::known(Fixed::from(v)));
    let known = |s: &str| TextValue::Known(Text::new(s).unwrap());
    for (key, name, tag, paint, slot) in [("KRR#0@0", "Korr Republic", "KRR", 0u8, 0i64), ("MNN#1@0", "Menn Directorate", "MNN", 1u8, 1i64)] {
        let art = Cell::Art(dataset::art::flag([tag], tag));
        table
            .push(RowKey::new(key), vec![Cell::Text(known(name)), Cell::Paint(Paint::Series(paint)), art, Cell::Text(known(tag)), num(slot), num(0), Cell::Empty])
            .unwrap();
    }
    Arc::new(State::new(table))
}

fn service_record_campaign() -> Campaign {
    let recording = recording(1, |synthetic, hour| {
        snapshot(
            synthetic,
            TableId::TagNames,
            &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }],
        );
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, KRR), holder("MNN", 1, 1, MNN)]);
        snapshot(
            synthetic,
            TableId::CountryLinks,
            &[CountryLinkRow { id: KRR, canonical_slot: 0 }, CountryLinkRow { id: MNN, canonical_slot: 1 }],
        );
        snapshot(synthetic, TableId::LexicalTokens, &[LexicalTokenRow { token: 77, literal: b"zz_iron_quill".to_vec() }]);
        snapshot(
            synthetic,
            TableId::Provinces,
            &[ProvinceRow { id: 10, state: 1, ..ProvinceRow::default() }, ProvinceRow { id: 20, state: 2, ..ProvinceRow::default() }],
        );
        snapshot(synthetic, TableId::ProvinceNames, &[ProvinceNameRow { province: 10, name: b"Vorn Crossing".to_vec() }]);
        snapshot(synthetic, TableId::States, &[StateRow { id: 2, ..StateRow::default() }]);
        snapshot(
            synthetic,
            TableId::DivisionTemplates,
            &[
                DivisionTemplateRow { template: 500, owner: KRR, name: b"Zorr Rifles".to_vec(), ..Default::default() },
                DivisionTemplateRow { template: 501, owner: MNN, name: b"Menn Line".to_vec(), ..Default::default() },
            ],
        );
        snapshot(
            synthetic,
            TableId::DivisionTemplateIcons,
            &[
                DivisionTemplateIconRow { template: 500, priority_unit: 3, priority_unit_name: b"zinfantry".to_vec(), custom_icon: -1, ..Default::default() },
                DivisionTemplateIconRow { template: 501, priority_unit: 3, priority_unit_name: b"zinfantry".to_vec(), custom_icon: -1, ..Default::default() },
            ],
        );
        if hour == BLIND_HOUR {
            return;
        }
        let mut divisions = Vec::new();
        if (1..=11).contains(&hour) {
            divisions.push(DivisionRow { id: 701, roster_owner: KRR, template: 500, ..Default::default() });
        }
        if hour >= 1 {
            divisions.push(DivisionRow { id: 702, roster_owner: MNN, template: 501, ..Default::default() });
        }
        snapshot(synthetic, TableId::Divisions, &divisions);

        let mut status = Vec::new();
        let mut land_inputs = Vec::new();
        let mut kills = Vec::new();
        if (1..=11).contains(&hour) {
            status.push(DivisionStatusRow {
                division: 701,
                name: Recorded::NotRecorded,
                naming: Recorded::Value(Some(NameOperands { kind: 0, group: b"ZZ_GUARD_GROUP".to_vec(), order: 1, ordered: 1, ..Default::default() })),
                experience: Recorded::Value(Some(40_000_000)),
                career_counter: Recorded::Value(Some(240)),
                ..Default::default()
            });
            land_inputs.push(DivisionLandInputsRow {
                division: 701,
                manpower: vec![DivisionManpowerContributor { country: KRR, amount: 1_000 }],
                ..Default::default()
            });
            kills.push(DivisionKillsRow { division: 701, killed_raw: 350_000, incomplete_from: None });
        }
        snapshot(synthetic, TableId::DivisionStatus, &status);
        snapshot(synthetic, TableId::DivisionLandInputs, &land_inputs);
        snapshot(synthetic, TableId::DivisionKills, &kills);

        let mut history: Vec<Arc<DivisionHistoryRow>> = Vec::new();
        if (1..=11).contains(&hour) {
            history.push(Arc::new(DivisionHistoryRow {
                division: 701,
                list: DivisionHistoryRow::SUMMARY,
                ordinal: 0,
                available: 1,
                amount: i32::from(hour >= 8),
                ..Default::default()
            }));
            if hour >= 6 {
                history.push(Arc::new(DivisionHistoryRow {
                    division: 701,
                    list: DivisionHistoryRow::CAREER,
                    ordinal: 0,
                    available: 1,
                    name: b"ZZ_OP_CROSSING".to_vec(),
                    kind: HISTORY_OPERATION,
                    target_country: MNN,
                    hour: 6,
                    provinces: vec![20],
                    ..Default::default()
                }));
            }
            if hour >= 8 {
                history.push(Arc::new(DivisionHistoryRow {
                    division: 701,
                    list: DivisionHistoryRow::AWARDS,
                    ordinal: 0,
                    available: 1,
                    hour: 8,
                    medal_token: Some(77),
                    medal_definition: Some(1),
                    medal_enabled: 1,
                    ..Default::default()
                }));
            }
        }
        snapshot(synthetic, TableId::DivisionHistory, &history);

        let mut battles = Vec::new();
        let mut combats = Vec::new();
        let mut sides = Vec::new();
        if (3..=4).contains(&hour) {
            battles.push(LandBattleRow { combat: 10, start_hour: 3, ..Default::default() });
            combats.push(LandCombatRow { id: 10, province: 10, attackers: vec![701], defenders: vec![703], ..Default::default() });
            sides.push(LandCombatSideRow { combat: 10, attacker_primary: vec![KRR], defender_primary: vec![MNN], ..Default::default() });
        }
        snapshot(synthetic, TableId::LandBattles, &battles);
        snapshot(synthetic, TableId::LandCombats, &combats);
        snapshot(synthetic, TableId::LandCombatSides, &sides);

        let mut events = Vec::new();
        if hour == 1 {
            events.push(DivisionEventRow {
                kind: DivisionEventRow::CREATED,
                hour: 1,
                division: 701,
                slot: 0,
                native_hour: 1,
                province: Recorded::Value(10),
                icon_unit: Recorded::Value(3),
                icon_name: Recorded::Value(b"zinfantry".to_vec()),
                icon_custom: Recorded::Value(-1),
                ..Default::default()
            });
        }
        if hour == 12 {
            events.push(DivisionEventRow {
                kind: DivisionEventRow::LOST,
                hour: 12,
                division: 701,
                disposition: Some(0),
                cause: Some(Cause::DivisionDestroyed as u32),
                slot: 0,
                native_hour: 12,
                province: Recorded::Value(20),
                killer_slot: Some(1),
                ..Default::default()
            });
        }
        snapshot(synthetic, TableId::DivisionEvents, &events);
    });
    Campaign {
        facts: k12_facts(),
        recording,
        stretches: vec![(0, 0, 17), (0, 21, 25)],
        span: Span::new(0, 25).unwrap(),
        witnessed: BTreeMap::new(),
    }
}

fn cell<'a>(state: &'a State, key: &str, col: &str) -> &'a Cell {
    let c = state.table.column(col).unwrap_or_else(|| panic!("no column {col}"));
    let r = state.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("no row {key}"));
    state.table.cell(r, c)
}

fn whole(n: i128) -> Value {
    Value::known(Fixed::integer(n))
}

#[test]
fn division_choices_tracks_active_and_removed_divisions_with_summary_figures() {
    let campaign = service_record_campaign();
    let instance = DIVISION_CHOICES_DESC.instance(DIVISION_CHOICES_DESC.defaults());
    let states = dataset_fixtures::states(&campaign, Registration::Chain(&division_choices::DATASET), &instance);

    let active = &states[&10];
    assert_eq!(cell(active, "701", "name").text().and_then(TextValue::text).map(Text::as_str), Some("1st Zorr Guard"));
    assert_eq!(cell(active, "701", "template").text().and_then(TextValue::text).map(Text::as_str), Some("Zorr Rifles"));
    assert_eq!(cell(active, "701", "country").text().and_then(TextValue::text).map(Text::as_str), Some("KRR"));
    assert_eq!(cell(active, "701", "serving").value(), Some(&whole(1)));
    assert!(matches!(cell(active, "701", "removed"), Cell::Text(TextValue::NotApplicable(_))));
    assert!(matches!(cell(active, "701", "last-seen"), Cell::Value(Value::NotApplicable(_))));
    assert_eq!(cell(active, "701", "medals").value(), Some(&whole(1)));
    assert_eq!(cell(active, "701", "level").value(), Some(&whole(2)));
    assert_eq!(cell(active, "701", "level-name").text().and_then(TextValue::text).map(Text::as_str), Some("Regular"));
    assert_eq!(cell(active, "701", "casualties").value(), Some(&whole(240)));
    assert_eq!(cell(active, "701", "enemy-killed").value(), Some(&whole(4)));
    assert_eq!(cell(active, "701", "awards").text().and_then(TextValue::text).map(Text::as_str), Some("Zorr Iron Quill"));

    assert!(matches!(cell(active, "702", "name"), Cell::Text(TextValue::Partial { text, .. }) if text.as_str() == "Menn Line (#702)"));
    assert!(matches!(cell(active, "702", "casualties"), Cell::Value(Value::NotRecorded(_))));
    assert!(matches!(cell(active, "702", "experience"), Cell::Value(Value::NotRecorded(_))));
    assert!(matches!(cell(active, "702", "medals"), Cell::Value(Value::NotRecorded(_))));

    let removed = &states[&14];
    assert_eq!(cell(removed, "701", "serving").value(), Some(&whole(0)));
    assert_eq!(cell(removed, "701", "removed").text().and_then(TextValue::text).map(Text::as_str), Some("Destroyed"));
    assert_eq!(cell(removed, "701", "last-seen").value(), Some(&whole(11)));
    assert_eq!(cell(removed, "701", "medals").value(), Some(&whole(1)), "summary figures stay preserved after removal");
    assert_eq!(cell(removed, "701", "enemy-killed").value(), Some(&whole(4)));

    assert!(states[&(BLIND_HOUR as i32)].missing.is_some());
    assert!(states[&19].missing.is_some());
    assert_eq!(cell(&states[&24], "701", "serving").value(), Some(&whole(0)));
}

#[test]
fn service_record_log_emits_battles_career_awards_events_and_filters_by_mode() {
    let campaign = service_record_campaign();
    let reg = Registration::Stream(&service_record::DATASET);
    let instance = SERVICE_RECORD.instance(SERVICE_RECORD.defaults());
    let mut baked = dataset_fixtures::log(&campaign, reg, &instance);

    let both = baked.page(25, Ask { offset: 0, limit: 20, filter: Some(Filter::one(service_record::DIVISION as u8, 701)), sift: Default::default() });
    assert_eq!(both.total, 5, "created, battle (deduplicated across 2 hours), career, award, removed");
    assert!(both.bounded);
    assert!(both.gaps.iter().any(|g| g.first == BLIND_HOUR as i32 && g.last == BLIND_HOUR as i32));
    assert!(both.gaps.iter().any(|g| g.first == 18 && g.last == 20));

    let kinds: Vec<&str> = both.rows.iter().filter_map(|r| r.occurrence.cells[service_record::KIND].text().and_then(TextValue::text).map(Text::as_str)).collect();
    assert_eq!(kinds, [KIND_REMOVED, KIND_AWARD, KIND_CAREER, KIND_BATTLE, KIND_CREATED]);

    let battle = &both.rows[3].occurrence;
    assert_eq!(service_record::battle_key(battle), Some(LandBattleKey { combat: 10, start_hour: 3, result_only_hour: None }));
    assert_eq!(battle.cells[service_record::PLACE].text().and_then(TextValue::text).map(Text::as_str), Some("Vorn Crossing"));
    assert_eq!(battle.cells[service_record::OWNER], Cell::Int(0));
    assert_eq!(battle.cells[service_record::OTHER], Cell::Int(1));

    let career = &both.rows[2].occurrence;
    assert_eq!(career.cells[service_record::TITLE].text().and_then(TextValue::text).map(Text::as_str), Some("Operation River Crossing"));
    assert_eq!(career.cells[service_record::PLACE].text().and_then(TextValue::text).map(Text::as_str), Some("Darnel Reach"));

    let award = &both.rows[1].occurrence;
    assert_eq!(award.cells[service_record::TITLE].text().and_then(TextValue::text).map(Text::as_str), Some("Zorr Iron Quill"));
    assert_eq!(award.cells[service_record::STATUS].text().and_then(TextValue::text).map(Text::as_str), Some("Awarded"));
    assert!(matches!(&award.cells[service_record::ART], Cell::Art(art) if art.handle.contains("GFX_zz_iron_quill")));

    let career_only = baked.page(25, Ask { offset: 0, limit: 20, filter: Some(Filter::one(service_record::KIND as u8, 701)), sift: Default::default() });
    assert_eq!(career_only.total, 4);
    let awards_only = baked.page(25, Ask { offset: 0, limit: 20, filter: Some(Filter::one(service_record::ART as u8, 701)), sift: Default::default() });
    assert_eq!(awards_only.total, 1);
}

#[test]
fn division_service_record_view_hosts_prompts_renders_summary_row_and_handles_gone_division() {
    let view: &View = &service_record_view::DEFAULT;
    assert_eq!((view.kind, view.view, view.title, view.group, view.label), ("division-service-record", "default", "Division Service Record", "Army", "Log"));
    assert_eq!(view.choose.as_ref().map(|c| (c.option, c.prompt)), Some((DIVISION_OPTION.name, CHOOSE)));
    view.hosted().expect("division-service-record must pass hosted() checks");

    let Program::Stamped(views::Stamped::Log(program)) = view.program else { panic!("division service record is a log view") };
    let unset = view.options(Vec::new()).unwrap();
    assert!(matches!(view.prompt(&unset), Some(widget_data::body::Choice::Row { prompt: None, action }) if action == "Choose A Division"), "an unchosen division is one Choose A Division button, never a sentence repeating it");
    assert_eq!((program.filter)(&unset), Some(Filter::new(service_record::DIVISION as u8, Vec::new())));

    let campaign = service_record_campaign();
    let choices_states = dataset_fixtures::states(&campaign, Registration::Chain(&division_choices::DATASET), &DIVISION_CHOICES_DESC.instance(DIVISION_CHOICES_DESC.defaults()));
    let mut baked = dataset_fixtures::log(&campaign, Registration::Stream(&service_record::DATASET), &SERVICE_RECORD.instance(SERVICE_RECORD.defaults()));

    let holders = holders_table();
    let choices_24 = Arc::new(choices_states[&24].clone());
    let sides = [Side::Read(Arc::clone(&choices_24)), Side::Read(Arc::clone(&holders))];
    let beside = Beside::new(view.beside(), &sides);

    let err_unset = (program.project)(&unset, &baked.page(24, Ask { offset: 0, limit: 20, filter: (program.filter)(&unset), sift: Default::default() }), &beside, 24);
    assert!(err_unset.is_err());

    let pick_701 = |show: &str| {
        view.options([
            (DIVISION_OPTION.name.to_owned(), OptionValue::Row(Some(Arc::from("701")))),
            (SHOW_OPTION.name.to_owned(), OptionValue::Choice(Arc::from(show))),
        ])
        .unwrap()
    };

    let opt_both = pick_701("both");
    let page_both = baked.page(24, Ask { offset: 0, limit: 20, filter: (program.filter)(&opt_both), sift: Default::default() });
    let model = (program.project)(&opt_both, &page_both, &beside, 24).unwrap();
    assert_eq!(model.len(), 6, "1 pinned summary row + 5 log entries");
    assert_eq!(model.rows().key(0).as_str(), "__summary");
    assert!(model.rows().info(0).total, "summary row sits at the top as a total row");
    match model.rows().cell(0, model.column("entry").unwrap()) {
        TableCell::Who(who) => {
            assert_eq!(who.name.text().map(Text::as_str), Some("1st Zorr Guard"));
            assert_eq!(who.sub.as_ref().and_then(TextValue::text).map(Text::as_str), Some("1 medal \u{00b7} 4 kills \u{00b7} 240 casualties"), "the lifetime figures sit under the division's name");
        }
        other => panic!("expected who summary cell: {other:?}"),
    }
    assert!(matches!(model.rows().cell(0, model.column("place").unwrap()), TableCell::Text(TextValue::NotApplicable(_), _)), "the place column holds places only");
    match model.rows().cell(0, model.column("country").unwrap()) {
        TableCell::Flags(widget_models::table::FlagList::Listed(flags, _)) => assert_eq!(flags.first().and_then(|who| who.name.text()).map(Text::as_str), Some("Korr Republic"), "the owner is named, never shown by its tag"),
        other => panic!("expected the owner's flag: {other:?}"),
    }
    let card: Vec<&str> = model.rows().info(0).tips.iter().map(|t| &*t.label).collect();
    assert!(!card.contains(&"Medals"), "the card does not repeat the figures the row shows: {card:?}");
    assert!(card.contains(&"Template") && card.contains(&"Experience level"), "and gives the template and level the row has no room for: {card:?}");
    match model.rows().cell(0, model.column("status").unwrap()) {
        TableCell::Status(st) => assert_eq!(st.word.text().map(Text::as_str), Some("Destroyed")),
        other => panic!("expected destroyed status: {other:?}"),
    }
    assert!(model.rows().info(0).tips.iter().any(|t| &*t.label == "Last Seen"));
    assert_eq!(model.spec().gaps.len(), 1, "only the gap in the recording is drawn; a stretch the reads missed is not");

    let opt_awards = pick_701("awards");
    let page_awards = baked.page(24, Ask { offset: 0, limit: 20, filter: (program.filter)(&opt_awards), sift: Default::default() });
    let model_awards = (program.project)(&opt_awards, &page_awards, &beside, 24).unwrap();
    assert_eq!(model_awards.len(), 2, "summary row + 1 award row");

    let opt_career = pick_701("career");
    let page_career = baked.page(24, Ask { offset: 0, limit: 20, filter: (program.filter)(&opt_career), sift: Default::default() });
    let model_career = (program.project)(&opt_career, &page_career, &beside, 24).unwrap();
    assert_eq!(model_career.len(), 5, "summary row + 4 career rows");

    let opt_702 = view.options([(DIVISION_OPTION.name.to_owned(), OptionValue::Row(Some(Arc::from("702"))))]).unwrap();
    let page_702 = baked.page(24, Ask { offset: 0, limit: 20, filter: (program.filter)(&opt_702), sift: Default::default() });
    let model_702 = (program.project)(&opt_702, &page_702, &beside, 24).unwrap();
    assert_eq!(model_702.len(), 1, "summary row stays even with zero log entries");
    assert_eq!(model_702.spec().end_note.as_deref(), Some("0 Service Record Entries"));

    let opt_gone = view.options([(DIVISION_OPTION.name.to_owned(), OptionValue::Row(Some(Arc::from("9999"))))]).unwrap();
    let page_gone = baked.page(24, Ask { offset: 0, limit: 20, filter: (program.filter)(&opt_gone), sift: Default::default() });
    let gone = (program.project)(&opt_gone, &page_gone, &beside, 24);
    assert!(gone.is_err(), "an unrecorded division reports a named error");
    assert!(matches!(gone.unwrap_err(), views::Blocked::Gone(_)));
}

#[test]
fn with_a_country_followed_the_record_starts_on_its_most_decorated_division_before_its_log_is_read() {
    let view: &View = &service_record_view::DEFAULT;
    let Program::Stamped(views::Stamped::Log(program)) = view.program else { panic!("division service record is a log view") };
    let following = |tag: &str| view.options([(views::common::COUNTRY.name.to_owned(), OptionValue::Country(Some(Arc::from(tag))))]).unwrap();
    let campaign = service_record_campaign();
    let choices_states = dataset_fixtures::states(&campaign, Registration::Chain(&division_choices::DATASET), &DIVISION_CHOICES_DESC.instance(DIVISION_CHOICES_DESC.defaults()));
    let mut baked = dataset_fixtures::log(&campaign, Registration::Stream(&service_record::DATASET), &SERVICE_RECORD.instance(SERVICE_RECORD.defaults()));
    let sides = [Side::Read(Arc::new(choices_states[&24].clone())), Side::Read(holders_table())];
    let beside = Beside::new(view.beside(), &sides);
    let unset = view.options(Vec::new()).unwrap();
    let krr = following("KRR");

    assert_eq!(view.prompt(&krr), None, "with a country followed the body does not ask");
    assert!(view.prompt(&unset).is_some(), "with no country followed it keeps its choice");
    let none = Filter::new(service_record::DIVISION as u8, Vec::new());
    assert_eq!(views::log::asked(&program, view.options, &krr, &Beside::NONE), Some(none.clone()), "the start is not guessed before the divisions are read");
    let started = Some(Filter::new(service_record::DIVISION as u8, vec![701]));
    assert_eq!(views::log::asked(&program, view.options, &krr, &beside), started, "the log is asked for the followed country's most decorated division");
    assert_eq!(views::log::asked(&program, view.options, &unset, &beside), Some(none), "with no country followed nothing is started");
    let chosen = view.options([(views::common::COUNTRY.name.to_owned(), OptionValue::Country(Some(Arc::from("KRR")))), (DIVISION_OPTION.name.to_owned(), OptionValue::Row(Some(Arc::from("702"))))]).unwrap();
    assert_eq!(views::log::asked(&program, view.options, &chosen, &beside), Some(Filter::new(service_record::DIVISION as u8, vec![702])), "a division the player chose is read as chosen");

    let options = views::log::options_for(&program, view.options, &krr, &beside).unwrap();
    assert_eq!(options.row(DIVISION_OPTION.name), Some("701"), "the started division is what the view projects");
    assert_eq!(krr.row(DIVISION_OPTION.name), None, "and it is never written back as the player's choice");
    let model = (program.project)(&options, &baked.page(24, Ask { offset: 0, limit: 20, filter: started, sift: Default::default() }), &beside, 24).unwrap();
    assert_eq!(model.rows().key(0).as_str(), "__summary", "the record of the started division is shown");

    let nobody = following("KQZ");
    let options = views::log::options_for(&program, view.options, &nobody, &beside).unwrap();
    let refused = (program.project)(&options, &baked.page(24, Ask { offset: 0, limit: 20, filter: views::log::asked(&program, view.options, &nobody, &beside), sift: Default::default() }), &beside, 24);
    assert!(matches!(refused, Err(views::Blocked::NotHere(_))), "a country with no divisions says so and offers the choice: {refused:?}");
}

#[test]
fn the_start_ranks_medals_then_a_serving_division_then_the_longer_record_then_the_roster() {
    use division_choices::{COUNTRY, MEDALS, RECORD, SERVING};
    let choices = |rows: &[(&str, i64, i64, i64)]| {
        let mut t = Table::new(vec![Column::new(COUNTRY.key, COUNTRY.label), Column::new(MEDALS.key, MEDALS.label), Column::new(SERVING.key, SERVING.label), Column::new(RECORD.key, RECORD.label)]);
        for &(key, medals, serving, record) in rows {
            t.push(RowKey::from(key), vec![Cell::Text(TextValue::Known(Text::new("KRR").unwrap())), Cell::Value(whole(i128::from(medals))), Cell::Value(whole(i128::from(serving))), Cell::Value(whole(i128::from(record)))]).unwrap();
        }
        State::new(t)
    };
    let start = |rows: &[(&str, i64, i64, i64)]| division_choices::most_decorated_of("KRR", &choices(rows), &Beside::NONE);
    let picks = |key: &str| Ok(views::Followed::Row(vec![key.to_owned()]));
    assert_eq!(start(&[("1", 0, 0, 1), ("2", 2, 0, 1), ("3", 1, 1, 9)]), picks("2"), "most medals first, gone or not");
    assert_eq!(start(&[("1", 0, 0, 9), ("2", 0, 1, 1)]), picks("2"), "on a tie, a division serving at the hour before one that is gone");
    assert_eq!(start(&[("1", 0, 1, 1), ("2", 0, 1, 6)]), picks("2"), "then the longer record");
    assert_eq!(start(&[("1", 0, 1, 3), ("2", 0, 1, 3)]), picks("1"), "then roster order");
}

#[test]
fn division_choices_is_a_function_of_the_recording_and_pinned() {
    let campaign = service_record_campaign();
    let choices_reg = Registration::Chain(&division_choices::DATASET);
    let choices_inst = DIVISION_CHOICES_DESC.instance(DIVISION_CHOICES_DESC.defaults());
    dataset_fixtures::shapes::property(&campaign, choices_reg, &choices_inst, 16).unwrap();
}

#[test]
fn service_record_is_a_function_of_the_recording_and_pinned() {
    let campaign = service_record_campaign();
    let log_reg = Registration::Stream(&service_record::DATASET);
    let log_inst = SERVICE_RECORD.instance(SERVICE_RECORD.defaults());
    dataset_fixtures::shapes::property(&campaign, log_reg, &log_inst, 16).unwrap();
}
