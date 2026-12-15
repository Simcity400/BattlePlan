use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset_fixtures::{states};
use dataset::definitions::{Decision, DefinitionSource, Definitions, Focus, Goal, Hasher, Idea, LeaderTrait, Operation, State as StateDef, TokenOf};
use dataset::parts;
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Facts, Identities, Identity, Names, Registration, State};
use native_air::bombing::{
    self, BOMBING, BUILDING_UNSPELLED, DIRECTION, UNATTRIBUTED_DEALT, UNSUPPORTED_CAUSE,
};
use native_air::bombing_view;
use replay_data::rows::{BuildingBombingDamageCause, BuildingBombingDamageRow, CountryLinkRow, LexicalTokenRow, StateRow, TableId, TagNameRow};
use timeline::Span;
use views::{Beside, OptionValue, Program};
use widget_data::model::{Cell, Paint, RowKey};
use widget_data::date::format_day;
use widget_data::{Bound, Fixed, Text, TextValue, Value};

const KRR_ID: u32 = 100;
const MNN_ID: u32 = 101;
const PQQ_ID: u32 = 102;

struct StateDefs;

impl DefinitionSource for StateDefs {
    fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
    fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
    fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
    fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
    fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
    fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
    fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
    fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }

    fn state(&self, id: u32) -> Result<Option<StateDef>, String> {
        Ok((id == 43).then(|| StateDef { name_key: Ok("ZZ_STATE_43".to_owned()) }))
    }

    fn digest(&self, hash: &mut Hasher) {
        hash.update(b"air-bombing-defs/v1");
    }
}

fn facts() -> Facts {
    let mut identities = Identities::default();
    identities.known(0, 1_000);
    for (index, (tag, name)) in [(0, ("KRR", "Korrland")), (1, ("MNN", "Mennish")), (2, ("PQQ", "Peqqia")), (3, ("QRR", "Qorrland"))] {
        identities.push(tag, 0, Identity { name: TextValue::Known(Text::new(name).unwrap()), paint: Paint::Series(index), art: None });
    }
    let mut names = Names::default();
    names.insert("zq_airstrip", "Zeqq Airstrip");
    names.insert("ZZ_STATE_43", "Sunken Fen");
    Facts {
        identities: Arc::new(identities),
        names: Arc::new(names),
        definitions: Arc::new(Definitions::with_source(Arc::new(StateDefs))),
        ..Facts::default()
    }
}

fn event(id: u64, game_hour: i32, attacker: Option<u32>, victim: u32, state: u32, building_type: u32, cause: BuildingBombingDamageCause, amount_raw: i64) -> BuildingBombingDamageRow {
    BuildingBombingDamageRow { id, game_hour, attacker, victim, state, province: None, building_type, native_cause: 0, cause, amount_raw, credited_raw: amount_raw }
}

