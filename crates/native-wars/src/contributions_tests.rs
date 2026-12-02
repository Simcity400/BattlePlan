use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::fold::Facts;
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Instance, Registration, State};
use replay_data::rows::{
    CountryLinkRow, FactionMemberRow, LocalPlayerRow, TableId, TagNameRow, WarLendLeaseHistoryRow, WarNameRuleRow, WarOverviewCountryRow, WarOwnedRelationRow, WarParticipationRow, WarRelationRow,
};
use replay_data::war_participation::share;
use timeline::Span;
use views::{OptionValue, Program};
use widget_core::model::{Cell, RowKey};
use widget_core::{Fixed, TextValue, Value};

use crate::contribution_measure::{MEASURE_VIEW, NO_WAR};
use crate::contributions::{self, NO_ORIENTATION, fixed5};

#[derive(Clone, Copy)]
struct Variant {
    ids: u32,
    factors: bool,
}

const ORDINARY: Variant = Variant { ids: 500, factors: true };
const COUNT: u32 = 6;
const LAST: u32 = 79;
const CUTS: [i32; 2] = [25, 62];
const UNREAD_PARTICIPATION: std::ops::Range<u32> = 44..47;
const LEND_FACTOR: i64 = 50_000;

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
    if h >= 10 {
        wars.extend([(0, 2, 10), (1, 2, 10), (4, 2, 10)]);
    }
    if h >= 30 {
        wars.extend([(0, 3, 30), (2, 3, 30)]);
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
        for (a, b, _) in wars(h) {
            for owner in [a, b] {
                let ordinal = ordinals.entry(owner).or_default();
                owned.push(WarOwnedRelationRow { owner: id(variant, owner), ordinal: *ordinal, first_country: id(variant, a), second_country: id(variant, b), ..WarOwnedRelationRow::default() });
                *ordinal += 1;
            }
        }
        snapshot(synthetic, TableId::WarOwnedRelations, &owned);
        if !UNREAD_PARTICIPATION.contains(&h) {
            snapshot(synthetic, TableId::WarParticipation, &participation(variant, h));
        }
        let histories = if h >= 10 { vec![WarLendLeaseHistoryRow { country: id(variant, 1), target: id(variant, 0), industry_sent: 300_000, ..WarLendLeaseHistoryRow::default() }] } else { Vec::new() };
        snapshot(synthetic, TableId::WarLendLeaseHistories, &histories);
    });
    let facts = if variant.factors { Facts { definitions: Arc::new(dataset::definitions::Definitions::with_source(Arc::new(Defines))), ..Facts::default() } } else { Facts::default() };
    let last = i32::try_from(LAST).unwrap();
    Campaign { facts, recording, stretches: vec![(0, 0, 49), (0, 55, last)], span: Span::new(0, last).unwrap(), witnessed: BTreeMap::new() }
}

struct Defines;

impl dataset::definitions::DefinitionSource for Defines {
    fn idea(&self, _: &str) -> Result<Option<dataset::definitions::Idea>, String> {
        Ok(None)
    }

    fn idea_category(&self, _: &str) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn decision(&self, _: &str) -> Result<Option<dataset::definitions::Decision>, String> {
        Ok(None)
    }

    fn focus(&self, _: &str) -> Result<Option<dataset::definitions::Focus>, String> {
        Ok(None)
    }

    fn faction_template(&self, _: &str, _: &mut dataset::definitions::TokenOf<'_>) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn faction_goal(&self, _: &str, _: &mut dataset::definitions::TokenOf<'_>) -> Result<Option<dataset::definitions::Goal>, String> {
        Ok(None)
    }

    fn leader_trait(&self, _: u32) -> Result<Option<dataset::definitions::LeaderTrait>, String> {
        Ok(None)
    }

    fn operation(&self, _: &str) -> Result<Option<dataset::definitions::Operation>, String> {
        Ok(None)
    }

    fn define_fixed5(&self, section: &str, name: &str) -> Result<i64, String> {
        match (section, name) {
            ("NMilitary", "WAR_SCORE_LEND_LEASE_GIVEN_IC_FACTOR") => Ok(LEND_FACTOR),
            ("NMilitary", _) if name.starts_with("WAR_SCORE_LEND_LEASE_") => Ok(0),
            _ => Err(format!("{section}.{name} is not defined")),
        }
    }

    fn digest(&self, _: &mut dataset::definitions::Hasher) {}
}

fn defaults() -> Instance {
    contributions::CONTRIBUTIONS.instance(contributions::CONTRIBUTIONS.defaults())
}

fn registration() -> Registration {
    Registration::Chain(&contributions::DATASET)
}

