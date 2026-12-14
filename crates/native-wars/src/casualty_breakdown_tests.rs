use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::definitions::{Decision, DefinitionSource, Definitions, Focus, Goal, Hasher, Idea, LeaderTrait, NamingLook, Operation, TokenOf};
use dataset::fold::Facts;
use dataset::testing::{Campaign, holder, recording, snapshot, snapshot_in_part};
use dataset::{Arg, Identities, Identity, NameSource, Names, Registration, State};
use replay_data::rows::{
    CasualtyLifetimeRow, CasualtyTotalRow, CountryAppearanceRow, CountryLinkRow, FactionMemberRow, LocalPlayerRow, PoliticalPartyRow, PoliticsRow, Recorded, TableId, TagHolderRow, TagNameRow,
    WarNameRuleRow, WarOverviewCountryRow, WarOwnedRelationRow, WarRelationRow,
};
use timeline::Span;
use views::{OptionValue, Program};
use widget_models::breakdown::{Form, child_key, col};
use widget_data::model::{Cell, Paint, RowKey};
use widget_data::{Bound, Fixed, Text, TextValue, Value};

use crate::casualty_breakdown::{self, MOSAIC, PARTS, RING, WAR_NOT_READ};
use crate::casualties_tests::{TWINS, Variant, cell, defaults, known, twin, twin_factor};
use crate::war_history;

const ORDINARY: Variant = Variant { ids: 8000, twins: 0 };
const COUNT: u32 = 12;
const HOURS: u32 = 80;
const GAP: std::ops::Range<u32> = 50..55;
const TOTALS_MISSING: std::ops::Range<u32> = 44..46;
const LIFETIMES_MISSING: std::ops::Range<u32> = 65..67;
const WAR_TABLES_MISSING: u32 = 68;
const ALLY_FOUGHT: std::ops::RangeInclusive<u32> = 10..=45;
const SECOND_WAR: std::ops::RangeInclusive<u32> = 58..=63;
const GER: u32 = 7;
const ENG: u32 = 8;
const SOV: u32 = 9;
const ITA: u32 = 10;
const JAP: u32 = 11;

fn tag(slot: u32) -> String {
    format!("Z{slot:02}")
}

fn id(variant: Variant, slot: u32, h: u32) -> u32 {
    variant.ids + if slot == 4 && h >= 35 { 100 + slot } else { slot }
}

fn old_four(variant: Variant) -> u32 {
    variant.ids + 4
}

struct WarNames;

impl NameSource for WarNames {
    fn lookup(&self, key: &str) -> Result<Option<String>, String> {
        Ok((key == "WAR_NAME").then(|| "$FIRST$-$SECOND$ War".to_owned()))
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
        hash.update(b"k8-war-names");
    }
}

struct WarDefs;

impl DefinitionSource for WarDefs {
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

    fn country_name_with(&self, chain: &[NamingLook], suffix: &str) -> Result<String, String> {
        let tag = &chain[0].tag;
        Ok(format!("{tag}{suffix}"))
    }

    fn war_goal_name_prefix(&self, _goal_type: &str) -> Result<String, String> {
        Ok(String::new())
    }

    fn digest(&self, hash: &mut Hasher) {
        hash.update(b"k8-war-defs");
    }
}

fn facts(last: i32) -> Facts {
    let mut identities = Identities::default();
    identities.known(0, last);
    for slot in 0..COUNT {
        identities.push(
            &tag(slot),
            0,
            Identity { name: TextValue::Known(Text::new(format!("Zland {slot}")).unwrap()), paint: Paint::Series(u8::try_from(slot).unwrap()), art: None },
        );
    }
    let names = Arc::new(Names::with_source(Arc::new(WarNames)));
    let definitions = Arc::new(Definitions::with_source(Arc::new(WarDefs)));
    Facts { identities: Arc::new(identities), names, definitions, ..Facts::default() }
}

fn score(country: u32, major: u8, factories: i32) -> WarOverviewCountryRow {
    WarOverviewCountryRow { country, major, divisions: 10, factories, view_subject: 0, score_available: 1 }
}

fn life(a: (u32, u32), b: (u32, u32), start: i32, taken_a: i64, taken_b: i64) -> CasualtyLifetimeRow {
    let (first, second, ta, tb) = if a < b { (a, b, taken_a, taken_b) } else { (b, a, taken_b, taken_a) };
    CasualtyLifetimeRow { slot_a: first.0, id_a: first.1, slot_b: second.0, id_b: second.1, start_hour: start, taken_a: ta, taken_b: tb, unknown_a: 0, unknown_b: 0 }
}

fn theatre(h: u32) -> Vec<(u32, u32, i32)> {
    let mut relations = Vec::new();
    if h >= 20 {
        relations.extend([(GER, ENG, 20), (GER, SOV, 20), (ITA, ENG, 20), (ITA, SOV, 20)]);
    }
    if h >= 25 {
        relations.push((JAP, SOV, 25));
    }
    if h >= WAR_TABLES_MISSING {
        relations.push((JAP, ENG, 68));
    }
    relations
}

