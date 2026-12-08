use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::definitions::{Decision, DefinitionSource, Definitions, Focus, Goal, Hasher, Idea, LeaderTrait, Operation, TokenOf};
use dataset::fold::Facts;
use dataset::stream::Decoder;
use dataset::stream_out::HistoryOut;
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Names, Registration};
use game_model::leader_career::{
    COMMAND_ARMY, COMMAND_ARMY_GROUP, COMMAND_NAVY, GAIN_FIRST_OBSERVED, GAIN_GAINED, GAIN_HELD_BEFORE, KIND_ARMY, KIND_NAVY,
    LAND_SKILL_ICONS, NAVY_SKILL_ICONS, TRAIT_LIST_FACTOR, TRAIT_LIST_TRAINING,
};
use native_land::detail::leaders::{
    self, DETAIL, INVALID_REFERENCE, NOT_SERVING, PORTRAIT_NOT_RECORDED, ServiceStartRead, TraitDateRead, TrainingRead, TraitsRead, build_dossier,
};
use native_land::generals::{self, LAND};
use native_land::leader_career::{self, LEADER_CAREER};
use native_land::leader_choices::{self, LEADER_CHOICES};
use native_land::leader_commands::{self, LEADER_COMMAND_NAMES, LEADER_COMMANDS};
use native_land::leaders as leaders_ds;
use replay_data::rows::{
    CharacterPortrait, CharacterPortraitRow, CharacterRow, LeaderBattleTotalRow, LeaderCommandRow, LeaderCommandSpanRow, LeaderTraitDateRow,
    LeaderTraitGainRow, LexicalTokenRow, PORTRAIT_LARGE, Recorded, TableId, TagNameRow, UnitLeaderRow, UnitLeaderTraitExperienceRow,
    UnitLeaderTraitRow,
};
use timeline::Span;
use views::{Base, Beside, Gain, Program, Slice, Window};
use widget_data::model::RowKey;
use widget_data::{TextValue, Value};

const REFERENCE: u32 = 7;
const COUNTRY: u32 = 3000;

fn handle(id: u32) -> u64 {
    (u64::from(id) << 32) | u64::from(REFERENCE)
}

fn tag(slot: u32) -> String {
    format!("K{slot:02}")
}

struct DossierDefs;

impl DefinitionSource for DossierDefs {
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

    fn operation(&self, _: &str) -> Result<Option<Operation>, String> {
        Ok(None)
    }

    fn leader_skill_cost(&self, skill: i32, category: i32) -> Result<Option<i32>, String> {
        let ceiling = if category == 2 { 7 } else { 9 };
        if skill < 0 {
            return Ok(None);
        }
        Ok((skill < ceiling).then_some((skill + 1) * 100))
    }

    fn gui_icon_sprite(&self, window: &str, icon: &str) -> Result<Option<String>, String> {
        for (i, &(w, n)) in LAND_SKILL_ICONS.iter().enumerate() {
            if w == window && n == icon {
                return Ok(Some(format!("GFX_zz_land_skill_{i}")));
            }
        }
        for (i, &(w, n)) in NAVY_SKILL_ICONS.iter().enumerate() {
            if w == window && n == icon {
                return Ok(Some(format!("GFX_zz_navy_skill_{i}")));
            }
        }
        Ok(None)
    }

    fn leader_trait_required(&self, token: &str) -> Result<Option<i32>, String> {
        Ok(match token {
            "ztrait_beta" => Some(500),
            "ztrait_gamma" => Some(700),
            _ => None,
        })
    }

    fn leader_trait_name_key(&self, token: &str, tag: &str) -> Result<Option<String>, String> {
        if token == "ztrait_alpha" && tag == "K00" {
            return Ok(Some("K00_ztrait_alpha".to_owned()));
        }
        Ok(None)
    }

    fn digest(&self, hash: &mut Hasher) {
        hash.update(b"d10b-dossier-defs/v1");
    }
}

