use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::definitions::{Decision, DefinitionSource, Definitions, Focus, Goal, Idea, LeaderTrait, Operation, State as DefState, StrategicRegion, TokenOf};
use dataset::log::Filter;
use dataset::log_read::Ask;
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Facts, Identities, Identity, NameSource, Names, Registration};
use native_intelligence::operations_log::{self, OPERATIONS_LOG, STATUS_COMPLETED, STATUS_ENDED, STATUS_PREPARING, STATUS_RUNNING};
use native_intelligence::operations_log_view;
use native_intelligence::raid_log::{
    self, OUTCOME_CANCELED, OUTCOME_FAILURE, OUTCOME_LIMITED_SUCCESS, PHASE_ASSEMBLING, PHASE_PREPARED, PHASE_PREPARING, RAID_LOG, STATUS_CRITICAL_SUCCESS, STATUS_FAILED, STATUS_IN_PROGRESS,
    STATUS_PREPARED, STATUS_PREPARING as RAID_PREPARING, STATUS_SUCCEEDED,
};
use native_intelligence::raid_log_view;
use replay_data::rows::{
    CountryLinkRow, LexicalTokenRow, OperationCompletionRow, OperationRow, ProvinceRow, RaidRow, RaidScope, RaidTargetRow, StateRow, TableId, TagNameRow,
};
use timeline::Span;
use views::{Beside, OptionValue, Program, Side};
use widget_data::model::{Cell, Paint};
use widget_data::{Text, TextValue};

fn identities() -> Identities {
    let mut identities = Identities::default();
    identities.known(0, 1_000);
    for (tag, name, index) in [("KRR", "Korr Republic", 0), ("MNN", "Menn Directorate", 1), ("PQQ", "Peqq Freeholds", 2)] {
        identities.push(tag, 0, Identity { name: TextValue::Known(Text::new(name).unwrap()), paint: Paint::Series(index), art: Some(dataset::art::flag([tag], tag)) });
    }
    identities
}

struct LogNames;

impl NameSource for LogNames {
    fn lookup(&self, key: &str) -> Result<Option<String>, String> {
        Ok(match key {
            "zz_op_heist" => Some("Vault Heist".to_owned()),
            "zz_op_probe" => Some("Border Probe".to_owned()),
            "raid_type_zz_raid_pier" => Some("Pier Strike".to_owned()),
            "ZZ_STATE_ZEDMERE" => Some("Zedmere".to_owned()),
            "VICTORY_POINTS_505" => Some("Korr Harbour".to_owned()),
            "ZZ_SEA_REACH" => Some("Vorn Reach".to_owned()),
            _ => None,
        })
    }

    fn digest(&self, hash: &mut dataset::definitions::Hasher) {
        hash.update(b"p8-intelligence-log-names-v1");
    }
}

struct LogDefs;

impl DefinitionSource for LogDefs {
    fn idea(&self, _: &str) -> Result<Option<Idea>, String> {
        Ok(None)
    }

    fn idea_category(&self, _: &str) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn decision(&self, _: &str) -> Result<Option<Decision>, String> {
        Ok(None)
    }

    fn focus(&self, _: &str) -> Result<Option<Focus>, String> {
        Ok(None)
    }

    fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> {
        Ok(None)
    }

    fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> {
        Ok(None)
    }

    fn operation(&self, token: &str) -> Result<Option<Operation>, String> {
        Ok(match token {
            "zz_op_heist" => Some(Operation { name_key: "zz_op_heist".to_owned(), icon: Some("GFX_zz_op_heist".to_owned()) }),
            "zz_op_probe" => Some(Operation { name_key: "zz_op_probe".to_owned(), icon: None }),
            _ => None,
        })
    }

    fn state(&self, id: u32) -> Result<Option<DefState>, String> {
        Ok(match id {
            50 => Some(DefState { name_key: Ok("ZZ_STATE_ZEDMERE".to_owned()) }),
            _ => None,
        })
    }

    fn strategic_region(&self, id: u32) -> Result<Option<StrategicRegion>, String> {
        Ok((id == 9).then(|| StrategicRegion { name_key: "ZZ_SEA_REACH".to_owned(), sea: Ok(true), naval_terrain: None }))
    }

    fn province_strategic_region(&self, province: u32) -> Result<Option<u32>, String> {
        Ok((province == 506).then_some(9))
    }

    fn province_state(&self, province: u32) -> Result<Option<u32>, String> {
        Ok((province == 500).then_some(50))
    }

    fn digest(&self, hash: &mut dataset::definitions::Hasher) {
        hash.update(b"p8-intelligence-log-defs-v1");
    }
}