fn theatre_taken(a: u32, b: u32, h: u32) -> (i64, i64) {
    let n = i64::from(h);
    match (a, b) {
        (GER, ENG) => (2 * n, n),
        (GER, SOV) => (3 * n, 5 * n),
        (ITA, ENG) => (n, n),
        (ITA, SOV) => (n, 2 * n),
        (JAP, SOV) => (4 * n, 6 * n),
        _ => (10, 20),
    }
}

fn campaign(variant: Variant) -> Campaign {
    campaign_with(variant, false)
}

const ALIAS: u32 = 900;

fn campaign_with(variant: Variant, war_alias: bool) -> Campaign {
    campaign_shaped(variant, war_alias, false)
}

fn campaign_shaped(variant: Variant, war_alias: bool, lives_in_part: bool) -> Campaign {
    let recording = recording(1, |synthetic, h| {
        let live_slots: Vec<u32> = (0..COUNT).filter(|&slot| !(slot == 5 && h >= 35)).collect();
        let mut holders: Vec<TagHolderRow> = live_slots.iter().map(|&slot| holder(&tag(slot), slot, slot, id(variant, slot, h))).collect();
        let tags: Vec<TagNameRow> = (0..COUNT).map(|number| TagNameRow { number, tag: tag(number).into_bytes() }).collect();
        let mut links: Vec<CountryLinkRow> = live_slots.iter().map(|&slot| CountryLinkRow { id: id(variant, slot, h), canonical_slot: slot }).collect();
        for at in 0..variant.twins {
            holders.push(holder(&tag(3), 3, 3, twin(variant, at)));
            links.push(CountryLinkRow { id: twin(variant, at), canonical_slot: 3 });
        }
        if war_alias {
            links.push(CountryLinkRow { id: variant.ids + ALIAS, canonical_slot: 2 });
        }
        let appearance: Vec<CountryAppearanceRow> = live_slots
            .iter()
            .map(|&slot| CountryAppearanceRow { country: id(variant, slot, h), name_tag: tag(slot).into_bytes(), ..Default::default() })
            .collect();
        let politics: Vec<PoliticsRow> = live_slots.iter().map(|&slot| PoliticsRow { country: id(variant, slot, h), ruling_party: Some(0), ..Default::default() }).collect();
        let parties: Vec<PoliticalPartyRow> = live_slots
            .iter()
            .map(|&slot| PoliticalPartyRow { country: id(variant, slot, h), id: 0, is_ruling: 1, token: b"neutrality".to_vec(), ..Default::default() })
            .collect();
        snapshot(synthetic, TableId::TagHolders, &holders);
        snapshot(synthetic, TableId::TagNames, &tags);
        snapshot(synthetic, TableId::CountryLinks, &links);
        snapshot(synthetic, TableId::CountryAppearance, &appearance);
        snapshot(synthetic, TableId::Politics, &politics);
        snapshot(synthetic, TableId::PoliticalParties, &parties);
        snapshot(synthetic, TableId::Autonomy, &[] as &[replay_data::rows::AutonomyRow]);
        snapshot(synthetic, TableId::States, &[] as &[replay_data::rows::StateRow]);
        snapshot(synthetic, TableId::LexicalTokens, &[] as &[replay_data::rows::LexicalTokenRow]);
        snapshot(synthetic, TableId::WarRelationGoals, &[] as &[replay_data::rows::WarRelationGoalRow]);
        snapshot(synthetic, TableId::Capitulation, &[] as &[replay_data::rows::CapitulationRow]);

        let c = |slot: u32| id(variant, slot, h);
        let at = |slot: u32| (slot, c(slot));
        snapshot(synthetic, TableId::LocalPlayer, &[LocalPlayerRow { country: c(0), observer_country: 0 }]);
        snapshot(synthetic, TableId::WarNameRules, &[WarNameRuleRow { index: 0, viewpoint: c(0), prefix: b"WAR_NAME".to_vec() }]);
        snapshot(
            synthetic,
            TableId::FactionMembers,
            &[
                FactionMemberRow { country: c(0), faction: 1, ..Default::default() },
                FactionMemberRow { country: c(1), faction: 1, ..Default::default() },
                FactionMemberRow { country: c(GER), faction: 2, ..Default::default() },
                FactionMemberRow { country: c(ITA), faction: 2, ..Default::default() },
            ],
        );
        snapshot(
            synthetic,
            TableId::WarOverviewCountries,
            &live_slots.iter().map(|&slot| score(c(slot), u8::from(slot <= 3), 20 - i32::try_from(slot).unwrap())).collect::<Vec<_>>(),
        );

        let mut relations = Vec::new();
        let mut owned = Vec::new();
        let w = |slot: u32| if war_alias && slot == 2 { variant.ids + ALIAS } else { c(slot) };
        let mut add_rel = |a: u32, b: u32, start: i32, ord_a: u32, ord_b: u32| {
            relations.push(WarRelationRow { first_country: w(a), second_country: w(b), start_hour: start, first_was_instigator: 1, ..Default::default() });
            owned.push(WarOwnedRelationRow { owner: w(a), ordinal: ord_a, first_country: w(a), second_country: w(b), ..Default::default() });
            owned.push(WarOwnedRelationRow { owner: w(b), ordinal: ord_b, first_country: w(a), second_country: w(b), ..Default::default() });
        };

        if h >= 10 {
            add_rel(0, 2, 10, 0, 0);
        }
        if ALLY_FOUGHT.contains(&h) {
            add_rel(1, 2, 10, 0, 1);
        }
        if (10..=20).contains(&h) {
            add_rel(0, 4, 10, 1, 0);
        }
        if (30..=49).contains(&h) {
            add_rel(0, 3, 30, 2, 0);
            add_rel(3, 2, 30, 1, 2);
        }
        if SECOND_WAR.contains(&h) {
            add_rel(0, 3, 58, 2, 0);
            add_rel(3, 2, 58, 1, 2);
        }
        if (15..=34).contains(&h) {
            add_rel(4, 5, 15, 1, 0);
        }
        for (a, b, start) in theatre(h) {
            add_rel(a, b, start, 10 + b, 10 + a);
        }
        snapshot(synthetic, TableId::WarRelations, &relations);
        if h < WAR_TABLES_MISSING {
            snapshot(synthetic, TableId::WarOwnedRelations, &owned);
        }

        if lives_in_part || !LIFETIMES_MISSING.contains(&h) {
            let mut lives = Vec::new();
            let n = i64::from(h);
            if h >= 10 {
                lives.push(life(at(0), at(2), 10, 10 * n, 5 * n));
            }
            if ALLY_FOUGHT.contains(&h) {
                lives.push(life(at(1), at(2), 10, 4 * n, 3 * n));
            }
            if (10..=20).contains(&h) {
                lives.push(life(at(0), (4, old_four(variant)), 10, 2 * n, n));
            }
            if (30..=49).contains(&h) {
                lives.push(life(at(0), at(3), 30, 100 + n, 50 + n));
                lives.push(life(at(3), at(2), 30, 20, 30));
            }
            if SECOND_WAR.contains(&h) {
                lives.push(life(at(0), at(3), 58, 0, n));
                lives.push(life(at(3), at(2), 58, 0, 0));
            }
            if (15..=34).contains(&h) {
                lives.push(life((4, old_four(variant)), at(5), 15, 7 * n, 9 * n));
            }
            for j in 0..variant.twins {
                lives.push(life(at(j % 2), (3, twin(variant, j)), 0, n, twin_factor(j) * n));
            }
            for (a, b, start) in theatre(h) {
                let (taken_a, taken_b) = theatre_taken(a, b, h);
                lives.push(life(at(a), at(b), start, taken_a, taken_b));
            }
            if lives_in_part && LIFETIMES_MISSING.contains(&h) {
                snapshot_in_part(synthetic, TableId::CasualtyLifetimes, &lives);
            } else {
                snapshot(synthetic, TableId::CasualtyLifetimes, &lives);
            }
        }

        if !TOTALS_MISSING.contains(&h) {
            let mut totals = vec![CasualtyTotalRow {
                slot: 0,
                id: c(0),
                dealt: Recorded::Value(100),
                taken: Recorded::Value(200),
                unknown: Recorded::Value(0),
                partial: u8::from(h >= 70),
            }];
            if h >= 15 {
                totals.push(CasualtyTotalRow { slot: 5, id: id(variant, 5, 15), dealt: Recorded::Value(50), taken: Recorded::Value(50), unknown: Recorded::Value(0), partial: 0 });
            }
            snapshot(synthetic, TableId::CasualtyTotals, &totals);
        }
    });
    let last = i32::try_from(HOURS).unwrap() - 1;
    Campaign {
        facts: facts(last),
        recording,
        stretches: vec![(0, 0, i32::try_from(GAP.start).unwrap() - 1), (0, i32::try_from(GAP.end).unwrap(), last)],
        span: Span::new(0, last).unwrap(),
        witnessed: BTreeMap::new(),
    }
}

