use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::definitions::{
    Decision, DefinitionSource, Definitions, Focus, Goal, Hasher, Idea, LeaderSkillValues, LeaderTrait, LeaderTraitValues, ModifierAmount, ModifierBlock, Operation, StatAdjuster,
    TokenOf,
};
use dataset::fold::{Dataset, Facts, Fold, Hour};
use dataset::stream::Decoder;
use dataset::stream_out::HistoryOut;
use dataset::testing::{Campaign, holder, recording, snapshot, snapshot_in_part};
use dataset::{Instance, Names, Registration, State};
use game_model::leader_career::{
    COMMAND_ARMY, COMMAND_ARMY_GROUP, COMMAND_NAVY, GAIN_FIRST_OBSERVED, GAIN_GAINED, GAIN_HELD_BEFORE, KIND_ARMY, KIND_NAVY,
    LAND_SKILL_ICONS, LEADERS_NOT_RECORDED_BEFORE, LEADERS_TRUNCATED_BEFORE, NAVY_SKILL_ICONS, TRAIT_LIST_FACTOR, TRAIT_LIST_TRAINING,
};
use native_land::career_views::{self, DOSSIER, TIMELINE};
use native_land::generals::LAND;
use native_land::leader_career::{
    self, DATE_HOUR, DATE_KIND, LEADER_CAREER, MAX_SKILL, REQUIRED, SERVICE_BEFORE, SERVICE_SINCE, SERVICE_UNKNOWN,
};
use native_land::leader_choices::{self, LEADER_CHOICES, top_commander_of};
use native_land::leader_commands::{self, LEADER_COMMAND_NAMES, LEADER_COMMANDS};
use native_land::leader_values::{self, SKILL_VALUES, TRAIT_VALUES};
use native_land::leaders;
use replay_data::rows::{
    CharacterPortrait, CharacterPortraitRow, CharacterRow, LeaderBattleTotalRow, LeaderCommandRow, LeaderCommandSpanRow, LeaderTraitDateRow,
    LeaderTraitGainRow, LexicalTokenRow, ModifierDefinitionRow, PORTRAIT_LARGE, Recorded, SimulationFeatureRow, TableId, TagNameRow, UnitLeaderRow,
    UnitLeaderTraitExperienceRow, UnitLeaderTraitRow,
};
use timeline::Span;
use views::{Base, Beside, Followed, Gain, OptionValue, Program, Side, Slice, Window};
use widget_models::card::col as card_col;
use widget_data::model::{Cell, RowKey};
use widget_data::{TextValue, Value};
use widget_models::table::{Kind as TableKind, TableCell};
use widget_models::timeline::{L, R};

const REFERENCE: u32 = 7;
const COUNTRY: u32 = 3000;

fn handle(id: u32) -> u64 {
    (u64::from(id) << 32) | u64::from(REFERENCE)
}

fn tag(slot: u32) -> String {
    format!("K{slot:02}")
}

struct CareerDefs;

impl DefinitionSource for CareerDefs {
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

    fn leader_trait_values(&self) -> Result<Vec<LeaderTraitValues>, String> {
        let amount = |name: &str, value| ModifierAmount { name: name.to_owned(), value };
        let mut alpha = LeaderTraitValues { token: "ztrait_alpha".to_owned(), trait_type: Some("personality_trait".to_owned()), ..LeaderTraitValues::default() };
        alpha.blocks[0] = ModifierBlock { values: vec![amount("zunknown_factor", 100), amount("zgated_factor", 2_000), amount("zattack_factor", 5_000)], tooltips: vec!["ztip".to_owned()] };
        alpha.adjusters = vec![StatAdjuster { key: "forest".to_owned(), attack: 10_000, ..StatAdjuster::default() }];
        alpha.skills = [("attack", 1), ("defense", 0), ("planning", 0), ("logistics", 0), ("maneuvering", 0), ("coordination", 0)];
        let beta = LeaderTraitValues { token: "ztrait_beta".to_owned(), refused: Some("ztrait_beta reads past its file".to_owned()), ..LeaderTraitValues::default() };
        Ok(vec![alpha, beta])
    }

    fn leader_skill_values(&self) -> Result<Vec<LeaderSkillValues>, String> {
        Ok(vec![LeaderSkillValues { category: 0, skill: "attack", level: 1, block: ModifierBlock { values: vec![ModifierAmount { name: "zattack_factor".to_owned(), value: 2_500 }], tooltips: Vec::new() } }])
    }

    fn digest(&self, hash: &mut Hasher) {
        hash.update(b"k11-career-defs/v1");
    }
}