fn facts() -> Facts {
    Facts {
        identities: Arc::new(identities()),
        names: Arc::new(Names::with_source(Arc::new(LogNames))),
        definitions: Arc::new(Definitions::with_source(Arc::new(LogDefs))),
        ..Facts::default()
    }
}

fn all() -> Ask {
    Ask { offset: 0, limit: 20, filter: None, sift: Default::default() }
}

fn named(cell: &Cell) -> Option<&str> {
    match cell {
        Cell::Text(t) => t.text().map(|s| s.as_str()),
        _ => None,
    }
}

fn operations_campaign() -> Campaign {
    let recording = recording(1, |synthetic, hour| {
        snapshot(synthetic, TableId::TagNames, &[
            TagNameRow { number: 0, tag: b"KRR".to_vec() },
            TagNameRow { number: 1, tag: b"MNN".to_vec() },
            TagNameRow { number: 2, tag: b"PQQ".to_vec() },
        ]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, 100), holder("MNN", 1, 1, 101), holder("PQQ", 2, 2, 102)]);
        snapshot(synthetic, TableId::CountryLinks, &[
            CountryLinkRow { id: 100, canonical_slot: 0 },
            CountryLinkRow { id: 101, canonical_slot: 1 },
            CountryLinkRow { id: 102, canonical_slot: 2 },
        ]);
        snapshot(synthetic, TableId::LexicalTokens, &[
            LexicalTokenRow { token: 901, literal: b"zz_op_heist".to_vec() },
            LexicalTokenRow { token: 902, literal: b"zz_op_probe".to_vec() },
        ]);
        let ops: Vec<OperationRow> = match hour {
            0 | 1 => vec![
                OperationRow { id: 10, owner: 100, target: 101, definition_token: 901, preparation_current: 50_000, preparation_required: 100_000, ..Default::default() },
                OperationRow { id: 20, owner: 101, target: 102, definition_token: 902, preparation_current: 20_000, preparation_required: 100_000, ..Default::default() },
            ],
            2 | 3 => vec![
                OperationRow { id: 10, owner: 100, target: 101, definition_token: 901, start_hour: 2, duration_days: 10, phase_count: 2, assigned_slots: 2, ..Default::default() },
                OperationRow { id: 20, owner: 101, target: 102, definition_token: 902, preparation_current: 40_000, preparation_required: 100_000, ..Default::default() },
            ],
            4 => vec![OperationRow { id: 20, owner: 101, target: 102, definition_token: 902, preparation_current: 40_000, preparation_required: 100_000, ..Default::default() }],
            5 => Vec::new(),
            7 | 8 => vec![OperationRow { id: 30, owner: 102, target: 100, definition_token: 901, preparation_current: 10_000, preparation_required: 100_000, ..Default::default() }],
            12..=15 => vec![OperationRow { id: 30, owner: 102, target: 100, definition_token: 901, start_hour: 12, duration_days: 5, ..Default::default() }],
            _ => Vec::new(),
        };
        if hour != 6 {
            snapshot(synthetic, TableId::Operations, &ops);
        }
        let comps: Vec<OperationCompletionRow> = match hour {
            4 => vec![OperationCompletionRow {
                owner: 100,
                sequence: 1,
                id: 10,
                target: 101,
                definition_token: 901,
                completion_hour: 4,
                terminal: 1,
                bonus: 1,
                detected: 0,
                effect_description: b"Blueprints taken".to_vec(),
                description_error: 0,
                description_required: 16,
            }],
            7 => vec![OperationCompletionRow {
                owner: 102,
                sequence: 2,
                id: 99,
                target: 101,
                definition_token: 902,
                completion_hour: 7,
                terminal: 1,
                bonus: 0,
                detected: 1,
                effect_description: b"(\x12MNN\x11HMannar\x11!)\n\x11H\x13GFX_text_signals_token Signals\x11! intercepted".to_vec(),
                description_error: 0,
                description_required: 19,
            }],
            _ => Vec::new(),
        };
        snapshot(synthetic, TableId::OperationCompletions, &comps);
    });
    Campaign { facts: facts(), recording, stretches: vec![(0, 0, 8), (0, 12, 15)], span: Span::new(0, 15).unwrap(), witnessed: BTreeMap::new() }
}