fn synthetic_bombing_campaign() -> Campaign {
    let recorded = recording(1, |synthetic, hour| {
        if hour == 8 {
            return;
        }
        snapshot(
            synthetic,
            TableId::TagNames,
            &["KRR", "MNN", "PQQ", "QRR"]
                .iter()
                .zip(0..)
                .map(|(tag, number)| TagNameRow { number, tag: tag.as_bytes().to_vec() })
                .collect::<Vec<_>>(),
        );
        let krr_holder = if hour >= 5 { holder("QRR", 3, 0, KRR_ID) } else { holder("KRR", 0, 0, KRR_ID) };
        snapshot(synthetic, TableId::TagHolders, &[krr_holder, holder("MNN", 1, 1, MNN_ID), holder("PQQ", 2, 2, PQQ_ID)]);
        snapshot(
            synthetic,
            TableId::CountryLinks,
            &[
                CountryLinkRow { id: KRR_ID, canonical_slot: 0 },
                CountryLinkRow { id: MNN_ID, canonical_slot: 1 },
                CountryLinkRow { id: PQQ_ID, canonical_slot: 2 },
            ],
        );
        snapshot(
            synthetic,
            TableId::LexicalTokens,
            &[
                LexicalTokenRow { token: 9, literal: b"zq_airstrip".to_vec() },
                LexicalTokenRow { token: 10, literal: b"zq_roadway".to_vec() },
                LexicalTokenRow { token: 12, literal: b"zq_airstrip".to_vec() },
            ],
        );
        snapshot(
            synthetic,
            TableId::States,
            &[
                StateRow { id: 42, custom_name: if hour >= 5 { b"Southvale".to_vec() } else { b"Northvale".to_vec() }, ..Default::default() },
                StateRow { id: 43, ..Default::default() },
            ],
        );
        if hour != 6 {
            let mut rows = Vec::new();
            if hour == 1 {
                rows.push(event(1, 1, Some(MNN_ID), KRR_ID, 42, 9, BuildingBombingDamageCause::AirMission, 25_000_000));
                rows.push(event(2, 1, Some(MNN_ID), KRR_ID, 42, 9, BuildingBombingDamageCause::LandCombat, 90_000_000));
            }
            if hour == 2 {
                rows.push(event(3, 2, Some(MNN_ID), KRR_ID, 0, 10, BuildingBombingDamageCause::AirNaval, 1_000_000));
                rows.push(event(4, 2, Some(MNN_ID), KRR_ID, 43, 11, BuildingBombingDamageCause::AirMission, 5_000_000));
            }
            if hour == 3 {
                rows.push(event(5, 3, Some(MNN_ID), KRR_ID, 42, 9, BuildingBombingDamageCause::Unknown, 5_000_000));
            }
            if hour == 4 {
                rows.push(event(6, 4, None, KRR_ID, 42, 9, BuildingBombingDamageCause::AirMission, 10_000_000));
            }
            if hour == 5 {
                rows.push(event(7, 5, Some(MNN_ID), KRR_ID, 42, 9, BuildingBombingDamageCause::AirMission, 2_000_000));
                rows.push(event(8, 5, Some(MNN_ID), KRR_ID, 42, 12, BuildingBombingDamageCause::AirMission, 3_000_000));
            }
            snapshot(synthetic, TableId::BuildingBombingDamage, &rows);
        }
    });
    Campaign {
        facts: facts(),
        recording: recorded,
        stretches: vec![(0, 0, 7), (0, 9, 10)],
        span: Span::new(0, 10).unwrap(),
        witnessed: BTreeMap::new(),
    }
}

fn cell<'s>(state: &'s State, key: &str, col: &str) -> &'s Cell {
    let row = state.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("row {key} missing"));
    let col = state.table.column(col).unwrap_or_else(|| panic!("column {col} missing"));
    state.table.cell(row, col)
}