fn names() -> Names {
    let mut names = Names::default();
    for (key, text) in [
        ("KZ_char_one", "Varo Quill"),
        ("KZ_char_two", "Tarn Vale"),
        ("KZ_char_three", "Ossa Brine"),
        ("KZ_char_four", "Mirel Kest"),
        ("fm_leader", "Marshal of Tests"),
        ("cc_leader", "Commander of Tests"),
        ("navy_leader", "Captain of Tests"),
        ("ztrait_alpha", "Alpha Knack"),
        ("K00_ztrait_alpha", "Korr Alpha Knack"),
        ("ztrait_beta", "Beta Grasp"),
        ("ztrait_gamma", "Gamma Craft"),
        ("MODIFIER_ZATTACK", "Division Attack"),
        ("forest", "Forest"),
        ("ztip", "Fights best at dawn"),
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

fn career_campaign(hours: u32) -> Campaign {
    career_campaign_with(hours, false)
}

fn career_campaign_with(hours: u32, moving: bool) -> Campaign {
    career_campaign_shaped(hours, moving, false)
}

fn career_campaign_shaped(hours: u32, moving: bool, in_part: bool) -> Campaign {
    let recording = recording(hours.div_ceil(720), |s, h| {
        let hi = i32::try_from(h).unwrap();
        let unheld = moving && (18..22).contains(&h);
        let holders: Vec<_> = (0..3).filter(|&slot| !(unheld && slot == 0)).map(|slot| holder(&tag(slot), slot, slot, COUNTRY + slot)).collect();
        snapshot(s, TableId::TagHolders, &holders);
        let tnames: Vec<TagNameRow> = (0..3).map(|number| TagNameRow { number, tag: tag(number).into_bytes() }).collect();
        snapshot(s, TableId::TagNames, &tnames);

        let mut one = make_leader(1, COUNTRY, KIND_ARMY, 0, 10, if h >= 30 { 5 } else { 4 }, i64::from(h) * 1_000_000);
        one.components = [5, 4, 3, 2];
        let mut two = make_leader(2, COUNTRY, KIND_ARMY, 1, 11, 3, 5_000_000);
        two.components = [2, 2, 2, 2];
        let three = make_leader(3, COUNTRY, KIND_NAVY, 2, 12, 7, 25_000_000);
        let four = make_leader(4, COUNTRY + 1, KIND_ARMY, 1, 13, 6, 12_000_000);

        let unowned = make_leader(5, 0, KIND_ARMY, 1, 13, 4, 1_000_000);
        let mut rows = vec![one, three, unowned];
        if (10..35).contains(&h) {
            rows.push(two);
        }
        if h >= 50 {
            rows.push(four);
        }
        if in_part && h >= 38 {
            rows.push(make_leader(6, COUNTRY, KIND_ARMY, 1, 13, 3, 2_000_000));
        }
        if in_part && (36..38).contains(&h) {
            snapshot_in_part(s, TableId::UnitLeaders, &rows);
        } else if !(moving && (36..38).contains(&h)) {
            snapshot(s, TableId::UnitLeaders, &rows);
        }

        let characters = [
            (10, "KZ_char_one"),
            (11, "KZ_char_two"),
            (12, "KZ_char_three"),
            (13, "KZ_char_four"),
        ]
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

        let mut lex = vec![
            LexicalTokenRow { token: 101, literal: b"ztrait_alpha".to_vec() },
            LexicalTokenRow { token: 102, literal: if moving && h >= 16 { b"ztrait_delta".to_vec() } else { b"ztrait_beta".to_vec() } },
            LexicalTokenRow { token: 103, literal: b"ztrait_gamma".to_vec() },
        ];
        if moving && h >= 40 {
            lex.push(LexicalTokenRow { token: 104, literal: b"ztrait_unread".to_vec() });
        }
        lex.push(LexicalTokenRow { token: 201, literal: b"zattack_factor".to_vec() });
        lex.push(LexicalTokenRow { token: 202, literal: b"zgated_factor".to_vec() });
        snapshot(s, TableId::LexicalTokens, &lex);
        let modifier = |index, token, name_key: &[u8], feature_selector| ModifierDefinitionRow {
            index,
            token,
            name_key: name_key.to_vec(),
            flags: dataset::modifier_values::flags::PERCENT_TIMES_HUNDRED | dataset::modifier_values::flags::POSITIVE_IS_GOOD,
            precision: 1,
            feature_selector,
            ..Default::default()
        };
        snapshot(s, TableId::ModifierDefinitions, &[modifier(3, 201, b"MODIFIER_ZATTACK", 0), modifier(4, 202, b"MODIFIER_ZGATED", 8)]);
        snapshot(s, TableId::SimulationFeatures, &[SimulationFeatureRow { dlc_mask: 1, ..Default::default() }]);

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
            gains.push(LeaderTraitGainRow { leader: handle(2), hour: hi, token: 103, class: GAIN_GAINED, spelling: b"ztrait_gamma".to_vec() });
        }
        snapshot(s, TableId::LeaderTraitGains, &gains);
    });
    let last = i32::try_from(hours).unwrap() - 1;
    let facts = Facts { names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(CareerDefs))), ..Facts::default() };
    Campaign { facts, recording, stretches: vec![(0, 0, 44), (0, 50, last)], span: Span::new(0, last).unwrap(), witnessed: BTreeMap::new() }
}

fn cell_of<'a>(state: &'a State, key: &str, col: &str) -> &'a Cell {
    let pos = state.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("no row {key}"));
    let idx = state.table.column(col).unwrap_or_else(|| panic!("no column {col}"));
    state.table.cell(pos, idx)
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
fn generals_and_admirals_show_portraits_and_skill_sprites_from_recorded_content() {
    let camp = career_campaign(70);
    let reg = Registration::Chain(&leaders::DATASET);
    let army_inst = leaders::LEADERS.instance(leaders::LEADERS.params([("force", "army")]).unwrap());
    let navy_inst = leaders::LEADERS.instance(leaders::LEADERS.params([("force", "navy")]).unwrap());

    let army_states = dataset_fixtures::states(&camp, reg, &army_inst);
    let navy_states = dataset_fixtures::states(&camp, reg, &navy_inst);

    let Program::Stamped(views::Stamped::Table(army_prog)) = LAND.program else { panic!("generals is a table") };
    let Program::Stamped(views::Stamped::Table(navy_prog)) = LAND.program else { panic!("admirals is a table") };
    let admirals = LAND.options([("leaders".to_owned(), views::OptionValue::Choice("navy".into()))]).unwrap();

    let army_model = army_prog(&LAND.options(Vec::new()).unwrap(), &army_states[&20], &army_states[&20].population, &Beside::NONE, 20).unwrap();
    assert!(army_model.spec().media, "generals table uses media row height for portraits");
    let one_row = army_model.rows().position(&RowKey::from(handle(1).to_string().as_str())).unwrap();
    let who_col = army_model.column("commander").unwrap();
    match army_model.rows().cell(one_row, who_col) {
        TableCell::Who(who) => assert_eq!(who.art.as_ref().map(|a| &*a.handle), Some("portrait/1/1/gfx/leaders/K00/zz_varo.dds")),
        other => panic!("expected Who cell with portrait, got {other:?}"),
    }
    for (i, key) in ["skill", "attack", "defense", "third", "fourth"].iter().enumerate() {
        let col = army_model.column(key).unwrap();
        let look = army_model.look(col);
        assert_eq!(look.kind, TableKind::Skill, "{key} column uses Kind::Skill");
        assert_eq!(look.icon.as_ref().map(|a| &*a.handle), Some(format!("sprite/1/0/GFX_zz_land_skill_{i}").as_str()));
    }

    let navy_model = navy_prog(&admirals, &navy_states[&20], &navy_states[&20].population, &Beside::NONE, 20).unwrap();
    let three_row = navy_model.rows().position(&RowKey::from(handle(3).to_string().as_str())).unwrap();
    match navy_model.rows().cell(three_row, navy_model.column("commander").unwrap()) {
        TableCell::Who(who) => assert_eq!(who.art.as_ref().map(|a| &*a.handle), Some("portrait/1/0/GFX_zz_ossa")),
        other => panic!("expected Who cell with admiral portrait, got {other:?}"),
    }
    for (i, key) in ["skill", "attack", "defense", "third", "fourth"].iter().enumerate() {
        let col = navy_model.column(key).unwrap();
        let look = navy_model.look(col);
        assert_eq!(look.kind, TableKind::Skill, "navy {key} column uses Kind::Skill");
        let expected = if i == 0 { "sprite/1/0/GFX_zz_land_skill_0".to_owned() } else { format!("sprite/1/0/GFX_zz_navy_skill_{i}") };
        assert_eq!(look.icon.as_ref().map(|a| &*a.handle), Some(expected.as_str()));
    }
}