#[test]
fn operations_log_records_lifecycle_completions_orphans_blind_and_gaps() {
    let campaign = operations_campaign();
    let mut baked = dataset_fixtures::log(&campaign, Registration::Stream(&operations_log::DATASET), &OPERATIONS_LOG.instance(OPERATIONS_LOG.defaults()));

    let h1 = baked.page(1, all());
    assert_eq!(h1.total, 2);
    let op10 = h1.rows.iter().find(|r| named(&r.occurrence.cells[operations_log::OPERATION]) == Some("Vault Heist")).unwrap();
    assert_eq!(named(&op10.occurrence.cells[operations_log::STATUS]), Some(STATUS_PREPARING));
    assert_eq!(op10.occurrence.cells[operations_log::ART], Cell::Art(dataset::art::sprite("GFX_zz_op_heist", "zz_op_heist")));

    let h2 = baked.page(2, all());
    let op10_run = h2.rows.iter().find(|r| named(&r.occurrence.cells[operations_log::OPERATION]) == Some("Vault Heist")).unwrap();
    assert_eq!(named(&op10_run.occurrence.cells[operations_log::STATUS]), Some(STATUS_RUNNING));
    assert_eq!(op10_run.occurrence.cells[operations_log::DURATION_DAYS], Cell::Int(10));
    assert_eq!((&op10_run.occurrence.cells[operations_log::PHASES], &op10_run.occurrence.cells[operations_log::PHASE]), (&Cell::Int(2), &Cell::Int(1)), "a running operation records its phases and the one in progress");
    assert_eq!(operations_log::current_phase(2 + 5 * 24, 2, 10, 2), Some(1), "half the run's days elapsed is the second phase");
    assert_eq!(operations_log::current_phase(2 + 10 * 24, 2, 10, 2), None, "the run's last day names no phase");
    let op20_prep = h2.rows.iter().find(|r| named(&r.occurrence.cells[operations_log::OPERATION]) == Some("Border Probe")).unwrap();
    assert_eq!((&op20_prep.occurrence.cells[operations_log::PHASES], &op20_prep.occurrence.cells[operations_log::PHASE]), (&Cell::Empty, &Cell::Empty), "a preparing operation has no phases yet");

    let h5 = baked.page(5, all());
    let op10_done = h5.rows.iter().find(|r| named(&r.occurrence.cells[operations_log::OPERATION]) == Some("Vault Heist")).unwrap();
    assert_eq!(named(&op10_done.occurrence.cells[operations_log::STATUS]), Some(STATUS_COMPLETED));
    assert_eq!(named(&op10_done.occurrence.cells[operations_log::OUTCOME]), Some("Blueprints taken · Bonus"));
    assert_eq!((&op10_done.occurrence.cells[operations_log::PHASES], &op10_done.occurrence.cells[operations_log::PHASE]), (&Cell::Int(2), &Cell::Empty), "a completed operation keeps its phase count and names no phase in progress");
    let op20_ended = h5.rows.iter().find(|r| named(&r.occurrence.cells[operations_log::OPERATION]) == Some("Border Probe")).unwrap();
    assert_eq!(named(&op20_ended.occurrence.cells[operations_log::STATUS]), Some(STATUS_ENDED));

    let h7 = baked.page(7, all());
    assert_eq!(h7.total, 4, "two initial operations, one orphan completion, one new operation");
    assert!(h7.bounded, "blind hour 6 makes count a lower bound");
    assert!(h7.rows.iter().any(|r| named(&r.occurrence.cells[operations_log::OUTCOME]) == Some("(Mannar) Signals intercepted · Detected")), "the game's colour, flag and icon codes and its line break are not shown as text");

    let filtered = baked.page(7, Ask { offset: 0, limit: 20, filter: Some(Filter::one(operations_log::COUNTRY as u8, 0)), sift: Default::default() });
    assert_eq!(filtered.total, 2, "Korr (slot 0) participated in op 10 and op 30");
    let owned = baked.page(7, Ask { offset: 0, limit: 20, filter: Some(Filter::one(operations_log::OWNER as u8, 0)), sift: Default::default() });
    assert_eq!(owned.total, 1, "Korr owns op 10");
    let targeted = baked.page(7, Ask { offset: 0, limit: 20, filter: Some(Filter::one(operations_log::TARGET as u8, 0)), sift: Default::default() });
    assert_eq!(targeted.total, 1, "Korr is the target of op 30");

    let h12 = baked.page(12, all());
    assert_eq!(h12.total, 5, "operation continuing in new session begins again after gap");
    assert!(h12.gaps.iter().any(|g| g.first == 9 && g.last == 11));
}