fn states(variant: Variant) -> BTreeMap<i32, State> {
    bake::testing::states(&campaign(variant), registration(), &defaults())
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
    assert!(at(5).table.rows().is_empty(), "at peace the viewpoint has no war and no row");
    let ten = at(12);
    assert_eq!(text(cell(ten, &key("10.0", 4), "war")).as_deref(), Some("10.0"), "a war is named by the hour it was first grouped and its number");
    assert_eq!(cell(ten, &key("10.0", 1), "side"), Some(&number(0)), "an ally fighting the same enemy is on the viewpoint's side");
    assert_eq!(cell(ten, &key("10.0", 2), "side"), Some(&number(1)));
    assert_eq!(cell(ten, &key("10.0", 0), "attacks"), Some(&number(1)), "the representative's instigator is on the viewpoint's side");
    assert_eq!(cell(ten, &key("10.0", 2), "attacks"), Some(&number(0)));
    assert_eq!(cell(ten, &key("10.0", 0), "participants"), Some(&number(4)));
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
    let unread = at(45);
    assert!(not_recorded(cell(unread, &key("10.0", 1), "equipment-damage")).is_some_and(|why| why.contains("not recorded")), "an unread ledger leaves the members, each measure not recorded with why");
    assert_eq!(cell(unread, &key("10.0", 1), "side"), Some(&number(0)), "the war and its sides stay known");
    assert!(hours.get(&52).is_none_or(|state| state.missing.is_some()), "the gap shows nothing");
    let after = at(60);
    assert_eq!(text(cell(after, &key("55.0", 4), "war")).as_deref(), Some("55.0"), "a recording gap starts the war anew, never invented history");
    assert_eq!(text(cell(after, &key("55.1", 3), "war")).as_deref(), Some("55.1"));
}

#[test]
fn war_contributions_without_the_lend_lease_defines_name_why() {
    let hours = states(Variant { factors: false, ..ORDINARY });
    let why = not_recorded(cell(&hours[&20], &key("10.0", 1), "equipment-damage")).expect("a measure is not recorded without the defines");
    assert!(why.contains("WAR_SCORE_LEND_LEASE"), "the missing define is named: {why}");
    assert_eq!(cell(&hours[&20], &key("10.0", 1), "side"), Some(&number(0)));
    assert!(NO_ORIENTATION.contains("not recorded"));
}

#[test]
fn war_contributions_are_keyed_by_war_and_slot_a_function_of_the_recording_and_pinned() {
    let registration = registration();
    let instance = defaults();
    let stored = |variant: Variant| bake::testing::stored_digest(&campaign(variant), registration, &instance, &CUTS);
    assert_eq!(stored(Variant { ids: 900, ..ORDINARY }), stored(ORDINARY), "countries are named through their slots, so other ids store the same bytes");
    let ordinary = campaign(ORDINARY);
    bake::testing::check_dataset(&ordinary, registration, &instance, &CUTS).unwrap();
    bake::carried::check_dataset(&ordinary, registration, &instance, &CUTS).unwrap();
    bake::testing::check_dataset(&bake::testing::fixed_campaign(), registration, &instance, &[50, 120]).unwrap();
    bake::testing::assert_pin(&ordinary, registration, &instance, &CUTS, 1, "9417 bytes c39ac71fa68cfed3f3db57a1d7a43c026b6539a730be021e23bd938643957fe1");
}

#[test]
fn by_measure_shows_each_members_share_of_the_main_war_under_its_side() {
    let view = &MEASURE_VIEW;
    assert_eq!((view.kind, view.view, view.title, view.label), ("war-contribution", "measure", "War contribution", "By measure"));
    assert_eq!(view.hosted(), Ok(()));
    let Program::BarsAt(project) = view.program else { panic!("by measure is bars") };
    let hours = states(ORDINARY);
    let state = &hours[&40];
    let beside = views::Beside::new(view.beside(), &[]);
    let options = view.options(Vec::new()).unwrap();
    let model = project(&options, state, &dataset::rows::population(state), &beside, 40).unwrap();
    let keys: Vec<&str> = model.rows.rows().iter().map(|row| row.key.as_str()).collect();
    assert_eq!(keys, ["side:0", key("10.0", 4).as_str(), key("10.0", 1).as_str(), key("10.0", 0).as_str(), "side:1", key("10.0", 2).as_str()], "the main war is the one with most participants; each side's largest part first");
    let value = model.rows.column(widget_bars::col::VALUE).unwrap();
    let whole = 3 * equipment(2) + equipment(0) + equipment(1) + equipment(4);
    let expected = game_model::war_overview::permyriad(i128::from(equipment(4)), i128::from(whole)).unwrap();
    assert_eq!(model.rows.cell(1, value).value().and_then(Value::measured), Some(Fixed::new(i128::from(expected), 4).unwrap()), "a member's share of the whole war's measure");
    let chosen = view.options([("measure".to_owned(), OptionValue::Choice(Arc::from("casualties")))]).unwrap();
    let model = project(&chosen, state, &dataset::rows::population(state), &beside, 40).unwrap();
    let row = model.rows.position(&RowKey::from(key("10.0", 1).as_str())).unwrap();
    assert!(matches!(model.rows.cell(row, value).value(), Some(Value::Partial { .. })), "unattributed casualties make the share partial");
    let peace = &hours[&5];
    assert_eq!(project(&options, peace, &dataset::rows::population(peace), &beside, 5).unwrap_err(), NO_WAR);
}