#[test]
fn leader_choices_tracks_serving_and_retired_commanders_ranks_top_general_and_is_pinned() {
    let camp = career_campaign(70);
    let reg = Registration::Chain(&leader_choices::DATASET);
    let inst = LEADER_CHOICES.instance(LEADER_CHOICES.defaults());
    let states = dataset_fixtures::states(&camp, reg, &inst);

    assert_eq!(top_commander_of("K00", &states[&20]), Ok(Followed::Row(handle(1).to_string())), "Varo Quill outranks Tarn Vale and admiral Ossa Brine");
    assert_eq!(top_commander_of("K01", &states[&20]), Ok(Followed::Absent(widget_data::body::Why::phrase(native_land::leader_choices::NO_COMMANDER))), "no serving commander is a known absence, not an unread fact");
    assert_eq!(top_commander_of("K01", &states[&55]), Ok(Followed::Row(handle(4).to_string())), "Mirel Kest serves K01 after hour 50");

    let two = handle(2).to_string();
    assert_eq!(cell_of(&states[&20], &two, "serving").value().and_then(Value::measured), Some(widget_data::Fixed::integer(1)));
    assert_eq!(cell_of(&states[&40], &two, "serving").value().and_then(Value::measured), Some(widget_data::Fixed::integer(0)), "retired commander stays listed with serving=0 for timeline");
    assert_eq!(cell_of(&states[&55], &two, "serving").value().and_then(Value::measured), Some(widget_data::Fixed::integer(0)), "retired commander stays listed after a gap");
    assert_eq!(cell_of(&states[&20], &two, "character").value().and_then(Value::measured), Some(widget_data::Fixed::integer(11)), "a commander links to its character by id, not by name");

    assert!(states[&20].table.position(&RowKey::from(handle(5).to_string().as_str())).is_none(), "a commander the game's zero country owns is no country's commander and is not listed");
    dataset_fixtures::shapes::property(&camp, reg, &inst, 16).unwrap();
}

#[test]
fn a_leader_first_seen_after_leaders_were_only_partly_recorded_says_so() {
    let camp = career_campaign_shaped(70, false, true);
    let states = dataset_fixtures::states(&camp, Registration::Chain(&leader_career::DATASET), &LEADER_CAREER.instance(LEADER_CAREER.defaults()));
    let six = handle(6).to_string();
    assert_eq!(cell_of(&states[&40], &six, DATE_KIND.key).text().and_then(TextValue::text).map(|t| t.as_str()), Some(SERVICE_UNKNOWN));
    assert!(matches!(cell_of(&states[&40], &six, DATE_HOUR.key), Cell::Value(Value::NotRecorded(why)) if why.as_str() == LEADERS_TRUNCATED_BEFORE), "the hour before it held the leaders only in part, which is why its start is not known: {:?}", cell_of(&states[&40], &six, DATE_HOUR.key));
}

#[test]
fn leader_career_tracks_service_start_traits_dates_and_training_and_is_pinned() {
    let camp = career_campaign(70);
    let reg = Registration::Chain(&leader_career::DATASET);
    let inst = LEADER_CAREER.instance(LEADER_CAREER.defaults());
    let states = dataset_fixtures::states(&camp, reg, &inst);

    let one = handle(1).to_string();
    let two = handle(2).to_string();
    let three = handle(3).to_string();
    let four = handle(4).to_string();

    assert_eq!(cell_of(&states[&20], &one, DATE_KIND.key).text().and_then(TextValue::text).map(|t| t.as_str()), Some(SERVICE_BEFORE));
    assert_eq!(cell_of(&states[&20], &one, DATE_HOUR.key).value().and_then(Value::measured), Some(widget_data::Fixed::integer(0)));
    assert_eq!(cell_of(&states[&20], &two, DATE_KIND.key).text().and_then(TextValue::text).map(|t| t.as_str()), Some(SERVICE_SINCE));
    assert_eq!(cell_of(&states[&20], &two, DATE_HOUR.key).value().and_then(Value::measured), Some(widget_data::Fixed::integer(10)));
    assert_eq!(cell_of(&states[&55], &one, DATE_KIND.key).text().and_then(TextValue::text).map(|t| t.as_str()), Some(SERVICE_UNKNOWN));
    assert!(matches!(cell_of(&states[&55], &one, DATE_HOUR.key), Cell::Value(Value::NotRecorded(why)) if why.as_str() == LEADERS_NOT_RECORDED_BEFORE));
    assert_eq!(cell_of(&states[&55], &four, DATE_KIND.key).text().and_then(TextValue::text).map(|t| t.as_str()), Some(SERVICE_UNKNOWN));

    assert_eq!(cell_of(&states[&20], &one, MAX_SKILL.key).value().and_then(Value::measured), Some(widget_data::Fixed::integer(9)));
    assert_eq!(cell_of(&states[&20], &one, REQUIRED.key).value().and_then(Value::measured), Some(widget_data::Fixed::integer(50_000_000)));
    assert!(matches!(cell_of(&states[&20], &three, REQUIRED.key), Cell::Value(Value::NotApplicable(_))), "admiral at max skill 7 marks next required as NotApplicable");

    assert_eq!(cell_of(&states[&20], &format!("{one}/t/0"), "name").text().and_then(TextValue::text).map(|t| t.as_str()), Some("Korr Alpha Knack"), "country-specific trait name key resolves through definitions");
    assert_eq!(cell_of(&states[&20], &format!("{one}/x/0"), "name").text().and_then(TextValue::text).map(|t| t.as_str()), Some("Beta Grasp"));
    assert_eq!(cell_of(&states[&20], &format!("{one}/x/0"), REQUIRED.key).value().and_then(Value::measured), Some(widget_data::Fixed::integer(50_000_000)));
    assert!(states[&20].table.position(&RowKey::from(format!("{one}/x/1").as_str())).is_none(), "factor rows (list=1) are not emitted as training rows");
    assert!(states[&20].table.rows().iter().all(|row| !row.key.as_str().starts_with(&handle(5).to_string())), "a commander the game's zero country owns is no country's commander and is not listed");
    let art = |key: &str| match cell_of(&states[&20], key, "art") {
        Cell::Art(art) => art.clone(),
        other => panic!("{key} holds no art: {other:?}"),
    };
    assert_eq!(art(&format!("{one}/x/0")), dataset::art::leader_trait("ztrait_beta"), "a trait in training shows its sprite as a held trait does");
    assert_eq!(art(&format!("{one}/t/0")), dataset::art::leader_trait("ztrait_alpha"));
    assert_eq!(cell_of(&states[&20], &two, "character").value().and_then(Value::measured), Some(widget_data::Fixed::integer(11)), "a commander links to its character by id");
    assert_eq!(cell_of(&states[&20], &two, "category").value().and_then(Value::measured), Some(widget_data::Fixed::integer(1)), "the category picks the commander's skill table");

    dataset_fixtures::shapes::property(&camp, reg, &inst, 16).unwrap();
}