#[test]
fn an_operation_open_at_a_load_goes_on_in_its_own_episode_when_the_loaded_game_keeps_its_id() {
    let recording = dataset::testing::recording_runs(&[(0, 4), (4, 4)], |synthetic, run, ordinal| {
        let hour = ordinal + if run == 0 { 0 } else { 4 };
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, 100), holder("MNN", 1, 1, 101)]);
        snapshot(synthetic, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 0 }, CountryLinkRow { id: 101, canonical_slot: 1 }]);
        snapshot(synthetic, TableId::LexicalTokens, &[LexicalTokenRow { token: 901, literal: b"zz_op_heist".to_vec() }, LexicalTokenRow { token: 902, literal: b"zz_op_probe".to_vec() }]);
        let heist = |running: bool| OperationRow {
            id: 10,
            owner: 100,
            target: 101,
            definition_token: 901,
            preparation_current: 60_000,
            preparation_required: 100_000,
            start_hour: if running { 4 } else { 0 },
            duration_days: if running { 10 } else { 0 },
            ..Default::default()
        };
        let probe = OperationRow { id: 20, owner: 101, target: 100, definition_token: 902, preparation_current: 30_000, preparation_required: 100_000, ..Default::default() };
        let ops = match hour {
            0..=3 => vec![heist(false), probe],
            4 | 5 => vec![heist(true)],
            _ => Vec::new(),
        };
        snapshot(synthetic, TableId::Operations, &ops);
        let comps = match hour {
            6 => vec![OperationCompletionRow {
                owner: 100,
                sequence: 3,
                id: 10,
                target: 101,
                definition_token: 901,
                completion_hour: 6,
                terminal: 1,
                effect_description: b"Ledgers copied".to_vec(),
                description_required: 14,
                ..Default::default()
            }],
            _ => Vec::new(),
        };
        snapshot(synthetic, TableId::OperationCompletions, &comps);
    });
    let campaign = Campaign { facts: facts(), recording, stretches: vec![(0, 0, 3), (1, 4, 7)], span: Span::new(0, 7).unwrap(), witnessed: BTreeMap::new() };
    let mut baked = dataset_fixtures::log(&campaign, Registration::Stream(&operations_log::DATASET), &OPERATIONS_LOG.instance(OPERATIONS_LOG.defaults()));
    let page = baked.page(7, all());
    let rows: Vec<_> = page.rows.iter().map(|r| (r.occurrence.born, named(&r.occurrence.cells[operations_log::OPERATION]), r.occurrence.cells[operations_log::STATUS].clone())).collect();
    assert_eq!(page.total, 2, "the operation the loaded game keeps under the same id is not logged again: {rows:?}");
    let heist = page.rows.iter().find(|r| named(&r.occurrence.cells[operations_log::OPERATION]) == Some("Vault Heist")).unwrap();
    assert_eq!(heist.occurrence.born, 0, "the operation first seen before the load goes on in its own episode: {rows:?}");
    assert_eq!(named(&heist.occurrence.cells[operations_log::STATUS]), Some(STATUS_COMPLETED));
    assert_eq!(named(&heist.occurrence.cells[operations_log::OUTCOME]), Some("Ledgers copied"));
    let probe = page.rows.iter().find(|r| named(&r.occurrence.cells[operations_log::OPERATION]) == Some("Border Probe")).unwrap();
    let unseen = format!("Completed or ended while the game was paused on {}", widget_data::date::format_day(4));
    for column in [operations_log::STATUS, operations_log::OUTCOME] {
        assert!(
            matches!(&probe.occurrence.cells[column], Cell::Text(TextValue::NotRecorded(why)) if why.as_str() == unseen),
            "the operation the loaded game no longer holds ended unseen at the load, and says so: {:?}",
            probe.occurrence.cells[column]
        );
    }
}

