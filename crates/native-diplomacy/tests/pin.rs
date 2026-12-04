use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Facts, Names};
use replay_data::rows::{AutonomyRow, CountryCivilWarRow, CountryCounterInputRow, CountryLinkRow, CountryRow, CountryWargoalRow, LexicalTokenRow, MilitaryAidRow, Recorded, RelationOpinionRow, RelationTupleRow, SliceReadRow, StateRow, SubjectRow, TableId, TagHolderRow, TagNameRow, WarOwnedRelationRow, WargoalJustificationRow, WargoalTargetRow};
use timeline::Span;

#[test]
fn diplomacy_subjects_stored_bytes_and_version_pin() {
    let planned = bake::testing::fixed_campaign();
    let wide = bake::testing::countries_campaign(40, 100);
    let registration = dataset::Registration::Stream(&native_diplomacy::subjects::DATASET);
    let instance = native_diplomacy::subjects::SUBJECTS.instance(native_diplomacy::subjects::SUBJECTS.defaults());
    bake::testing::check_dataset(&planned, registration, &instance, &[50, 120]).unwrap();
    bake::testing::assert_pin(&planned, registration, &instance, &[50, 120], 7, "4929 bytes 8d2c4e7f3465bb14e6e890c1da299b8a0a9a9b7c2b61010aa72794fe2ea222ad");
    bake::testing::assert_pin(&wide, registration, &instance, &[45], 7, "846 bytes fe4b83466c58948feb2d75a5ada569a85dafed2ac2c9fdfbb5dbd36efb52d239");
}

fn synthetic_relations_campaign(countries: u32, hours: u32) -> Campaign {
    let opinions_table = TableId::RelationOpinions.index() as u32;
    let tags: Vec<String> = (0..countries).map(|i| format!("Z{:02}", i)).collect();
    let rec = recording(hours, |s, h| {
        let names: Vec<TagNameRow> = tags.iter().enumerate().map(|(i, t)| TagNameRow { number: i as u32 + 1, tag: t.as_bytes().to_vec() }).collect();
        let holders: Vec<_> = tags.iter().enumerate().map(|(i, t)| holder(t, i as u32 + 1, i as u32, 1000 + i as u32)).collect();
        let links: Vec<CountryLinkRow> = (0..countries).map(|i| CountryLinkRow { id: 1000 + i, canonical_slot: i }).collect();
        snapshot(s, TableId::TagNames, &names);
        snapshot(s, TableId::TagHolders, &holders);
        snapshot(s, TableId::CountryLinks, &links);
        let day = (h / 24) as i32;
        let mut opinions = Vec::new();
        for owner in 0..countries {
            let neighbors = 3.min(countries.saturating_sub(1));
            for step in 1..=neighbors {
                let target = (owner + step) % countries;
                let base = if (owner + target) % 2 == 0 { 25 } else { -20 };
                let drift = if owner == (h % countries) { day * 5 } else { 0 };
                opinions.push(RelationOpinionRow { owner_country: 1000 + owner, target_country: 1000 + target, opinion: base + drift });
            }
        }
        snapshot(s, TableId::RelationOpinions, &opinions);
        let reads: Vec<SliceReadRow> = (0..countries).filter(|i| i % 4 != 3).map(|i| SliceReadRow { table: opinions_table, owner: 1000 + i, sample_hour: h as i32 }).collect();
        snapshot(s, TableId::SliceReads, &reads);
    });
    Campaign {
        facts: Facts::default(),
        recording: rec,
        stretches: vec![(0, 0, hours as i32 - 1)],
        span: Span::new(0, hours as i32 - 1).unwrap(),
        witnessed: BTreeMap::new(),
    }
}

#[test]
fn diplomacy_relations_stored_bytes_and_version_pin() {
    let campaign = synthetic_relations_campaign(12, 72);
    let registration = dataset::Registration::Chain(&native_diplomacy::relations::DATASET);
    let instance = native_diplomacy::relations::RELATIONS.instance(native_diplomacy::relations::RELATIONS.defaults());
    bake::testing::check_dataset(&campaign, registration, &instance, &[24, 48]).unwrap();
    bake::testing::assert_pin(&campaign, registration, &instance, &[24, 48], 1, "4340 bytes 3ccf7e64db51e973feefc40b32bce77b86e0215595c282dcb61e6d159bba40fc");
}

