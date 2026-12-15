use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::definitions::{Building, Decision, DefinitionSource, Definitions, Focus, Goal, Idea, LeaderTrait, Operation, State as StateDef, TokenOf};
use dataset::fold::{self, Hour};
use dataset::log::Filter;
use dataset::log_read::{Ask, Page};
use dataset::source::{Listings, StoreInputs};
use dataset::testing::{Campaign, Coverage, Covering, HourPlan, Plan, RunPlan, holder, recording, snapshot};
use dataset::{Facts, Identities, Identity, Names, Registration, State};
use native_production::construction_log::{self as log, DATASET, LOG};
use native_production::construction_log_view::{CONSTRUCTION_LOG, construction_table};
use replay_data::rows::{ConstructionProjectRow as P, CountryAppearanceRow, CountryLinkRow, LexicalTokenRow, Recorded, TableId, TagNameRow};
use timeline::Span;
use views::{Beside, OptionValue, Side};
use widget_data::model::{Cell, Paint, RowKey};
use widget_data::{Text, TextValue, Value};

const KRR: u32 = 100;
const MNN: u32 = 101;
const PLANT: u64 = 1;
const RAIL: u64 = 2;
const SEEN: u64 = 3;
const BLIND: i32 = 8;

struct Places;

impl DefinitionSource for Places {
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

    fn state(&self, id: u32) -> Result<Option<StateDef>, String> {
        Ok(match id {
            5 => Some(StateDef { name_key: Ok("zq_state_alder".to_owned()) }),
            6 => Some(StateDef { name_key: Ok("zq_state_brisk".to_owned()) }),
            _ => None,
        })
    }

    fn define_i32(&self, section: &str, name: &str) -> Result<i32, String> {
        match (section, name) {
            ("NProduction", "MAX_CIV_FACTORIES_PER_LINE") => Ok(15),
            _ => Err(format!("{section}.{name} is not defined here")),
        }
    }

    fn gui_icon_sprite(&self, window: &str, icon: &str) -> Result<Option<String>, String> {
        Ok(((window, icon) == ("production_building_line_entry", "picture")).then(|| "GFX_zq_strip".to_owned()))
    }

    fn building(&self, token: &str) -> Result<Option<Building>, String> {
        Ok(match token {
            "zq_plant" => Some(Building { name_key: "zq_plant_name".to_owned(), icon_frame: Some(1), special_icon: None }),
            "zq_track" => Some(Building { name_key: "zq_track_name".to_owned(), icon_frame: None, special_icon: Some("GFX_zq_track".to_owned()) }),
            _ => None,
        })
    }

    fn digest(&self, hash: &mut dataset::definitions::Hasher) {
        hash.update(b"native-production-construction-log-places-v1");
    }
}

fn names() -> Names {
    let mut names = Names::default();
    names.insert("zq_plant_name", "Zeqq works");
    names.insert("zq_track_name", "Zeqq track");
    names.insert("zq_state_alder", "Alder Reach");
    names.insert("zq_state_brisk", "Brisk Fold");
    names
}

fn identities() -> Identities {
    let mut ids = Identities::default();
    ids.known(0, 100);
    for (tag, name, index) in [("KRR", "Korr Republic", 0), ("MNN", "Menn Union", 1)] {
        ids.push(tag, 0, Identity { name: TextValue::Known(Text::new(name).unwrap()), paint: Paint::Series(index), art: Some(dataset::art::flag([tag], tag)) });
    }
    ids
}

fn plant(h: i32) -> Option<P> {
    let row = P { line: PLANT, kind: P::BUILDING, country: KRR, building_type: Some(11), target_state: Some(5), created_hour: Some(1), first_read: 1, factories: Recorded::Value(5), remaining: Recorded::Value(3), repair_levels: Recorded::Value(0), cost: Some(1_080_000_000), construction_raw: Recorded::Value(500_000), observed_since_creation: true, ..Default::default() };
    match h {
        1..=3 => Some(row),
        4 | 5 => Some(P { built: 1, remaining: Recorded::Value(2), ..row }),
        6 => Some(P { built: 3, remaining: Recorded::Value(0), end: P::FINISHED, end_known_at: Some(6), ..row }),
        _ => None,
    }
}

