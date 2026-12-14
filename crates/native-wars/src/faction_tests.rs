use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::fold::{Dataset, Facts};
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Instance, Names, Registration, State};
use replay_data::rows::{CountryFactoriesRow, CountryLinkRow, FactionGoalEntryRow, FactionGoalStatusRow, FactionManpowerRow, FactionMemberRow, FactionResourceRow, FactionRow, FactionTotalRow, FactionUnlockRow, LexicalTokenRow, Recorded, ResourceDefinitionRow, TableId, TagNameRow};
use timeline::Span;
use views::{OptionValue, Program, Side, View};
use widget_data::model::{Cell, RowKey};
use widget_data::{Fixed, TextValue, Value};

#[derive(Clone, Copy)]
pub struct Variant {
    pub ids: u32,
}

pub const ORDINARY: Variant = Variant { ids: 5000 };
pub const COUNT: u32 = 10;
pub const HOURS: u32 = 120;
pub const EMBER: u64 = 7_000_000_001;
pub const GREY: u64 = 42;
pub const UNLINKED: u32 = 4444;
pub const MISSING: std::ops::Range<u32> = 100..104;

pub fn tag(slot: u32) -> String {
    format!("J{slot:02}")
}

pub fn id(variant: Variant, slot: u32, h: u32) -> u32 {
    variant.ids + if slot == 1 && h >= 40 { 100 } else { slot }
}

pub fn faction_of(slot: u32, h: u32) -> Option<u64> {
    match slot {
        0 | 1 => Some(EMBER),
        2 if h < 50 => Some(EMBER),
        6 if h >= 30 => Some(EMBER),
        4 | 5 => Some(GREY),
        7 if (20..25).contains(&h) => Some(GREY),
        _ => None,
    }
}

pub fn contribution(slot: u32, h: u32) -> i32 {
    match slot {
        0 => 1000 + i32::try_from(h).unwrap(),
        1 => 500,
        2 => 250,
        4 => 300,
        _ => 0,
    }
}

pub fn grey_open(h: u32) -> bool {
    h >= 60
}

fn members(variant: Variant, h: u32) -> Vec<FactionMemberRow> {
    let mut rows: Vec<FactionMemberRow> = (0..COUNT)
        .filter_map(|slot| {
            let faction = faction_of(slot, h)?;
            let country = if slot == 7 { UNLINKED } else { id(variant, slot, h) };
            Some(FactionMemberRow { country, faction, ordinal: slot })
        })
        .collect();
    rows.push(FactionMemberRow { country: id(variant, 8, h), faction: 0, ordinal: 0 });
    rows
}

fn manpower(variant: Variant, h: u32) -> Vec<FactionManpowerRow> {
    let mut rows = Vec::new();
    for (faction, slots) in [(EMBER, vec![0, 1, 2]), (GREY, vec![4])] {
        if faction == GREY && !grey_open(h) {
            continue;
        }
        let held: Vec<u32> = slots.into_iter().filter(|&slot| faction_of(slot, h) == Some(faction)).collect();
        rows.extend(held.into_iter().enumerate().map(|(ordinal, slot)| FactionManpowerRow { faction, ordinal: u32::try_from(ordinal).unwrap(), country: id(variant, slot, h), value: contribution(slot, h) }));
    }
    rows
}

fn resources(h: u32) -> Vec<FactionResourceRow> {
    let row = |faction, ordinal, token, raw| FactionResourceRow { faction, ordinal, token, raw };
    vec![row(EMBER, 0, 0, 0), row(EMBER, 1, 11, 1_250_000), row(EMBER, 2, 12, i64::from(h) * 1_000), row(EMBER, 3, 99, 5), row(GREY, 0, 0, 0), row(GREY, 1, 11, 700_000)]
}

pub fn names() -> Names {
    let mut names = Names::default();
    names.insert("PRODUCTION_MATERIALS_ZZ_ORE", "Ore of Tarn");
    names.insert("zz_goal_unity", "Unity of the Pact");
    names
}

pub const GREY_TEMPLATE: u32 = 31;
pub const BOUND_TOKEN: u32 = 41;

struct Content;

impl dataset::definitions::DefinitionSource for Content {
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

