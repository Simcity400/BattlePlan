use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::definitions::{Decision, DefinitionSource, Definitions, Focus, Goal, Hasher, Idea, LeaderTrait, NamingLook, Operation, TokenOf};
use dataset::fold::Facts;
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Arg, Identities, Identity, Instance, NameSource, Names, Registration, State};
use replay_data::rows::{
    CapitulationRow, CountryAppearanceRow, CountryLinkRow, FactionMemberRow, LexicalTokenRow, LocalPlayerRow, PoliticalPartyRow, PoliticsRow, StateRow, TableId, TagNameRow, WarLendLeaseHistoryRow, WarNameRuleRow,
    WarOverviewCountryRow, WarOwnedRelationRow, WarParticipationRow, WarRelationGoalRow, WarRelationRow,
};
use replay_data::war_participation::share;
use timeline::Span;
use views::{Base, OptionValue, Program, Read, Side, Slice, Window, WindowSide};
use widget_data::date::format_day;
use widget_data::model::{Cell, Paint, RowKey};
use widget_data::{Fixed, TextValue, Value};
use widget_models::table::{TableCell, TipFigure, TipLine};

use crate::contribution_measure::{MEASURE_VIEW, NO_WAR};
use crate::contribution_sides::{CAPITULATED, JOINED, LEFT, NO_PARTICIPANTS, PARTICIPATION_IS_A_SHARE, SIDES_MEASURES, SIDES_VIEW};
use crate::contributions::{self, NO_ORIENTATION, fixed5};
use crate::war_choice::WAR_CHOICES;
use crate::war_history::{self, WAR_LABELS};

#[derive(Clone, Copy)]
struct Variant {
    ids: u32,
    factors: bool,
}

const ORDINARY: Variant = Variant { ids: 500, factors: true };
const COUNT: u32 = 6;
const LAST: u32 = 79;
const UNREAD_PARTICIPATION: std::ops::Range<u32> = 44..47;
const LEND_FACTOR: i64 = 50_000;
const CLAIM_TOKEN: u32 = 7;
const VALE: u32 = 11;

fn tag(slot: u32) -> String {
    format!("X{slot:02}")
}

fn key(war: &str, slot: u32) -> String {
    format!("{war}:{}#{slot}", tag(slot))
}

fn id(variant: Variant, slot: u32) -> u32 {
    variant.ids + slot
}

fn wars(h: u32) -> Vec<(u32, u32, i32)> {
    let mut wars = Vec::new();
    if (10..=47).contains(&h) || h >= 55 {
        let start = if h >= 55 { 55 } else { 10 };
        wars.extend([(0, 2, start), (1, 2, start), (4, 2, start)]);
    }
    if (30..=41).contains(&h) || h >= 55 {
        let start = if h >= 55 { 55 } else { 30 };
        wars.extend([(0, 3, start), (2, 3, start)]);
    }
    wars
}

fn equipment(from: u32) -> i64 {
    100_000 * i64::from(from + 1)
}

fn participation(variant: Variant, h: u32) -> Vec<WarParticipationRow> {
    let mut rows = Vec::new();
    for (a, b, _) in wars(h) {
        for (direction, (from, to)) in [(0, (a, b)), (1, (b, a))] {
            rows.push(WarParticipationRow {
                war_first: id(variant, a),
                war_second: id(variant, b),
                direction,
                first_country: id(variant, from),
                second_country: id(variant, to),
                equipment_damage: equipment(from),
                casualties: if (from, to) == (0, 2) { 50_000 } else { 0 },
                unknown_casualties: if (from, to) == (1, 2) { 20_000 } else { 0 },
                ..WarParticipationRow::default()
            });
        }
    }
    rows
}

struct Localised;

const TEXTS: [(&str, &str); 2] = [("zq_claim_war", "$FIRST$ claim on $STATE$"), ("zq_war", "$FIRST$ against $SECOND$")];

impl NameSource for Localised {
    fn lookup(&self, key: &str) -> Result<Option<String>, String> {
        Ok(TEXTS.iter().find(|(held, _)| *held == key).map(|(_, text)| (*text).to_owned()))
    }