fn synthetic_autonomy_campaign(subjects: u32, hours: u32) -> Campaign {
    let overlords = 3u32;
    let total = overlords + subjects;
    let tags: Vec<String> = (0..total).map(|i| format!("V{:02}", i)).collect();
    let mut names = Names::default();
    names.insert("syn_tier_low", "Vassal Band");
    names.insert("syn_tier_high", "Chartered March");
    let rec = recording(hours, |s, h| {
        let tag_names: Vec<TagNameRow> = tags.iter().enumerate().map(|(i, t)| TagNameRow { number: i as u32 + 1, tag: t.as_bytes().to_vec() }).collect();
        let holders: Vec<_> = tags.iter().enumerate().map(|(i, t)| holder(t, i as u32 + 1, i as u32, 2000 + i as u32)).collect();
        let links: Vec<CountryLinkRow> = (0..total).map(|i| CountryLinkRow { id: 2000 + i, canonical_slot: i }).collect();
        snapshot(s, TableId::TagNames, &tag_names);
        snapshot(s, TableId::TagHolders, &holders);
        snapshot(s, TableId::CountryLinks, &links);
        let day = i64::from(h / 24);
        let subj_rows: Vec<SubjectRow> = (0..subjects)
            .map(|i| {
                let overlord = 2000 + (i % overlords);
                let subject = 2000 + overlords + i;
                let end_hour = if i == subjects - 1 { 48 } else { 0 };
                SubjectRow { overlord, subject, start_hour: 0, end_hour, cancel: 0, autonomy_ratio: 0, state: b"syn_tier_low".to_vec() }
            })
            .collect();
        snapshot(s, TableId::Subjects, &subj_rows);
        let auto_rows: Vec<AutonomyRow> = (0..subjects)
            .map(|i| {
                let subject = 2000 + overlords + i;
                let score = (100_000 + i64::from(i) * 50_000 + day * 10_000).min(1_000_000);
                let tier = if i == 0 && h >= 36 { b"syn_tier_high".to_vec() } else { b"syn_tier_low".to_vec() };
                AutonomyRow { subject, score, lower_score: 0, upper_score: 1_000_000, state: tier, ..AutonomyRow::default() }
            })
            .collect();
        snapshot(s, TableId::Autonomy, &auto_rows);
    });
    Campaign {
        facts: Facts { names: Arc::new(names), ..Facts::default() },
        recording: rec,
        stretches: vec![(0, 0, hours as i32 - 1)],
        span: Span::new(0, hours as i32 - 1).unwrap(),
        witnessed: BTreeMap::new(),
    }
}

#[test]
fn diplomacy_autonomy_levels_stored_bytes_and_version_pin() {
    let campaign = synthetic_autonomy_campaign(10, 72);
    let registration = dataset::Registration::Chain(&native_diplomacy::autonomy::DATASET);
    let instance = native_diplomacy::autonomy::AUTONOMY_LEVELS.instance(native_diplomacy::autonomy::AUTONOMY_LEVELS.defaults());
    bake::testing::check_dataset(&campaign, registration, &instance, &[24, 48]).unwrap();
    bake::testing::assert_pin(&campaign, registration, &instance, &[24, 48], 1, "2684 bytes d20d6d309dee4622390d2edd76d5527c4461ce15133956c318a8fe9879d69914");
}