    fn faction_template(&self, template: &str, token_of: &mut dataset::definitions::TokenOf<'_>) -> Result<Option<String>, String> {
        match template {
            "zz_grey_template" => Ok(Some(format!("Grey Accord {}", token_of(b"ZZ_BOUND")?.ok_or("zz_bound is not spelled")?))),
            _ => Ok(None),
        }
    }

    fn faction_goal(&self, goal: &str, _: &mut dataset::definitions::TokenOf<'_>) -> Result<Option<dataset::definitions::Goal>, String> {
        let named = |name: Result<&str, &str>| Ok(Some(dataset::definitions::Goal { name: name.map(str::to_owned).map_err(str::to_owned), term: None }));
        match goal {
            "zz_goal_unity" => named(Ok("Unity of the Pact")),
            "zz_goal_dawn" => named(Err("the name holds a scripted expression")),
            "zz_goal_forge" => named(Ok("")),
            _ => Ok(None),
        }
    }

    fn faction_goal_details(&self, goal: &str, _: &mut dataset::definitions::TokenOf<'_>) -> Result<Option<dataset::definitions::FactionGoalDetails>, String> {
        let make = |name: Result<&str, &str>, description: Result<Option<&str>, &str>, term: Option<&str>, term_name: Option<&str>| {
            Ok(Some(dataset::definitions::FactionGoalDetails {
                name: name.map(str::to_owned).map_err(str::to_owned),
                description: description.map(|d| d.map(str::to_owned)).map_err(str::to_owned),
                description_scripted: description.is_ok_and(|d| d.is_some_and(|d| d.contains('['))),
                term: term.map(str::to_owned),
                term_name: term_name.map(str::to_owned),
            }))
        };
        match goal {
            "zz_goal_unity" => make(Ok("Unity of the Pact"), Ok(Some("Unite every member under one banner.")), Some("long_term"), Some("Long Term")),
            "zz_goal_dawn" => make(Err("the name holds a scripted expression"), Ok(Some("[faction.GetName] rises")), Some("short_term"), Some("Short Term")),
            "zz_goal_forge" => make(Ok(""), Ok(None), Some("medium_term"), Some("Medium Term")),
            _ => Ok(None),
        }
    }

    fn faction_goal_icon(&self, goal: &str) -> Result<Option<String>, String> {
        Ok((goal == "zz_goal_unity").then(|| "GFX_zz_goal_unity_group".to_owned()))
    }

    fn leader_trait(&self, _: u32) -> Result<Option<dataset::definitions::LeaderTrait>, String> {
        Ok(None)
    }

    fn operation(&self, _: &str) -> Result<Option<dataset::definitions::Operation>, String> {
        Ok(None)
    }

    fn digest(&self, _: &mut dataset::definitions::Hasher) {}
}

struct Factions;

impl dataset::ScriptedSource for Factions {
    fn expand(&self, scope: dataset::Scope<'_>, _: i32, key: &str, text: &str) -> Result<String, String> {
        match scope {
            dataset::Scope::Faction(EMBER) => Ok(text.replace("[faction.GetName]", "Ember Pact")),
            _ => Err(format!("{key}: {scope:?} is not a faction here")),
        }
    }
}

pub fn definitions() -> dataset::definitions::Definitions {
    dataset::definitions::Definitions::with_source(Arc::new(Content))
}

pub fn goal_progress(h: u32) -> i64 {
    i64::from(h) * 500
}

fn goals(h: u32) -> Vec<FactionGoalEntryRow> {
    let goal = |faction, kind, ordinal, token, status, progress_raw| FactionGoalEntryRow { faction, kind, ordinal, token: Some(token), status, progress_raw, active_sections: Vec::new(), date: 0, slots: 0 };
    vec![
        goal(EMBER, 0, 0, 21, if h >= 70 { 3 } else { 0 }, goal_progress(h)),
        goal(EMBER, 0, 1, 22, 0, crate::faction_goals::UNMEASURED),
        goal(EMBER, 0, 2, 23, 9, 0),
        goal(EMBER, 1, 0, 24, 0, 0),
        goal(EMBER, 2, 0, 25, 0, 0),
        goal(EMBER, 3, 0, 26, 0, 0),
        goal(GREY, 0, 0, 21, 0, 100_000),
    ]
}