fn rail(h: i32) -> Option<P> {
    (h >= 2).then(|| P { line: RAIL, kind: P::RAILWAY, country: MNN, building_type: Some(12), target_state: Some(5), to_state: Some(6), created_hour: Some(0), first_read: 2, earlier_unknown: true, factories: Recorded::Value(0), remaining: Recorded::Value(4), repair_levels: Recorded::Value(0), census_read: Some(2), route_provinces: Some(7), base_level: Some(1), target_level: Some(3), cost: Some(5_000_000_000), first_repair_tick: Some(2), observed_since_creation: true, left_unbuilt: Recorded::NotRecorded, ..Default::default() })
}

fn seen(h: i32) -> Option<P> {
    (3..=5).contains(&h).then(|| P { line: SEEN, kind: P::BUILDING, output_alone: true, first_read: 3, factories: Recorded::NotRecorded, remaining: Recorded::NotRecorded, repair_levels: Recorded::NotRecorded, ..Default::default() })
}

fn campaign() -> Campaign {
    let recording = recording(1, |s, ordinal| {
        let h = ordinal as i32;
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR), holder("MNN", 1, 1, MNN)]);
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: KRR, canonical_slot: 0 }, CountryLinkRow { id: MNN, canonical_slot: 1 }]);
        snapshot(s, TableId::CountryAppearance, &[CountryAppearanceRow { country: KRR, ..Default::default() }, CountryAppearanceRow { country: MNN, ..Default::default() }]);
        let literal = |token: u32, text: &str| LexicalTokenRow { token, literal: text.as_bytes().to_vec() };
        snapshot(s, TableId::LexicalTokens, &[literal(11, "zq_plant"), literal(12, "zq_track")]);
        if h != BLIND {
            let rows: Vec<P> = [plant(h), rail(h), seen(h)].into_iter().flatten().collect();
            snapshot(s, TableId::ConstructionProjects, &rows);
        }
    });
    Campaign {
        recording,
        stretches: vec![(0, 0, 9), (0, 12, 19)],
        span: Span::new(0, 19).unwrap(),
        facts: Facts { identities: Arc::new(identities()), names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(Places))), ..Facts::default() },
        witnessed: BTreeMap::new(),
    }
}

fn instance() -> dataset::Instance {
    LOG.instance(LOG.defaults())
}

fn all() -> Ask {
    Ask { offset: 0, limit: 10, filter: None, sift: Default::default() }
}

fn said(cell: &Cell) -> Option<&str> {
    match cell {
        Cell::Text(text) => text.text().map(|t| t.as_str()),
        _ => None,
    }
}

fn why(cell: &Cell) -> Option<&str> {
    match cell {
        Cell::Text(TextValue::NotRecorded(why)) | Cell::Value(Value::NotRecorded(why) | Value::NotApplicable(why)) => Some(why.as_str()),
        _ => None,
    }
}

fn row<'p>(page: &'p Page, id: u64) -> &'p [Cell] {
    &page.rows.iter().find(|r| r.occurrence.id == id).unwrap_or_else(|| panic!("project {id} is not on the page")).occurrence.cells
}