#[test]
fn bombing_dataset_accumulates_taken_and_dealt_with_names_unsupported_unattributed_refusal_and_gap() {
    let campaign = synthetic_bombing_campaign();
    let reg = Registration::Chain(&bombing::DATASET);
    let taken_inst = BOMBING.instance(BOMBING.defaults());
    let dealt_inst = BOMBING.instance(BOMBING.params([(DIRECTION.name, "dealt")]).unwrap());

    let taken = states(&campaign, reg, &taken_inst);
    let dealt = states(&campaign, reg, &dealt_inst);

    assert_eq!(cell(&taken[&0], "KRR#0", parts::VALUE), &Cell::Value(Value::Zero));
    assert_eq!(cell(&taken[&1], "KRR#0", parts::VALUE), &Cell::Value(Value::known(Fixed::new(25_000_000, 7).unwrap())));
    assert_eq!(cell(&taken[&1], "KRR#0/building:zq_airstrip", parts::NAME.key), &Cell::Text(TextValue::Known(Text::new("Zeqq Airstrip").unwrap())));
    assert_eq!(cell(&taken[&1], "KRR#0/building:zq_airstrip/state:42", parts::NAME.key), &Cell::Text(TextValue::Known(Text::new("Northvale").unwrap())));

    let t2 = &taken[&2];
    assert_eq!(cell(t2, "KRR#0", parts::VALUE), &Cell::Value(Value::known(Fixed::new(31_000_000, 7).unwrap())));
    assert_eq!(cell(t2, "KRR#0/building:zq_roadway/state:0", parts::NAME.key), &Cell::Text(TextValue::NotRecorded(widget_data::Reason::new("The bombed state was not recorded.").unwrap())), "a state the recording does not hold is not recorded, with its reason, never a made-up name");
    assert!(matches!(
        cell(t2, "KRR#0/building:11", parts::NAME.key),
        Cell::Text(TextValue::NotRecorded(reason)) if reason.as_str() == BUILDING_UNSPELLED
    ));
    assert_eq!(cell(t2, "KRR#0/building:11/state:43", parts::NAME.key), &Cell::Text(TextValue::Known(Text::new("Sunken Fen").unwrap())));
    assert!(matches!(
        bombing::state_template_name(99, &facts().names, &facts().definitions),
        TextValue::Partial { text, reason, .. } if text.as_str() == "State 99" && reason.as_str().contains("game content")
    ));
    assert_eq!(cell(&dealt[&2], "MNN#1", parts::VALUE), &Cell::Value(Value::known(Fixed::new(31_000_000, 7).unwrap())));

    let t3 = &taken[&3];
    assert!(matches!(
        cell(t3, "KRR#0", parts::VALUE),
        Cell::Value(Value::Partial { reason, bound: Bound::AtLeast, .. }) if reason.as_str().contains(UNSUPPORTED_CAUSE)
    ));
    assert_eq!(cell(t3, "PQQ#2", parts::VALUE), &Cell::Value(Value::Zero));

    let d4 = &dealt[&4];
    assert!(matches!(
        cell(d4, "PQQ#2", parts::VALUE),
        Cell::Value(Value::Partial { value, reason, bound: Bound::AtLeast }) if *value == Fixed::from(0) && reason.as_str().contains(UNATTRIBUTED_DEALT)
    ), "a country with no attributed damage may have done some of the unattributed: at least none");
    assert!(matches!(
        cell(d4, "MNN#1", parts::VALUE),
        Cell::Value(Value::Partial { reason, bound: Bound::AtLeast, .. }) if reason.as_str().contains(UNATTRIBUTED_DEALT)
    ));

    let t5 = &taken[&5];
    assert_eq!(cell(t5, "QRR#0/building:zq_airstrip/state:42", parts::NAME.key), &Cell::Text(TextValue::Known(Text::new("Southvale").unwrap())));

    assert!(taken[&6].missing.as_deref().is_some_and(|why| why.contains("Bombing damage is")));
    let in_part = format!("An hour on {} was only partly recorded, so anything in it may not be counted", format_day(6));
    assert!(matches!(
        cell(&taken[&7], "QRR#0", parts::VALUE),
        Cell::Value(Value::Partial { reason, bound: Bound::AtLeast, .. }) if reason.as_str().starts_with(&in_part)
    ), "after an hour not read in full the damage is at least what was read, and the bound names that hour, as in air.bombing-totals");
    assert_eq!(
        cell(&taken[&7], "MNN#1", parts::VALUE),
        &Cell::Value(Value::partial(Fixed::from(0), dataset::rows::reason(&in_part), Bound::AtLeast)),
        "a country with no damage read is at least undamaged, never not recorded"
    );

    assert!(taken[&8].missing.is_some());
    let both = format!("An hour on {} was not recorded, so anything in it is not counted. {in_part}", format_day(8));
    let (Cell::Value(Value::Partial { value: before, .. }), Cell::Value(Value::Partial { value: after, reason, bound: Bound::AtLeast })) = (cell(&taken[&7], "QRR#0", parts::VALUE), cell(&taken[&9], "QRR#0", parts::VALUE)) else {
        panic!("the damage after the gap is not a lower bound: {:?}", cell(&taken[&9], "QRR#0", parts::VALUE));
    };
    assert_eq!(after, before, "a new stretch, as after a gap or a load, goes on with the branch's damage, at least that much");
    assert!(reason.as_str().starts_with(&both), "and names every hour it did not read: {reason:?}");
}