fn breakdown_states(variant: Variant) -> BTreeMap<i32, State> {
    let reg = Registration::Chain(&casualty_breakdown::DATASET);
    dataset_fixtures::states(&campaign(variant), reg, &defaults(reg))
}

fn label_states(variant: Variant) -> BTreeMap<i32, State> {
    let reg = Registration::Chain(&war_history::LABELS);
    dataset_fixtures::states(&campaign(variant), reg, &defaults(reg))
}

fn value_of(model: &widget_models::breakdown::BreakdownModel, row: &str) -> Option<Value> {
    let at = model.rows.position(&RowKey::from(row))?;
    let c = model.rows.column(col::VALUE)?;
    model.rows.cell(at, c).value().cloned()
}

fn name_of(model: &widget_models::breakdown::BreakdownModel, row: &str) -> Option<String> {
    let at = model.rows.position(&RowKey::from(row))?;
    let c = model.rows.column(col::NAME)?;
    model.rows.cell(at, c).text().and_then(|t| t.text()).map(|s| s.as_str().to_owned())
}

fn note_of(model: &widget_models::breakdown::BreakdownModel, row: &str) -> Option<String> {
    let at = model.rows.position(&RowKey::from(row))?;
    let c = model.rows.column(col::NOTE)?;
    model.rows.cell(at, c).text().and_then(|t| t.text()).map(|s| s.as_str().to_owned())
}