fn names() -> Names {
    let mut names = Names::default();
    for (key, text) in [
        ("KZ_char_one", "Varo Quill"),
        ("KZ_char_two", "Tarn Vale"),
        ("KZ_char_three", "Ossa Brine"),
        ("fm_leader", "Marshal of Tests"),
        ("cc_leader", "Commander of Tests"),
        ("navy_leader", "Captain of Tests"),
        ("ztrait_alpha", "Alpha Knack"),
        ("K00_ztrait_alpha", "Korr Alpha Knack"),
        ("ztrait_beta", "Beta Grasp"),
        ("ztrait_gamma", "Gamma Craft"),
    ] {
        names.insert(key, text);
    }
    names
}

fn make_leader(id: u32, owner: u32, kind: u8, category: i32, character: u32, skill: i32, exp: i64) -> UnitLeaderRow {
    UnitLeaderRow {
        id,
        reference_type: REFERENCE,
        owner,
        kind,
        category,
        character_id: character,
        skill_valid: 1,
        skill_level: skill,
        components: [4, 3, 2, 1],
        experience: exp,
        visible_state: Recorded::Value(Some(UnitLeaderRow::NO_ROLE)),
        ..Default::default()
    }
}

fn dossier_campaign(hours: u32) -> Campaign {
    let recording = recording(hours.div_ceil(720), |s, h| {
        let hi = i32::try_from(h).unwrap();
        let holders: Vec<_> = (0..2).map(|slot| holder(&tag(slot), slot, slot, COUNTRY + slot)).collect();
        snapshot(s, TableId::TagHolders, &holders);
        let tnames: Vec<TagNameRow> = (0..2).map(|number| TagNameRow { number, tag: tag(number).into_bytes() }).collect();
        snapshot(s, TableId::TagNames, &tnames);

        let mut one = make_leader(1, COUNTRY, KIND_ARMY, 0, 10, if h >= 30 { 5 } else { 4 }, i64::from(h) * 1_000_000);
        one.components = [5, 4, 3, 2];
        let mut two = make_leader(2, COUNTRY, KIND_ARMY, 1, 11, 3, 5_000_000);
        two.components = [2, 2, 2, 2];
        let mut three = make_leader(3, COUNTRY, KIND_NAVY, 2, 12, 7, 25_000_000);
        three.components = [6, 5, 4, 3];

        let mut rows = vec![one, three];
        if (10..35).contains(&h) {
            rows.push(two);
        }
        snapshot(s, TableId::UnitLeaders, &rows);

        let characters = [(10, "KZ_char_one"), (11, "KZ_char_two"), (12, "KZ_char_three")]
            .map(|(id, tok)| CharacterRow { id, token: tok.as_bytes().to_vec(), ..Default::default() });
        snapshot(s, TableId::Characters, &characters);

        let portraits = [
            CharacterPortraitRow {
                character: 10,
                portraits: vec![CharacterPortrait { category: 1, size: PORTRAIT_LARGE, is_set: 1, kind: 1, identity: b"gfx/leaders/K00/zz_varo.dds".to_vec() }],
            },
            CharacterPortraitRow {
                character: 12,
                portraits: vec![CharacterPortrait { category: 2, size: PORTRAIT_LARGE, is_set: 1, kind: 0, identity: b"GFX_zz_ossa".to_vec() }],
            },
        ];
        snapshot(s, TableId::CharacterPortraits, &portraits);

        let mut traits = vec![UnitLeaderTraitRow { leader_reference: handle(1), ordinal: 0, token: b"ztrait_alpha".to_vec(), ..Default::default() }];
        if h >= 25 {
            traits.push(UnitLeaderTraitRow { leader_reference: handle(1), ordinal: 1, token: b"ztrait_gamma".to_vec(), ..Default::default() });
        }
        snapshot(s, TableId::UnitLeaderTraits, &traits);

        let mut dates = vec![LeaderTraitDateRow {
            leader: handle(1),
            token: 101,
            first_hour: 0,
            first_class: GAIN_HELD_BEFORE,
            gained_hour: None,
            spelling: b"ztrait_alpha".to_vec(),
        }];
        if h >= 25 {
            dates.push(LeaderTraitDateRow {
                leader: handle(1),
                token: 103,
                first_hour: 25,
                first_class: GAIN_GAINED,
                gained_hour: Some(25),
                spelling: b"ztrait_gamma".to_vec(),
            });
        }
        snapshot(s, TableId::LeaderTraitDates, &dates);

        let lex = [
            LexicalTokenRow { token: 101, literal: b"ztrait_alpha".to_vec() },
            LexicalTokenRow { token: 102, literal: b"ztrait_beta".to_vec() },
            LexicalTokenRow { token: 103, literal: b"ztrait_gamma".to_vec() },
        ];
        snapshot(s, TableId::LexicalTokens, &lex);

        let training = [
            UnitLeaderTraitExperienceRow { leader_reference: handle(1), list: TRAIT_LIST_TRAINING, ordinal: 0, token_id: 102, definition_ordinal: 0, experience: 15_000_000 },
            UnitLeaderTraitExperienceRow { leader_reference: handle(1), list: TRAIT_LIST_FACTOR, ordinal: 0, token_id: 103, definition_ordinal: 1, experience: 20_000 },
        ];
        snapshot(s, TableId::UnitLeaderTraitExperience, &training);

        let battles = [
            LeaderBattleTotalRow { leader: handle(1), fought: 10, won: 7, lost: 2 },
            LeaderBattleTotalRow { leader: handle(2), fought: 4, won: 1, lost: 1 },
            LeaderBattleTotalRow { leader: handle(3), fought: 0, won: 0, lost: 0 },
        ];
        snapshot(s, TableId::LeaderBattleTotals, &battles);

        let mut cmd_spans = Vec::new();
        if h < 28 {
            cmd_spans.push(LeaderCommandSpanRow {
                source: LeaderCommandRow::ORDERS_GROUP,
                formation: 500,
                leader: handle(1),
                first_hour: 0,
                kind: COMMAND_ARMY,
                name: Recorded::Value(Some(b"First Zed Army".to_vec())),
            });
        } else {
            cmd_spans.push(LeaderCommandSpanRow {
                source: LeaderCommandRow::ORDERS_GROUP,
                formation: 501,
                leader: handle(1),
                first_hour: 28,
                kind: COMMAND_ARMY_GROUP,
                name: Recorded::Value(None),
            });
        }
        if (12..30).contains(&h) {
            cmd_spans.push(LeaderCommandSpanRow {
                source: LeaderCommandRow::ORDERS_GROUP,
                formation: 502,
                leader: handle(2),
                first_hour: 12,
                kind: COMMAND_ARMY,
                name: Recorded::Value(Some(b"Second Zed Army".to_vec())),
            });
        }
        cmd_spans.push(LeaderCommandSpanRow {
            source: LeaderCommandRow::FLEET,
            formation: 800,
            leader: handle(3),
            first_hour: 0,
            kind: COMMAND_NAVY,
            name: Recorded::Value(Some(b"Northern Zed Fleet".to_vec())),
        });
        snapshot(s, TableId::LeaderCommandSpans, &cmd_spans);

        let mut gains = Vec::new();
        if h == 0 {
            gains.push(LeaderTraitGainRow { leader: handle(1), hour: hi, token: 101, class: GAIN_HELD_BEFORE, spelling: b"ztrait_alpha".to_vec() });
        } else if h == 15 {
            gains.push(LeaderTraitGainRow { leader: handle(1), hour: hi, token: 101, class: GAIN_FIRST_OBSERVED, spelling: b"ztrait_alpha".to_vec() });
        } else if h == 25 {
            gains.push(LeaderTraitGainRow { leader: handle(1), hour: hi, token: 103, class: GAIN_GAINED, spelling: b"ztrait_gamma".to_vec() });
        }
        snapshot(s, TableId::LeaderTraitGains, &gains);
    });
    let last = i32::try_from(hours).unwrap() - 1;
    let facts = Facts { names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(DossierDefs))), ..Facts::default() };
    Campaign { facts, recording, stretches: vec![(0, 0, 44), (0, 50, last)], span: Span::new(0, last).unwrap(), witnessed: BTreeMap::new() }
}