#[test]
fn leader_commands_and_names_track_command_spans_and_trait_milestones_and_are_pinned() {
    let camp = career_campaign(70);
    let hist_reg = Registration::Stream(&leader_commands::DATASET);
    let hist_inst = LEADER_COMMANDS.instance(LEADER_COMMANDS.defaults());
    let names_reg = Registration::Chain(&leader_commands::NAMES_DATASET);
    let names_inst = LEADER_COMMAND_NAMES.instance(LEADER_COMMAND_NAMES.defaults());

    dataset_fixtures::shapes::property(&camp, hist_reg, &hist_inst, 16).unwrap();

    dataset_fixtures::shapes::property(&camp, names_reg, &names_inst, 16).unwrap();
}

#[test]
fn general_career_dossier_and_timeline_views_host_follow_pick_step_and_handle_missing() {
    assert_eq!(DOSSIER.hosted(), Ok(()));
    assert_eq!(TIMELINE.hosted(), Ok(()));
    assert_eq!((DOSSIER.kind, DOSSIER.view, DOSSIER.title, DOSSIER.group, DOSSIER.label), ("general-career", "dossier", "General Career", "Army", "Dossier"));
    assert_eq!((TIMELINE.kind, TIMELINE.view, TIMELINE.title, TIMELINE.group, TIMELINE.label), ("general-career", "timeline", "General Career", "Army", "Timeline"));
    assert!(DOSSIER.unbound(&DOSSIER.options(Vec::new()).unwrap()).is_some());
    assert!(TIMELINE.unbound(&TIMELINE.options(Vec::new()).unwrap()).is_some());

    let one = handle(1).to_string();
    let two = handle(2).to_string();
    let three = handle(3).to_string();

    let only_leader = DOSSIER.options(vec![("leader".into(), OptionValue::Row(Some(Arc::from(three.as_str()))))]).unwrap();
    assert!(DOSSIER.unbound(&only_leader).is_none(), "a chosen commander draws without a header country");
    let only_leader_tl = TIMELINE.options(vec![("leader".into(), OptionValue::Row(Some(Arc::from(three.as_str()))))]).unwrap();
    assert!(TIMELINE.unbound(&only_leader_tl).is_none(), "a chosen commander draws timeline without a header country");

    let camp = career_campaign(70);
    let choice_states = dataset_fixtures::states(&camp, Registration::Chain(&leader_choices::DATASET), &LEADER_CHOICES.instance(LEADER_CHOICES.defaults()));
    let career_states = dataset_fixtures::states(&camp, Registration::Chain(&leader_career::DATASET), &LEADER_CAREER.instance(LEADER_CAREER.defaults()));
    let country_states = dataset_fixtures::states(&camp, Registration::Chain(&dataset::countries::DATASET), &dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults()));
    let names_states = dataset_fixtures::states(&camp, Registration::Chain(&leader_commands::NAMES_DATASET), &LEADER_COMMAND_NAMES.instance(LEADER_COMMAND_NAMES.defaults()));

    let Program::Stamped(views::Stamped::Card(dossier_prog)) = DOSSIER.program else { panic!("dossier is a card") };
    let run_dossier = |h: i32, given: Vec<(String, OptionValue)>| {
        let unread = || Side::Without(Arc::from("not read in this test"));
        let sides = [Side::Read(Arc::new(choice_states[&h].clone())), unread(), unread(), unread(), Side::Read(Arc::new(country_states[&h].clone()))];
        let beside = Beside::new(DOSSIER.beside(), &sides);
        let opts = DOSSIER.options(given).unwrap();
        dossier_prog(&opts, &career_states[&h], &career_states[&h].population, &beside, h)
    };

    let d25 = run_dossier(25, vec![("country".into(), OptionValue::Country(Some(Arc::from("K00"))))]).unwrap();
    let head = |key: &str| d25.head.get(key).clone();
    assert_eq!(head(widget_models::card::profile::NAME).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Varo Quill"), "the profile head names the commander");
    assert_eq!(head(widget_models::card::profile::ART), Cell::Art(dataset::art::portrait(1, "gfx/leaders/K00/zz_varo.dds", "LD")), "beside the portrait");
    assert_eq!(head(widget_models::card::profile::LINE).text().and_then(TextValue::text).map(|t| t.as_str()), Some("10 Battles \u{b7} 7 Won \u{b7} 2 Lost"), "under the skills, the battles fought, won and lost");
    let looks: Vec<(&str, widget_models::card::HeroLook)> = d25.spec.0.heroes.iter().map(|h| (&*h.label, h.look)).collect();
    assert_eq!(looks, [("Skill", widget_models::card::HeroLook::Badge), ("Attack", widget_models::card::HeroLook::Skill), ("Defense", widget_models::card::HeroLook::Skill), ("Planning", widget_models::card::HeroLook::Skill), ("Logistics", widget_models::card::HeroLook::Skill)], "the skill badge, then the four skills");
    assert_eq!(d25.head.get(widget_models::card::profile::METER), &Cell::Key(RowKey::from(widget_models::card::profile::METER_KEY)), "experience is the profile head's meter, beside the stats");
    assert!(d25.meters.rows.position(&RowKey::from(widget_models::card::profile::METER_KEY)).is_some());
    let keys: Vec<&str> = d25.rows.rows().iter().map(|r| r.key.as_str()).collect();
    let traits = keys.iter().position(|k| *k == career_views::TRAITS_SECTION).expect("a Traits section");
    let training = keys.iter().position(|k| *k == career_views::TRAINING_SECTION).expect("a Trait Experience section");
    assert!(traits < training, "Traits before Trait Experience: {keys:?}");
    let words = |t: &widget_data::model::Table, row: &str, col: &str| t.cell(t.position(&RowKey::from(row)).unwrap(), t.column(col).unwrap()).text().and_then(TextValue::text).map(|t| t.as_str().to_owned());
    let held = keys[traits + 1];
    assert_eq!(d25.rows.cell(traits + 1, d25.rows.column(card_col::LOOK).unwrap()), &Cell::Int(widget_models::card::ItemLook::Tile.code()), "a held trait is a tile");
    assert!(words(&d25.rows, held, card_col::SUB).is_some_and(|said| said.starts_with("Held By ") || said.starts_with("Gained ")), "a trait's hover card says when it was gained, or held by");
    assert!(d25.rows.position(&RowKey::from(format!("{one}/x/0").as_str())).is_some(), "each trait in training is its own meter row");

    let admiral_dossier = run_dossier(25, vec![("leader".into(), OptionValue::Row(Some(Arc::from(three.as_str()))))]).unwrap();
    let hero_labels: Vec<&str> = admiral_dossier.spec.0.heroes.iter().map(|h| &*h.label).collect();
    assert_eq!(hero_labels, ["Skill", "Attack", "Defense", "Maneuvering", "Coordination"], "an admiral's badge, then the navy's four skills");

    assert_eq!(
        run_dossier(40, vec![("leader".into(), OptionValue::Row(Some(Arc::from(two.as_str()))))]).unwrap_err(),
        views::choices::not_here(&native_land::leader_choices::COMMANDER_OPTION, "This commander is not serving at this hour")
    );
    assert_eq!(
        run_dossier(25, vec![("leader".into(), OptionValue::Row(Some(Arc::from("999999"))))]).unwrap_err(),
        views::choices::chosen_gone(&native_land::leader_choices::COMMANDER_OPTION, false)
    );

    let Program::Timeline(tl_prog) = TIMELINE.program else { panic!("timeline is a timeline") };
    let window = history_window(&camp, Registration::Stream(&leader_commands::DATASET), &LEADER_COMMANDS.instance(LEADER_COMMANDS.defaults()));
    let run_tl = |h: i32, given: Vec<(String, OptionValue)>| {
        let sides = [Side::Read(Arc::new(choice_states[&h].clone())), Side::Read(Arc::new(names_states[&h].clone())), Side::Read(Arc::new(career_states[&h].clone())), Side::Read(Arc::new(country_states[&h].clone()))];
        let beside = Beside::new(TIMELINE.beside(), &sides);
        let opts = TIMELINE.options(given).unwrap();
        (tl_prog.project)(&opts, &Slice { window: Arc::clone(&window), through: h }, &beside, h)
    };

    let t35 = run_tl(35, vec![("country".into(), OptionValue::Country(Some(Arc::from("K00"))))]).unwrap();
    let lane_keys: Vec<&str> = t35.lanes.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(lane_keys[..4], ["leader", "command", "traits", "training"], "the timeline has the leader heading, command spans, trait milestones and the traits in training");
    assert!(lane_keys.len() > 4 && lane_keys[4..].iter().all(|key| key.starts_with("training:")), "each trait in training is a row of its own under the Training group: {lane_keys:?}");
    let head = t35.lanes.position(&RowKey::from("leader")).unwrap();
    assert_eq!(t35.lanes.cell(head, L::Name.at()).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Varo Quill"));
    let lane_text = |key: &str, at: L| t35.lanes.cell(t35.lanes.position(&RowKey::from(key)).unwrap(), at.at()).text().and_then(TextValue::text).map(|t| t.as_str().to_owned());
    assert_eq!(lane_text("leader", L::Outcome).as_deref(), Some("10 fought \u{b7} 7 won \u{b7} 2 lost \u{b7} 1 unresolved \u{b7} 78%"), "the heading reads the battles fought, won, lost, unresolved and the decided win rate");
    let standing = lane_text("leader", L::Sub).unwrap();
    let countries = &country_states[&35].table;
    let k00 = dataset::rows::holder(countries, "K00").ok().flatten().and_then(|row| countries.cell(row, countries.column(dataset::NAME.key)?).text().and_then(TextValue::text).map(|n| n.as_str().to_owned())).expect("K00 is named");
    assert!(standing.starts_with(&format!("{k00} \u{b7} ")) && standing.contains("\u{2605} "), "the heading names the country, rank and skill: {standing}");
    let unnamed = {
        let sides = [Side::Read(Arc::new(choice_states[&35].clone())), Side::Read(Arc::new(names_states[&35].clone())), Side::Read(Arc::new(career_states[&35].clone())), Side::Without(Arc::from("not read in this test"))];
        let opts = TIMELINE.options(vec![("country".into(), OptionValue::Country(Some(Arc::from("K00"))))]).unwrap();
        (tl_prog.project)(&opts, &Slice { window: Arc::clone(&window), through: 35 }, &Beside::new(TIMELINE.beside(), &sides), 35).unwrap()
    };
    let head = unnamed.lanes.position(&RowKey::from("leader")).unwrap();
    let unnamed_standing = unnamed.lanes.cell(head, L::Sub.at()).text().and_then(TextValue::text).map(|t| t.as_str().to_owned()).unwrap();
    assert!(!unnamed_standing.contains("K00"), "a country the recording cannot name is left out, never written as its tag (ADR 0301): {unnamed_standing}");
    assert!(lane_keys[4..].iter().all(|key| lane_text(key, L::Note).is_some_and(|t| t.ends_with('%'))), "each trait in training gives its progress");
    assert!(lane_keys[4..].iter().all(|key| t35.lanes.cell(t35.lanes.position(&RowKey::from(*key)).unwrap(), L::Parent.at()) == &Cell::Key(RowKey::from("training"))), "and sits under the Training group");
    assert_eq!(t35.lanes.cell(head, L::Icon.at()), &Cell::Art(dataset::art::portrait(1, "gfx/leaders/K00/zz_varo.dds", "LD")));

    let cmd_runs: Vec<_> = t35.runs.rows().filter(|r| matches!(r.cells[R::Lane.at()], Cell::Key(ref k) if k.as_str() == "command")).collect();
    assert_eq!(cmd_runs.len(), 2, "two command spans: First Zed Army (0..27) and unnamed Formation 501 (28..35)");
    assert_eq!(cmd_runs[0].cells[R::Label.at()].text().and_then(TextValue::text).map(|t| t.as_str()), Some("First Zed Army"));
    assert!(matches!(cmd_runs[1].cells[R::Label.at()], Cell::Text(TextValue::Partial { ref text, .. }) if text.as_str() == "Formation 501"));

    let trait_runs: Vec<_> = t35.runs.rows().filter(|r| matches!(r.cells[R::Lane.at()], Cell::Key(ref k) if k.as_str() == "traits")).collect();
    assert_eq!(trait_runs.len(), 2, "duplicate FIRST_OBSERVED at hour 15 is suppressed, leaving HELD_BEFORE at 0 and GAINED at 25");

    let retired_tl = run_tl(40, vec![("leader".into(), OptionValue::Row(Some(Arc::from(two.as_str()))))]).unwrap();
    let retired_cmds: Vec<_> = retired_tl.runs.rows().filter(|r| matches!(r.cells[R::Lane.at()], Cell::Key(ref k) if k.as_str() == "command")).collect();
    assert_eq!(retired_cmds.len(), 1, "retired commander still shows past command span on timeline");
    assert_eq!(retired_cmds[0].cells[R::Label.at()].text().and_then(TextValue::text).map(|t| t.as_str()), Some("Second Zed Army"));

    let opts = TIMELINE.options(vec![("country".into(), OptionValue::Country(Some(Arc::from("K00"))))]).unwrap();
    let mut stepped = run_tl(24, vec![("country".into(), OptionValue::Country(Some(Arc::from("K00"))))]).unwrap();
    let sides35 = [Side::Read(Arc::new(choice_states[&35].clone())), Side::Read(Arc::new(names_states[&35].clone())), Side::Read(Arc::new(career_states[&35].clone())), Side::Read(Arc::new(country_states[&35].clone()))];
    let beside35 = Beside::new(TIMELINE.beside(), &sides35);
    let mut gains = Vec::new();
    window.gains(Some(24), 35, |slice| gains.extend_from_slice(slice));
    (tl_prog.step)(&opts, &Slice { window: Arc::clone(&window), through: 35 }, &beside35, &mut stepped, &gains, 35).unwrap();
    assert_eq!(*stepped, *t35, "stepping matches full projection");
}

thread_local! {
    static HAND_OVER: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
}

struct HandedOver {
    instance: Instance,
    facts: Facts,
    inner: Box<dyn Fold>,
    at: Option<i32>,
    ledger: BTreeMap<u128, Vec<u8>>,
    hour: i32,
    quiet: bool,
}

impl Fold for HandedOver {
    fn hour(&mut self, at: &Hour<'_>) {
        if self.at.is_none_or(|hour| hour == at.hour) {
            let mut records = Vec::new();
            assert!(self.inner.export(&mut |key, bytes| records.push((key, bytes.to_vec()))), "land.leader-career hands over its state");
            self.inner = (leader_career::DATASET.open)(&self.instance, &self.facts);
            self.inner.import(&records).unwrap_or_else(|why| panic!("hour {}: {why}", at.hour));
            self.quiet = true;
        }
        self.quiet |= at.fresh;
        self.hour = at.hour;
        self.inner.hour(at);
    }

    fn gap(&mut self, why: &str) {
        self.quiet = true;
        self.inner.gap(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        let taken = self.inner.take(out);
        let mut exported = BTreeMap::new();
        self.inner.export(&mut |key, bytes| {
            exported.insert(key, bytes.to_vec());
        });
        let mut changed = Vec::new();
        let answered = self.inner.changed(&mut |key, bytes| changed.push((key, bytes.map(<[u8]>::to_vec))));
        assert!(answered || std::mem::take(&mut self.quiet), "hour {}: the fold cannot say what an hour inside a stretch changed", self.hour);
        self.quiet = false;
        if answered {
            for (key, bytes) in changed {
                match bytes {
                    Some(bytes) => self.ledger.insert(key, bytes),
                    None => self.ledger.remove(&key),
                };
            }
            assert!(self.ledger == exported, "hour {}: the records the fold says changed do not carry its state forward", self.hour);
        }
        self.ledger = exported;
        taken
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.inner.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.inner.fault()
    }

    fn shown(&self) -> &State {
        self.inner.shown()
    }
}

fn handed_over(at: Option<i32>) -> Registration {
    HAND_OVER.with(|hour| hour.set(at));
    let dataset: &'static Dataset = Box::leak(Box::new(Dataset {
        descriptor: leader_career::DATASET.descriptor,
        inputs: leader_career::DATASET.inputs,
        stored: leader_career::DATASET.stored,
        seed: leader_career::DATASET.seed,
        series: leader_career::DATASET.series,
        open: |instance, facts| {
            Box::new(HandedOver { instance: instance.clone(), facts: facts.clone(), inner: (leader_career::DATASET.open)(instance, facts), at: HAND_OVER.with(std::cell::Cell::get), ledger: BTreeMap::new(), hour: 0, quiet: true })
        },
    }));
    Registration::Chain(dataset)
}