#[test]
fn casualty_breakdown_attributes_client_and_own_wars_ended_relations_and_departed_identities() {
    for (view, name, label) in [(&PARTS, "parts", "Parts"), (&RING, "ring", "Ring"), (&MOSAIC, "mosaic", "Mosaic")] {
        assert_eq!((view.kind, view.view, view.title, view.label, view.group), ("casualties-breakdown", name, "Casualties Breakdown", label, "Army"));
        assert_eq!(view.hosted(), Ok(()));
        assert!(view.unbound(&view.options(Vec::new()).unwrap()).is_some(), "view asks for a country first");
    }
    let states = breakdown_states(ORDINARY);

    let run = |h: i32, country: &str, form: &str| {
        let view = match form {
            "parts" => &PARTS,
            "mosaic" => &MOSAIC,
            _ => &RING,
        };
        let Program::Breakdown(project) = view.program else { panic!("casualties-breakdown is Breakdown") };
        let state = &states[&h];
        let beside = views::Beside::new(view.beside(), &[]);
        let options = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from(country))))]).unwrap();
        project(&options, state, &dataset::rows::population(state), &beside, h)
    };

    assert!(run(5, "Z00", "ring").unwrap().spec.0.empty.as_ref().map(|e| e.label()).is_some_and(|s| s == crate::casualty_breakdown::NO_CASUALTIES), "at peace with complete totals: said as a fact, not as an unread one");

    let at_25 = run(25, "Z00", "ring").unwrap();
    assert_eq!(at_25.spec.0.form, Form::Ring);
    assert_eq!(at_25.spec.0.whole, Value::known(Fixed::from(250 + 40)), "living Z02 (250) + ended Z04 (40)");
    assert_eq!(name_of(&at_25, "10.0").as_deref(), Some("Z00_ADJ-Z02_ADJ War"), "war label is the one wars.war-labels gives");
    assert_eq!(value_of(&at_25, "10.0"), Some(Value::known(Fixed::from(250))));
    assert_eq!(value_of(&at_25, &child_key("10.0", "Z02#2")), Some(Value::known(Fixed::from(250))));
    assert_eq!(name_of(&at_25, "15.0").as_deref(), Some("Z00_ADJ-Z04_ADJ War"), "an ended war keeps its name");
    assert_eq!(value_of(&at_25, "15.0"), Some(Value::known(Fixed::from(40))), "the war the relation was in at its last hour, as the old rule groups an ended lifetime");
    assert_eq!(value_of(&at_25, &child_key("15.0", "Z04#4")), Some(Value::known(Fixed::from(40))), "ended lifetime keeps its last count and war attribution");
    assert!(note_of(&at_25, &child_key("15.0", "Z04#4")).as_deref().is_some_and(|n| n.starts_with("Last fought ")), "ended enemy carries last fought date");

    let at_32 = run(32, "Z00", "parts").unwrap();
    assert_eq!(at_32.spec.0.form, Form::Parts);
    assert_eq!(at_32.spec.0.whole, Value::known(Fixed::from(320 + 40 + 132)), "two wars summed");
    assert_eq!(value_of(&at_32, "10.0"), Some(Value::known(Fixed::from(320))));
    assert_eq!(value_of(&at_32, "15.0"), Some(Value::known(Fixed::from(40))));
    assert_eq!(value_of(&at_32, "30.0"), Some(Value::known(Fixed::from(132))));
    assert_eq!(name_of(&at_32, "30.0").as_deref(), Some("Z00_ADJ-Z03_ADJ War"));

    let outside = run(25, "Z05", "mosaic").unwrap();
    assert_eq!(outside.spec.0.form, Form::Mosaic);
    assert_eq!(outside.spec.0.whole, Value::known(Fixed::from(225)), "a war the recording client is not in still reports exact enemy casualties");
    assert_eq!(name_of(&outside, "own:21.0").as_deref(), Some("War With Zland 4"), "once the client made peace, the relation is grouped as Z05's own war overview groups it, named by its enemies");
    assert_eq!(note_of(&outside, "own:21.0").as_deref(), Some(casualty_breakdown::OWN_WAR));
    assert_eq!(value_of(&outside, &child_key("own:21.0", "Z04#4")), Some(Value::known(Fixed::from(225))));

    let departed = run(40, "Z05", "ring").unwrap();
    assert_eq!(departed.spec.0.whole, Value::known(Fixed::from(9 * 34)), "annexed/departed Z05 still resolves and shows its final casualties");
    assert_eq!(value_of(&departed, &child_key("own:21.0", "Z04#4@34")), Some(Value::known(Fixed::from(9 * 34))), "departed enemy keeps its own identity key");

    let unread_totals = run(45, "Z00", "ring").unwrap();
    assert!(
        matches!(unread_totals.spec.0.whole, Value::Partial { value, bound: Bound::Partial, .. } if value == Fixed::from(450 + 40 + 145)),
        "unread CasualtyTotals makes witnessed breakdown partial: {:?}",
        unread_totals.spec.0.whole
    );

    let unread_empty_totals = run(45, "Z06", "ring").unwrap();
    assert!(
        matches!(unread_empty_totals.spec.0.whole, Value::NotRecorded(_)),
        "a country with no witnessed lifetimes when CasualtyTotals is unread shows NotRecorded, never no casualties: {:?}",
        unread_empty_totals.spec.0.whole
    );

    assert!(run(66, "Z00", "ring").unwrap_err().to_string().starts_with("War casualties were not recorded at this hour"), "unread lifetimes refuses the hour");
    assert!(run(52, "Z00", "ring").is_err(), "gap refuses the hour");

    let partial_72 = run(72, "Z00", "ring").unwrap();
    assert!(
        matches!(partial_72.spec.0.whole, Value::Partial { value, bound: Bound::Partial, .. } if value == Fixed::from(720 + 40 + 149)),
        "partial CasualtyTotals marks witnessed casualties partial, and the relations seen before the gap stay counted, the one live into it at its last count: {:?}",
        partial_72.spec.0.whole
    );

}

