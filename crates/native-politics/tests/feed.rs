use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::definitions::{self, DefinitionSource, Definitions};
use dataset::log::Filter;
use dataset::log_read::{Ask, Page};
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Facts, Identities, Identity, Names, Registration, State};
use native_politics::feed::{self, DATASET, FEED_LOG, column};
use native_politics::feed_logs;
use native_politics::feed_view::{DEFAULT, feed_table};
use replay_data::event_feed_rows::EventFeedCountry;
use replay_data::rows::{FeedEventRow, LexicalTokenRow, NuclearEquipmentLoss, NuclearStrikePart, NuclearStrikeRefusal, NuclearStrikeRow, NuclearUnitDamage, NuclearWarSupport, NuclearWingLoss, Recorded, TableId, TagHolderRow, TagNameRow};
use timeline::Span;
use views::{Beside, OptionValue, Side};
use widget_core::model::{Cell, Paint, RowKey};
use widget_core::{Fixed, Text, TextValue, Value};

const ZAR: u32 = 100;
const QEL: u32 = 101;
const VOS: u32 = 102;
const NONE: u32 = TagHolderRow::NONE;

fn identities() -> Identities {
    let mut ids = Identities::default();
    ids.known(0, 100);
    for (tag, name, index) in [("ZAR", "Zarovian Union", 0), ("QEL", "Qeland March", 1), ("VOS", "Vossic League", 2)] {
        ids.push(tag, 0, Identity { name: TextValue::Known(Text::new(name).unwrap()), paint: Paint::Series(index), art: Some(dataset::art::flag([tag], tag)) });
    }
    ids
}

struct Content;

impl DefinitionSource for Content {
    fn idea(&self, _: &str) -> Result<Option<definitions::Idea>, String> {
        Ok(None)
    }

    fn idea_category(&self, _: &str) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn decision(&self, token: &str) -> Result<Option<definitions::Decision>, String> {
        Ok((token == "synth_dec_dam").then(|| definitions::Decision { category: "synth_cat_civic".to_owned() }))
    }

    fn focus(&self, _: &str) -> Result<Option<definitions::Focus>, String> {
        Ok(None)
    }

    fn faction_template(&self, _: &str, _: &mut definitions::TokenOf<'_>) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn faction_goal(&self, _: &str, _: &mut definitions::TokenOf<'_>) -> Result<Option<definitions::Goal>, String> {
        Ok(None)
    }

    fn leader_trait(&self, _: u32) -> Result<Option<definitions::LeaderTrait>, String> {
        Ok(None)
    }

    fn operation(&self, _: &str) -> Result<Option<definitions::Operation>, String> {
        Ok(None)
    }

    fn state(&self, id: u32) -> Result<Option<definitions::State>, String> {
        Ok((id == 7).then(|| definitions::State { name_key: Ok("synth_state_glass".to_owned()) }))
    }

    fn digest(&self, _: &mut definitions::Hasher) {}
}

fn names() -> Names {
    let mut names = Names::default();
    names.insert("synth_bomb", "Sun Lance");
    names.insert("synth_cat_civic", "Civic Works");
    names.insert("synth_state_glass", "Glass Coast");
    names
}

fn native(sequence: u64, hour: i32, kind: u8, actor: u32, target: u32) -> FeedEventRow {
    FeedEventRow { generation: 1, sequence, hour, read_hour: hour, kind, actor_slot: Recorded::Value(actor), target_slot: Recorded::Value(target), ..FeedEventRow::default() }
}

fn derived(sequence: u64, hour: i32, kind: u8, actor: u32, target: u32, dated: i32) -> FeedEventRow {
    FeedEventRow { generation: FeedEventRow::DERIVED, dated: Some(dated), ..native(sequence, hour, kind, actor, target) }
}

fn token(row: FeedEventRow, token: &str) -> FeedEventRow {
    FeedEventRow { token: Recorded::Value(token.as_bytes().to_vec()), ..row }
}