#[test]
fn bombing_after_a_load_at_the_parents_last_hour_says_it_may_miss_what_was_done_while_the_game_was_paused() {
    let recorded = dataset::testing::recording_runs(&[(0, 3), (2, 3)], |synthetic, run, ordinal| {
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, KRR_ID), holder("MNN", 1, 1, MNN_ID)]);
        snapshot(synthetic, TableId::CountryLinks, &[CountryLinkRow { id: KRR_ID, canonical_slot: 0 }, CountryLinkRow { id: MNN_ID, canonical_slot: 1 }]);
        snapshot(synthetic, TableId::LexicalTokens, &[LexicalTokenRow { token: 9, literal: b"zq_airstrip".to_vec() }]);
        snapshot(synthetic, TableId::States, &[StateRow { id: 42, custom_name: b"Northvale".to_vec(), ..Default::default() }]);
        if run == 1 && ordinal == 0 {
            synthetic.unavailable_unwritten(&[TableId::BuildingBombingDamage], b"event ledger first/branch/recovery interval is partial").unwrap();
        } else {
            let rows = match (run, ordinal) {
                (0, 1) => vec![event(1, 1, Some(MNN_ID), KRR_ID, 42, 9, BuildingBombingDamageCause::AirMission, 25_000_000)],
                (0, 2) => vec![event(2, 2, Some(MNN_ID), KRR_ID, 42, 9, BuildingBombingDamageCause::AirMission, 5_000_000)],
                _ => Vec::new(),
            };
            snapshot(synthetic, TableId::BuildingBombingDamage, &rows);
        }
    });
    let campaign = Campaign { facts: facts(), recording: recorded, stretches: vec![(0, 0, 2), (1, 2, 4)], span: Span::new(0, 4).unwrap(), witnessed: BTreeMap::new() };
    let instance = BOMBING.instance(BOMBING.defaults());
    let reg = &bombing::DATASET;
    let fed = |fold: &mut Box<dyn dataset::Fold>, run: u32, hours: std::ops::RangeInclusive<i32>| {
        let mut cursor = campaign.recording.cursor(run, reg.inputs);
        let first = *hours.start();
        for hour in hours {
            fold.hour(&cursor.at(hour, hour == first));
            fold.take(&mut Vec::new());
        }
    };
    let mut fold = (reg.open)(&instance, &campaign.facts);
    fed(&mut fold, 0, 0..=1);
    let mut records = Vec::new();
    assert!(fold.export(&mut |k, b| records.push((k, b.to_vec()))));
    let mut next = (reg.open)(&instance, &campaign.facts);
    next.import(&records).expect("the new run's fold takes the hand-over");
    next.joined(dataset::fold::Seam { last: 2, first: 2, handed: 1 });
    fed(&mut next, 1, 2..=4);
    let paused = format!("Anything in the hour of the load on {}, or done while the game was paused there, was not recorded", format_day(2));
    assert_eq!(
        cell(next.shown(), "KRR#0", parts::VALUE),
        &Cell::Value(Value::partial(Fixed::new(25_000_000, 7).unwrap(), dataset::rows::reason(&paused), Bound::AtLeast)),
        "handed the parent's state of the hour before, the run does not count the damage the parent read in the hour of the load, and the bound names that hour and the pause there"
    );
}