#[test]
fn the_construction_log_logs_each_project_once_and_amends_its_levels_factories_and_status() {
    let campaign = campaign();
    let mut baked = dataset_fixtures::log(&campaign, Registration::Stream(&DATASET), &instance());

    let early = baked.page(5, all());
    assert_eq!(early.total, 3);
    let born: Vec<i32> = early.rows.iter().map(|r| r.occurrence.born).collect();
    assert_eq!(born, [3, 2, 1], "newest first, each born the hour it was first seen");
    let works = row(&early, PLANT);
    assert_eq!(works[log::DATE], Cell::Int(1));
    assert_eq!(said(&works[log::BUILDING]), Some("Zeqq works"), "named through the recorded building definitions");
    assert_eq!(works[log::ART], Cell::Art(dataset::art::sprite_frame("GFX_zq_strip", 1, "zq_plant")), "a building is drawn from the queue's strip at its icon frame");
    assert_eq!(works[log::COUNTRY], Cell::Int(0));
    assert_eq!(said(&works[log::PLACE]), Some("Alder Reach"));
    assert_eq!(said(&works[log::LEVELS]), Some("1 / 3 levels"));
    assert_eq!(works[log::FACTORIES], Cell::Int(5));
    assert_eq!(said(&works[log::STATUS]), Some(log::BUILDING_NOW));
    assert_eq!(works[log::MOST_FACTORIES], Cell::Int(15), "the most a line takes, from the recording's own defines");
    assert_eq!(works[log::COST], Cell::Value(Value::known(widget_data::Fixed::integer(10_800))));
    assert_eq!(works[log::CONSTRUCTION_OUTPUT], Cell::Value(Value::known(widget_data::Fixed::from_i64(500_000, 5).unwrap())), "read from its creation, its output is whole");
    assert_eq!((works[log::ENDED].clone(), works[log::RAILWAY].clone()), (Cell::Empty, Cell::Int(0)));

    let track = row(&early, RAIL);
    assert_eq!(said(&track[log::PLACE]), Some("Alder Reach \u{2013} Brisk Fold"), "a railway runs between two states");
    assert_eq!(said(&track[log::STATUS]), Some(log::WAITING), "no factories on it");
    assert_eq!((track[log::DATE].clone(), track[log::FIRST_SEEN].clone()), (Cell::Int(0), Cell::Int(2)), "created before the recording first read it, the railway is dated by its creation and remembers when it was first seen");
    assert_eq!((works[log::BUILDING_KEY].clone(), track[log::BUILDING_KEY].clone()), (Cell::Key(RowKey::from("zq_plant")), Cell::Key(RowKey::from("zq_track"))), "each project keeps its building's token for the building-type filter");
    assert_eq!((works[log::WORK].clone(), track[log::WORK].clone()), (Cell::Key(RowKey::from(log::NEW_WORK)), Cell::Key(RowKey::from(log::BOTH_WORK))), "levels left to build are new work, and a begun repair makes the railway a repair too");
    assert_eq!(said(&track[log::LEVELS]), Some("0 / 4 levels"), "a project read before levels were counted shows the levels its queue reads support, as of its first read");
    assert!(matches!(track[log::ART], Cell::Art(_)), "a special icon is the building's own sprite");
    assert_eq!(track[log::MOST_FACTORIES], Cell::Empty, "the game settles a railway line's most factories only once factories arrive");
    assert_eq!((track[log::ROUTE_PROVINCES].clone(), said(&track[log::RAILWAY_LEVELS])), (Cell::Int(7), Some("1 \u{2192} 3")), "the census reads a railway's route and levels");
    assert_eq!((track[log::CONSTRUCTION_OUTPUT].clone(), track[log::REPAIR_OUTPUT].clone()), (Cell::Value(Value::Zero), Cell::Value(Value::Zero)), "a line waiting for factories has put nothing into new levels yet, and a repair begun without output is an exact zero");

    let alone = row(&early, SEEN);
    assert!(why(&alone[log::COUNTRY]).is_some_and(|w| w.contains("owner")), "{:?}", alone[log::COUNTRY]);
    assert_eq!(said(&alone[log::STATUS]), Some(log::OBSERVED));
    assert!(why(&alone[log::BUILDING]).is_some_and(|w| w.contains("Building type")));
    assert_eq!((alone[log::BUILDING_KEY].clone(), alone[log::WORK].clone()), (Cell::Empty, Cell::Empty), "a project whose building and work no read shows matches no building type and no work kind");

    let done = baked.page(7, all());
    let works = row(&done, PLANT);
    assert_eq!(said(&works[log::STATUS]), Some(log::BUILT), "amended at its end");
    assert_eq!(said(&works[log::LEVELS]), Some("3 / 3 levels"));
    assert_eq!(works[log::WORK], Cell::Key(RowKey::from(log::NEW_WORK)), "a finished project keeps the work it did");
    assert!(why(&works[log::FACTORIES]).is_some_and(|w| w.contains("No longer in queue")));
    assert_eq!((works[log::ENDED].clone(), works[log::MOST_FACTORIES].clone()), (Cell::Int(6), Cell::Empty), "the hour its end was known, and no factory cap once out of the queue");
    assert_eq!(done.total, 3, "an ended project keeps its place");

    let blind = baked.page(9, all());
    assert_eq!(blind.gaps.len(), 1);
    assert_eq!((blind.gaps[0].first, blind.gaps[0].last), (BLIND, BLIND));
    assert!(blind.bounded, "the count is a lower bound once an hour was dark");

    let later = baked.page(13, all());
    assert_eq!(later.total, 4, "a project open when the next stretch begins is logged again there");
    assert_eq!(later.rows[0].occurrence.born, 12);

    let mut by = |slot| baked.page(7, Ask { filter: Some(Filter::one(log::COUNTRY as u8, slot)), ..all() }).total;
    assert_eq!((by(0), by(1), by(2)), (1, 1, 0), "the filter is the owner's slot");
}