fn career_by_hour(campaign: &Campaign, registration: Registration, instance: &Instance) -> Vec<State> {
    match dataset_fixtures::shapes::fold(campaign, registration, instance, &campaign.stretches, campaign.hours()) {
        dataset_fixtures::shapes::Hours::Chain(states) => states,
        _ => panic!("land.leader-career folds a table chain"),
    }
}

#[test]
fn leader_career_folds_what_each_hour_changed_to_the_table_a_whole_rebuild_gives_and_continues_after_a_hand_over() {
    let instance = LEADER_CAREER.instance(LEADER_CAREER.defaults());
    for moving in [false, true] {
        let campaign = career_campaign_with(70, moving);
        let unbroken = career_by_hour(&campaign, Registration::Chain(&leader_career::DATASET), &instance);
        let whole = career_by_hour(&campaign, handed_over(None), &instance);
        for ((hour, kept), rebuilt) in campaign.hours().zip(&unbroken).zip(&whole) {
            assert!(kept == rebuilt, "moving {moving} at hour {hour}: the fold differs from one rebuilt whole from its handed-over state");
        }
        for at in campaign.hours() {
            let resumed = career_by_hour(&campaign, handed_over(Some(at)), &instance);
            for ((hour, kept), continued) in campaign.hours().zip(&unbroken).zip(&resumed) {
                assert!(kept == continued, "moving {moving}: handed over at hour {at}, the fold differs at hour {hour}");
            }
        }
    }
}