#[test]
fn bombing_handed_the_parents_reading_of_the_load_hour_counts_it_and_misses_nothing() {
    let recorded = dataset::testing::recording_runs(&[(0, 3), (2, 3)], |synthetic, run, ordinal| {
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, KRR_ID), holder("MNN", 1, 1, MNN_ID)]);
        snapshot(synthetic, TableId::CountryLinks, &[CountryLinkRow { id: KRR_ID, canonical_slot: 0 }, CountryLinkRow { id: MNN_ID, canonical_slot: 1 }]);
        snapshot(synthetic, TableId::LexicalTokens, &[LexicalTokenRow { token: 9, literal: b"zq_airstrip".to_vec() }]);
        snapshot(synthetic, TableId::States, &[StateRow { id: 42, custom_name: b"Northvale".to_vec(), ..Default::default() }]);
        if run == 1 && ordinal == 0 {
            synthetic.unavailable_unwritten(&[TableId::BuildingBombingDamage], b"event ledger first/branch/recovery interval is partial").unwrap();
        } else {
            let rows = match (run, ordinal) {
                (0, 1) => vec![event(1, 1, Some(MNN_ID), KRR_ID, 42, 9, BuildingBombingDamageCause::AirMission, 25_000_000)],
                (0, 2) => vec![event(2, 2, Some(MNN_ID), KRR_ID, 42, 9, BuildingBombingDamageCause::AirMission, 5_000_000)],
                _ => Vec::new(),
            };
            snapshot(synthetic, TableId::BuildingBombingDamage, &rows);
        }
    });
    let campaign = Campaign { facts: facts(), recording: recorded, stretches: vec![(0, 0, 2), (1, 2, 4)], span: Span::new(0, 4).unwrap(), witnessed: BTreeMap::new() };
    let instance = BOMBING.instance(BOMBING.defaults());
    let reg = &bombing::DATASET;
    let fed = |fold: &mut Box<dyn dataset::Fold>, run: u32, hours: std::ops::RangeInclusive<i32>| {
        let mut cursor = campaign.recording.cursor(run, reg.inputs);
        let first = *hours.start();
        for hour in hours {
            fold.hour(&cursor.at(hour, hour == first));
            fold.take(&mut Vec::new());
        }
    };
    let mut fold = (reg.open)(&instance, &campaign.facts);
    fed(&mut fold, 0, 0..=2);
    let mut records = Vec::new();
    assert!(fold.export(&mut |k, b| records.push((k, b.to_vec()))));
    let mut next = (reg.open)(&instance, &campaign.facts);
    next.import(&records).expect("the new run's fold takes the hand-over");
    next.joined(dataset::fold::Seam { last: 2, first: 2, handed: 2 });
    fed(&mut next, 1, 2..=4);
    assert_eq!(
        cell(next.shown(), "KRR#0", parts::VALUE),
        &Cell::Value(Value::known(Fixed::new(30_000_000, 7).unwrap())),
        "handed the parent's reading of the hour of the load, the run counts its damage; the game runs no hour while paused at the load, so nothing is missed there"
    );
}

#[test]
fn two_building_ids_spelled_alike_are_one_building_row() {
    let campaign = synthetic_bombing_campaign();
    let taken = states(&campaign, Registration::Chain(&bombing::DATASET), &BOMBING.instance(BOMBING.defaults()));
    let measured = |state: &State, key: &str| match cell(state, key, parts::VALUE) {
        Cell::Value(value) => value.measured().unwrap_or_else(|| panic!("{key} holds no figure")),
        other => panic!("{key} holds {other:?}"),
    };
    let t5 = &taken[&5];
    assert_eq!(t5.missing, None, "the fold does not stop on two building ids with one spelling");
    let airstrips = t5.table.rows().iter().filter(|row| row.key.as_str().ends_with("/building:zq_airstrip")).count();
    assert_eq!(airstrips, 1, "the two ids are one building row");
    let grown = measured(t5, "QRR#0/building:zq_airstrip").checked_sub(measured(&taken[&4], "KRR#0/building:zq_airstrip")).unwrap();
    assert_eq!(grown, Fixed::new(5_000_000, 7).unwrap(), "both ids' damage sums on the one row");
}