fn synthetic_war_goals_campaign(countries: u32, hours: u32) -> Campaign {
    let tags: Vec<String> = (0..countries).map(|i| format!("W{i:02}")).collect();
    let mut names = Names::default();
    names.insert("syn_claim", "Claim Land");
    names.insert("syn_bind", "$ACTOR$ binds $TARGET$");
    let rec = recording(hours, |s, h| {
        let day = i64::from(h / 24);
        snapshot(s, TableId::TagNames, &tags.iter().zip(1..).map(|(t, n)| TagNameRow { number: n, tag: t.as_bytes().to_vec() }).collect::<Vec<_>>());
        snapshot(s, TableId::TagHolders, &tags.iter().zip(0..).map(|(t, i)| holder(t, i + 1, i, 3000 + i)).collect::<Vec<_>>());
        snapshot(s, TableId::LexicalTokens, &[LexicalTokenRow { token: 1, literal: b"syn_claim".to_vec() }, LexicalTokenRow { token: 2, literal: b"syn_bind".to_vec() }]);
        snapshot(s, TableId::States, &(0..countries).map(|i| StateRow { id: 10 + i, custom_name: format!("Varn {i}").into_bytes(), ..StateRow::default() }).collect::<Vec<_>>());
        let goals: Vec<CountryWargoalRow> = (0..countries)
            .map(|i| CountryWargoalRow { country: 3000 + i, ordinal: 0, handle: u64::from(i), actor: 3000 + i, recipient: 3000 + (i + 1) % countries, goal_type: 1 + i % 2, name_token: 0, expires: 43_830_000 + i32::try_from(i).unwrap() * 24 })
            .collect();
        snapshot(s, TableId::CountryWargoals, &goals);
        let mut targets: Vec<WargoalTargetRow> = (0..countries).map(|i| WargoalTargetRow { country: 3000 + i, kind: 0, goal: 0, ordinal: 0, value: u64::from(10 + (i + 1) % countries) }).collect();
        targets.extend((0..countries).filter(|i| i % 2 == 0).map(|i| WargoalTargetRow { country: 3000 + i, kind: 3, goal: 0, ordinal: 0, value: u64::from(i) }));
        targets.extend((0..countries).filter(|i| i % 3 == 0).map(|i| WargoalTargetRow { country: 3000 + i, kind: 4, goal: 0, ordinal: 0, value: u64::from(10 + (i + 2) % countries) }));
        snapshot(s, TableId::WargoalTargets, &targets);
        let justifications: Vec<WargoalJustificationRow> = (0..countries)
            .filter(|i| i % 3 == 0)
            .map(|i| WargoalJustificationRow {
                country: 3000 + i,
                ordinal: 0,
                actor: 3000 + i,
                recipient: 3000 + (i + 2) % countries,
                goal_type: 1,
                total_cost_raw: 5_000_000,
                daily_cost_raw: 100_000,
                progress_raw: (day * 100_000).min(5_000_000),
                start: 0,
                end: if i == 0 { WargoalJustificationRow::INVALID_HOUR } else { 1_200 },
                pay_upfront: 0,
                threat_raw: 0,
            })
            .collect();
        snapshot(s, TableId::WargoalJustifications, &justifications);
        snapshot(s, TableId::Countries, &(0..countries).map(|i| CountryRow { id: 3000 + i, canonical_slot: i, tag: tags[i as usize].as_bytes().to_vec(), political_power_raw: Some(day * 40_000 + i64::from(i) * 10_000), ..CountryRow::default() }).collect::<Vec<_>>());
        let wars: Vec<WarOwnedRelationRow> = (0..countries).filter(|i| i % 5 == 0).map(|i| WarOwnedRelationRow { owner: 3000 + i, ordinal: 0, first_country: 3000 + i, second_country: 3000 + (i + 1) % countries, retired: u8::from(h >= 48), ..WarOwnedRelationRow::default() }).collect();
        snapshot(s, TableId::WarOwnedRelations, &wars);
    });
    Campaign {
        facts: Facts { names: Arc::new(names), ..Facts::default() },
        recording: rec,
        stretches: vec![(0, 0, hours as i32 - 1)],
        span: Span::new(0, hours as i32 - 1).unwrap(),
        witnessed: BTreeMap::new(),
    }
}

#[test]
fn diplomacy_war_goals_stored_bytes_and_version_pin() {
    let campaign = synthetic_war_goals_campaign(12, 72);
    let registration = dataset::Registration::Chain(&native_diplomacy::war_goals::DATASET);
    let instance = native_diplomacy::war_goals::WAR_GOALS.instance(native_diplomacy::war_goals::WAR_GOALS.defaults());
    bake::testing::check_dataset(&campaign, registration, &instance, &[24, 48]).unwrap();
    bake::testing::assert_pin(&campaign, registration, &instance, &[24, 48], 2, "10329 bytes 0c118887bf4ae73eaabaf632ff61653a45b461882f26f5c9c807d284d9b23f3a");
}