fn feed(hour: u32) -> Vec<FeedEventRow> {
    let h = i32::try_from(hour).unwrap();
    match hour {
        1 => vec![
            FeedEventRow { route: Recorded::Value(1), ..native(1, h, feed::code::WAR_DECLARED, 0, 1) },
            FeedEventRow { days: Some(20), ..token(native(2, h, feed::code::DECISION_SELECTED, 2, NONE), "synth_dec_dam") },
            token(native(3, h, 19, 2, NONE), "synth_dec_dam"),
        ],
        2 => vec![FeedEventRow { route: Recorded::Value(25), ally_slot: Recorded::Value(Some(0)), reason: Recorded::Value(Some(2)), flags: Recorded::Value(1), ..native(4, h, feed::code::WAR_JOINED, 2, 1) }],
        3 => vec![token(native(5, h, feed::code::NEWS_EVENT, NONE, 0), "synth_news_tide"), FeedEventRow { option: Some(1), ..token(native(6, h, feed::code::EVENT_OPTION, 0, NONE), "synth_news_tide") }],
        5 => vec![
            derived(7, h, FeedEventRow::GUARANTEE_GRANTED, 1, 2, 2),
            FeedEventRow { coverage: Some(1), failure: b"synthetic overflow".to_vec(), ..native(8, h, FeedEventRow::READ_INCOMPLETE, NONE, NONE) },
        ],
        6 => vec![FeedEventRow { state: Recorded::Value(Some(7)), ..native(9, h, feed::code::STATE_TRANSFERRED, 0, 2) }],
        11 => vec![derived(11, h, FeedEventRow::CEASED_TO_EXIST, 2, NONE, 10)],
        _ => Vec::new(),
    }
}

fn country(id: u32) -> EventFeedCountry {
    EventFeedCountry { reference: id, id, instance: 0 }
}

fn strikes(hour: u32) -> Vec<NuclearStrikeRow> {
    if hour != 6 {
        return Vec::new();
    }
    vec![
        NuclearStrikeRow {
            id: 9,
            hour: 6,
            launcher: country(ZAR),
            nuke_type: 0,
            province: 321,
            state: 7,
            owner: country(VOS),
            war_support: vec![NuclearWarSupport { country: VOS, before_raw: 50_000, after_raw: 42_500 }],
            units: vec![NuclearUnitDamage { manpower_before: 1_000, manpower_after: 400, ..NuclearUnitDamage::default() }],
            wings: vec![NuclearWingLoss { country: VOS, manpower_before: 50, manpower_after: 20 }],
            equipment: vec![NuclearEquipmentLoss { country: VOS, wing: false, variant: 3, amount_raw: 250_000 }],
            ..NuclearStrikeRow::default()
        },
        NuclearStrikeRow {
            id: 10,
            hour: 6,
            launcher: country(QEL),
            nuke_type: 5,
            province: 400,
            state: 0,
            refusals: vec![NuclearStrikeRefusal { part: NuclearStrikePart::Equipment, reason: b"synthetic refusal".to_vec(), count: 2 }],
            ..NuclearStrikeRow::default()
        },
    ]
}

fn campaign() -> Campaign {
    let rec = recording(1, |s, ord| {
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"ZAR".to_vec() }, TagNameRow { number: 1, tag: b"QEL".to_vec() }, TagNameRow { number: 2, tag: b"VOS".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("ZAR", 0, 0, ZAR), holder("QEL", 1, 1, QEL), holder("VOS", 2, 2, VOS)]);
        snapshot(s, TableId::LexicalTokens, &[LexicalTokenRow { token: game_model::nukes::NUCLEAR_BOMB_TOKEN, literal: b"synth_bomb".to_vec() }]);
        snapshot(s, TableId::NuclearStrikes, &strikes(ord));
        if ord != 4 {
            snapshot(s, TableId::FeedEvents, &feed(ord));
        }
    });
    Campaign {
        recording: rec,
        stretches: vec![(0, 0, 7), (0, 10, 13)],
        span: Span::new(0, 13).unwrap(),
        facts: Facts { identities: Arc::new(identities()), names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(Content))), ..Facts::default() },
        witnessed: BTreeMap::new(),
    }
}