const GOAL_TOKENS: [&str; 6] = ["zz_goal_unity", "zz_goal_march", "zz_goal_dawn", "zz_goal_forge", "zz_goal_ashes", "zz_goal_spare"];

pub fn built(slot: u32) -> i64 {
    10 * i64::from(slot + 1)
}

pub fn factories_missing(slot: u32, h: u32) -> bool {
    slot == 5 && (80..90).contains(&h)
}

fn factories(variant: Variant, h: u32) -> Vec<CountryFactoriesRow> {
    (0..COUNT).filter(|&slot| !factories_missing(slot, h)).map(|slot| CountryFactoriesRow { country: id(variant, slot, h), military_total_raw: built(slot) * 100_000 + 99_999, ..Default::default() }).collect()
}

pub fn faction_states(h: u32) -> i64 {
    20 + i64::from(h / 10)
}

pub fn faction_totals(h: u32) -> Vec<FactionTotalRow> {
    let grey = if factories_missing(5, h) { Recorded::NotRecorded } else { Recorded::Value(9) };
    let mut rows = vec![FactionTotalRow { faction: EMBER, controlled_states: Recorded::Value(faction_states(h)), owned_states: Recorded::Value(18), owned_provinces: Recorded::Value(70), ..Default::default() }];
    if h < 60 || h >= 70 {
        rows.push(FactionTotalRow { faction: GREY, controlled_states: grey, ..Default::default() });
    }
    rows
}

pub fn campaign(variant: Variant) -> Campaign {
    let recording = recording(1, |synthetic, h| {
        let holders: Vec<_> = (0..COUNT).map(|slot| holder(&tag(slot), slot, slot, id(variant, slot, h))).collect();
        snapshot(synthetic, TableId::TagHolders, &holders);
        let tags: Vec<TagNameRow> = (0..COUNT).map(|number| TagNameRow { number, tag: tag(number).into_bytes() }).collect();
        snapshot(synthetic, TableId::TagNames, &tags);
        let links: Vec<CountryLinkRow> = (0..COUNT).map(|slot| CountryLinkRow { id: id(variant, slot, h), canonical_slot: slot }).collect();
        snapshot(synthetic, TableId::CountryLinks, &links);
        snapshot(synthetic, TableId::Factions, &[FactionRow { id: GREY, template_token: Some(GREY_TEMPLATE), ..Default::default() }, FactionRow { id: EMBER, name: b"Ember Pact".to_vec(), ..Default::default() }]);
        let definitions: Vec<ResourceDefinitionRow> = (1..=3).map(|id| ResourceDefinitionRow { id, token: 10 + id, active: 1, factory_cost: 0 }).collect();
        snapshot(synthetic, TableId::ResourceDefinitions, &definitions);
        let spelled = |token: u32, literal: &str| LexicalTokenRow { token, literal: literal.as_bytes().to_vec() };
        let goal_tokens = (21..).zip(GOAL_TOKENS).map(|(token, literal)| spelled(token, literal));
        let tokens: Vec<LexicalTokenRow> = [spelled(11, "zz_ore"), spelled(12, "zz_resin"), spelled(13, "zz_glass"), spelled(GREY_TEMPLATE, "zz_grey_template"), spelled(BOUND_TOKEN, "zz_bound")].into_iter().chain(goal_tokens).collect();
        snapshot(synthetic, TableId::LexicalTokens, &tokens);
        snapshot(synthetic, TableId::CountryFactories, &factories(variant, h));
        if !MISSING.contains(&h) {
            snapshot(synthetic, TableId::FactionMembers, &members(variant, h));
            snapshot(synthetic, TableId::FactionUnlocks, &[FactionUnlockRow { faction: GREY, research: 0, manpower: u8::from(grey_open(h)) }, FactionUnlockRow { faction: EMBER, research: 1, manpower: 1 }]);
            snapshot(synthetic, TableId::FactionManpower, &manpower(variant, h));
            snapshot(synthetic, TableId::FactionResources, &resources(h));
            snapshot(synthetic, TableId::FactionGoalEntries, &goals(h));
            snapshot(synthetic, TableId::FactionGoalStatus, &[FactionGoalStatusRow { faction: EMBER, manifest: Some(21) }, FactionGoalStatusRow { faction: GREY, manifest: None }]);
            snapshot(synthetic, TableId::FactionTotals, &faction_totals(h));
        }
    });
    let last = i32::try_from(HOURS).unwrap() - 1;
    let facts = Facts { names: Arc::new(names()), definitions: Arc::new(definitions()), scripted: Arc::new(dataset::Scripted::with_source(Arc::new(Factions))), ..Facts::default() };
    Campaign { facts, recording, stretches: vec![(0, 0, 44), (0, 50, last)], span: Span::new(0, last).unwrap(), witnessed: BTreeMap::new() }
}