    fn format(&self, key: &str, args: &[(&str, Arg<'_>)]) -> Result<Option<String>, String> {
        Ok(self.lookup(key)?.map(|mut text| {
            for (name, arg) in args {
                if let Arg::Text(value) = arg {
                    text = text.replace(&format!("${name}$"), value);
                }
            }
            text
        }))
    }

    fn digest(&self, hash: &mut Hasher) {
        hash.update(b"zq-contrib-names");
    }
}

struct Defines;

impl DefinitionSource for Defines {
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

    fn define_fixed5(&self, section: &str, name: &str) -> Result<i64, String> {
        match (section, name) {
            ("NMilitary", "WAR_SCORE_LEND_LEASE_GIVEN_IC_FACTOR") => Ok(LEND_FACTOR),
            ("NMilitary", _) if name.starts_with("WAR_SCORE_LEND_LEASE_") => Ok(0),
            _ => Err(format!("{section}.{name} is not defined")),
        }
    }

    fn country_name_with(&self, chain: &[NamingLook], suffix: &str) -> Result<String, String> {
        let look = chain.first().ok_or("no country")?;
        let group = look.ruling_group.as_deref().map(String::from_utf8_lossy).unwrap_or_default();
        Ok(format!("{}-{group}{}", look.tag, suffix.to_ascii_lowercase()))
    }

    fn war_goal_name_prefix(&self, goal_type: &str) -> Result<String, String> {
        match goal_type {
            "zq_claim" => Ok("zq_claim_war".to_owned()),
            _ => Err(format!("war goal type {goal_type:?} is absent from the recorded content")),
        }
    }

    fn digest(&self, hash: &mut Hasher) {
        hash.update(b"zq-contrib-defines");
    }
}

fn campaign(variant: Variant) -> Campaign {
    let recording = recording(1, |synthetic, h| {
        let all: Vec<u32> = (0..COUNT).collect();
        snapshot(synthetic, TableId::TagHolders, &all.iter().map(|&slot| holder(&tag(slot), slot, slot, id(variant, slot))).collect::<Vec<_>>());
        snapshot(synthetic, TableId::TagNames, &all.iter().map(|&slot| TagNameRow { number: slot, tag: tag(slot).into_bytes() }).collect::<Vec<_>>());
        snapshot(synthetic, TableId::CountryLinks, &all.iter().map(|&slot| CountryLinkRow { id: id(variant, slot), canonical_slot: slot }).collect::<Vec<_>>());
        snapshot(synthetic, TableId::LocalPlayer, &[LocalPlayerRow { country: id(variant, 0), observer_country: 0 }]);
        snapshot(synthetic, TableId::WarNameRules, &[WarNameRuleRow { index: 0, prefix: b"zq_war".to_vec(), viewpoint: id(variant, 0) }]);
        snapshot(synthetic, TableId::FactionMembers, &[] as &[FactionMemberRow]);
        let scores: Vec<WarOverviewCountryRow> = all.iter().map(|&slot| WarOverviewCountryRow { country: id(variant, slot), major: 1, divisions: 10, factories: 10, view_subject: 0, score_available: 1 }).collect();
        snapshot(synthetic, TableId::WarOverviewCountries, &scores);
        let relations: Vec<WarRelationRow> = wars(h)
            .into_iter()
            .map(|(a, b, start)| WarRelationRow { first_country: id(variant, a), second_country: id(variant, b), start_hour: start, first_was_instigator: 1, ..WarRelationRow::default() })
            .collect();
        snapshot(synthetic, TableId::WarRelations, &relations);
        let mut ordinals: BTreeMap<u32, u32> = BTreeMap::new();
        let mut owned = Vec::new();
        let mut goals = Vec::new();
        for (a, b, _) in wars(h) {
            for owner in [a, b] {
                let ordinal = ordinals.entry(owner).or_default();
                let claimed = owner == 0 && b == 2;
                owned.push(WarOwnedRelationRow {
                    owner: id(variant, owner),
                    ordinal: *ordinal,
                    first_country: id(variant, a),
                    second_country: id(variant, b),
                    first_goal_count: u32::from(claimed),
                    ..WarOwnedRelationRow::default()
                });
                if claimed {
                    goals.push(WarRelationGoalRow {
                        owner: id(variant, owner),
                        relation_ordinal: *ordinal,
                        side: 0,
                        ordinal: 0,
                        resolved: 1,
                        type_token: CLAIM_TOKEN,
                        state_count: 1,
                        first_state: VALE,
                        ..WarRelationGoalRow::default()
                    });
                }
                *ordinal += 1;
            }
        }
        snapshot(synthetic, TableId::WarOwnedRelations, &owned);
        snapshot(synthetic, TableId::WarRelationGoals, &goals);
        snapshot(synthetic, TableId::LexicalTokens, &[LexicalTokenRow { token: CLAIM_TOKEN, literal: b"zq_claim".to_vec() }]);
        snapshot(synthetic, TableId::States, &[StateRow { id: VALE, custom_name: b"Kestrel Vale".to_vec(), ..StateRow::default() }]);
        snapshot(synthetic, TableId::CountryAppearance, &all.iter().map(|&slot| CountryAppearanceRow { country: id(variant, slot), ..CountryAppearanceRow::default() }).collect::<Vec<_>>());
        snapshot(synthetic, TableId::Politics, &all.iter().map(|&slot| PoliticsRow { country: id(variant, slot), ruling_party: Some(1), ..PoliticsRow::default() }).collect::<Vec<_>>());
        snapshot(synthetic, TableId::PoliticalParties, &all.iter().map(|&slot| PoliticalPartyRow { country: id(variant, slot), id: 1, is_ruling: 1, token: b"neutral".to_vec(), ..PoliticalPartyRow::default() }).collect::<Vec<_>>());
        snapshot(synthetic, TableId::Autonomy, &[] as &[replay_data::rows::AutonomyRow]);
        let caps = if h >= 40 { vec![CapitulationRow { country: id(variant, 3), capitulated: 1, capitulated_hour: 40, ..CapitulationRow::default() }] } else { Vec::new() };
        snapshot(synthetic, TableId::Capitulation, &caps);
        if !UNREAD_PARTICIPATION.contains(&h) {
            snapshot(synthetic, TableId::WarParticipation, &participation(variant, h));
        }
        let histories = if h >= 10 { vec![WarLendLeaseHistoryRow { country: id(variant, 1), target: id(variant, 0), industry_sent: 300_000, ..WarLendLeaseHistoryRow::default() }] } else { Vec::new() };
        snapshot(synthetic, TableId::WarLendLeaseHistories, &histories);
    });
    let last = i32::try_from(LAST).unwrap();
    let mut identities = Identities::default();
    identities.known(0, last);
    for slot in 0..COUNT {
        identities.push(&tag(slot), 0, Identity { name: TextValue::Known(widget_data::Text::new(format!("Realm {slot}")).unwrap()), paint: Paint::Series(slot as u8), art: None });
    }
    let stretches = vec![(0, 0, 49), (0, 55, last)];
    let tenures = Arc::new(dataset::tenures::Tenures::read(&recording, &stretches));
    let facts = if variant.factors {
        Facts {
            identities: Arc::new(identities),
            names: Arc::new(Names::with_source(Arc::new(Localised))),
            definitions: Arc::new(Definitions::with_source(Arc::new(Defines))),
            tenures,
            ..Facts::default()
        }
    } else {
        Facts::default()
    };
    Campaign { facts, recording, stretches, span: Span::new(0, last).unwrap(), witnessed: BTreeMap::new() }
}

fn defaults() -> Instance {
    contributions::CONTRIBUTIONS.instance(contributions::CONTRIBUTIONS.defaults())
}

fn label_defaults() -> Instance {
    WAR_LABELS.instance(WAR_LABELS.defaults())
}

fn registration() -> Registration {
    Registration::Chain(&contributions::DATASET)
}

fn states(variant: Variant) -> BTreeMap<i32, State> {
    dataset_fixtures::states(&campaign(variant), registration(), &defaults())
}

fn label_states(variant: Variant) -> BTreeMap<i32, State> {
    dataset_fixtures::states(&campaign(variant), Registration::Chain(&war_history::LABELS), &label_defaults())
}

fn cell<'s>(state: &'s State, row: &str, column: &str) -> Option<&'s Cell> {
    let t = &state.table;
    Some(t.cell(t.position(&RowKey::from(row))?, t.column(column)?))
}