fn all() -> Ask {
    Ask { offset: 0, limit: 20, filter: None }
}

fn only(slots: &[u64]) -> Ask {
    Ask { filter: Some(Filter::new(column::COUNTRY as u8, slots.iter().copied())), ..all() }
}

fn words(cell: &Cell) -> Option<String> {
    cell.text().and_then(TextValue::text).map(|t| t.as_str().to_owned())
}

fn why(cell: &Cell) -> Option<String> {
    match cell {
        Cell::Text(TextValue::NotRecorded(why) | TextValue::NotApplicable(why) | TextValue::Partial { reason: why, .. }) => Some(why.as_str().to_owned()),
        Cell::Value(Value::NotRecorded(why) | Value::NotApplicable(why)) => Some(why.as_str().to_owned()),
        _ => None,
    }
}

fn row<'p>(page: &'p Page, kind: &str) -> &'p dataset::log::Occurrence {
    &page.rows.iter().find(|row| words(&row.occurrence.cells[column::KIND]).as_deref() == Some(kind)).unwrap_or_else(|| panic!("no {kind} row")).occurrence
}

fn detail<'o>(occurrence: &'o dataset::log::Occurrence, what: &str) -> &'o [Cell] {
    &occurrence.children.iter().find(|child| words(&child.cells[column::KIND]).as_deref() == Some(what)).unwrap_or_else(|| panic!("no {what} detail")).cells
}

#[test]
fn politics_feed_logs_each_native_and_scripted_event_once_with_its_details() {
    let campaign = campaign();
    let mut baked = bake::testing::log(&campaign, Registration::Stream(&DATASET), &FEED_LOG.instance(FEED_LOG.defaults()));
    let page = baked.page(3, all());
    assert_eq!(page.total, 5, "two events at hour 1 (a decision's removal effect is not listed), one at 2, two at 3");
    assert!(page.rows.iter().all(|row| words(&row.occurrence.cells[column::KIND]).as_deref() != Some("Decision effect")));

    let war = row(&page, "War declared");
    assert_eq!((war.cells[column::ACTOR].clone(), war.cells[column::TARGET].clone()), (Cell::Int(0), Cell::Int(1)), "the parties by recorded holder slot");
    assert_eq!(words(&war.cells[column::CATEGORY]).as_deref(), Some(feed::WARS_PEACE));
    assert_eq!(why(&war.cells[column::EVENT]).as_deref(), Some(feed::NO_ITEM));
    assert_eq!(words(&detail(war, "How")[column::EVENT]).as_deref(), Some("a diplomatic action"), "the recorded cause is a detail");

    let joined = row(&page, "Joined a war");
    assert_eq!(detail(joined, "Ally")[column::ACTOR], Cell::Int(0), "the ally is a detail naming its country");
    assert_eq!(words(&detail(joined, "Reason")[column::EVENT]).as_deref(), Some("ally"));
    assert_eq!(words(&detail(joined, "Note")[column::EVENT]).as_deref(), Some("against every enemy of the ally's side"));
    assert_eq!(words(&detail(joined, "How")[column::EVENT]).as_deref(), Some("a call to arms"));

    let decision = row(&page, "Decision selected");
    assert_eq!(words(&decision.cells[column::EVENT]).as_deref(), Some("synth_dec_dam"));
    assert_eq!(why(&decision.cells[column::EVENT]).as_deref(), Some(feed_logs::DECISION_NAME), "a decision is shown by its key, partial");
    assert_eq!(why(&decision.cells[column::TARGET]).as_deref(), Some(feed::NO_ROLE), "no target is not applicable, never a guess");
    assert_eq!(words(&detail(decision, "Decision category")[column::EVENT]).as_deref(), Some("Civic Works"), "the category from the recording's definitions");
    assert_eq!(detail(decision, "Timer, days")[column::AMOUNT], Cell::Value(Value::known(Fixed::from(20))));

    let news = row(&page, "News event");
    assert_eq!(news.cells[column::ACTOR], Cell::Int(0), "the receiving country");
    assert_eq!(why(&news.cells[column::EVENT]).as_deref(), Some(feed_logs::EVENT_NAME));
    let option = row(&page, "Option chosen");
    assert_eq!(words(&detail(option, "Chosen option")[column::EVENT]).as_deref(), Some("Option 2"));

    assert!(!page.bounded);
    assert!(baked.page(4, all()).bounded, "an hour without feed events makes the count a lower bound");
    let guaranteed = baked.page(5, all());
    let guarantee = row(&guaranteed, "Guaranteed");
    assert_eq!(guarantee.cells[column::DATE], Cell::Int(5), "dated at the read that saw it");
    let start = detail(guarantee, "Recorded start");
    assert_eq!(start[column::DATE], Cell::Int(2), "the recorded start is a dated detail");
    assert_eq!(words(&guarantee.cells[column::CATEGORY]).as_deref(), Some(feed::DIPLOMACY));
    assert_eq!(guaranteed.total, 6, "an incomplete read is darkness, not an event");
    let transferred = baked.page(6, all());
    assert_eq!(words(&detail(row(&transferred, "State transferred"), "State")[column::EVENT]).as_deref(), Some("Glass Coast"), "the state named through the recording's definitions");
}