fn alias_dates(s: &mut replay_journal::synthetic::Synthetic, h: u32, dates: &[LeaderTraitDateRow]) {
    snapshot(s, TableId::TagHolders, &[holder(&tag(0), 0, 0, COUNTRY)]);
    snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: tag(0).into_bytes() }]);
    snapshot(s, TableId::UnitLeaders, &[make_leader(1, COUNTRY, KIND_ARMY, 0, 10, 4, i64::from(h) * 1_000_000)]);
    snapshot(s, TableId::Characters, &[CharacterRow { id: 10, token: b"KZ_char_one".to_vec(), ..Default::default() }]);
    snapshot(s, TableId::CharacterPortraits, &Vec::<CharacterPortraitRow>::new());
    snapshot(s, TableId::UnitLeaderTraits, &[UnitLeaderTraitRow { leader_reference: handle(1), ordinal: 0, token: b"ztrait_alpha".to_vec(), ..Default::default() }]);
    snapshot(s, TableId::LeaderTraitDates, dates);
    snapshot(s, TableId::UnitLeaderTraitExperience, &Vec::<UnitLeaderTraitExperienceRow>::new());
    snapshot(s, TableId::LeaderBattleTotals, &[LeaderBattleTotalRow { leader: handle(1), fought: 1, won: 1, lost: 0 }]);
    snapshot(s, TableId::LexicalTokens, &[LexicalTokenRow { token: 201, literal: b"ztrait_alpha".to_vec() }, LexicalTokenRow { token: 202, literal: b"ztrait_alpha".to_vec() }]);
}