fn number(n: i128) -> Cell {
    Cell::Value(Value::known(Fixed::integer(n)))
}

fn not_recorded(cell: Option<&Cell>) -> Option<String> {
    match cell? {
        Cell::Value(Value::NotRecorded(why)) => Some(why.as_str().to_owned()),
        _ => None,
    }
}

fn text(cell: Option<&Cell>) -> Option<String> {
    cell?.text().and_then(TextValue::text).map(|t| t.as_str().to_owned())
}

#[test]
fn war_contributions_list_each_wars_members_with_their_side_and_scores_hour_by_hour() {
    let hours = states(ORDINARY);
    let at = |h: i32| hours.get(&h).unwrap_or_else(|| panic!("no state at hour {h}"));
    assert_eq!(at(5).missing, None);
    assert!(at(5).table.rows().is_empty(), "at peace before any war the viewpoint has no row");
    let ten = at(12);
    assert_eq!(text(cell(ten, &key("10.0", 4), "war")).as_deref(), Some("10.0"), "a war is named by the hour it was first grouped and its number");
    assert_eq!(cell(ten, &key("10.0", 1), "side"), Some(&number(0)), "an ally fighting the same enemy is on the viewpoint's side");
    assert_eq!(cell(ten, &key("10.0", 2), "side"), Some(&number(1)));
    assert_eq!(cell(ten, &key("10.0", 0), "attacks"), Some(&number(1)), "the representative's instigator is on the viewpoint's side");
    assert_eq!(cell(ten, &key("10.0", 2), "attacks"), Some(&number(0)));
    assert_eq!(cell(ten, &key("10.0", 0), "participants"), Some(&number(4)));
    assert_eq!(cell(ten, &key("10.0", 0), "active"), Some(&number(1)));
    assert_eq!(cell(ten, &key("10.0", 0), "as-of"), Some(&number(12)));
    assert_eq!(cell(ten, &key("10.0", 4), "slot"), Some(&number(4)));
    assert_eq!(cell(ten, &key("10.0", 1), "equipment-damage"), Some(&Cell::Value(fixed5(equipment(1)))), "a member scores against the enemies it fights");
    assert_eq!(cell(ten, &key("10.0", 2), "equipment-damage"), Some(&Cell::Value(fixed5(3 * equipment(2)))), "summed over every enemy of the side it fights");
    assert_eq!(cell(ten, &key("10.0", 1), "lend-lease-sent"), Some(&Cell::Value(fixed5(300_000 * LEND_FACTOR / 100_000))), "deliveries to an ally not at war with it count, weighted by the recording's defines");
    assert_eq!(cell(ten, &key("10.0", 1), "unknown-casualties"), Some(&Cell::Value(fixed5(20_000))));
    let totals = [equipment(0) + 50_000, equipment(1) + 150_000 + 20_000, equipment(4)];
    assert_eq!(cell(ten, &key("10.0", 1), "score"), Some(&Cell::Value(fixed5(totals[1]))));
    assert_eq!(cell(ten, &key("10.0", 4), "participation"), Some(&Cell::Value(fixed5(share(totals[2], totals)))), "participation is the member's share of its side's scores");
    assert!(ten.table.position(&RowKey::from(key("10.0", 3).as_str())).is_none(), "a country in no war of the viewpoint has no row");
    let both = at(40);
    assert_eq!(text(cell(both, &key("30.0", 3), "war")).as_deref(), Some("30.0"), "a later war is a war of its own");
    assert_eq!(text(cell(both, &key("10.0", 4), "war")).as_deref(), Some("10.0"), "the first war keeps its name while its relations go on");
    let ended_second = at(42);
    assert_eq!(cell(ended_second, &key("30.0", 3), "active"), Some(&number(0)), "an ended war is carried as inactive");
    assert_eq!(cell(ended_second, &key("30.0", 3), "as-of"), Some(&number(41)), "with as-of fixed at its last observed hour");
    assert_eq!(cell(ended_second, &key("30.0", 3), "equipment-damage"), Some(&Cell::Value(fixed5(equipment(3)))), "and keeps its last recorded figures");
    assert_eq!(cell(ended_second, &key("10.0", 0), "active"), Some(&number(1)), "while ongoing wars stay active");
    let unread = at(45);
    assert!(not_recorded(cell(unread, &key("10.0", 1), "equipment-damage")).is_some_and(|why| why.contains("not recorded")), "an unread ledger leaves the active war's members, each measure not recorded with why");
    assert_eq!(cell(unread, &key("10.0", 1), "side"), Some(&number(0)), "the war and its sides stay known");
    assert_eq!(cell(unread, &key("30.0", 3), "equipment-damage"), Some(&Cell::Value(fixed5(equipment(3)))), "while an already-ended war keeps its last figures");
    let peace = at(48);
    assert_eq!(peace.missing, None);
    assert_eq!(cell(peace, &key("10.0", 4), "active"), Some(&number(0)), "at peace both wars carry their last figures");
    assert_eq!(cell(peace, &key("10.0", 4), "as-of"), Some(&number(47)));
    assert_eq!(cell(peace, &key("30.0", 3), "as-of"), Some(&number(41)));
    assert!(hours.get(&52).is_none_or(|state| state.missing.is_some()), "the gap shows nothing");
    let after = at(60);
    assert_eq!(text(cell(after, &key("55.0", 4), "war")).as_deref(), Some("55.0"), "a recording gap starts the war anew, never invented history");
    assert_eq!(text(cell(after, &key("55.1", 3), "war")).as_deref(), Some("55.1"));
    assert_eq!(cell(after, &key("55.0", 4), "active"), Some(&number(1)));
    assert_eq!(cell(after, &key("10.0", 4), "active"), Some(&number(0)), "pre-gap ended wars survive across the gap");
    assert_eq!(cell(after, &key("10.0", 4), "as-of"), Some(&number(47)));
}