#[test]
fn a_project_open_at_a_load_goes_on_in_its_own_occurrence_when_the_loaded_game_keeps_its_line() {
    let recording = dataset::testing::recording_runs(&[(0, 6), (6, 6)], |s, run, ordinal| {
        let h = i32::try_from(ordinal).unwrap() + if run == 0 { 0 } else { 6 };
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR), holder("MNN", 1, 1, MNN)]);
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: KRR, canonical_slot: 0 }, CountryLinkRow { id: MNN, canonical_slot: 1 }]);
        snapshot(s, TableId::CountryAppearance, &[CountryAppearanceRow { country: KRR, ..Default::default() }, CountryAppearanceRow { country: MNN, ..Default::default() }]);
        let literal = |token: u32, text: &str| LexicalTokenRow { token, literal: text.as_bytes().to_vec() };
        snapshot(s, TableId::LexicalTokens, &[literal(11, "zq_plant"), literal(12, "zq_track")]);
        let works = P { line: PLANT, kind: P::BUILDING, country: KRR, building_type: Some(11), target_state: Some(5), created_hour: Some(1), first_read: 1, factories: Recorded::Value(5), remaining: Recorded::Value(3), repair_levels: Recorded::Value(0), construction_raw: Recorded::Value(500_000), observed_since_creation: true, ..Default::default() };
        let loaded = P { first_read: 6, construction_raw: Recorded::Value(100_000), observed_since_creation: false, ..works.clone() };
        let rows: Vec<P> = match h {
            0 => Vec::new(),
            1..=5 => [Some(works), rail(h)].into_iter().flatten().collect(),
            6..=7 => vec![loaded],
            _ => vec![P { built: 1, remaining: Recorded::Value(2), ..loaded }],
        };
        snapshot(s, TableId::ConstructionProjects, &rows);
    });
    let campaign = Campaign {
        recording,
        stretches: vec![(0, 0, 5), (1, 6, 11)],
        span: Span::new(0, 11).unwrap(),
        facts: Facts { identities: Arc::new(identities()), names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(Places))), ..Facts::default() },
        witnessed: BTreeMap::new(),
    };
    let mut baked = dataset_fixtures::log(&campaign, Registration::Stream(&DATASET), &instance());
    let page = baked.page(9, all());
    assert_eq!(page.total, 2, "the factory the loaded game still builds under the same line is not logged again: {:?}", page.rows.iter().map(|r| (r.occurrence.born, r.occurrence.id)).collect::<Vec<_>>());
    let works = row(&page, PLANT);
    assert_eq!(page.rows.iter().find(|r| r.occurrence.id == PLANT).unwrap().occurrence.born, 1, "it keeps the hour it was first seen");
    assert_eq!(said(&works[log::LEVELS]), Some("1 / 3 levels"), "and is amended by the session that loaded the game");
    assert_eq!(works[log::CONSTRUCTION_OUTPUT], Cell::Value(Value::known(widget_data::Fixed::integer(6))), "the loaded game's count starts again, so it adds to what the earlier session read");
    let track = row(&page, RAIL);
    assert!(why(&track[log::STATUS]).is_some_and(|w| w.contains("not recorded")), "the railway the loaded game no longer holds ended while construction was not recorded: {:?}", track[log::STATUS]);
}

fn labels(campaign: &Campaign, hour: i32) -> State {
    let countries = dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults());
    dataset_fixtures::states(campaign, Registration::Chain(&dataset::countries::DATASET), &countries)[&hour].clone()
}