#[test]
fn politics_feed_lists_nuclear_strikes_with_their_recorded_effects() {
    let campaign = campaign();
    let mut baked = bake::testing::log(&campaign, Registration::Stream(&DATASET), &FEED_LOG.instance(FEED_LOG.defaults()));
    let page = baked.page(6, all());
    let strikes: Vec<_> = page.rows.iter().map(|row| &row.occurrence).filter(|o| words(&o.cells[column::KIND]).as_deref() == Some(feed::NUCLEAR_STRIKE)).collect();
    assert_eq!(strikes.len(), 2);
    let named = strikes.iter().find(|o| words(&o.cells[column::EVENT]).as_deref() == Some("Sun Lance")).expect("the weapon named through its recorded token");
    assert_eq!((named.cells[column::ACTOR].clone(), named.cells[column::TARGET].clone()), (Cell::Int(0), Cell::Int(2)), "launcher and owner by holder slot");
    assert_eq!(detail(named, "Units hit")[column::AMOUNT], Cell::Value(Value::known(Fixed::from(1))));
    assert_eq!(detail(named, "Manpower lost")[column::AMOUNT], Cell::Value(Value::known(Fixed::from(630))), "units and air crews");
    assert_eq!(detail(named, "Equipment lost")[column::AMOUNT], Cell::Value(Value::known(Fixed::from_i64(250_000, 5).unwrap())));
    assert_eq!(detail(named, "War support change, percentage points")[column::AMOUNT], Cell::Value(Value::known(Fixed::from_i64(-7_500, 3).unwrap())));
    assert!(why(&detail(named, "Building levels destroyed")[column::AMOUNT]).is_some_and(|why| why.starts_with(feed::BUILDING_LEVELS)), "a figure whose rule game-model lacks is not recorded, naming why");
    assert_eq!(words(&detail(named, "State")[column::EVENT]).as_deref(), Some("Glass Coast"));
    assert_eq!(why(&detail(named, "Province")[column::EVENT]).as_deref(), Some(feed::PROVINCE_NAME));

    let unnamed = strikes.iter().find(|o| o.cells[column::ACTOR] == Cell::Int(1)).expect("the second strike");
    assert!(why(&unnamed.cells[column::EVENT]).is_some_and(|why| why.contains("Nuclear type 5")), "an unnamed type is not recorded, naming why");
    assert_eq!(why(&unnamed.cells[column::TARGET]).as_deref(), Some(feed::NO_ROLE), "a province without a state has no owner");
    assert!(why(&detail(unnamed, "Equipment lost")[column::AMOUNT]).is_some_and(|why| why.contains("synthetic refusal (2×)")), "a refused part is not recorded with its recorded reason");
    assert!(why(&detail(unnamed, "Manpower lost")[column::AMOUNT]).is_some());
}