fn synthetic_volunteers_campaign(countries: u32, hours: u32) -> Campaign {
    let rec = recording(hours, |s, h| {
        let day = i64::from(h / 24);
        let mut rows = Vec::new();
        for sender in 0..countries {
            let host = (sender + 1) % countries;
            if sender % 2 == 0 {
                rows.push(MilitaryAidRow { sender, host, channel: MilitaryAidRow::VOLUNTEERS, divisions: Recorded::Value(2 + day) });
            }
            if sender % 3 == 0 {
                rows.push(MilitaryAidRow { sender, host, channel: MilitaryAidRow::EXPEDITIONARIES, divisions: Recorded::Value(1 + i64::from(sender % 4)) });
            }
            if sender == countries - 1 && h >= 36 {
                rows.push(MilitaryAidRow { sender, host: TagHolderRow::NONE, channel: MilitaryAidRow::VOLUNTEERS, divisions: Recorded::NotRecorded });
            }
        }
        snapshot(s, TableId::MilitaryAid, &rows);
    });
    Campaign {
        facts: Facts::default(),
        recording: rec,
        stretches: vec![(0, 0, hours as i32 - 1)],
        span: Span::new(0, hours as i32 - 1).unwrap(),
        witnessed: BTreeMap::new(),
    }
}

#[test]
fn diplomacy_volunteers_stored_bytes_and_version_pin() {
    let campaign = synthetic_volunteers_campaign(12, 72);
    let registration = dataset::Registration::Chain(&native_diplomacy::volunteers::DATASET);
    let instance = native_diplomacy::volunteers::VOLUNTEERS.instance(native_diplomacy::volunteers::VOLUNTEERS.defaults());
    bake::testing::check_dataset(&campaign, registration, &instance, &[24, 48]).unwrap();
    bake::testing::assert_pin(&campaign, registration, &instance, &[24, 48], 1, "1676 bytes 8ba10a136055f33fe2eef4d89dbb686fba11397b682d2c209699f129653d929c");
}

fn synthetic_pacts_campaign(countries: u32, hours: u32) -> Campaign {
    use game_model::diplomacy::{EMBARGO, GUARANTEE, MILITARY_ACCESS, NON_AGGRESSION_PACT};
    let tags: Vec<String> = (0..countries).map(|i| format!("P{i:02}")).collect();
    let mut names = Names::default();
    names.insert("DIPLOMACY_NONAGGRESSIONPACT", "Non-Aggression Pact");
    names.insert("DIPLOMACY_GUARANTEE_TITLE", "Guarantee");
    names.insert("DIPLOMACY_MILACC", "Military Access");
    names.insert("DIPLOMACY_EMBARGO_TITLE", "Trade Embargo");
    let rec = recording(hours, |s, h| {
        snapshot(s, TableId::TagNames, &tags.iter().zip(1..).map(|(t, n)| TagNameRow { number: n, tag: t.as_bytes().to_vec() }).collect::<Vec<_>>());
        snapshot(s, TableId::TagHolders, &tags.iter().zip(0..).map(|(t, i)| holder(t, i + 1, i, 4000 + i)).collect::<Vec<_>>());
        snapshot(s, TableId::CountryLinks, &(0..countries).map(|i| CountryLinkRow { id: 4000 + i, canonical_slot: i }).collect::<Vec<_>>());
        let mut rows = Vec::new();
        for a in 0..countries {
            let b = (a + 1) % countries;
            if a % 2 == 0 {
                rows.push(RelationTupleRow { owner_country: 4000 + a, target_country: 4000 + b, type_id: NON_AGGRESSION_PACT, ordinal: 0, first_country: 4000 + a, second_country: 4000 + b, start_hour: 0, end_hour: 0, cancel: 0, retired: 0 });
            }
            if a % 3 == 0 && h >= 12 {
                rows.push(RelationTupleRow { owner_country: 4000 + a, target_country: 4000 + b, type_id: GUARANTEE, ordinal: 0, first_country: 4000 + a, second_country: 4000 + b, start_hour: 12, end_hour: 600, cancel: 0, retired: 0 });
            }
            if a % 4 == 0 && (h / 24) % 2 == 1 {
                rows.push(RelationTupleRow { owner_country: 4000 + a, target_country: 4000 + b, type_id: MILITARY_ACCESS, ordinal: 0, first_country: 4000 + a, second_country: 4000 + b, start_hour: ((h / 24) * 24) as i32, end_hour: 0, cancel: 0, retired: 0 });
            }
            if a % 5 == 0 && h >= 36 {
                rows.push(RelationTupleRow { owner_country: 4000 + a, target_country: 4000 + b, type_id: EMBARGO, ordinal: 0, first_country: 4000 + a, second_country: 4000 + b, start_hour: 36, end_hour: 0, cancel: 0, retired: 0 });
            }
        }
        snapshot(s, TableId::RelationTuples, &rows);
    });
    Campaign {
        facts: Facts { names: Arc::new(names), ..Facts::default() },
        recording: rec,
        stretches: vec![(0, 0, hours as i32 - 1)],
        span: Span::new(0, hours as i32 - 1).unwrap(),
        witnessed: BTreeMap::new(),
    }
}