fn history_window(camp: &Campaign, registration: Registration, instance: &dataset::Instance) -> Arc<Window> {
    let baked = dataset_fixtures::history(camp, registration, instance);
    let mut out = HistoryOut::new();
    let mut decoder = Decoder::default();
    let mut prev_keys = std::collections::BTreeSet::<u64>::new();
    let first = camp.span.first();
    let last = camp.span.last();
    let gains: Vec<(i32, Gain)> = (first..=last)
        .map(|h| {
            out.begin(h);
            let at = baked.at(h);
            if let Some(dark) = &at.dark {
                prev_keys.clear();
                out.dark(dark.clone());
            } else {
                let _ = out.lit();
                let mut cur = std::collections::BTreeSet::new();
                for run in &at.open {
                    cur.insert(run.key);
                }
                for gone in prev_keys.difference(&cur) {
                    out.absent(*gone);
                }
                for run in &at.open {
                    out.present(run.key, run.lane, run.id, !run.held_before && run.start == h);
                }
                prev_keys = cur;
            }
            let mut bytes = Vec::new();
            if h == first {
                out.take(&mut Vec::new());
                out.seed(&mut bytes);
            } else {
                out.take(&mut bytes);
            }
            (h, Gain::History { hour: h, records: decoder.hour(h, &bytes).unwrap() })
        })
        .collect();
    Window::new(Base::History { from: first }, first, last, gains)
}