fn alias(token: u32, first_hour: i32, first_class: u8, gained_hour: Option<i32>) -> LeaderTraitDateRow {
    LeaderTraitDateRow { leader: handle(1), token, first_hour, first_class, gained_hour, spelling: b"ztrait_alpha".to_vec() }
}

#[test]
fn leader_career_dates_a_trait_two_recorded_tokens_spell_alike_from_its_latest_gain_whichever_storage_holds_first() {
    let instance = LEADER_CAREER.instance(LEADER_CAREER.defaults());
    let early = alias(201, 0, GAIN_GAINED, Some(3));
    let late = alias(202, 0, GAIN_GAINED, Some(6));
    let shown = |first: &LeaderTraitDateRow| {
        let recording = recording(1, |s, h| {
            let dates = if h == 0 { vec![first.clone()] } else { vec![early.clone(), late.clone()] };
            alias_dates(s, h, &dates);
        });
        let facts = Facts { names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(CareerDefs))), ..Facts::default() };
        let campaign = Campaign { facts, recording, stretches: vec![(0, 2, 6)], span: Span::new(2, 6).unwrap(), witnessed: BTreeMap::new() };
        dataset_fixtures::states(&campaign, Registration::Chain(&leader_career::DATASET), &instance)
    };
    let (early_first, late_first) = (shown(&early), shown(&late));
    let trait_row = format!("{}/t/0", handle(1));
    assert_eq!(cell_of(&early_first[&2], &trait_row, DATE_HOUR.key).value().and_then(Value::measured), Some(widget_data::Fixed::integer(6)), "the trait is dated by its latest recorded gain");
    for (hour, state) in &early_first {
        assert!(state == &late_first[hour], "hour {hour}: the trait date differs with the order storage holds its two recorded tokens");
    }
}

type Taken = Vec<(i32, Vec<u8>, Vec<(u128, Vec<u8>)>)>;

use replay_journal::synthetic::stores;

fn career_taken_up_after(hours: u32, write: impl Fn(&mut replay_journal::synthetic::Synthetic, u32), stop: Option<usize>) -> Taken {
    use dataset::fold;
    use dataset::source::{Listings, StoreInputs};
    let facts = Facts { names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(CareerDefs))), ..Facts::default() };
    let instance = LEADER_CAREER.instance(LEADER_CAREER.defaults());
    let dataset = &leader_career::DATASET;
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
    let mut career = (dataset.open)(&instance, &facts);
    let mut inputs: Option<StoreInputs> = None;
    let mut before = Vec::new();
    let mut held: Option<(Listings, Vec<_>)> = None;
    let mut recorded = 0usize;
    let mut took = Vec::new();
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
        let at = Hour::stored(hour, first, held_inputs.inputs(), store, &map, &before).projecting(&fields);
        career.hour(&if resumed { at.resuming() } else { at });
        held_inputs.statuses(store, &mut before);
        let mut bytes = Vec::new();
        career.take(&mut bytes);
        if first || hour.rem_euclid(24) == 23 {
            career.take_day(&mut Vec::new());
        }
        let mut records = Vec::new();
        assert!(career.export(&mut |key, bytes| records.push((key, bytes.to_vec()))), "land.leader-career hands over its state");
        took.push((hour, bytes, records.clone()));
        recorded += 1;
        if stop == Some(recorded) {
            career = (dataset.open)(&instance, &facts);
            career.import(&records).unwrap_or_else(|why| panic!("hour {hour}: {why}"));
            held = Some((held_inputs.listings(), before.clone()));
            inputs = None;
        }
    });
    took
}