#[test]
fn war_contributions_without_the_lend_lease_defines_name_why() {
    let hours = states(Variant { factors: false, ..ORDINARY });
    let why = not_recorded(cell(&hours[&20], &key("10.0", 1), "equipment-damage")).expect("a measure is not recorded without the defines");
    assert!(why.contains("lend-lease rule"), "the missing define is named: {why}");
    assert_eq!(cell(&hours[&20], &key("10.0", 1), "side"), Some(&number(0)));
    assert!(NO_ORIENTATION.contains("not recorded"));
}

#[test]
fn war_contributions_are_keyed_by_war_and_slot_a_function_of_the_recording_and_pinned() {
    let registration = registration();
    let instance = defaults();
    let stored = |variant: Variant| dataset_fixtures::folded(&campaign(variant), registration, &instance);
    assert_eq!(stored(Variant { ids: 900, ..ORDINARY }), stored(ORDINARY), "countries are named through their slots, so other ids store the same bytes");
    let ordinary = campaign(ORDINARY);
    dataset_fixtures::shapes::property(&ordinary, registration, &instance, 16).unwrap();
}

#[test]
fn by_measure_shows_facing_sides_war_and_viewpoint_choice_ended_wars_and_as_of() {
    let view = &MEASURE_VIEW;
    assert_eq!((view.kind, view.view, view.title, view.label), ("war-contribution", "measure", "War Contribution", "By Measure"));
    assert_eq!(view.hosted(), Ok(()));
    let Program::BarsAt(project) = view.program else { panic!("by measure is bars") };
    let hours = states(ORDINARY);
    let labels = label_states(ORDINARY);
    let side_at = |h: i32| [Side::Read(Arc::new(labels[&h].clone()))];

    let listed = views::choices::listed(&WAR_CHOICES, &labels[&42]);
    assert_eq!(
        listed.iter().map(|item| (item.key.as_str(), item.label.as_str())).collect::<Vec<_>>(),
        [("30.0", "X00-neutral_adj against X03-neutral_adj"), ("10.0", "X00-neutral_adj claim on Kestrel Vale")],
        "war choices read wars.war-labels keyed by war id and skip capitulation rows"
    );

    let s40 = side_at(40);
    let b40 = views::Beside::new(view.beside(), &s40);
    let options = view.options(Vec::new()).unwrap();
    let model = project(&options, &hours[&40], &dataset::rows::population(&hours[&40]), &b40, 40).unwrap();
    assert_eq!(model.spec.0.form, widget_models::bars::Form::Split, "sides face each other");
    let keys: Vec<&str> = model.rows.rows().iter().map(|row| row.key.as_str()).collect();
    assert_eq!(keys, [key("10.0", 4).as_str(), key("10.0", 1).as_str(), key("10.0", 0).as_str()], "main war attackers on the left, largest part first");
    let opp = model.rows.column(widget_models::bars::col::OPP).unwrap();
    assert_eq!(model.rows.cell(0, opp).key().map(RowKey::as_str), Some(key("10.0", 2).as_str()), "defenders face them on the right");
    let action = model.rows.column(widget_models::bars::col::ACTION).unwrap();
    assert!((0..model.rows.len()).all(|row| model.rows.cell(row, action).text().is_none()), "a pair row opens no popup: its bars and hover already show each member's contribution, so a click shows the country");
    let value = model.rows.column(widget_models::bars::col::VALUE).unwrap();
    let whole = 3 * equipment(2) + equipment(0) + equipment(1) + equipment(4);
    let expected = game_model::war_overview::permyriad(i128::from(equipment(4)), i128::from(whole)).unwrap();
    assert_eq!(model.rows.cell(0, value).value().and_then(Value::measured), Some(Fixed::new(i128::from(expected), 4).unwrap()), "a member's share of the whole war's measure");
    assert!(model.spec.0.caption_right.as_deref().is_some_and(|text| text.contains("Realm 0") && text.contains("Realm 2")), "caption_right names both sides' shares: {:?}", model.spec.0.caption_right);
    let fact = |label: &str| model.rows.columns().iter().position(|c| &*c.label == label).map(|at| model.rows.cell(0, at).value().cloned());
    assert_eq!(fact("Attackers"), Some(Some(Value::known(Fixed::new(i128::from(equipment(4)), 5).unwrap()))), "the left bar's recorded amount is a hover fact beside its share");
    assert!(matches!(fact("Defenders"), Some(Some(Value::Known(_)))), "and the right bar's, named by its side");

    let casualties = view.options([("measure".to_owned(), OptionValue::Choice(Arc::from("casualties")))]).unwrap();
    let model = project(&casualties, &hours[&40], &dataset::rows::population(&hours[&40]), &b40, 40).unwrap();
    let row = model.rows.position(&RowKey::from(key("10.0", 1).as_str())).unwrap();
    assert!(matches!(model.rows.cell(row, value).value(), Some(Value::Partial { .. })), "unattributed casualties make the share partial");

    let by_war = view.options([("war".to_owned(), OptionValue::Row(Some(Arc::from("30.0"))))]).unwrap();
    let model = project(&by_war, &hours[&40], &dataset::rows::population(&hours[&40]), &b40, 40).unwrap();
    assert_eq!(model.rows.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), [key("30.0", 0).as_str()]);
    assert_eq!(model.rows.cell(0, opp).key().map(RowKey::as_str), Some(key("30.0", 3).as_str()));

    let by_viewpoint = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("X03"))))]).unwrap();
    let model = project(&by_viewpoint, &hours[&40], &dataset::rows::population(&hours[&40]), &b40, 40).unwrap();
    assert_eq!(model.rows.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), [key("30.0", 0).as_str()], "choosing X03 as viewpoint picks war 30.0");

    let bystander = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("X05"))))]).unwrap();
    assert!(
        project(&bystander, &hours[&40], &dataset::rows::population(&hours[&40]), &b40, 40).unwrap_err() == crate::war_choice::unrecorded_here(None),
        "a country in none of the player's wars has its wars not recorded, with the war chooser: the recording follows only the player's country's wars"
    );
    let mut countries = widget_data::model::Table::new(dataset::countries::COUNTRIES.columns.iter().map(|c| widget_data::model::Column::new(c.key, c.label)).collect());
    let named = |text: &str| Cell::Text(TextValue::Known(widget_data::Text::new(text).unwrap()));
    for (key, name, tag) in [("X00#0", "First Realm", "X00"), ("X05#5", "Fifth Republic", "X05")] {
        countries.push(RowKey::from(key), dataset::countries::COUNTRIES.columns.iter().map(|c| match c.key {
            "name" => named(name),
            "tag" => named(tag),
            _ => Cell::Empty,
        }).collect::<Vec<Cell>>()).unwrap();
    }
    let with_names = [Side::Read(Arc::new(labels[&40].clone())), Side::Read(Arc::new(dataset::testing::holders_of(&State::new(countries), 0)))];
    let named = project(&bystander, &hours[&40], &dataset::rows::population(&hours[&40]), &views::Beside::new(view.beside(), &with_names), 40).unwrap_err();
    assert!(named == crate::war_choice::unrecorded_here(Some("First Realm")), "and names the player's country, whose wars are the ones recorded, by its recorded name: {named:?}");
    let views::Blocked::NotHere(ask) = &named else { panic!("a not-recorded state with the war chooser: {named:?}") };
    assert_eq!((ask.title.as_deref(), ask.why.as_deref()), (Some(widget_data::body::STATE_NOT_RECORDED), Some("Only the wars First Realm has fought are recorded.")), "said once, as not recorded, never as \"has fought in no war\"");

    let s20 = side_at(20);
    let b20 = views::Beside::new(view.beside(), &s20);
    assert_eq!(
        project(&by_war, &hours[&20], &dataset::rows::population(&hours[&20]), &b20, 20).unwrap_err(),
        views::choices::chosen_gone(&crate::war_choice::WAR_OPTION, false),
        "before a chosen war begins, the named state says it is not at this hour"
    );

    let s48 = side_at(48);
    let b48 = views::Beside::new(view.beside(), &s48);
    let ended_main = project(&options, &hours[&48], &dataset::rows::population(&hours[&48]), &b48, 48).unwrap();
    assert!(ended_main.spec.0.caption_right.as_deref().is_some_and(|text| text.contains(&format!("As of {}", format_day(47)))), "at peace, the largest ended war is shown with As of: {:?}", ended_main.spec.0.caption_right);
    let ended_chosen = project(&by_war, &hours[&48], &dataset::rows::population(&hours[&48]), &b48, 48).unwrap();
    assert!(ended_chosen.spec.0.caption_right.as_deref().is_some_and(|text| text.contains(&format!("As of {}", format_day(41)))), "an explicitly chosen ended war keeps its own As of date");

    let s60 = side_at(60);
    let b60 = views::Beside::new(view.beside(), &s60);
    let across_gap = project(&by_war, &hours[&60], &dataset::rows::population(&hours[&60]), &b60, 60).unwrap();
    assert!(across_gap.spec.0.caption_right.as_deref().is_some_and(|text| text.contains(&format!("As of {}", format_day(41)))), "a chosen ended war stays readable after a later gap");

    let s5 = side_at(5);
    let b5 = views::Beside::new(view.beside(), &s5);
    assert_eq!(project(&options, &hours[&5], &dataset::rows::population(&hours[&5]), &b5, 5).unwrap_err(), views::choices::not_here(&crate::war_choice::WAR_OPTION, crate::war_choice::no_war()), "not being at war is said as a fact, with the war chooser beside it");
    assert_eq!(
        project(&bystander, &hours[&5], &dataset::rows::population(&hours[&5]), &b5, 5).unwrap_err(),
        views::choices::not_here(&crate::war_choice::WAR_OPTION, crate::war_choice::no_war()),
        "before the player's country fights, a chosen country gets the same words: only the player's wars are recorded"
    );
    assert!(NO_WAR.contains("player's country") && !NO_WAR.contains("broken out"), "no war of the player's country is all the recording can say, never that no war broke out anywhere: {NO_WAR}");
}