#[test]
fn generals_and_admirals_rows_emit_commander_dossier_detail_and_carry_no_hour() {
    let camp = dossier_campaign(40);
    let reg = Registration::Chain(&leaders_ds::DATASET);
    let army_inst = leaders_ds::LEADERS.instance(leaders_ds::LEADERS.params([("force", "army")]).unwrap());
    let navy_inst = leaders_ds::LEADERS.instance(leaders_ds::LEADERS.params([("force", "navy")]).unwrap());

    let army_states = dataset_fixtures::states(&camp, reg, &army_inst);
    let navy_states = dataset_fixtures::states(&camp, reg, &navy_inst);

    let Program::Stamped(views::Stamped::Table(army_prog)) = LAND.program else { panic!("generals is a table") };
    let Program::Stamped(views::Stamped::Table(navy_prog)) = LAND.program else { panic!("admirals is a table") };
    let admirals = LAND.options([("leaders".to_owned(), views::OptionValue::Choice("navy".into()))]).unwrap();

    let army = army_prog(&LAND.options(Vec::new()).unwrap(), &army_states[&20], &army_states[&20].population, &Beside::NONE, 20).unwrap();
    let one = handle(1).to_string();
    let one_row = army.rows().position(&RowKey::from(one.as_str())).unwrap();
    let one_info = army.rows().info(one_row);
    assert_eq!(one_info.hour, None, "a commander row is the table's hour, so a stamped table keeps it");
    let one_detail = one_info.detail.as_ref().expect("general row opens commander dossier");
    assert_eq!(&*one_detail.detail, generals::DETAIL);
    assert_eq!(&*one_detail.detail, DETAIL);
    assert_eq!(&*one_detail.subject, one.as_str());

    let navy = navy_prog(&admirals, &navy_states[&20], &navy_states[&20].population, &Beside::NONE, 20).unwrap();
    let three = handle(3).to_string();
    let three_row = navy.rows().position(&RowKey::from(three.as_str())).unwrap();
    let three_info = navy.rows().info(three_row);
    assert_eq!(three_info.hour, None);
    let three_detail = three_info.detail.as_ref().expect("admiral row opens commander dossier");
    assert_eq!(&*three_detail.detail, DETAIL);
    assert_eq!(&*three_detail.subject, three.as_str());
}