#[test]
fn a_building_spelled_in_one_countrys_bombing_keys_every_countrys_row_for_it_whatever_else_the_hour_shows_again() {
    let recorded = recording(1, |synthetic, hour| {
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }, TagNameRow { number: 2, tag: b"PQQ".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, KRR_ID), holder("MNN", 1, 1, MNN_ID), holder("PQQ", 2, 2, PQQ_ID)]);
        snapshot(
            synthetic,
            TableId::CountryLinks,
            &[CountryLinkRow { id: KRR_ID, canonical_slot: 0 }, CountryLinkRow { id: MNN_ID, canonical_slot: 1 }, CountryLinkRow { id: PQQ_ID, canonical_slot: 2 }],
        );
        let mut tokens = vec![LexicalTokenRow { token: 9, literal: b"zq_airstrip".to_vec() }];
        match hour {
            0 => {}
            1 => tokens.push(LexicalTokenRow { token: 11, literal: b"zq_bunker".to_vec() }),
            _ => tokens.push(LexicalTokenRow { token: 11, literal: b"zq_vault".to_vec() }),
        }
        snapshot(synthetic, TableId::LexicalTokens, &tokens);
        snapshot(synthetic, TableId::States, &[StateRow { id: 42, custom_name: b"Northvale".to_vec(), ..Default::default() }]);
        let rows = match hour {
            0 => vec![event(1, 0, Some(MNN_ID), KRR_ID, 42, 11, BuildingBombingDamageCause::AirMission, 5_000_000)],
            1 => vec![event(2, 1, Some(MNN_ID), PQQ_ID, 42, 11, BuildingBombingDamageCause::AirMission, 2_000_000)],
            _ => Vec::new(),
        };
        snapshot(synthetic, TableId::BuildingBombingDamage, &rows);
    });
    let mut campaign = Campaign { facts: facts(), recording: recorded, stretches: vec![(0, 0, 2)], span: Span::new(0, 2).unwrap(), witnessed: BTreeMap::new() };
    let reg = Registration::Chain(&bombing::DATASET);
    let instance = BOMBING.instance(BOMBING.defaults());
    let keys = |state: &State| state.table.rows().iter().map(|row| row.key.as_str().to_owned()).collect::<BTreeSet<String>>();

    let plain = states(&campaign, reg, &instance);
    let first = keys(&plain[&0]);
    assert!(first.contains("KRR#0/building:11"), "a building the lexical tokens do not spell yet is keyed by its id: {first:?}");
    let learned = keys(&plain[&1]);
    assert!(
        learned.contains("KRR#0/building:zq_bunker") && learned.contains("KRR#0/building:zq_bunker/state:42") && !learned.contains("KRR#0/building:11"),
        "spelled in the hour PQQ's bombing first names it, the building is keyed by its spelling for KRR, bombed before, too: {learned:?}"
    );
    assert!(learned.contains("PQQ#2/building:zq_bunker"), "{learned:?}");
    let respelled = keys(&plain[&2]);
    assert!(
        respelled.contains("KRR#0/building:zq_vault") && respelled.contains("PQQ#2/building:zq_vault") && !respelled.iter().any(|key| key.contains("zq_bunker")),
        "spelled anew with no bombing in the hour, the building is keyed by its new spelling for every country: {respelled:?}"
    );

    let mut identities = (*campaign.facts.identities).clone();
    identities.push("MNN", 1, Identity { name: TextValue::Known(Text::new("Mennish Union").unwrap()), paint: Paint::Series(1), art: None });
    campaign.facts.identities = Arc::new(identities);
    let renamed = states(&campaign, reg, &instance);
    for hour in 0..=2 {
        assert_eq!(keys(&renamed[&hour]), keys(&plain[&hour]), "at hour {hour}, a part's key does not depend on whether a country's rename had the fold show every row again");
    }
}