#[test]
fn casualty_breakdown_is_a_function_of_the_recording_carried_and_pinned() {
    let registration = Registration::Chain(&casualty_breakdown::DATASET);
    let instance = defaults(registration);
    let ordinary = campaign(ORDINARY);
    assert_eq!(
        dataset_fixtures::folded(&campaign(Variant { ids: 9000, ..ORDINARY }), registration, &instance),
        dataset_fixtures::folded(&ordinary, registration, &instance),
        "breakdown rows are keyed by slots, ordinals and war ids, so other raw country ids store identical bytes"
    );
    dataset_fixtures::shapes::property(&ordinary, registration, &instance, 16).unwrap();
    dataset_fixtures::read_again_at_a_load(&ordinary, registration, &instance, (0, 0), 30, 40);
}

#[test]
fn identities_sharing_a_tag_and_a_slot_from_a_whole_hour_are_broken_down_in_identity_order() {
    let states = breakdown_states(Variant { twins: TWINS, ..ORDINARY });
    for h in [5, 20, 40, 60] {
        let state = &states[&h];
        for j in 0..TWINS {
            let owner = format!("{}#3.{}", tag(3), j + 1);
            assert_eq!(cell(state, &owner, dataset::parts::VALUE), Some(&known(twin_factor(j) * i64::from(h))), "hour {h}: twin {j} is numbered by its identity");
        }
    }
}

fn projected(states: &BTreeMap<i32, State>, h: i32, country: &str) -> widget_models::breakdown::BreakdownModel {
    let Program::Breakdown(project) = RING.program else { panic!("casualties-breakdown is Breakdown") };
    let beside = views::Beside::new(RING.beside(), &[]);
    let options = RING.options([("country".to_owned(), OptionValue::Country(Some(Arc::from(country))))]).unwrap();
    project(&options, &states[&h], &dataset::rows::population(&states[&h]), &beside, h).unwrap().into_model()
}

fn parts(model: &widget_models::breakdown::BreakdownModel) -> Vec<String> {
    let parent = model.rows.column(col::PARENT).unwrap();
    model.rows.rows().iter().enumerate().filter(|&(at, _)| matches!(model.rows.cell(at, parent), Cell::Empty)).map(|(_, row)| row.key.as_str().to_owned()).collect()
}