#[test]
fn the_construction_log_view_lists_projects_newest_first_with_their_owner_gaps_and_a_count() {
    assert_eq!(CONSTRUCTION_LOG.hosted(), Ok(()));
    assert_eq!((CONSTRUCTION_LOG.kind, CONSTRUCTION_LOG.view, CONSTRUCTION_LOG.title, CONSTRUCTION_LOG.group), ("construction-log", "default", "Construction Log", "Economy"));
    let campaign = campaign();
    let mut baked = dataset_fixtures::log(&campaign, Registration::Stream(&DATASET), &instance());
    let page = baked.page(9, all());
    let sides = [Side::Read(Arc::new(labels(&campaign, 7)))];
    let beside = Beside::new(CONSTRUCTION_LOG.beside(), &sides);
    let options = CONSTRUCTION_LOG.options(Vec::new()).unwrap();
    let model = construction_table(&options, &page, &beside, 9).unwrap();
    let works = model.rows().position(&RowKey::from("1-1")).expect("the plant's row, keyed by its birth hour and id");
    let text = widget_models::table::exact_text(&model, works, model.column("country").unwrap());
    assert!(text.contains("Korr Republic"), "the owner named through world.countries: {text}");
    assert!(model.spec().gaps.is_empty(), "a stretch the reads missed is not a gap in the recording");
    assert!(model.spec().end_note.as_deref().is_some_and(|n| n == "3 Construction Projects"), "{:?}", model.spec().end_note);
    let tips = |model: &widget_models::table::TableModel, row: usize| model.rows().info(row).tips.iter().map(|tip| tip.label.to_string()).collect::<Vec<_>>();
    assert_eq!(tips(&model, works), ["Started", "Finished", "Cost Per Level", "Construction Output"], "an ended project's lifecycle and what went into it");
    let track = model.rows().position(&RowKey::from("2-2")).expect("the railway's row");
    assert_eq!(tips(&model, track), ["Factories", "Started", "Route Cost", "Construction Output", "Repair Output", "Railway Level", "Provinces On Route"]);
    assert_eq!(widget_models::table::exact_text(&model, track, model.column("factories").unwrap()), "0", "a railway with no factories has no most to show yet");
    let bare = CONSTRUCTION_LOG.options([("art".to_owned(), OptionValue::Toggle(false))]).unwrap();
    let plain = construction_table(&bare, &page, &beside, 9).unwrap();
    let track = plain.rows().position(&RowKey::from("2-2")).unwrap();
    assert_eq!(tips(&plain, track).len(), 7, "game artwork off keeps every fact");
    let art = |model: &widget_models::table::TableModel, row: usize| match model.rows().cell(row, model.column("building").unwrap()) {
        widget_models::table::TableCell::Who(who) => who.art.is_some(),
        _ => false,
    };
    assert!(art(&model, track) && !art(&plain, track), "the toggle shows and hides the building's game artwork");

    let chosen = CONSTRUCTION_LOG.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("MNN#1"))))]).unwrap();
    assert_eq!(views::log::country(&LOG, "country", &chosen, "country"), Some(Filter::one(log::COUNTRY as u8, 1)), "the country option is the store's filter");
}

#[test]
fn production_construction_log_holds_the_bakes_property_and_its_pin() {
    let campaign = campaign();
    let registration = Registration::Stream(&DATASET);
    dataset_fixtures::shapes::property(&campaign, registration, &instance(), 16).unwrap();
}

type Took = (i32, Vec<u8>, Vec<(i32, u64)>);

fn hours_handed_over_after(plan: &Plan, covering: &Covering, stop: Option<usize>) -> Vec<Took> {
    let facts = Facts::default();
    let instance = instance();
    let tables: Vec<(TableId, Vec<usize>, bool)> = DATASET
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
    let mut stream = (DATASET.open)(&instance, &facts);
    let mut inputs: Option<StoreInputs> = None;
    let mut before = Vec::new();
    let mut held: Option<(Listings, Vec<_>)> = None;
    let mut open: Option<(u32, i32)> = None;
    let mut recorded = 0usize;
    let mut took = Vec::new();
    plan.write_seen_covering(covering, &mut |store, run, hour, seen| {
        if !seen {
            open = None;
            return;
        }
        let first = open != Some((run, hour - 1));
        open = Some((run, hour));
        if first {
            stream = (DATASET.open)(&instance, &facts);
            inputs = None;
            held = None;
        }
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
        stream.hour(&if resumed { at.resuming() } else { at });
        held_inputs.statuses(store, &mut before);
        let mut bytes = Vec::new();
        stream.take(&mut bytes);
        if first {
            bytes.clear();
            stream.seed(&mut bytes);
        }
        let mut closed = Vec::new();
        stream.closed(&mut |born, id| closed.push((born, id)));
        took.push((hour, bytes, closed));
        recorded += 1;
        if stop == Some(recorded) {
            let mut records = Vec::new();
            assert!(stream.export(&mut |key, bytes| records.push((key, bytes.to_vec()))), "the construction log hands over its state");
            stream = (DATASET.open)(&instance, &facts);
            stream.import(&records).unwrap_or_else(|why| panic!("hour {hour}: {why}"));
            held = Some((held_inputs.listings(), before.clone()));
            inputs = None;
        }
    });
    took
}