#[test]
fn diplomacy_pacts_stored_bytes_and_version_pin() {
    let campaign = synthetic_pacts_campaign(12, 72);
    let registration = dataset::Registration::Stream(&native_diplomacy::pacts::DATASET);
    let instance = native_diplomacy::pacts::PACTS.instance(native_diplomacy::pacts::PACTS.defaults());
    bake::testing::check_dataset(&campaign, registration, &instance, &[24, 48]).unwrap();
    bake::testing::assert_pin(&campaign, registration, &instance, &[24, 48], 2, "1107 bytes c1099790dc8ac6f19a51c16be4f9d9d79f41646bd4b1bb6b3c88a1ac2cac4bfa");
}

#[test]
fn diplomacy_pact_kinds_stored_bytes_and_version_pin() {
    let campaign = synthetic_pacts_campaign(12, 72);
    let registration = dataset::Registration::Chain(&native_diplomacy::pacts::KINDS_DATASET);
    let instance = native_diplomacy::pacts::PACT_KINDS.instance(native_diplomacy::pacts::PACT_KINDS.defaults());
    bake::testing::check_dataset(&campaign, registration, &instance, &[24, 48]).unwrap();
    bake::testing::assert_pin(&campaign, registration, &instance, &[24, 48], 1, "2040 bytes 861a3190c867882f2f95eee888bb476b97437607ddc702daa6665f2b95b95450");
}

fn synthetic_civil_wars_campaign(countries: u32, hours: u32) -> Campaign {
    let tags: Vec<String> = (0..countries).map(|i| format!("C{i:02}")).collect();
    let rec = recording(hours, |s, h| {
        snapshot(s, TableId::TagNames, &tags.iter().zip(1..).map(|(t, n)| TagNameRow { number: n, tag: t.as_bytes().to_vec() }).collect::<Vec<_>>());
        snapshot(s, TableId::TagHolders, &tags.iter().zip(0..).map(|(t, i)| holder(t, i + 1, i, 5000 + i)).collect::<Vec<_>>());
        let mut wars = Vec::new();
        let mut states = Vec::new();
        for a in 0..countries {
            let owned = if a % 6 == 0 && (h / 24) % 2 == 1 { 0 } else { 2 };
            states.push(CountryCounterInputRow { country: 5000 + a, owned_state_count: owned, ..CountryCounterInputRow::default() });
            if a % 4 == 0 && a + 1 < countries {
                let b = a + 1;
                if h >= 12 {
                    wars.push(CountryCivilWarRow { country: 5000 + a, ordinal: 0, target: 5000 + b });
                    wars.push(CountryCivilWarRow { country: 5000 + b, ordinal: 0, target: 5000 + a });
                }
                if a + 2 < countries && (24..60).contains(&h) {
                    wars.push(CountryCivilWarRow { country: 5000 + b, ordinal: 1, target: 5000 + a + 2 });
                }
            }
        }
        snapshot(s, TableId::CountryCivilWars, &wars);
        snapshot(s, TableId::CountryCounterInputs, &states);
    });
    Campaign {
        facts: Facts::default(),
        recording: rec,
        stretches: vec![(0, 0, hours as i32 - 1)],
        span: Span::new(0, hours as i32 - 1).unwrap(),
        witnessed: BTreeMap::new(),
    }
}