#[test]
fn espionage_log_view_projects_dates_flags_operation_art_live_progress_and_filter() {
    let campaign = operations_campaign();
    let mut baked = dataset_fixtures::log(&campaign, Registration::Stream(&operations_log::DATASET), &OPERATIONS_LOG.instance(OPERATIONS_LOG.defaults()));
    let countries = dataset_fixtures::states(&campaign, Registration::Chain(&dataset::countries::DATASET), &dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults()));

    let view = &operations_log_view::DEFAULT;
    assert_eq!(view.hosted(), Ok(()));
    assert_eq!((view.kind, view.view, view.title, view.label, view.group), ("espionage-log", "default", "Espionage Operations", "Table", "Intelligence"));
    let Program::Log(program) = view.program else { panic!("espionage-log is Program::Log") };
    let opts = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR#0"))))]).unwrap();
    assert_eq!((program.filter)(&opts), Some(Filter::one(operations_log::OWNER as u8, 0)), "the chosen country is matched as the owner by default");
    let as_role = |role: &str| view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR#0")))), ("role".to_owned(), OptionValue::Choice(Arc::from(role)))]).unwrap();
    assert_eq!((program.filter)(&as_role("target")), Some(Filter::one(operations_log::TARGET as u8, 0)));
    assert_eq!((program.filter)(&as_role("either")), Some(Filter::one(operations_log::COUNTRY as u8, 0)));

    let page = baked.page(5, all());
    let sides = [Side::Read(Arc::new(countries[&5].clone()))];
    let beside = Beside::new(view.beside(), &sides);
    let all_opts = view.options([]).unwrap();
    let model = (program.project)(&all_opts, &page, &beside, 5).unwrap();
    assert_eq!(model.rows().len(), 2);
    assert!(all_opts.toggle("art"), "game artwork is shown by default");
    let operation = model.column("operation").unwrap();
    let art = |model: &widget_models::table::TableModel| (0..model.rows().len()).filter(|&row| matches!(model.rows().cell(row, operation), widget_models::table::TableCell::Who(who) if who.art.is_some())).count();
    assert!(art(&model) > 0, "the operation's recorded icon sits beside its name");
    let plain = (program.project)(&view.options([("art".to_owned(), OptionValue::Toggle(false))]).unwrap(), &page, &beside, 5).unwrap();
    assert_eq!(art(&plain), 0, "hiding game artwork leaves the operation's name alone");

    let tips = |row: usize| model.rows().info(row).tips.iter().map(|tip| format!("{} {:?}", tip.label, tip.figure)).collect::<Vec<_>>();
    let rows: Vec<Vec<String>> = (0..model.rows().len()).map(tips).collect();
    let day = |hour: i32| widget_data::date::format_day(hour);
    assert!(
        rows.iter().any(|lines| lines.len() == 3 && lines[0].starts_with("Started") && lines[0].contains(&day(2)) && lines[1].starts_with("Completed") && lines[1].contains(&day(4)) && lines[2].starts_with("Phases") && lines[2].contains("2 phases")),
        "a completed operation names when it started and when it completed, and its phases: {rows:?}"
    );
    let running = (program.project)(&all_opts, &baked.page(2, all()), &beside, 2).unwrap();
    let running_tips: Vec<String> = (0..running.rows().len()).flat_map(|row| running.rows().info(row).tips.iter().map(|tip| format!("{} {:?}", tip.label, tip.figure)).collect::<Vec<_>>()).collect();
    assert!(running_tips.iter().any(|tip| tip.starts_with("Phases") && tip.contains("Phase 1 of 2")), "a running operation names the phase in progress: {running_tips:?}");
    assert!(rows.iter().any(|lines| lines.len() == 1 && lines[0].starts_with("Ended") && lines[0].contains(&day(5))), "an operation that ended before running names when it ended: {rows:?}");
}

#[test]
fn operations_log_is_a_function_of_the_recording_and_pinned() {
    let campaign = operations_campaign();
    let registration = Registration::Stream(&operations_log::DATASET);
    let instance = OPERATIONS_LOG.instance(OPERATIONS_LOG.defaults());
    dataset_fixtures::shapes::property(&campaign, registration, &instance, 16).unwrap();
}

fn raid_campaign() -> Campaign {
    let recording = recording(1, |synthetic, hour| {
        snapshot(synthetic, TableId::TagNames, &[
            TagNameRow { number: 0, tag: b"KRR".to_vec() },
            TagNameRow { number: 1, tag: b"MNN".to_vec() },
            TagNameRow { number: 2, tag: b"PQQ".to_vec() },
        ]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, 100), holder("MNN", 1, 1, 101), holder("PQQ", 2, 2, 102)]);
        snapshot(synthetic, TableId::CountryLinks, &[
            CountryLinkRow { id: 100, canonical_slot: 0 },
            CountryLinkRow { id: 101, canonical_slot: 1 },
            CountryLinkRow { id: 102, canonical_slot: 2 },
        ]);
        snapshot(synthetic, TableId::LexicalTokens, &[LexicalTokenRow { token: 801, literal: b"zz_raid_pier".to_vec() }]);
        snapshot(synthetic, TableId::Provinces, &[ProvinceRow { id: 500, state: 50, controller: 101, ..Default::default() }]);
        snapshot(synthetic, TableId::States, &[
            StateRow { id: 50, controller: 101, ..Default::default() },
            StateRow { id: 51, controller: 102, custom_name: b"Bexholm".to_vec(), ..Default::default() },
        ]);
        let targets = vec![
            RaidTargetRow {
                reference_type: 1,
                id: 1,
                scope: RaidScope { province: 500, ..Default::default() },
                raid_type: 801,
                detected: 0,
            },
            RaidTargetRow {
                reference_type: 1,
                id: 2,
                scope: RaidScope { state: 51, building_type: 2, building_country: 102, ..Default::default() },
                raid_type: 801,
                detected: 0,
            },
        ];
        snapshot(synthetic, TableId::RaidTargets, &targets);
        let raids: Vec<RaidRow> = match hour {
            0 => vec![RaidRow { reference_type: 1, id: 1, parent_slot: 0, phase: PHASE_PREPARING, outcome: 0, preparation_hours: 48, ..Default::default() }],
            1 => vec![
                RaidRow { reference_type: 1, id: 1, parent_slot: 0, phase: PHASE_PREPARED, outcome: 0, preparation_hours: 72, ..Default::default() },
                RaidRow { reference_type: 1, id: 2, parent_slot: 1, phase: PHASE_ASSEMBLING, outcome: 0, ..Default::default() },
            ],
            2 => vec![
                RaidRow { reference_type: 1, id: 1, parent_slot: 0, phase: 4, outcome: 0, travelled: Some(10), ..Default::default() },
                RaidRow { reference_type: 1, id: 2, parent_slot: 1, phase: 5, outcome: OUTCOME_FAILURE, ..Default::default() },
            ],
            3 => vec![RaidRow {
                reference_type: 1,
                id: 1,
                parent_slot: 0,
                phase: 5,
                outcome: 3,
                end_hour: Some(3),
                completion_country: Some(101),
                completion_recorded: RaidRow::END_HOUR_RECORDED | RaidRow::COMPLETION_COUNTRY_RECORDED,
                ..Default::default()
            }],
            4 => vec![RaidRow { reference_type: 1, id: 1, parent_slot: 0, phase: PHASE_PREPARING, outcome: 0, preparation_hours: 12, ..Default::default() }],
            6 => vec![RaidRow { reference_type: 1, id: 1, parent_slot: 0, phase: 5, outcome: 4, ..Default::default() }],
            10 | 12 => vec![RaidRow { reference_type: 1, id: 1, parent_slot: 2, phase: 4, outcome: 0, ..Default::default() }],
            11 => vec![RaidRow { reference_type: 1, id: 1, parent_slot: 2, phase: 4, outcome: 0, ..Default::default() }, RaidRow { reference_type: 1, id: 3, parent_slot: 1, phase: 4, outcome: 0, ..Default::default() }],
            _ => Vec::new(),
        };
        if hour != 5 {
            snapshot(synthetic, TableId::Raids, &raids);
        }
    });
    Campaign { facts: facts(), recording, stretches: vec![(0, 0, 6), (0, 10, 12)], span: Span::new(0, 12).unwrap(), witnessed: BTreeMap::new() }
}

