use std::collections::BTreeMap;
use std::sync::Arc;

use dashboard_engine::{Clock, Page, Placement, Store};
use dataset::definitions::{Decision, DefinitionSource, Focus, Goal, Hasher, Idea, LeaderTrait, Operation, StrategicRegion, Terrain, TokenOf};
use dataset::testing::{Campaign, holder, recording, snapshot, subject_row};
use dataset::{Facts, Identities, Identity, Instance, Registration};
use replay_data::rows::{
    AirLossTotalRow, CountryFactoriesRow, CountryLinkRow, CountryNukeTotalRow, CountryRow, NavalRegionControlRow, Recorded, RelationOpinionRow, SliceReadRow, SubjectRow, TableId, TagHolderRow, TagNameRow,
};
use scene_marks::{Fades, Rect};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use timeline::Span;
use views::{OptionValue, View};
use widget_core::model::{Paint, RowKey};
use widget_core::testing::MonoMeasure;
use widget_core::{Body, Ctx, Fixed, Text, TextValue};
use widget_time_chart::{Answer, TimeChart};

const MOVE: i32 = 24;
const LAST: i32 = 47;
const KQA: u32 = 70;
const KQB: u32 = 20;
const KQC: u32 = 30;
const KQD: u32 = 40;
const REGION: u32 = 9;

fn slot_of(id: u32, hour: i32) -> Option<u32> {
    match id {
        KQA => Some(if hour < MOVE { 7 } else { 3 }),
        KQB => (hour < MOVE).then_some(3),
        KQC => (hour >= MOVE).then_some(7),
        KQD => Some(5),
        _ => None,
    }
}

fn tag(id: u32) -> (&'static str, u32) {
    match id {
        KQA => ("KQA", 1),
        KQB => ("KQB", 2),
        KQC => ("KQC", 3),
        _ => ("KQD", 4),
    }
}

fn nukes(id: u32, hour: i32) -> i64 {
    match id {
        KQA if hour < MOVE => 100,
        KQA => 110,
        KQB => 500,
        KQC => 50,
        _ => 300,
    }
}

fn share(id: u32, hour: i32) -> i64 {
    match id {
        KQA if hour < MOVE => 75,
        KQA => 60,
        KQB => 20,
        _ => 10,
    }
}

struct Seas;

impl DefinitionSource for Seas {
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
    fn strategic_region(&self, id: u32) -> Result<Option<StrategicRegion>, String> {
        Ok((id == REGION).then(|| StrategicRegion { name_key: "ZZ_SEA_9".to_owned(), sea: Ok(true), naval_terrain: Some("zz_flat".to_owned()) }))
    }
    fn terrain(&self, name: &str) -> Result<Option<Terrain>, String> {
        Ok((name == "zz_flat").then_some(Terrain { minimum_seazone_dominance: 0 }))
    }
    fn define_fixed5(&self, section: &str, name: &str) -> Result<i64, String> {
        if section == "NNavy" && name == "DOMINANCE_CONTROLLED_THRESHOLD_RATIO" { Ok(50_000) } else { Err(format!("NDefines.{section}.{name} is absent")) }
    }
    fn digest(&self, hash: &mut Hasher) {
        hash.update(b"identity-seas/v1");
    }
}