pub fn defaults(registration: Registration) -> Instance {
    let descriptor = registration.descriptor();
    descriptor.instance(descriptor.defaults())
}

pub fn stored(registration: Registration, variant: Variant) -> dataset_fixtures::shapes::Hours {
    dataset_fixtures::folded(&campaign(variant), registration, &defaults(registration))
}

pub fn states(dataset: &'static Dataset) -> BTreeMap<i32, State> {
    let registration = Registration::Chain(dataset);
    dataset_fixtures::states(&campaign(ORDINARY), registration, &defaults(registration))
}

pub fn factions_hours() -> BTreeMap<i32, State> {
    states(&crate::factions::DATASET)
}

pub fn cell<'s>(state: &'s State, row: &str, column: &str) -> Option<&'s Cell> {
    let t = &state.table;
    Some(t.cell(t.position(&RowKey::from(row))?, t.column(column)?))
}

pub fn text(cell: Option<&Cell>) -> Option<(String, bool)> {
    match cell? {
        Cell::Text(TextValue::Known(text)) => Some((text.as_str().to_owned(), true)),
        Cell::Text(TextValue::Partial { text, .. }) => Some((text.as_str().to_owned(), false)),
        _ => None,
    }
}

pub fn why(cell: Option<&Cell>) -> Option<String> {
    match cell? {
        Cell::Text(TextValue::NotRecorded(why)) | Cell::Value(Value::NotRecorded(why) | Value::NotApplicable(why)) => Some(why.as_str().to_owned()),
        Cell::Text(TextValue::Partial { reason, .. }) => Some(reason.as_str().to_owned()),
        _ => None,
    }
}

pub fn figure(cell: Option<&Cell>) -> Option<Fixed> {
    match cell? {
        Cell::Value(Value::Zero) => Some(Fixed::from(0)),
        Cell::Value(value) => value.measured(),
        _ => None,
    }
}

pub fn keys(state: &State) -> Vec<&str> {
    let mut keys: Vec<&str> = state.table.rows().iter().map(|row| row.key.as_str()).collect();
    keys.sort_unstable();
    keys
}

fn member(slot: u32) -> String {
    format!("{}#{slot}", tag(slot))
}

#[test]
fn faction_members_name_each_members_faction_hour_by_hour() {
    let hours = factions_hours();
    let at = |h: i32| &hours[&h];
    let ember = crate::factions::key(EMBER);
    let grey = crate::factions::key(GREY);
    assert_eq!(keys(at(10)), [member(0), member(1), member(2), member(4), member(5)], "a row for every linked member; none for a country in no faction, and the unlinked member is not shown");
    assert_eq!(text(cell(at(10), &member(0), "faction")), Some((ember, true)), "the member's faction, by the faction's key");
    assert_eq!(text(cell(at(10), &member(4), "faction")), Some((grey, true)));
    assert_eq!(text(cell(at(10), &member(1), "faction-name")), Some(("Ember Pact".to_owned(), true)), "the name the game stored for the faction");
    assert_eq!(text(cell(at(10), &member(5), "faction-name")), Some((format!("Grey Accord {BOUND_TOKEN}"), true)), "a faction named through its template is named by the recorded template, its token arguments looked up by their spelling");
    let mut unread = campaign(ORDINARY);
    unread.facts.definitions = Arc::default();
    let registration = Registration::Chain(&crate::factions::DATASET);
    let unread = dataset_fixtures::states(&unread, registration, &defaults(registration));
    assert_eq!(text(cell(&unread[&10], &member(5), "faction-name")), Some((format!("Faction {GREY}"), false)), "without the recording's definitions a template-named faction is shown by its id");
    assert!(why(cell(&unread[&10], &member(5), "faction-name")).is_some_and(|why| why.contains("was not read")), "and says why");
    assert!(at(10).population.refused.is_none());
    assert!(at(22).population.refused.as_ref().is_some_and(|why| why.as_str().starts_with("1 faction member is not shown")), "the unlinked member is counted, not dropped silently: {:?}", at(22).population);
    assert!(keys(at(35)).contains(&member(6).as_str()) && !keys(at(25)).contains(&member(6).as_str()), "a country that joins a faction gains its row");
    assert!(keys(at(41)).contains(&member(1).as_str()), "a member stays on its slot when the slot's country id changes");
    assert!(!keys(at(55)).contains(&member(2).as_str()), "a country that leaves loses its row");
    assert!(at(46).missing.is_some() && keys(at(46)).is_empty(), "an hour no session recorded is refused");
    assert!(at(101).missing.as_deref().is_some_and(|why| why.starts_with("Faction memberships are")), "the hour is refused, naming why, while FactionMembers is not recorded: {:?}", at(101).missing);
    assert_eq!(keys(at(110)).len(), 5, "the rows come back with the table");
}