#[test]
fn raid_log_records_phases_outcomes_targets_places_victims_restarts_blind_and_gaps() {
    assert_eq!(raid_log::raid_status(5, OUTCOME_LIMITED_SUCCESS).text().map(|t| t.as_str()), Some("Limited Success"));
    assert_eq!(raid_log::raid_status(5, OUTCOME_CANCELED).text().map(|t| t.as_str()), Some("Cancelled"));
    assert!(matches!(raid_log::raid_status(5, 99), TextValue::NotRecorded(r) if r.as_str().contains("Unsupported raid outcome")));
    assert!(matches!(raid_log::raid_status(99, 0), TextValue::NotRecorded(r) if r.as_str().contains("Unsupported raid phase")));

    let campaign = raid_campaign();
    let mut baked = dataset_fixtures::log(&campaign, Registration::Stream(&raid_log::DATASET), &RAID_LOG.instance(RAID_LOG.defaults()));

    let h0 = baked.page(0, all());
    assert_eq!(h0.total, 1);
    let r1 = &h0.rows[0].occurrence;
    assert_eq!(named(&r1.cells[raid_log::RAID_TYPE]), Some("Pier Strike"));
    assert_eq!(named(&r1.cells[raid_log::PLACE]), Some("Zedmere"));
    assert_eq!(r1.cells[raid_log::RAIDER], Cell::Int(0));
    assert_eq!(r1.cells[raid_log::VICTIM], Cell::Int(1));
    assert_eq!(named(&r1.cells[raid_log::STATUS]), Some(RAID_PREPARING));

    let h1 = baked.page(1, all());
    assert_eq!(h1.total, 2);
    assert_eq!(named(&h1.rows[1].occurrence.cells[raid_log::STATUS]), Some(STATUS_PREPARED));
    assert_eq!(named(&h1.rows[0].occurrence.cells[raid_log::PLACE]), Some("Bexholm"));
    assert_eq!(h1.rows[0].occurrence.cells[raid_log::VICTIM], Cell::Int(2));

    let h2 = baked.page(2, all());
    assert_eq!(named(&h2.rows[1].occurrence.cells[raid_log::STATUS]), Some(STATUS_IN_PROGRESS));
    assert_eq!(named(&h2.rows[0].occurrence.cells[raid_log::STATUS]), Some(STATUS_FAILED));

    let h3 = baked.page(3, all());
    assert_eq!(named(&h3.rows[1].occurrence.cells[raid_log::STATUS]), Some(STATUS_SUCCEEDED));

    let h6 = baked.page(6, all());
    assert_eq!(h6.total, 3, "backwards phase at hour 4 started a new raid episode");
    assert!(h6.bounded, "blind hour 5 makes count a lower bound");
    assert_eq!(named(&h6.rows[0].occurrence.cells[raid_log::STATUS]), Some(STATUS_CRITICAL_SUCCESS));

    let filtered = baked.page(6, Ask { offset: 0, limit: 20, filter: Some(Filter::one(raid_log::COUNTRY as u8, 2)), sift: Default::default() });
    assert_eq!(filtered.total, 1, "Peqq (slot 2) was target of raid 2");

    let h10 = baked.page(10, all());
    assert_eq!(h10.total, 4);
    assert!(h10.gaps.iter().any(|g| g.first == 7 && g.last == 9));
}