fn campaign() -> Campaign {
    let ids = [KQA, KQB, KQC, KQD];
    let recorded = recording(1, |s, ordinal| {
        let hour = i32::try_from(ordinal).unwrap();
        snapshot(s, TableId::TagNames, &ids.iter().map(|&id| TagNameRow { number: tag(id).1, tag: tag(id).0.as_bytes().to_vec() }).collect::<Vec<_>>());
        let held: Vec<(u32, u32)> = ids.iter().filter_map(|&id| Some((id, slot_of(id, hour)?))).collect();
        snapshot(s, TableId::TagHolders, &held.iter().map(|&(id, slot)| holder(tag(id).0, tag(id).1, slot, id)).collect::<Vec<TagHolderRow>>());
        snapshot(s, TableId::Countries, &held.iter().map(|&(id, slot)| CountryRow { id, canonical_slot: slot, tag: tag(id).0.as_bytes().to_vec(), ..Default::default() }).collect::<Vec<_>>());
        snapshot(s, TableId::CountryLinks, &held.iter().map(|&(id, slot)| CountryLinkRow { id, canonical_slot: slot }).collect::<Vec<_>>());
        snapshot(s, TableId::CountryFactories, &held.iter().map(|&(id, _)| CountryFactoriesRow { country: id, military_total_raw: nukes(id, hour) * 100_000, ..Default::default() }).collect::<Vec<_>>());
        snapshot(s, TableId::CountryNukeTotals, &held.iter().map(|&(id, _)| CountryNukeTotalRow { country: id, total: Recorded::Value(nukes(id, hour)), ..Default::default() }).collect::<Vec<_>>());
        let losses = |id: u32, slot: u32| AirLossTotalRow {
            slot,
            id,
            region: REGION,
            cause: 1,
            dealt_known: Recorded::Value(0),
            dealt_unknown: Recorded::Value(0),
            taken_known: Recorded::Value(nukes(id, hour) * 100_000),
            taken_unknown: Recorded::Value(0),
            late: 0,
        };
        snapshot(s, TableId::AirLossTotals, &held.iter().map(|&(id, slot)| losses(id, slot)).collect::<Vec<_>>());
        let control = |id: u32, slot: u32| NavalRegionControlRow {
            viewer: slot,
            region: REGION,
            friendly: Recorded::Value(share(id, hour) * 1_000),
            enemy: Recorded::Value((100 - share(id, hour)) * 1_000),
            ratio_friendly: Recorded::Value(share(id, hour) * 1_000),
            ratio_enemy: Recorded::Value((100 - share(id, hour)) * 1_000),
            own: Recorded::Value(share(id, hour) * 1_000),
            control_refusal: Vec::new(),
            share_refusal: Vec::new(),
        };
        snapshot(s, TableId::NavalRegionControl, &held.iter().filter(|(id, _)| *id != KQD).map(|&(id, slot)| control(id, slot)).collect::<Vec<_>>());
        snapshot::<replay_data::rows::ShipRow>(s, TableId::Ships, &[]);
        snapshot::<replay_data::rows::NavalMissionLedgerRow>(s, TableId::NavalMissionLedgers, &[]);
        snapshot::<replay_data::rows::AirCountryRelationRow>(s, TableId::AirCountryRelations, &[]);
        let overlord = if hour < MOVE { KQB } else { KQA };
        snapshot(s, TableId::Subjects, &[SubjectRow { start_hour: if hour < MOVE { 0 } else { MOVE }, ..subject_row(overlord, KQD) }]);
        let opinion = if hour < MOVE { 45 } else { -20 };
        snapshot(s, TableId::RelationOpinions, &[RelationOpinionRow { owner_country: overlord, target_country: KQD, opinion }]);
        let opinions = u32::try_from(TableId::RelationOpinions.index()).unwrap();
        snapshot(s, TableId::SliceReads, &held.iter().map(|&(id, _)| SliceReadRow { table: opinions, owner: id, sample_hour: hour }).collect::<Vec<_>>());
    });
    let stretches = vec![(0, 0, LAST)];
    let mut identities = Identities::default();
    identities.known(0, LAST);
    for (index, (tag, name)) in [("KQA", "Zedland"), ("KQB", "Bexmark"), ("KQC", "Corvane"), ("KQD", "Dravosk")].into_iter().enumerate() {
        identities.push(tag, 0, Identity { name: TextValue::Known(Text::new(name).unwrap()), paint: Paint::Series(u8::try_from(index).unwrap()), art: None });
    }
    let tenures = dataset::tenures::Tenures::read(&recorded, &stretches);
    let definitions = Arc::new(dataset::definitions::Definitions::with_source(Arc::new(Seas)));
    let facts = Facts { identities: Arc::new(identities), tenures: Arc::new(tenures), definitions, ..Facts::default() };
    Campaign { facts, recording: recorded, stretches, span: Span::new(0, LAST).unwrap(), witnessed: BTreeMap::new() }
}

struct Seen {
    baked: bake::testing::Baked,
    store: Store,
}

fn view(kind: &str, name: &str) -> &'static View {
    catalogue::view(kind, name).unwrap_or_else(|| panic!("no view {kind}/{name}"))
}

fn options(view: &'static View, given: Vec<(&str, OptionValue)>) -> views::Options {
    view.options(given.into_iter().map(|(k, v)| (k.to_owned(), v))).unwrap()
}

fn baked(campaign: &Campaign, views: &[(&'static View, &views::Options)]) -> Seen {
    let mut units: Vec<(Registration, Instance)> = Vec::new();
    for (view, options) in views {
        for instance in view.sources(options).unwrap() {
            if !units.iter().any(|(_, i)| *i == instance) {
                units.push((catalogue::dataset(instance.name()).unwrap_or_else(|| panic!("{} is catalogued", instance.name())), instance));
            }
        }
    }
    let baked = bake::testing::bake_campaign(campaign, &units).unwrap();
    let store = Store::new(baked.cache.clone(), baked.recording.clone(), baked.span, catalogue::dataset);
    Seen { baked, store }
}

struct Kit {
    tokens: Tokens,
    styles: FamilyStyles,
    text: MonoMeasure,
}

impl Kit {
    fn new() -> Self {
        Kit { tokens: Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE), styles: FamilyStyles::at(Scale::ONE), text: MonoMeasure { em: 0.55 } }
    }

    fn cx(&self) -> Ctx<'_> {
        Ctx::new(&self.tokens, &self.styles, &self.text, 0)
    }
}