#[test]
fn sides_table_shows_two_panes_with_leads_ten_shares_totals_raw_tips_war_choice_and_as_of() {
    let view = &SIDES_VIEW;
    assert_eq!((view.kind, view.view, view.title, view.label, view.group), ("war-contribution", "sides", "War Contribution", "Sides", "Diplomacy"));
    assert_eq!(view.hosted(), Ok(()));
    let Program::Table(project) = view.program else { panic!("sides is a table") };
    let hours = states(ORDINARY);
    let labels = label_states(ORDINARY);
    let side_at = |h: i32| [Side::Read(Arc::new(labels[&h].clone()))];

    let s40 = side_at(40);
    let b40 = views::Beside::new(view.beside(), &s40);
    let options = view.options(Vec::new()).unwrap();
    let model = project(&options, &hours[&40], &dataset::rows::population(&hours[&40]), &b40, 40).unwrap();
    assert_eq!(model.spec().panes.len(), 2, "two panes, one per side");
    assert_eq!(model.spec().panes[0].title.text().map(widget_data::Text::as_str), Some("Realm 0"), "attacking side lead");
    assert_eq!(model.spec().panes[1].title.text().map(widget_data::Text::as_str), Some("Realm 2"), "defending side lead");
    assert_eq!(model.spec().title.as_deref(), Some("X00-neutral_adj claim on Kestrel Vale"), "active war title carries the localised war name");
    let col_keys: Vec<&str> = model.columns().iter().skip(1).map(|c| &*c.key).collect();
    let mut expected_cols = vec!["country"];
    expected_cols.extend(SIDES_MEASURES.iter().map(|(k, ..)| *k));
    assert_eq!(col_keys, expected_cols, "country plus the ten measures in old order");

    let member_row = model.rows().position(&RowKey::from(format!("0:{}", key("10.0", 1)).as_str())).unwrap();
    let info = model.rows().info(member_row);
    assert_eq!(info.pane, Some(0));
    assert_eq!(info.tips.len(), 11, "each member's tooltip holds all ten raw recorded amounts and when it joined");
    assert_eq!(info.tips[10], TipLine::text(JOINED, TextValue::NotRecorded(dataset::rows::reason(NO_PARTICIPANTS))), "the war's participants not read leave the joining not recorded, never a guess");
    assert!(info.detail.is_none(), "a member row opens no popup: its hover is the summary");

    let camp = campaign(ORDINARY);
    let history = dataset_fixtures::history(&camp, Registration::Stream(&war_history::HISTORY), &war_history::PARTICIPANTS.instance(war_history::PARTICIPANTS.defaults()));
    let window = Window::new(Base::History { from: 0 }, 0, 48, crate::war_histories_tests::gains(&history, 48));
    let window_reads = [Read { dataset: &war_history::PARTICIPANTS, params: &[] }];
    let tips_at = |options: &views::Options, h: i32, row: &str| {
        let sides = side_at(h);
        let windows = [WindowSide::Read(Slice { window: Arc::clone(&window), through: h })];
        let beside = views::Beside::with_windows(view.beside(), &sides, &window_reads, &windows);
        let model = project(options, &hours[&h], &dataset::rows::population(&hours[&h]), &beside, h).unwrap();
        let at = model.rows().position(&RowKey::from(row)).unwrap_or_else(|| panic!("{row} at hour {h}"));
        model.rows().info(at).tips[10..].iter().map(|tip| (tip.label.to_string(), tip.figure.clone())).collect::<Vec<_>>()
    };
    let dated = |h: i32| TipFigure::Text(TextValue::Known(widget_data::Text::new(widget_data::date::format_date_time(h)).unwrap()));
    assert_eq!(tips_at(&options, 40, &format!("0:{}", key("10.0", 1))), [(JOINED.to_owned(), dated(10))], "a member still in the war gives the hour it joined and no leaving");
    let fallen = history.runs().iter().find(|run| run.lane == crate::war_choice::rank("30.0") && war_history::run_slot(run.key) == 3).expect("the fallen member's run");
    let left = fallen.end.expect("the fallen member left the war");
    assert_eq!(
        tips_at(&view.options([("war".to_owned(), OptionValue::Row(Some(Arc::from("30.0"))))]).unwrap(), 48, &format!("1:{}", key("30.0", 3))),
        [(JOINED.to_owned(), dated(30)), (LEFT.to_owned(), dated(left)), (CAPITULATED.to_owned(), dated(40))],
        "a member of an ended war gives when it joined, left and capitulated, as the popup it replaces did"
    );
    let part_col = model.column("participation").unwrap();
    let eq_col = model.column("equipment-damage").unwrap();
    assert!(matches!(model.rows().cell(member_row, eq_col), TableCell::Figure(fig) if fig.bar.is_some()), "share cells carry bar fractions");

    let total0 = model.rows().position(&RowKey::from("total:0")).unwrap();
    assert!(model.rows().info(total0).total);
    assert!(matches!(model.rows().cell(total0, part_col).value(), Some(Value::NotApplicable(why)) if why.as_str() == PARTICIPATION_IS_A_SHARE), "participation total is not applicable");
    let side0_eq = equipment(0) + equipment(1) + equipment(4);
    let side1_eq = 3 * equipment(2);
    let expected_side0 = game_model::war_overview::permyriad(i128::from(side0_eq), i128::from(side0_eq + side1_eq)).unwrap();
    assert_eq!(model.rows().cell(total0, eq_col).value().and_then(Value::measured), Some(Fixed::new(i128::from(expected_side0), 4).unwrap()), "pane total shows the side's share of the war");

    let by_war = view.options([("war".to_owned(), OptionValue::Row(Some(Arc::from("30.0"))))]).unwrap();
    let s48 = side_at(48);
    let b48 = views::Beside::new(view.beside(), &s48);
    let ended = project(&by_war, &hours[&48], &dataset::rows::population(&hours[&48]), &b48, 48).unwrap();
    assert_eq!(
        ended.spec().title.as_deref(),
        Some(format!("X00-neutral_adj against X03-neutral_adj · As of {}", format_day(41)).as_str()),
        "ended war title carries the war name and As of date"
    );
    assert_eq!(ended.spec().panes[1].title.text().map(widget_data::Text::as_str), Some("Realm 3"));

    let by_viewpoint = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("X03"))))]).unwrap();
    let vp = project(&by_viewpoint, &hours[&48], &dataset::rows::population(&hours[&48]), &b48, 48).unwrap();
    assert_eq!(vp.spec().panes[1].title.text().map(widget_data::Text::as_str), Some("Realm 3"), "viewpoint X03 follows its ended war 30.0");

    let s20 = side_at(20);
    let b20 = views::Beside::new(view.beside(), &s20);
    assert_eq!(
        project(&by_war, &hours[&20], &dataset::rows::population(&hours[&20]), &b20, 20).unwrap_err(),
        views::choices::chosen_gone(&crate::war_choice::WAR_OPTION, false)
    );
}