#[test]
fn a_raid_open_at_a_load_goes_on_in_its_own_episode_when_the_loaded_game_keeps_its_id() {
    let recording = dataset::testing::recording_runs(&[(0, 4), (4, 4)], |synthetic, run, ordinal| {
        let hour = ordinal + if run == 0 { 0 } else { 4 };
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, 100), holder("MNN", 1, 1, 101)]);
        snapshot(synthetic, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 0 }, CountryLinkRow { id: 101, canonical_slot: 1 }]);
        snapshot(synthetic, TableId::LexicalTokens, &[LexicalTokenRow { token: 801, literal: b"zz_raid_pier".to_vec() }]);
        snapshot(synthetic, TableId::Provinces, &[ProvinceRow { id: 500, state: 50, controller: 101, ..Default::default() }]);
        snapshot(synthetic, TableId::States, &[StateRow { id: 50, controller: 101, ..Default::default() }]);
        let target = |id| RaidTargetRow { reference_type: 1, id, scope: RaidScope { province: 500, ..Default::default() }, raid_type: 801, detected: 0 };
        snapshot(synthetic, TableId::RaidTargets, &[target(1), target(2)]);
        let raids: Vec<RaidRow> = match hour {
            1..=3 => vec![
                RaidRow { reference_type: 1, id: 1, parent_slot: 0, phase: PHASE_PREPARING, outcome: 0, preparation_hours: 48, ..Default::default() },
                RaidRow { reference_type: 1, id: 2, parent_slot: 0, phase: PHASE_ASSEMBLING, outcome: 0, ..Default::default() },
            ],
            4..=5 => vec![RaidRow { reference_type: 1, id: 1, parent_slot: 0, phase: PHASE_PREPARING, outcome: 0, preparation_hours: 24, ..Default::default() }],
            6.. => vec![RaidRow { reference_type: 1, id: 1, parent_slot: 0, phase: PHASE_PREPARED, outcome: 0, preparation_hours: 0, ..Default::default() }],
            _ => Vec::new(),
        };
        snapshot(synthetic, TableId::Raids, &raids);
    });
    let campaign = Campaign { facts: facts(), recording, stretches: vec![(0, 0, 3), (1, 4, 7)], span: Span::new(0, 7).unwrap(), witnessed: BTreeMap::new() };
    let mut baked = dataset_fixtures::log(&campaign, Registration::Stream(&raid_log::DATASET), &RAID_LOG.instance(RAID_LOG.defaults()));
    let page = baked.page(7, all());
    assert_eq!(page.total, 2, "the raid the loaded game keeps under the same id is not logged again: {:?}", page.rows.iter().map(|r| (r.occurrence.born, r.occurrence.id)).collect::<Vec<_>>());
    let pier = page.rows.iter().find(|r| r.occurrence.born == 1 && named(&r.occurrence.cells[raid_log::STATUS]) == Some(STATUS_PREPARED));
    assert!(pier.is_some(), "the raid first seen before the load is prepared in its own episode: {:?}", page.rows.iter().map(|r| (r.occurrence.born, r.occurrence.cells[raid_log::STATUS].clone())).collect::<Vec<_>>());
    assert!(
        page.rows.iter().any(|r| matches!(&r.occurrence.cells[raid_log::STATUS], Cell::Text(TextValue::NotRecorded(why)) if why.as_str() == raid_log::OUTCOME_NOT_RECORDED)),
        "the raid the loaded game no longer holds ended unseen"
    );
}