#[test]
fn a_war_fought_across_a_load_is_one_war_and_a_later_war_of_the_same_name_is_another() {
    let states = breakdown_states(ORDINARY);
    let labels = label_states(ORDINARY);
    let run = |h: i32, country: &str| projected(&states, h, country);

    let measured = |model: &widget_models::breakdown::BreakdownModel, row: &str| value_of(model, row).and_then(|value| value.measured());
    let defender = run(60, "Z02");
    assert_eq!(measured(&defender, &child_key("10.0", "Z00#0")), Some(Fixed::from(5 * 60)), "the relation fought on after the load stays in the war it began in");
    assert_eq!(measured(&defender, &child_key("10.0", "Z01#1")), Some(Fixed::from(3 * 45)), "beside the relation that ended before the load");
    assert!(parts(&defender).iter().all(|part| !part.starts_with("55.")), "the load starts no second part for the same war: {:?}", parts(&defender));
    let named = |h: i32, label: &str| -> Vec<String> {
        let t = &labels[&h].table;
        let (label_col, war_col) = (t.column(war_history::LABEL.key).unwrap(), t.column(crate::contributions::WAR.key).unwrap());
        (0..t.len())
            .filter(|&row| t.cell(row, label_col).text().and_then(TextValue::text).is_some_and(|text| text.as_str() == label))
            .filter_map(|row| t.cell(row, war_col).text().and_then(TextValue::text).map(|text| text.as_str().to_owned()))
            .collect()
    };
    assert_eq!(named(60, "Z00_ADJ-Z02_ADJ War"), ["10.0"], "wars.war-labels holds the war once across the load");

    let again = run(62, "Z03");
    assert_eq!(measured(&again, &child_key("30.0", "Z00#0")), Some(Fixed::from(50 + 49)), "the war that ended before the load keeps its casualties");
    assert_eq!(measured(&again, &child_key("58.0", "Z00#0")), Some(Fixed::from(62)), "a war between the same countries begun after the load is another war");
    let told_apart = told_apart("Z00_ADJ-Z03_ADJ War", "30.0", "Zland 0");
    assert_eq!((name_of(&again, "30.0"), name_of(&again, "58.0")), (Some(told_apart.clone()), Some(told_apart)), "though the game gives both the same name, and the dataset tells them apart as far as it can");
    assert_eq!(named(62, "Z00_ADJ-Z03_ADJ War"), ["30.0", "58.0"]);
}

#[test]
fn every_casualty_falls_in_its_owners_own_war_once_and_unread_wars_name_their_hours() {
    let states = breakdown_states(ORDINARY);
    let run = |h: i32, country: &str| projected(&states, h, country);

    let ger = run(40, "Z07");
    assert_eq!(parts(&ger), ["own:20.0"], "Z07's own war overview places its relation with Z09 in two wars, and it stays in the war it was first placed in");
    assert_eq!(ger.spec.0.whole, Value::known(Fixed::from(5 * 40)));
    assert_eq!(value_of(&ger, &child_key("own:20.0", "Z09#9")), Some(Value::known(Fixed::from(3 * 40))));
    assert_eq!(name_of(&ger, "own:20.0").as_deref(), Some("War With Zland 9 And Zland 8"), "named by its enemies, the costliest first");

    let sov = run(40, "Z09");
    assert_eq!(sov.spec.0.whole, Value::known(Fixed::from(13 * 40)));
    assert_eq!(value_of(&sov, "own:20.0"), Some(Value::known(Fixed::from(7 * 40))), "the war with Z07 and Z10 keeps both, though the overview also places them beside Z11");
    assert_eq!(value_of(&sov, "own:25.0"), Some(Value::known(Fixed::from(6 * 40))), "Z11 joined later as its own war");
    assert_eq!(name_of(&sov, "own:25.0").as_deref(), Some("War With Zland 11"));

    let jap = run(72, "Z11");
    assert_eq!(jap.spec.0.whole, Value::known(Fixed::from(4 * 72 + 10)), "every casualty is counted");
    assert_eq!(value_of(&jap, "own:25.0"), Some(Value::known(Fixed::from(4 * 72))), "a war placed before the war tables went unread keeps its relations");
    assert_eq!(name_of(&jap, WAR_NOT_READ).as_deref(), Some("War With Zland 8"), "relations placed in no war are named by their enemies; only the hours note says the war tables went unread");
    assert_eq!(value_of(&jap, &child_key(WAR_NOT_READ, "Z08#8")), Some(Value::known(Fixed::from(10))));
    let mut older = states.clone();
    let swap = |text: &str| text.replace(WAR_NOT_READ, "~war:none");
    let at = older.get_mut(&72).unwrap();
    let mut table = widget_data::model::Table::new(at.table.columns().to_vec());
    for row in at.table.rows() {
        let cells = row.cells.iter().map(|c| match c {
            Cell::Text(TextValue::Known(t)) => Cell::Text(TextValue::Known(Text::new(swap(t.as_str())).unwrap())),
            other => other.clone(),
        });
        table.push(RowKey::new(swap(row.key.as_str())), cells.collect::<Vec<Cell>>()).unwrap();
    }
    at.table = table;
    assert_eq!(name_of(&projected(&older, 72, "Z11"), "~war:none").as_deref(), Some("War With Zland 8"), "a form stored before the bucket was renamed is named by its enemies too");
    let note = note_of(&jap, WAR_NOT_READ).unwrap();
    assert!(note.contains(&widget_data::date::format_day(68)), "the hours the war was not read are named: {note}");
    assert_eq!(note_of(&run(70, "Z11"), WAR_NOT_READ).as_deref(), Some(note.as_str()), "a relation still fought unread names where its unread hours began, not the hour shown");
}