#[test]
fn commander_dossier_builds_general_and_admiral_facts_with_assignments_and_switch_choices() {
    let camp = dossier_campaign(60);
    let career_states = dataset_fixtures::states(&camp, Registration::Chain(&leader_career::DATASET), &LEADER_CAREER.instance(LEADER_CAREER.defaults()));
    let choice_states = dataset_fixtures::states(&camp, Registration::Chain(&leader_choices::DATASET), &LEADER_CHOICES.instance(LEADER_CHOICES.defaults()));
    let names_states = dataset_fixtures::states(&camp, Registration::Chain(&leader_commands::NAMES_DATASET), &LEADER_COMMAND_NAMES.instance(LEADER_COMMAND_NAMES.defaults()));
    let win = history_window(&camp, Registration::Stream(&leader_commands::DATASET), &LEADER_COMMANDS.instance(LEADER_COMMANDS.defaults()));
    let slice30 = Slice { window: Arc::clone(&win), through: 30 };

    let one = handle(1).to_string();
    let three = handle(3).to_string();

    let general = build_dossier(&one, 30, Ok(&career_states[&30]), Some(Ok(&choice_states[&30])), Some(Ok(&slice30)), Some(Ok(&names_states[&30]))).unwrap();
    assert!(general.serving);
    assert_eq!(general.status, None);
    assert_eq!(general.name.text().map(|t| t.as_str()), Some("Varo Quill"));
    assert_eq!(general.rank.text().map(|t| t.as_str()), Some("Marshal of Tests"));
    assert_eq!(general.country.text().map(|t| t.as_str()), Some("K00"));
    assert_eq!(general.portrait.as_ref().map(|a| &*a.handle), Some("portrait/1/1/gfx/leaders/K00/zz_varo.dds"));
    assert!(general.portrait_missing.is_none());
    assert_eq!(general.components.iter().map(|c| c.label).collect::<Vec<_>>(), ["Attack", "Defense", "Planning", "Logistics"]);
    assert_eq!(general.service_start, ServiceStartRead::Before(0));
    assert_eq!(general.combat.unresolved, Some(1));
    assert!((general.combat.win_share.unwrap() - (7.0 / 9.0)).abs() < 1e-6);
    assert_eq!(general.experience.whole, Some(300));
    assert_eq!(general.experience.required_whole, Some(600));
    assert!(!general.experience.at_max);
    assert!((general.experience.progress.unwrap() - 0.5).abs() < 1e-6);

    assert!(general.assignments.current_missing.is_none());
    assert_eq!(general.assignments.current.len(), 1);
    assert_eq!(general.assignments.current[0].kind_label, "Army group");
    assert!(matches!(general.assignments.current[0].name, TextValue::Partial { .. }), "unnamed formation keeps partial fallback with missing reason");
    assert_eq!(general.assignments.past.len(), 1);
    assert_eq!(general.assignments.past[0].name.text().map(|t| t.as_str()), Some("First Zed Army"));
    assert_eq!(general.assignments.past[0].end, Some(27));

    let TraitsRead::Available(traits) = &general.traits else { panic!("traits should be available") };
    assert_eq!(traits.len(), 2);
    assert_eq!(traits[0].name.text().map(|t| t.as_str()), Some("Korr Alpha Knack"));
    assert_eq!(traits[0].date, TraitDateRead::HeldBefore(0));
    assert!(!traits[0].date.short_label().contains("before"), "a trait held at the recording's first hour shows its earliest date plain: {}", traits[0].date.short_label());
    assert_eq!(traits[0].date.detail_label(), format!("Held since {}", widget_data::date::format_day(0)), "held at the recording's first hour: no \"before\"");
    assert_eq!(traits[1].name.text().map(|t| t.as_str()), Some("Gamma Craft"));
    assert_eq!(traits[1].date, TraitDateRead::Gained(25));

    let TrainingRead::Available(training) = &general.training else { panic!("training should be available") };
    assert_eq!(training.len(), 1, "factor row is excluded from traits in training");
    assert_eq!(training[0].name.text().map(|t| t.as_str()), Some("Beta Grasp"));
    assert_eq!(training[0].experience.whole, Some(150));
    assert_eq!(training[0].experience.required_whole, Some(500));

    assert!(general.adjacent(1).is_some(), "dossier carries choices to switch commanders");

    let adm = build_dossier(&three, 30, Ok(&career_states[&30]), Some(Ok(&choice_states[&30])), Some(Ok(&slice30)), Some(Ok(&names_states[&30]))).unwrap();
    assert!(adm.serving);
    assert_eq!(adm.name.text().map(|t| t.as_str()), Some("Ossa Brine"));
    assert_eq!(adm.rank.text().map(|t| t.as_str()), Some("Captain of Tests"));
    assert_eq!(adm.components.iter().map(|c| c.label).collect::<Vec<_>>(), ["Attack", "Defense", "Maneuvering", "Coordination"]);
    assert!(adm.experience.at_max);
    assert!(matches!(adm.experience.required_raw, Value::NotApplicable(_)));
    assert_eq!(adm.assignments.current.len(), 1);
    assert_eq!(adm.assignments.current[0].kind_label, "Fleet");
    assert_eq!(adm.assignments.current[0].name.text().map(|t| t.as_str()), Some("Northern Zed Fleet"));
    assert!(!adm.assignments.current[0].after_gap, "a command held at the recording's first hour is plain");

    let slice55 = Slice { window: Arc::clone(&win), through: 55 };
    let resumed = build_dossier(&three, 55, Ok(&career_states[&55]), Some(Ok(&choice_states[&55])), Some(Ok(&slice55)), Some(Ok(&names_states[&55]))).unwrap();
    assert_eq!(resumed.assignments.current.len(), 1);
    assert_eq!(resumed.assignments.current[0].start, 50);
    assert!(resumed.assignments.current[0].after_gap, "a command first held after the gap inside the recording keeps saying so");
}