#[test]
fn leader_commands_refuse_an_hour_two_formations_share_one_command_lane_whichever_storage_holds_first() {
    let instance = LEADER_COMMANDS.instance(LEADER_COMMANDS.defaults());
    let span = |formation: u64, leader: u32| LeaderCommandSpanRow { source: LeaderCommandRow::ORDERS_GROUP, formation, leader: handle(leader), first_hour: 0, kind: COMMAND_ARMY, name: Recorded::Value(None) };
    let (high, low) = (span(1 << 60, 1), span(0x0E37_79B9_7F4A_7C15, 2));
    assert_eq!(leader_commands::command_key(high.source, high.kind, high.formation), leader_commands::command_key(low.source, low.kind, low.formation), "the two formations share one lane key");
    let shown = |first: &LeaderCommandSpanRow| {
        let recording = recording(1, |s, h| {
            let spans = match h {
                0 => vec![first.clone()],
                1..=3 => vec![high.clone(), low.clone()],
                _ => vec![low.clone()],
            };
            snapshot(s, TableId::LeaderCommandSpans, &spans);
            snapshot(s, TableId::LeaderTraitGains, &Vec::<LeaderTraitGainRow>::new());
        });
        let campaign = Campaign { facts: Facts::default(), recording, stretches: vec![(0, 2, 5)], span: Span::new(2, 5).unwrap(), witnessed: BTreeMap::new() };
        dataset_fixtures::history(&campaign, Registration::Stream(&leader_commands::DATASET), &instance)
    };
    let (high_first, low_first) = (shown(&high), shown(&low));
    for hour in 2..=5 {
        assert!(high_first.at(hour) == low_first.at(hour), "hour {hour}: the lanes differ with the order storage holds the two formations: {:?} against {:?}", high_first.at(hour), low_first.at(hour));
    }
    assert!(matches!(&high_first.at(3).dark, Some(dataset::stream::Dark::Blind(why)) if &**why == leader_commands::SHARED_LANE), "an hour two formations share a lane is refused by name: {:?}", high_first.at(3));
    assert!(high_first.at(4).dark.is_none() && high_first.at(4).open.len() == 1, "the hour after, the one formation left is shown: {:?}", high_first.at(4));
}

fn a_gain_recorded_again_earlier(s: &mut replay_journal::synthetic::Synthetic, h: u32) {
    let first = alias(201, 0, GAIN_GAINED, Some(if h >= 3 { 1 } else { 4 }));
    alias_dates(s, h, &[first, alias(202, 0, GAIN_GAINED, Some(2))]);
}

#[test]
fn leader_career_taken_up_at_any_hour_dates_a_trait_two_recorded_tokens_spell_alike_as_the_unbroken_fold_does() {
    let unbroken = career_taken_up_after(6, a_gain_recorded_again_earlier, None);
    for stop in 1..unbroken.len() {
        let resumed = career_taken_up_after(6, a_gain_recorded_again_earlier, Some(stop));
        for (kept, continued) in unbroken.iter().zip(&resumed) {
            assert!(kept == continued, "taken up after {stop} recorded hours: the leader career differs at hour {}", kept.0);
        }
    }
}

#[test]
fn trait_and_skill_values_list_each_line_as_the_game_tooltip_does_and_name_what_they_cannot() {
    let camp = career_campaign(30);
    let traits = dataset_fixtures::states(&camp, Registration::Chain(&leader_values::TRAIT_DATASET), &TRAIT_VALUES.instance(TRAIT_VALUES.defaults()));
    let at = &traits[&20];
    let text = |key: &str, col: &str| cell_of(at, key, col).text().and_then(TextValue::text).map(|t| t.as_str().to_owned());
    let value = |key: &str| cell_of(at, key, "value").value().and_then(Value::measured);
    assert_eq!(text("ztrait_alpha", "trait-type").as_deref(), Some("personality_trait"));
    assert_eq!(text("ztrait_alpha/0", "name").as_deref(), Some("Division Attack"), "the modifier is named by its recorded definition");
    assert_eq!(text("ztrait_alpha/0", "text").as_deref(), Some("+5.0%"), "the value reads as the definition's flags and precision write it");
    assert_eq!(text("ztrait_alpha/0", "tone").as_deref(), Some("good"));
    assert_eq!(value("ztrait_alpha/0"), widget_data::Fixed::from_i64(5_000, 5).ok());
    assert!(matches!(cell_of(at, "ztrait_alpha/1", "name"), Cell::Text(TextValue::NotRecorded(why)) if why.as_str().contains("zunknown_factor")), "a modifier without a recorded definition is not recorded, by name");
    assert_eq!(text("ztrait_alpha/2", "name").as_deref(), Some("Fights best at dawn"), "the block's tooltip follows its modifiers; the modifier of a feature the game did not enable is not listed");
    assert_eq!(text("ztrait_alpha/3", "group").as_deref(), Some(leader_values::GROUP_TERRAIN));
    assert_eq!(text("ztrait_alpha/3", "scope").as_deref(), Some("Forest"));
    assert_eq!(value("ztrait_alpha/3"), widget_data::Fixed::from_i64(10_000, 5).ok());
    assert_eq!(text("ztrait_alpha/4", "group").as_deref(), Some(leader_values::GROUP_SKILL));
    assert_eq!(value("ztrait_alpha/4"), Some(widget_data::Fixed::integer(1)));
    assert!(at.table.position(&RowKey::from("ztrait_alpha/5")).is_none(), "a skill the trait does not change is not listed");
    assert!(matches!(cell_of(at, "ztrait_beta", "status"), Cell::Text(TextValue::NotRecorded(why)) if why.as_str().contains("reads past")));
    assert!(at.table.position(&RowKey::from("ztrait_beta/0")).is_none(), "a trait whose definition cannot be followed lists no values");

    let skills = dataset_fixtures::states(&camp, Registration::Chain(&leader_values::SKILL_DATASET), &SKILL_VALUES.instance(SKILL_VALUES.defaults()));
    let level = cell_of(&skills[&20], "0/attack/1/0", "text").text().and_then(TextValue::text).map(|t| t.as_str().to_owned());
    assert_eq!(level.as_deref(), Some("+2.5%"), "a field marshal's attack level gives its modifiers, keyed by category, skill and level");
}