#[test]
fn faction_members_are_keyed_by_slot_a_function_of_the_recording_and_pinned() {
    let registration = Registration::Chain(&crate::factions::DATASET);
    assert_eq!(stored(registration, Variant { ids: 8000 }), stored(registration, ORDINARY), "members are keyed by their slots, so other ids on the same slots store the same bytes");
}

pub fn pool_row(faction: u64, rest: &str) -> String {
    format!("{}/{rest}", crate::factions::key(faction))
}

#[test]
fn faction_pools_hold_each_factions_manpower_and_resources_hour_by_hour() {
    let hours = states(&crate::faction_pools::DATASET);
    let at = |h: i32| &hours[&h];
    let whole = |n: i64| Some(Fixed::from(n));
    assert_eq!(figure(cell(at(10), &pool_row(EMBER, "manpower"), "manpower")), whole(1010 + 500 + 250), "the pool's total is the sum of its contributions");
    assert_eq!(figure(cell(at(10), &pool_row(EMBER, "manpower#0"), "manpower")), whole(1010), "each contribution as recorded");
    assert_eq!(text(cell(at(10), &pool_row(EMBER, "manpower#1"), "tag")).map(|t| t.0), Some(tag(1)), "named by the contributor's country, through its link and slot");
    assert_eq!(text(cell(at(41), &pool_row(EMBER, "manpower#1"), "tag")).map(|t| t.0), Some(tag(1)), "and still after its id changes");
    assert_eq!(why(cell(at(10), &pool_row(GREY, "manpower"), "manpower")).as_deref(), Some(crate::faction_pools::LOCKED), "a pool not unlocked is not applicable, never zero");
    assert!(cell(at(10), &pool_row(GREY, "manpower#0"), "manpower").is_none());
    assert_eq!(figure(cell(at(65), &pool_row(GREY, "manpower"), "manpower")), whole(300), "an unlocked pool shows its contributions");
    assert_eq!(figure(cell(at(55), &pool_row(EMBER, "manpower"), "manpower")), whole(1055 + 500), "a member that leaves stops contributing");
    assert!(cell(at(10), &pool_row(EMBER, "resource#0"), "amount").is_none(), "an empty first slot is not a resource");
    assert_eq!(figure(cell(at(10), &pool_row(EMBER, "resource#1"), "amount")), Some(Fixed::new(1_250_000, 5).unwrap()), "pooled amounts are hundred-thousandths");
    assert_eq!(text(cell(at(10), &pool_row(EMBER, "resource#1"), "name")), Some(("Ore of Tarn".to_owned(), true)), "the resource's name from the interface key of its token");
    assert_eq!(text(cell(at(10), &pool_row(EMBER, "resource#2"), "name")), Some(("PRODUCTION_MATERIALS_ZZ_RESIN".to_owned(), true)), "a key the recording's localisation has no entry for is shown as the key, as the game shows it");
    assert!(matches!(cell(at(10), &pool_row(EMBER, "resource#2"), "art"), Some(Cell::Art(art)) if &*art.handle == "resource/1/1/zz_resin"), "the resource's icon uses ResourceDefs occurrence ordinal");
    assert_eq!(why(cell(at(10), &pool_row(EMBER, "resource#3"), "name")).as_deref(), Some("This resource does not match its recorded definition"), "a slot whose token disagrees is not named");
    assert_eq!(figure(cell(at(30), &pool_row(EMBER, "resource#2"), "amount")), Some(Fixed::new(30_000, 5).unwrap()), "an amount that moves is followed");
    assert_eq!(figure(cell(at(10), &pool_row(GREY, "resource#1"), "amount")), Some(Fixed::new(700_000, 5).unwrap()));
    assert!(at(46).missing.is_some() && keys(at(46)).is_empty(), "an hour no session recorded is refused");
    assert!(
        why(cell(at(101), crate::faction_pools::MANPOWER_STATUS_KEY, "manpower")).is_some_and(|w| w.starts_with("Faction manpower pool is")),
        "missing manpower emits per-pool refusal"
    );
    assert!(
        why(cell(at(101), crate::faction_pools::RESOURCES_STATUS_KEY, "amount")).is_some_and(|w| w.starts_with("Faction resources pool is")),
        "missing resources emits per-pool refusal"
    );
    assert!(cell(at(110), &pool_row(EMBER, "manpower"), "manpower").is_some(), "the rows come back with the tables");
}