#[test]
fn commander_dossier_reports_missing_reasons_dark_assignments_and_not_serving_commander() {
    let camp = dossier_campaign(60);
    let career_states = dataset_fixtures::states(&camp, Registration::Chain(&leader_career::DATASET), &LEADER_CAREER.instance(LEADER_CAREER.defaults()));
    let choice_states = dataset_fixtures::states(&camp, Registration::Chain(&leader_choices::DATASET), &LEADER_CHOICES.instance(LEADER_CHOICES.defaults()));
    let names_states = dataset_fixtures::states(&camp, Registration::Chain(&leader_commands::NAMES_DATASET), &LEADER_COMMAND_NAMES.instance(LEADER_COMMAND_NAMES.defaults()));
    let win = history_window(&camp, Registration::Stream(&leader_commands::DATASET), &LEADER_COMMANDS.instance(LEADER_COMMANDS.defaults()));

    let two = handle(2).to_string();
    let slice20 = Slice { window: Arc::clone(&win), through: 20 };
    let two_serving = build_dossier(&two, 20, Ok(&career_states[&20]), Some(Ok(&choice_states[&20])), Some(Ok(&slice20)), Some(Ok(&names_states[&20]))).unwrap();
    assert!(two_serving.serving);
    assert!(two_serving.portrait.is_none());
    assert_eq!(two_serving.portrait_missing.as_ref().map(|r| r.as_str()), Some(PORTRAIT_NOT_RECORDED));
    assert_eq!(two_serving.service_start, ServiceStartRead::Since(10));

    let slice40 = Slice { window: Arc::clone(&win), through: 40 };
    let retired = build_dossier(&two, 40, Ok(&career_states[&40]), Some(Ok(&choice_states[&40])), Some(Ok(&slice40)), Some(Ok(&names_states[&40]))).unwrap();
    assert!(!retired.serving);
    assert_eq!(retired.status.as_deref(), Some(NOT_SERVING));
    assert_eq!(retired.name.text().map(|t| t.as_str()), Some("Tarn Vale"), "remembered name survives retirement");
    assert_eq!(retired.assignments.past.len(), 1);
    assert_eq!(retired.assignments.past[0].name.text().map(|t| t.as_str()), Some("Second Zed Army"));

    let one = handle(1).to_string();
    let slice46 = Slice { window: Arc::clone(&win), through: 46 };
    let in_gap = build_dossier(&one, 46, Ok(&career_states[&46]), Some(Ok(&choice_states[&46])), Some(Ok(&slice46)), Some(Ok(&names_states[&46]))).unwrap();
    assert!(!in_gap.serving);
    assert!(in_gap.assignments.current_missing.is_some(), "gap hour marks current assignments missing with a reason");

    assert_eq!(
        build_dossier("not-a-handle", 20, Ok(&career_states[&20]), None, None, None).unwrap_err(),
        INVALID_REFERENCE
    );
    assert_eq!(leaders::DETAIL, "leaders:dossier");
}