#[test]
fn bombing_views_project_suffered_and_inflicted_damage_in_every_view_with_a_drilled_title_per_building() {
    let campaign = synthetic_bombing_campaign();
    let reg = Registration::Chain(&bombing::DATASET);
    let taken_inst = BOMBING.instance(BOMBING.defaults());
    let dealt_inst = BOMBING.instance(BOMBING.params([(DIRECTION.name, "dealt")]).unwrap());
    let taken = states(&campaign, reg, &taken_inst);
    let dealt = states(&campaign, reg, &dealt_inst);

    let Program::Stamped(views::Stamped::Breakdown(project)) = bombing_view::PARTS.program else { panic!("expected breakdown program") };
    let unbound = bombing_view::PARTS.options([]).unwrap();
    assert!(project(&unbound, &taken[&2], &taken[&2].population, &Beside::NONE, 2).is_err());

    let suffered_opts = bombing_view::PARTS.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR"))))]).unwrap();
    let suffered = project(&suffered_opts, &taken[&2], &taken[&2].population, &Beside::NONE, 2).unwrap();
    assert_eq!((suffered.spec.0.label.as_ref(), suffered.spec.0.unit.as_deref(), suffered.spec.0.title.as_ref()), ("Suffered", Some("Building Levels"), "Bombing Damage Breakdown"));
    assert_eq!(suffered.spec.0.whole, Value::known(Fixed::new(31_000_000, 7).unwrap()));
    assert_eq!(suffered.rows.len(), 6);
    let titles: Vec<String> = (0..suffered.rows.len())
        .filter(|&i| suffered.rows.cell(i, suffered.rows.column(widget_models::breakdown::col::PARENT).unwrap()).key().is_none())
        .filter_map(|i| suffered.rows.cell(i, suffered.rows.column(widget_models::breakdown::col::TITLE).unwrap()).text().and_then(|t| t.text()).map(|t| t.as_str().to_owned()))
        .collect();
    assert!(titles.is_empty(), "a building drills to its own name, leaving the header room for the measure: {titles:?}");

    let inflicted_opts = bombing_view::PARTS
        .options([("country".to_owned(), OptionValue::Country(Some(Arc::from("MNN")))), ("direction".to_owned(), OptionValue::Choice(Arc::from("dealt")))])
        .unwrap();
    let inflicted = project(&inflicted_opts, &dealt[&2], &dealt[&2].population, &Beside::NONE, 2).unwrap();
    assert_eq!(inflicted.spec.0.label.as_ref(), "Inflicted");
    assert_eq!(inflicted.spec.0.whole, Value::known(Fixed::new(31_000_000, 7).unwrap()));

    for (view, form) in [(&bombing_view::RING, widget_models::breakdown::Form::Ring), (&bombing_view::MOSAIC, widget_models::breakdown::Form::Mosaic)] {
        let Program::Stamped(views::Stamped::Breakdown(project)) = view.program else { panic!("expected breakdown program") };
        let model = project(&view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR"))))]).unwrap(), &taken[&2], &taken[&2].population, &Beside::NONE, 2).unwrap();
        assert_eq!(model.spec.0.form, form);
        assert_eq!((model.spec.0.whole.clone(), model.rows.len()), (suffered.spec.0.whole.clone(), suffered.rows.len()), "the {form:?} view draws the same parts");
    }
}

#[test]
fn bombing_dataset_is_a_function_of_the_recording_and_pinned() {
    let campaign = synthetic_bombing_campaign();
    let reg = Registration::Chain(&bombing::DATASET);
    let taken_inst = BOMBING.instance(BOMBING.defaults());
    let dealt_inst = BOMBING.instance(BOMBING.params([(DIRECTION.name, "dealt")]).unwrap());
    dataset_fixtures::shapes::property(&campaign, reg, &taken_inst, 16).unwrap();
    dataset_fixtures::shapes::property(&campaign, reg, &dealt_inst, 16).unwrap();
}