#[test]
fn the_construction_log_taken_up_at_any_hour_keeps_untouched_projects_as_the_unbroken_log_does_after_the_lexicon_was_not_read() {
    let read = || HourPlan::recorded(Vec::new());
    let unread = |coverage| HourPlan::recorded(Vec::new()).covered(TableId::LexicalTokens, coverage);
    let plan = Plan::new(vec![RunPlan::new(vec![unread(Coverage::Unavailable), unread(Coverage::Truncated), read(), read(), read(), unread(Coverage::NotRecorded), read(), read(), read(), read()])]);
    for seed in 0..6 {
        let covering = Covering::of([TableId::ConstructionProjects], seed);
        let unbroken = hours_handed_over_after(&plan, &covering, None);
        for stop in 1..unbroken.len() {
            let resumed = hours_handed_over_after(&plan, &covering, Some(stop));
            for (kept, continued) in unbroken.iter().zip(&resumed) {
                assert!(kept == continued, "seed {seed}, taken up after {stop} recorded hours: the log differs at hour {}", kept.0);
            }
        }
    }
}

fn sifted_ids(baked: &mut dataset_fixtures::Log, hour: i32, options: &views::Options) -> Vec<u64> {
    let views::Program::Stamped(views::Stamped::Log(program)) = CONSTRUCTION_LOG.program else { panic!("the construction log is a stamped log") };
    let sift = views::log::sifted(&program, options, &Beside::NONE);
    baked.page(hour, Ask { sift, ..all() }).rows.iter().map(|row| row.occurrence.id).collect()
}

#[test]
fn the_construction_log_narrows_to_building_types_work_and_the_queue_and_orders_by_its_date() {
    use native_production::construction_log_view::{ORDER, PROJECTS, QUEUED, START, TYPES};
    let campaign = campaign();
    let mut baked = dataset_fixtures::log(&campaign, Registration::Stream(&DATASET), &instance());
    let with = |given: Vec<(&str, OptionValue)>| CONSTRUCTION_LOG.options(given.into_iter().map(|(name, value)| (name.to_owned(), value))).unwrap();
    let types = |keys: &[&str]| (TYPES.name, OptionValue::Rows(keys.iter().map(|key| Arc::from(*key)).collect()));

    assert_eq!(sifted_ids(&mut baked, 7, &with(Vec::new())), [SEEN, RAIL, PLANT], "with nothing chosen, every project in the order first seen");
    assert_eq!(sifted_ids(&mut baked, 7, &with(vec![types(&["zq_track"])])), [RAIL], "a building type keeps its own projects");
    assert_eq!(sifted_ids(&mut baked, 7, &with(vec![types(&["zq_plant", "zq_track"])])), [RAIL, PLANT], "several types keep each, and a project whose building is not spelled matches none");
    let projects = |kind: &str| (PROJECTS.name, OptionValue::Choice(Arc::from(kind)));
    assert_eq!(sifted_ids(&mut baked, 7, &with(vec![projects("new")])), [RAIL, PLANT], "new buildings keep every project that builds levels");
    assert_eq!(sifted_ids(&mut baked, 7, &with(vec![projects("repair")])), [RAIL], "repairs keep a project that repairs, though it also builds");
    let queued = (QUEUED.name, OptionValue::Toggle(true));
    let in_queue = sifted_ids(&mut baked, 7, &with(vec![queued.clone()]));
    assert!(in_queue.contains(&RAIL) && !in_queue.contains(&PLANT), "the queue keeps the waiting railway and leaves out the finished plant: {in_queue:?}");
    assert_eq!(sifted_ids(&mut baked, 5, &with(vec![queued])), [SEEN, RAIL, PLANT], "and keeps every project still building at the hour shown");

    let order = |choice: &str| (ORDER.name, OptionValue::Choice(Arc::from(choice)));
    assert_eq!(sifted_ids(&mut baked, 7, &with(vec![order(START)])), [SEEN, PLANT, RAIL], "by date, the railway created before the recording read it comes last");
    assert_eq!(sifted_ids(&mut baked, 7, &with(vec![order(START), (views::log::REVERSED.name, OptionValue::Toggle(true))])), [RAIL, PLANT, SEEN]);
    assert_eq!(sifted_ids(&mut baked, 7, &with(vec![(views::log::REVERSED.name, OptionValue::Toggle(true))])), [PLANT, RAIL, SEEN], "first seen reversed is the order the recording first read them");

    assert!(CONSTRUCTION_LOG.options([("search".to_owned(), OptionValue::Text(Arc::from("works")))]).is_err(), "the construction log offers no search");
}