fn clock(hour: i32, generation: u64) -> Clock {
    Clock { position: f64::from(hour) + 0.5, speed: 0.0, frame_rate: 60.0, playing: false, generation }
}

fn shown(seen: &mut Seen, view: &'static View, options: views::Options, hour: i32) -> Page {
    let rect = Rect::new(0.0, 0.0, 600.0, 360.0);
    let mut page = Page::new(vec![Placement { key: 0, view, options, rect }], seen.baked.span).unwrap();
    let kit = Kit::new();
    for _ in 0..8 {
        page.read(&mut seen.store, &clock(hour, 1));
        page.update(&kit.cx(), &clock(hour, 1), 0.0, Fades::NONE, |_, _| {});
        if matches!(page.hosted(0).body(), Body::Picture) {
            return page;
        }
    }
    panic!("{} at hour {hour} shows {:?}", view.id(), page.hosted(0).body());
}

fn number(answer: Option<Answer>) -> Option<i64> {
    match answer? {
        Answer::At { value, .. } | Answer::Listed { value, .. } => value.measured().and_then(|f| i64::try_from(f.trunc()).ok()),
        _ => None,
    }
}

fn chart_numbers(page: &Page, line: &str, hours: &[i32]) -> Vec<Option<i64>> {
    let model = page.panel_of::<TimeChart>(0).and_then(|p| p.model()).expect("a chart model");
    hours.iter().map(|&h| number(model.answer(&RowKey::from(line), h))).collect()
}

fn chart_lines(page: &Page) -> Vec<(String, Option<String>)> {
    let model = page.panel_of::<TimeChart>(0).and_then(|p| p.model()).expect("a chart model");
    model.keys().map(|k| (k.as_str().to_owned(), model.name(k).and_then(TextValue::text).map(|t| t.as_str().to_owned()))).collect()
}

#[test]
fn a_chart_follows_each_country_through_its_slots_and_never_names_another_countrys_values() {
    let campaign = campaign();
    let lines = view("nuclear-arsenal", "lines");
    let chosen = |tag: &str| options(lines, vec![("countries", OptionValue::Countries(vec![Arc::from(tag)]))]);
    let top = options(lines, vec![("top", OptionValue::Count(Some(3)))]);
    let mut seen = baked(&campaign, &[(lines, &chosen("KQA")), (lines, &top)]);
    let hours = [10, 30];

    let page = shown(&mut seen, lines, chosen("KQA"), 40);
    assert_eq!(chart_lines(&page), [("KQA".to_owned(), Some("Zedland".to_owned()))], "one line for the chosen country, named as itself");
    assert_eq!(chart_numbers(&page, "KQA", &hours), [Some(100), Some(110)], "KQA's values from slot 7 before it moved and from slot 3 after, never KQB's 500 from slot 3");

    let page = shown(&mut seen, lines, chosen("KQB"), 40);
    assert_eq!(chart_lines(&page), [("KQB".to_owned(), Some("Bexmark".to_owned()))]);
    assert_eq!(chart_numbers(&page, "KQB", &hours), [Some(500), None], "KQB's own slot-3 values, and none of KQA's after it took the slot");

    let page = shown(&mut seen, lines, top, 40);
    let named: Vec<(String, Option<String>)> = chart_lines(&page);
    for (line, name) in [("KQA", "Zedland"), ("KQB", "Bexmark"), ("KQC", "Corvane"), ("KQD", "Dravosk")] {
        assert!(named.contains(&(line.to_owned(), Some(name.to_owned()))), "the top slots' lines are split into every country that held them: {named:?}");
    }
    assert_eq!(chart_numbers(&page, "KQA", &hours), [Some(100), Some(110)]);
    assert_eq!(chart_numbers(&page, "KQB", &hours), [Some(500), None]);
    assert_eq!(chart_numbers(&page, "KQC", &hours), [None, Some(50)], "KQC's line starts when it took slot 7; KQA's slot-7 values are not KQC's");
    assert_eq!(chart_numbers(&page, "KQD", &hours), [Some(300), Some(300)]);
}