#[test]
fn an_hour_that_holds_the_casualty_list_only_in_part_keeps_what_it_read() {
    let reg = Registration::Chain(&casualty_breakdown::DATASET);
    let states = dataset_fixtures::states(&campaign_shaped(ORDINARY, false, true), reg, &defaults(reg));
    let at = i32::try_from(LIFETIMES_MISSING.start).unwrap();
    assert_eq!(states[&at].missing, None, "a list read in part is drawn from the rows it holds, never refused as not recorded");
}

#[test]
fn a_war_naming_a_country_by_another_id_of_its_slot_still_groups_its_casualties() {
    use dataset::keyed::Named;

    let reg = Registration::Chain(&casualty_breakdown::DATASET);
    let mut camp = campaign_with(ORDINARY, true);
    let identities = Arc::make_mut(&mut camp.facts.identities);
    let country = |name: &str| Identity {
        name: TextValue::Known(Text::new(name).unwrap()),
        paint: Paint::Series(4),
        art: Some(widget_data::Art::new(name, name)),
    };
    identities.push_slot("Z04", 4, 0, country("Old Fourth"));
    identities.push_slot("Z04", 4, 35, country("New Fourth"));
    identities.push_slot("Z04", 14, 0, country("Other Fourth"));
    let aliased = dataset_fixtures::states(&camp, reg, &defaults(reg));
    let plain = breakdown_states(ORDINARY);
    for h in [12, 25, 32] {
        let war = cell(&aliased[&h], "Z00#0/10.0", dataset::parts::VALUE);
        assert_eq!(war, cell(&plain[&h], "Z00#0/10.0", dataset::parts::VALUE), "hour {h}: the war tables name Z02 by a link of its slot, as the game names the Spanish Republic, and its casualties are still the war's");
        assert!(war.is_some(), "hour {h}: the war holds Z02's casualties");
        assert_eq!(cell(&aliased[&h], &format!("Z00#0/{WAR_NOT_READ}"), dataset::parts::VALUE), None, "hour {h}: nothing is left ungrouped");
    }

    let state = &aliased[&40];
    let (_, _, keys) = dataset_fixtures::keyed_states(&camp, reg, &defaults(reg)).into_iter().find(|(hour, ..)| *hour == 40).unwrap();
    let war = "Z00#0/15.0";
    let key = keys.get(war);
    let Some(Named::Cells(label)) = war_history::named(&camp.facts, "w:15.0", key, 40) else { panic!("missing war label") };
    let Some(Named::Cells(breakdown)) = casualty_breakdown::named(&camp.facts, war, key, 40) else { panic!("missing breakdown label") };
    assert_eq!(label[0].text().and_then(TextValue::text).map(|text| text.as_str()), Some("Z00_ADJ-Z04_ADJ War"));
    assert_eq!(label[0], breakdown[0]);
    assert_eq!(Some(&label[0]), cell(state, war, "name"));
    let enemy = "Z05#5@34/own:21.0/Z04#4@34";
    let Some(Named::Cells(named)) = casualty_breakdown::named(&camp.facts, enemy, keys.get(enemy), 40) else { panic!("missing opponent") };
    assert_eq!(named, country("Old Fourth").cells());
    for (column, cell_value) in ["name", "paint", "art"].into_iter().zip(named) {
        assert_eq!(cell(state, enemy, column), Some(&cell_value));
        assert_eq!(cell(state, "Z04#4@34", column), Some(&cell_value));
    }
}

fn told_apart(name: &str, war: &str, enemy: &str) -> String {
    [Some(name.to_owned()), casualty_breakdown::war_year(war), Some(enemy.to_owned())].into_iter().flatten().collect::<Vec<_>>().join(" \u{b7} ")
}

fn war_name_of(state: &State, row: &str) -> Option<String> {
    cell(state, row, dataset::parts::NAME.key).and_then(Cell::text).and_then(TextValue::text).map(|text| text.as_str().to_owned())
}