#[test]
fn politics_feed_is_found_under_any_country_involved_once_and_keeps_counting_across_a_gap() {
    let campaign = campaign();
    let mut baked = bake::testing::log(&campaign, Registration::Stream(&DATASET), &FEED_LOG.instance(FEED_LOG.defaults()));
    assert_eq!(baked.page(6, all()).total, 9);
    assert_eq!(baked.page(6, only(&[1])).total, 4, "war declared, joined (as target), guarantee and the strike it launched");
    assert_eq!(baked.page(6, only(&[0, 2])).total, 8, "an event involving both chosen countries counts once");
    let later = baked.page(11, all());
    assert_eq!(later.total, 10);
    let ceased = row(&later, "Ceased to exist");
    assert_eq!(ceased.cells[column::ACTOR], Cell::Int(2));
    assert_eq!(detail(ceased, "Last read with states")[column::DATE], Cell::Int(10));
    assert!(!later.gaps.is_empty(), "the hours no session recorded are placed");
}

fn labels(campaign: &Campaign, hour: i32) -> State {
    let countries = dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults());
    bake::testing::states(campaign, Registration::Chain(&dataset::countries::DATASET), &countries)[&hour].clone()
}

#[test]
fn event_feed_view_lists_events_newest_first_with_details_countries_and_counts() {
    assert_eq!(DEFAULT.hosted(), Ok(()));
    assert_eq!((DEFAULT.kind, DEFAULT.view, DEFAULT.title), ("event-feed", "default", "Event feed"));
    let campaign = campaign();
    let mut baked = bake::testing::log(&campaign, Registration::Stream(&DATASET), &FEED_LOG.instance(FEED_LOG.defaults()));
    let page = baked.page(6, all());
    let sides = [Side::Read(Arc::new(labels(&campaign, 6)))];
    let beside = Beside::new(DEFAULT.beside(), &sides);
    let options = DEFAULT.options(std::iter::empty()).unwrap();
    let model = (*feed_table(&options, &page, &beside, 6).unwrap()).clone();
    let war = model.rows().position(&RowKey::from("1-0")).expect("the first event's row, keyed by its birth hour and id");
    assert!(model.rows().position(&RowKey::from("1-0/0")).is_some(), "its details are child rows");
    let countries = widget_table::exact_text(&model, war, model.column("countries").unwrap());
    assert!(countries.contains("Zarovian Union") && countries.contains("Qeland March"), "both parties named through world.countries: {countries}");
    let strike = model.rows().position(&RowKey::from("6-6")).expect("the named strike's row");
    assert!(widget_table::exact_text(&model, strike, model.column("event").unwrap()).contains("Sun Lance"));
    let equipment = model.rows().position(&RowKey::from("6-6/4")).expect("the strike's equipment detail");
    assert!(widget_table::exact_text(&model, equipment, model.column("amount").unwrap()).contains("2.5"));
    assert!(model.spec().end_note.as_deref().is_some_and(|note| note.starts_with("At least 9 events")), "{:?}", model.spec().end_note);
    assert!(!model.spec().gaps.is_empty(), "the unread hours are placed");

    let chosen = DEFAULT.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("QEL#1"), Arc::from("ZAR#0")]))]).unwrap();
    assert_eq!(views::log::countries(&FEED_LOG, "country", &chosen, "countries"), Some(Filter::new(column::COUNTRY as u8, [0, 1])), "the standard several-countries filter");
}

#[test]
fn politics_feed_holds_the_bakes_property_and_its_pin() {
    let campaign = campaign();
    let instance = FEED_LOG.instance(FEED_LOG.defaults());
    bake::testing::check_dataset(&campaign, Registration::Stream(&DATASET), &instance, &[4, 11]).unwrap();
    bake::carried::check_dataset(&campaign, Registration::Stream(&DATASET), &instance, &[4, 11]).unwrap();
    bake::testing::assert_pin(&campaign, Registration::Stream(&DATASET), &instance, &[4, 11], 1, "7980 bytes 3f079fedb724ccfbc37dad490474951071055e392ebd645919536954432fefba");
}