#[test]
fn diplomacy_civil_wars_stored_bytes_and_version_pin() {
    let campaign = synthetic_civil_wars_campaign(12, 72);
    let registration = dataset::Registration::Stream(&native_diplomacy::civil_wars::DATASET);
    let instance = native_diplomacy::civil_wars::CIVIL_WARS.instance(native_diplomacy::civil_wars::CIVIL_WARS.defaults());
    bake::testing::check_dataset(&campaign, registration, &instance, &[24, 48]).unwrap();
    bake::testing::assert_pin(&campaign, registration, &instance, &[24, 48], 1, "633 bytes b9434ff0f325472af38d71c5bed9c6868b78231655812886528487c0bbaac3f6");
}

#[test]
fn diplomacy_autonomy_series_stored_bytes_and_version_pin() {
    let campaign = synthetic_autonomy_campaign(10, 72);
    let registration = dataset::Registration::Stream(&native_diplomacy::autonomy_series::DATASET);
    let instance = native_diplomacy::autonomy_series::AUTONOMY.instance(native_diplomacy::autonomy_series::AUTONOMY.defaults());
    bake::testing::check_dataset(&campaign, registration, &instance, &[24, 48]).unwrap();
    bake::testing::assert_pin(&campaign, registration, &instance, &[24, 48], 1, "1660 bytes 299c5b1567658add1fd40df44f824ab9311cd3ff1e62167fd5be5516d6de5292");
}

fn synthetic_peace_campaign(countries: u32, hours: u32) -> Campaign {
    use replay_data::rows::{PeaceSettlementRow, SettledPeaceAction, SettledPeaceSubject, SettledPeaceTransfer};
    let tags: Vec<String> = (0..countries).map(|i| format!("P{i:02}")).collect();
    let rec = recording(hours, |s, h| {
        snapshot(s, TableId::TagNames, &tags.iter().zip(1..).map(|(t, n)| TagNameRow { number: n, tag: t.as_bytes().to_vec() }).collect::<Vec<_>>());
        snapshot(s, TableId::TagHolders, &tags.iter().zip(0..).map(|(t, i)| holder(t, i + 1, i, 5000 + i)).collect::<Vec<_>>());
        snapshot(s, TableId::States, &(0..countries).map(|i| StateRow { id: 30 + i, custom_name: format!("Fen {i}").into_bytes(), ..StateRow::default() }).collect::<Vec<_>>());
        let rows: Vec<PeaceSettlementRow> = if h % 6 == 3 {
            let n = h / 6;
            let (winner, loser) = (5000 + n % countries, 5000 + (n + 1) % countries);
            vec![PeaceSettlementRow {
                sequence: u64::from(n),
                conference: Some(u64::from(900 + n)),
                hour: Some(i32::try_from(h).unwrap()),
                winners: vec![winner],
                losers: vec![loser],
                transfers: (0..n % 3).map(|k| SettledPeaceTransfer { state: i32::try_from(30 + (n + k) % countries).unwrap(), taker: winner, automatic: k == 1 }).collect(),
                actions: vec![SettledPeaceAction { form: 0, state: Some(i32::try_from(30 + n % countries).unwrap()), giver: loser, taker: winner, ..SettledPeaceAction::default() }],
                subjects: if n % 4 == 0 { vec![SettledPeaceSubject { overlord: winner, subject: loser }] } else { Vec::new() },
                ..PeaceSettlementRow::default()
            }]
        } else {
            Vec::new()
        };
        snapshot(s, TableId::PeaceSettlements, &rows);
    });
    Campaign {
        facts: Facts::default(),
        recording: rec,
        stretches: vec![(0, 0, hours as i32 - 1)],
        span: Span::new(0, hours as i32 - 1).unwrap(),
        witnessed: BTreeMap::new(),
    }
}

#[test]
fn diplomacy_peace_log_stored_bytes_and_version_pin() {
    let campaign = synthetic_peace_campaign(12, 72);
    let registration = dataset::Registration::Stream(&native_diplomacy::peace_log::DATASET);
    let instance = native_diplomacy::peace_log::PEACE_LOG.instance(native_diplomacy::peace_log::PEACE_LOG.defaults());
    bake::testing::check_dataset(&campaign, registration, &instance, &[24, 48]).unwrap();
    bake::testing::assert_pin(&campaign, registration, &instance, &[24, 48], 1, "7260 bytes 125183a5d81bd7467d0465487b636a88126561e80fcac32ffda76a761fd49dd4");
}