#[test]
fn a_race_row_is_the_country_holding_the_slot_at_that_hour() {
    let campaign = campaign();
    let race = view("nuclear-arsenal", "race");
    let given = options(race, vec![]);
    let mut seen = baked(&campaign, &[(race, &given)]);
    for (hour, key, name, value) in [(10, "KQB#3", "Bexmark", 500), (30, "KQA#3", "Zedland", 110)] {
        let page = shown(&mut seen, race, given.clone(), hour);
        let model = page.panel(0).model().expect("a race model");
        let at = model.rows.position(&RowKey::from(key)).unwrap_or_else(|| panic!("hour {hour}: no row {key} in {:?}", model.rows.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>()));
        let name_col = model.rows.column(dataset::NAME.key).expect("a name column");
        assert_eq!(model.rows.cell(at, name_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some(name), "hour {hour}: slot 3's row is named by its holder at that hour");
        let found = model.rows.rows()[at].cells.iter().filter_map(|c| c.value()).find_map(|v| v.measured()).map(|f| i64::try_from(f.trunc()).unwrap());
        assert_eq!(found, Some(value), "hour {hour}");
    }
}

#[test]
fn air_losses_follow_the_country_through_its_slots() {
    let campaign = campaign();
    let lines = view("air-kills-losses", "lines");
    let given = options(lines, vec![("countries", OptionValue::Countries(vec![Arc::from("KQA")]))]);
    let mut seen = baked(&campaign, &[(lines, &given)]);
    let page = shown(&mut seen, lines, given, 40);
    assert_eq!(chart_lines(&page), [("KQA~part0".to_owned(), Some("Zedland · Own losses".to_owned())), ("KQA~part1".to_owned(), Some("Zedland · Enemy losses".to_owned()))]);
    let model = page.panel_of::<TimeChart>(0).and_then(|p| p.model()).expect("a chart model");
    let at = |hour: i32| match model.answer(&RowKey::from("KQA~part0"), hour) {
        Some(Answer::At { value, .. } | Answer::Listed { value, .. }) => value.measured(),
        _ => None,
    };
    assert_eq!((at(10), at(30)), (Some(Fixed::integer(100)), Some(Fixed::integer(110))), "KQA's own losses from slot 7 and then slot 3, never KQB's from slot 3");
}

#[test]
fn naval_supremacy_follows_the_chosen_country_through_its_slots() {
    let campaign = campaign();
    let timeline = view("naval-supremacy", "timeline");
    let given = options(timeline, vec![("country", OptionValue::Country(Some(Arc::from("KQA"))))]);
    let mut seen = baked(&campaign, &[(timeline, &given)]);
    let page = shown(&mut seen, timeline, given, 40);
    let model = page.panel_of::<widget_heat::HeatLanes>(0).and_then(|p| p.model()).expect("a lanes model");
    let tile_at = |hour: i32| {
        model.runs.rows().filter_map(|r| r.cells.first()).find(|run| run.start <= hour && run.end.is_none_or(|e| e >= hour)).map(|run| run.tile.clone())
    };
    let friendly = Some(widget_heat::Tile::Category(Arc::from("friendly")));
    assert_eq!(tile_at(10), friendly, "before the move, KQA's own control from its slot-7 rows (75% friendly), not KQB's in slot 3 (20%)");
    assert_eq!(tile_at(30), friendly, "after the move, KQA's control from its slot-3 rows (60% friendly), not KQC's in slot 7 (10%)");
}

#[test]
fn a_subject_relation_keeps_the_names_of_the_countries_that_held_its_slots_when_it_was_recorded() {
    let campaign = campaign();
    let subjects = view("subjects", "default");
    let given = options(subjects, vec![]);
    let mut seen = baked(&campaign, &[(subjects, &given)]);
    let page = shown(&mut seen, subjects, given, 40);
    let model = page.panel_of::<widget_timeline::Timeline>(0).and_then(|p| p.model()).expect("a timeline model");
    let lane = |key: &str| model.lanes.position(&RowKey::from(key)).map(|at| model.lanes.cell(at, widget_timeline::L::Name.at()).text().and_then(TextValue::text).map(|t| t.as_str().to_owned()));
    assert_eq!(lane("lane@KQB"), Some(Some("Bexmark".to_owned())), "the relation recorded while KQB held slot 3 stays in KQB's lane, named KQB");
    assert_eq!(lane("lane@KQA"), Some(Some("Zedland".to_owned())), "and KQA's own relation from slot 3 is in KQA's lane");
    let labels: Vec<(String, Option<String>)> = model.runs.rows().map(|r| (r.key.as_str().to_owned(), r.cells[widget_timeline::R::Label.at()].text().and_then(TextValue::text).map(|t| t.as_str().to_owned()))).collect();
    assert!(labels.iter().all(|(_, name)| name.as_deref() == Some("Dravosk")), "each run is named by its subject's holder: {labels:?}");
    assert!(labels.iter().any(|(key, _)| key.starts_with("lane@KQB")) && labels.iter().any(|(key, _)| key.starts_with("lane@KQA")), "{labels:?}");
}

#[test]
fn a_relations_matrix_names_each_end_by_its_holder_at_that_hour() {
    let campaign = campaign();
    let matrix = view("diplomatic-relations", "default");
    let given = options(matrix, vec![]);
    let mut seen = baked(&campaign, &[(matrix, &given)]);
    for (hour, here, gone) in [(10, "KQB#3", "KQA#3"), (30, "KQA#3", "KQB#3")] {
        let page = shown(&mut seen, matrix, given.clone(), hour);
        let model = page.panel_of::<widget_heat::HeatMatrix>(0).and_then(|p| p.model()).expect("a matrix model");
        let keys: Vec<&str> = model.rows.rows().iter().map(|r| r.key.as_str()).collect();
        assert!(keys.contains(&here) && !keys.contains(&gone), "hour {hour}: slot 3 is {here} as both ends: {keys:?}");
    }
}

#[test]
fn after_a_seek_a_new_value_is_never_drawn_beside_the_previous_holders_name() {
    use dashboard_engine::Read;
    let campaign = campaign();
    let race = view("nuclear-arsenal", "race");
    let given = options(race, vec![]);
    let mut seen = baked(&campaign, &[(race, &given)]);
    let mut page = shown(&mut seen, race, given, 10);
    let kit = Kit::new();
    let rows = |page: &Page| -> Vec<(String, Option<i64>)> {
        let model = page.panel(0).model().expect("a race model");
        model.rows.rows().iter().map(|r| (r.key.as_str().to_owned(), r.cells.iter().filter_map(|c| c.value()).find_map(|v| v.measured()).map(|f| i64::try_from(f.trunc()).unwrap()))).collect()
    };
    assert!(rows(&page).contains(&("KQB#3".to_owned(), Some(500))), "{:?}", rows(&page));
    let seek = clock(30, 2);
    let requests = page.requests(&seek);
    let labels = dataset::countries::COUNTRIES.name;
    let (held, primary): (Vec<_>, Vec<_>) = requests.into_iter().partition(|r| page.engine().instance(r.source).name() == labels);
    assert!(!held.is_empty() && !primary.is_empty(), "the seek asks for the series and for its labels");
    for request in &primary {
        let delivery = seen.store.read(page.engine().instance(request.source), request);
        page.deliver(delivery);
    }
    page.update(&kit.cx(), &seek, 0.0, Fades::NONE, |_, _| {});
    assert_eq!(page.hosted(0).body(), &Body::Held { since: 10 }, "with the labels of hour 30 not yet read, the picture is the hour-10 one, marked as held at hour 10");
    assert!(rows(&page).contains(&("KQB#3".to_owned(), Some(500))) && !rows(&page).iter().any(|(_, v)| *v == Some(110)), "and never KQA's hour-30 value under KQB's name: {:?}", rows(&page));
    for request in &held {
        let delivery = seen.store.read(page.engine().instance(request.source), request);
        page.deliver(delivery);
    }
    for _ in 0..4 {
        page.read(&mut seen.store, &seek);
        page.update(&kit.cx(), &seek, 0.0, Fades::NONE, |_, _| {});
    }
    assert_eq!(page.hosted(0).body(), &Body::Picture);
    assert!(rows(&page).contains(&("KQA#3".to_owned(), Some(110))), "once both readings are of hour 30 the picture is current: {:?}", rows(&page));
}

#[test]
fn a_table_of_countries_names_each_row_by_the_holder_at_that_hour() {
    let campaign = campaign();
    let race = view("factories", "race");
    let given = options(race, vec![]);
    let mut seen = baked(&campaign, &[(race, &given)]);
    for (hour, here, gone) in [(10, ["KQB#3", "KQA#7"], ["KQA#3", "KQC#7"]), (30, ["KQA#3", "KQC#7"], ["KQB#3", "KQA#7"])] {
        let page = shown(&mut seen, race, given.clone(), hour);
        let model = page.panel(0).model().expect("a race model");
        let keys: Vec<&str> = model.rows.rows().iter().map(|r| r.key.as_str()).collect();
        assert!(here.iter().all(|k| keys.contains(k)) && gone.iter().all(|k| !keys.contains(k)), "hour {hour}: each row is the country holding its slot at that hour: {keys:?}");
    }
}