#[test]
fn faction_pools_are_a_function_of_the_recording_and_pinned() {
    let registration = Registration::Chain(&crate::faction_pools::DATASET);
    assert_eq!(stored(registration, Variant { ids: 8000 }), stored(registration, ORDINARY), "contributors are named through their slots, so other ids on the same slots store the same bytes");
}

pub fn members_side(hour: i32) -> Side {
    Side::Read(Arc::new(factions_hours().remove(&hour).unwrap()))
}

pub fn faction_names_side(hour: i32) -> Side {
    Side::Read(Arc::new(states(&crate::factions::NAMES_DATASET).remove(&hour).unwrap()))
}

pub fn country(tag: &str) -> Vec<(String, OptionValue)> {
    vec![("country".to_owned(), OptionValue::Country(Some(Arc::from(tag))))]
}

#[test]
fn the_pooled_strength_views_show_the_chosen_countrys_faction_pools() {
    let pools = states(&crate::faction_pools::DATASET);
    let (manpower, resources): (&View, &View) = (&crate::faction_pooled_strength::MANPOWER_VIEW, &crate::faction_pooled_strength::RESOURCES_VIEW);
    let (Program::Stamped(views::Stamped::Bars(manpower_at)), Program::Stamped(views::Stamped::Bars(resources_at))) = (manpower.program, resources.program) else { panic!("pooled strength is drawn as bars") };
    assert_eq!((manpower.kind, manpower.view, resources.view), ("faction-pooled-strength", "manpower", "resources"), "the old app's kind and views");
    assert!(manpower.unbound(&manpower.options(Vec::new()).unwrap()).is_some(), "the view asks for a country first");
    let sides = [members_side(10)];
    let beside = views::Beside::new(manpower.beside(), &sides);
    let state = &pools[&10];
    let population = dataset::rows::population(state);
    let model = manpower_at(&manpower.options(country(&tag(1))).unwrap(), state, &population, &beside, 10).unwrap();
    let rows: Vec<&str> = model.rows.rows().iter().map(|row| row.key.as_str()).collect();
    assert_eq!(rows, [pool_row(EMBER, "manpower#0"), pool_row(EMBER, "manpower#1"), pool_row(EMBER, "manpower#2")], "every contribution of the country's faction, largest first");
    assert!(model.spec.0.caption_right.as_deref().is_some_and(|s| s.contains("manpower")), "pooled manpower total is shown in caption");
    let direct = manpower.options(vec![("faction".to_owned(), OptionValue::Row(Some(Arc::from(crate::factions::key(EMBER)))))]).unwrap();
    assert!(manpower.unbound(&direct).is_none(), "direct faction picker needs no country");
    assert_eq!(manpower_at(&direct, state, &population, &beside, 10).unwrap().rows.len(), 3);
    let locked = manpower_at(&manpower.options(country(&tag(4))).unwrap(), state, &population, &beside, 10).unwrap();
    assert_eq!(locked.rows.len(), 0);
    assert_eq!(locked.spec.0.empty.as_ref().map(|empty| empty.label()), Some("Manpower Pool Locked"));
    assert_eq!(manpower_at(&manpower.options(country(&tag(8))).unwrap(), state, &population, &beside, 10).unwrap_err(), views::choices::not_here(&crate::faction_goals_table::FACTION_OPTION, crate::faction_goals_table::no_faction()), "no faction is a known absence, with the faction chooser beside it");
    let pooled = resources_at(&resources.options(country(&tag(0))).unwrap(), state, &population, &beside, 10).unwrap();
    assert_eq!(pooled.rows.len(), 3, "every pooled resource of the faction");
    assert_eq!(pooled.rows.rows().first().map(|row| row.key.as_str()), Some(pool_row(EMBER, "resource#1").as_str()), "the largest amount first");
    let direct_res = resources.options(vec![("faction".to_owned(), OptionValue::Row(Some(Arc::from(crate::factions::key(GREY)))))]).unwrap();
    assert_eq!(resources_at(&direct_res, state, &population, &beside, 10).unwrap().rows.len(), 1);
    let refused = &pools[&101];
    assert!(manpower_at(&manpower.options(country(&tag(1))).unwrap(), refused, &dataset::rows::population(refused), &beside, 101).unwrap_err().to_string().starts_with("Faction manpower pool is"), "a refused pool says why");
    assert!(resources_at(&resources.options(country(&tag(1))).unwrap(), refused, &dataset::rows::population(refused), &beside, 101).unwrap_err().to_string().starts_with("Faction resources pool is"), "a refused resources pool says why");
}