#[test]
fn raid_log_view_projects_dates_flags_type_place_preparation_status_and_filter() {
    let campaign = raid_campaign();
    let mut baked = dataset_fixtures::log(&campaign, Registration::Stream(&raid_log::DATASET), &RAID_LOG.instance(RAID_LOG.defaults()));
    let countries = dataset_fixtures::states(&campaign, Registration::Chain(&dataset::countries::DATASET), &dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults()));

    let view = &raid_log_view::DEFAULT;
    assert_eq!(view.hosted(), Ok(()));
    assert_eq!((view.kind, view.view, view.title, view.label, view.group), ("raid-log", "default", "Raid Log", "Table", "Intelligence"));
    let Program::Stamped(views::Stamped::Log(program)) = view.program else { panic!("raid-log is a stamped log") };
    let opts = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("PQQ#2"))))]).unwrap();
    assert_eq!((program.filter)(&opts), Some(Filter::one(raid_log::COUNTRY as u8, 2)));

    let page = baked.page(3, all());
    let sides = [Side::Read(Arc::new(countries[&3].clone()))];
    let beside = Beside::new(view.beside(), &sides);
    let all_opts = view.options([]).unwrap();
    let model = (program.project)(&all_opts, &page, &beside, 3).unwrap();
    assert_eq!(model.rows().len(), 2);
    let tips = |model: &widget_models::table::TableModel| (0..model.rows().len()).flat_map(|row| model.rows().info(row).tips.iter().map(|tip| format!("{} {:?}", tip.label, tip.figure)).collect::<Vec<_>>()).collect::<Vec<_>>();
    assert!(tips(&model).iter().all(|tip| !tip.starts_with("No longer seen")), "an ended raid is not one no longer seen: {:?}", tips(&model));
    let later = (program.project)(&all_opts, &baked.page(12, all()), &beside, 12).unwrap();
    let day = widget_data::date::format_day(12);
    assert!(tips(&later).iter().any(|tip| tip.starts_with("No longer seen") && tip.contains(&day)), "a raid that vanished before it ended names the hour it was no longer seen: {:?}", tips(&later));
}

#[test]
fn raid_log_is_a_function_of_the_recording_and_pinned() {
    let campaign = raid_campaign();
    let registration = Registration::Stream(&raid_log::DATASET);
    let instance = RAID_LOG.instance(RAID_LOG.defaults());
    dataset_fixtures::shapes::property(&campaign, registration, &instance, 16).unwrap();
}

#[test]
fn raid_log_resolves_vp_region_and_unmapped_province_targets() {
    let recording = recording(1, |synthetic, _hour| {
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, 100), holder("MNN", 1, 1, 101)]);
        snapshot(synthetic, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 0 }, CountryLinkRow { id: 101, canonical_slot: 1 }]);
        snapshot(synthetic, TableId::LexicalTokens, &[LexicalTokenRow { token: 801, literal: b"zz_raid_pier".to_vec() }]);
        snapshot(synthetic, TableId::Provinces, &[ProvinceRow { id: 506, state: 0, controller: 101, ..Default::default() }]);
        snapshot::<StateRow>(synthetic, TableId::States, &[]);
        snapshot(
            synthetic,
            TableId::RaidTargets,
            &[
                RaidTargetRow { reference_type: 1, id: 1, scope: RaidScope { province: 505, ..Default::default() }, raid_type: 801, detected: 0 },
                RaidTargetRow { reference_type: 1, id: 2, scope: RaidScope { province: 506, ..Default::default() }, raid_type: 801, detected: 0 },
                RaidTargetRow { reference_type: 1, id: 3, scope: RaidScope { province: 599, ..Default::default() }, raid_type: 801, detected: 0 },
            ],
        );
        snapshot(
            synthetic,
            TableId::Raids,
            &[
                RaidRow { reference_type: 1, id: 1, parent_slot: 0, phase: PHASE_PREPARING, outcome: 0, preparation_hours: 12, ..Default::default() },
                RaidRow { reference_type: 1, id: 2, parent_slot: 0, phase: PHASE_PREPARING, outcome: 0, preparation_hours: 12, ..Default::default() },
                RaidRow { reference_type: 1, id: 3, parent_slot: 0, phase: PHASE_PREPARING, outcome: 0, preparation_hours: 12, ..Default::default() },
            ],
        );
    });
    let campaign = Campaign { facts: facts(), recording, stretches: vec![(0, 0, 1)], span: Span::new(0, 1).unwrap(), witnessed: BTreeMap::new() };
    let mut baked = dataset_fixtures::log(&campaign, Registration::Stream(&raid_log::DATASET), &RAID_LOG.instance(RAID_LOG.defaults()));
    let page = baked.page(1, all());
    assert_eq!(page.total, 3);
    assert!(matches!(
        &page.rows[0].occurrence.cells[raid_log::PLACE],
        Cell::Text(TextValue::Partial { text, reason, .. }) if text.as_str() == "Province 599" && reason.as_str().contains("game content")
    ));
    assert_eq!(page.rows[1].occurrence.cells[raid_log::PLACE], Cell::Text(TextValue::Known(Text::new("Vorn Reach").unwrap())));
    assert_eq!(page.rows[2].occurrence.cells[raid_log::PLACE], Cell::Text(TextValue::Known(Text::new("Korr Harbour").unwrap())));
}