#[test]
fn the_dataset_names_each_war_by_its_label_or_its_enemies_and_tells_same_named_wars_apart() {
    let states = breakdown_states(ORDINARY);
    assert_eq!(war_name_of(&states[&25], "Z00#0/10.0").as_deref(), Some("Z00_ADJ-Z02_ADJ War"), "a war the game names keeps the name wars.war-labels gives it");
    assert_eq!(war_name_of(&states[&25], "Z00#0/15.0").as_deref(), Some("Z00_ADJ-Z04_ADJ War"), "an ended war keeps its name");
    assert_eq!(war_name_of(&states[&25], "Z05#5/own:21.0").as_deref(), Some("War With Zland 4"), "a war the game does not name is named by its enemies");
    assert_eq!(war_name_of(&states[&40], "Z07#7/own:20.0").as_deref(), Some("War With Zland 9 And Zland 8"), "the costliest enemies first");
    assert_eq!(war_name_of(&states[&72], &format!("Z11#11/{WAR_NOT_READ}")).as_deref(), Some("War With Zland 8"), "relations placed in no war are named by their enemies");
    assert_eq!(
        (war_name_of(&states[&62], "Z03#3/30.0"), war_name_of(&states[&62], "Z03#3/58.0")),
        (Some(told_apart("Z00_ADJ-Z03_ADJ War", "30.0", "Zland 0")), Some(told_apart("Z00_ADJ-Z03_ADJ War", "58.0", "Zland 0"))),
        "two wars the game gives one name are told apart by their year, then by their costliest enemy"
    );
    assert_eq!(war_name_of(&states[&40], "Z03#3/30.0").as_deref(), Some("Z00_ADJ-Z03_ADJ War"), "a name no other war of the country shares is left as it is");

    for h in [25, 40, 62, 72] {
        let read = &states[&h].table;
        let (part, parent, name) = (read.column(dataset::parts::PART.key).unwrap(), read.column(dataset::parts::PARENT.key).unwrap(), read.column(dataset::parts::NAME.key).unwrap());
        let folded: Vec<(RowKey, Vec<Cell>)> = read.rows().iter().map(|row| (row.key.clone(), row.cells.to_vec())).collect();
        let mut rows = folded.clone();
        for (key, cells) in &mut rows {
            let war = matches!(&cells[parent], Cell::Empty) && !matches!(&cells[part], Cell::Empty);
            if war {
                let label = cells[name].text().cloned().filter(|_| !key.as_str().contains("/own:") && !key.as_str().contains("/~"));
                let label = label.filter(|text| text.text().is_some_and(|text| text.as_str().ends_with(" War") || text.as_str().contains(" War \u{b7} ")));
                cells[name] = Cell::Text(label.map_or_else(|| TextValue::NotRecorded(dataset::rows::reason("not resolved")), |text| TextValue::Known(Text::new(text.text().unwrap().as_str().split(" \u{b7} ").next().unwrap()).unwrap())));
            }
        }
        casualty_breakdown::finish_names(read.columns(), &mut rows);
        assert_eq!(rows, folded, "hour {h}: the reader, naming each row alone, names the wars as the fold does");
    }
}

#[test]
fn a_war_whose_enemy_has_no_recorded_name_names_an_unnamed_opponent_and_never_its_key() {
    use widget_data::model::Column;
    let columns: Vec<Column> = [dataset::parts::OWNER.key, dataset::parts::PART.key, dataset::parts::PARENT.key, dataset::parts::NAME.key, dataset::parts::VALUE].into_iter().map(|key| Column::new(key, key)).collect();
    let text = |s: &str| Cell::Text(TextValue::Known(Text::new(s).unwrap()));
    let unnamed = || Cell::Text(TextValue::NotRecorded(dataset::rows::reason("not named")));
    let war = |key: &str| (RowKey::from(format!("Z00#0/{key}").as_str()), vec![text("Z00#0"), text(key), Cell::Empty, unnamed(), known(92_493)]);
    let enemy = |war: &str, key: &str, n: i64| (RowKey::from(format!("Z00#0/{war}/{key}").as_str()), vec![text("Z00#0"), text(key), text(war), unnamed(), known(n)]);
    let mut rows = vec![war("own:21.0"), enemy("own:21.0", "D01#365", 92_306), war("own:40.0"), enemy("own:40.0", "D01#365", 10), war("own:41.0"), enemy("own:41.0", "D01#365", 9)];
    casualty_breakdown::finish_names(&columns, &mut rows);
    let names: Vec<TextValue> = rows.iter().step_by(2).map(|(_, cells)| cells[3].text().cloned().unwrap()).collect();
    for name in &names {
        let shown = name.text().map(|t| t.as_str().to_owned()).unwrap_or_default();
        assert!(shown.starts_with("War With Unnamed Opponent"), "an enemy the recording does not name reads as an Unnamed Opponent: {shown}");
        assert!(!shown.contains("D01"), "the enemy's internal key never reaches the war's name: {shown}");
        assert!(matches!(name, TextValue::Partial { .. }), "the name is marked as not wholly recorded, with the reason kept");
    }
    assert_eq!(rows[1].1[4], known(92_306), "the opponent keeps its own casualties");
}