#[test]
fn faction_goals_reevaluates_scripted_description_when_faction_renames_on_quiet_step() {
    struct HourRename;
    impl dataset::ScriptedSource for HourRename {
        fn expand(&self, scope: dataset::Scope<'_>, hour: i32, _key: &str, text: &str) -> Result<String, String> {
            match scope {
                dataset::Scope::Faction(EMBER) => {
                    let name = if hour >= 1 { "Ash Pact" } else { "Ember Pact" };
                    Ok(text.replace("[faction.GetName]", name))
                }
                _ => Err("unknown faction".to_owned()),
            }
        }
    }

    let recording = dataset::testing::recording(2, |synthetic, _h| {
        dataset::testing::snapshot(synthetic, TableId::LexicalTokens, &[LexicalTokenRow { token: 21, literal: b"zz_goal_dawn".to_vec() }]);
        dataset::testing::snapshot(synthetic, TableId::FactionGoalEntries, &[FactionGoalEntryRow { faction: EMBER, kind: 0, ordinal: 0, token: Some(21), status: 0, progress_raw: 0, active_sections: Vec::new(), date: 0, slots: 0 }]);
        dataset::testing::snapshot(synthetic, TableId::FactionGoalStatus, &[FactionGoalStatusRow { faction: EMBER, manifest: None }]);
    });
    let facts = Facts {
        names: Arc::new(names()),
        definitions: Arc::new(definitions()),
        scripted: Arc::new(dataset::Scripted::with_source(Arc::new(HourRename))),
        ..Facts::default()
    };
    let camp = Campaign { facts, recording, stretches: vec![(0, 0, 1)], span: Span::new(0, 1).unwrap(), witnessed: BTreeMap::new() };
    let reg = Registration::Chain(&crate::faction_goals::DATASET);
    let stepped = dataset_fixtures::states(&camp, reg, &defaults(reg));
    let key = format!("{}/held#0", crate::factions::key(EMBER));
    assert_eq!(cell(&stepped[&0], &key, "description"), Some(&Cell::Text(TextValue::Known(widget_data::Text::new("Ember Pact rises").unwrap()))));
    assert_eq!(cell(&stepped[&1], &key, "description"), Some(&Cell::Text(TextValue::Known(widget_data::Text::new("Ash Pact rises").unwrap()))), "quiet step re-evaluates scripted goal description at hour 1");
}
