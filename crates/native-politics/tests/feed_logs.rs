use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::definitions::{self, DefinitionSource, Definitions};
use dataset::log::Filter;
use dataset::log_read::{Ask, Page};
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Arg, Facts, Identities, Identity, NameSource, Names, Registration, State};
use native_politics::feed_log_views::{CHOICES_VIEW, DECISIONS_VIEW, choices_table, decisions_table};
use native_politics::feed_logs::{self, CHOICES, CHOICES_DATASET, DECISIONS, DECISIONS_DATASET, choice, decision};
use replay_data::rows::{FeedEventRow, Recorded, TableId, TagNameRow};
use timeline::Span;
use views::{Beside, OptionValue, Side};
use widget_core::model::{Cell, Paint, RowKey};
use widget_core::{Text, TextValue};

const KRR: u32 = 100;
const MNN: u32 = 101;

fn identities() -> Identities {
    let mut ids = Identities::default();
    ids.known(0, 100);
    for (tag, name, index) in [("KRR", "Korr Republic", 0), ("MNN", "Menn Directorate", 1)] {
        ids.push(tag, 0, Identity { name: TextValue::Known(Text::new(name).unwrap()), paint: Paint::Series(index), art: Some(dataset::art::flag([tag], tag)) });
    }
    ids
}

struct Localised;

impl NameSource for Localised {
    fn lookup(&self, key: &str) -> Result<Option<String>, String> {
        Ok((key == "synth_cat_works").then(|| "Public Works".to_owned()))
    }

    fn format(&self, key: &str, _: &[(&str, Arg<'_>)]) -> Result<Option<String>, String> {
        self.lookup(key)
    }

    fn digest(&self, _: &mut definitions::Hasher) {}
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
        Ok((token == "synth_dec_bridge").then(|| definitions::Decision { category: "synth_cat_works".to_owned() }))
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

    fn digest(&self, _: &mut definitions::Hasher) {}
}

fn edge(sequence: u64, hour: i32, kind: u8, actor: u32, target: u32, token: &str) -> FeedEventRow {
    FeedEventRow {
        generation: 1,
        sequence,
        hour,
        read_hour: hour,
        kind,
        actor_id: Recorded::Value(actor),
        target_id: Recorded::Value(target),
        token: Recorded::Value(token.as_bytes().to_vec()),
        ..FeedEventRow::default()
    }
}

fn feed(hour: u32) -> Vec<FeedEventRow> {
    let h = i32::try_from(hour).unwrap();
    match hour {
        1 => vec![FeedEventRow { days: Some(30), ..edge(1, h, feed_logs::SELECTED, KRR, 0, "synth_dec_bridge") }, edge(2, h, feed_logs::SCRIPT_EVENT, 0, MNN, "synth_event_flood")],
        2 => vec![edge(3, h, feed_logs::SELECTED, MNN, KRR, "synth_dec_border")],
        3 => vec![FeedEventRow { opener: Some(2), option: Some(1), ..edge(4, h, feed_logs::EVENT_OPTION, MNN, 0, "synth_event_flood") }],
        5 => vec![FeedEventRow { opener: Some(1), ..edge(5, h, feed_logs::COMPLETED, KRR, 0, "synth_dec_bridge") }, edge(6, h, feed_logs::NEWS_EVENT, 0, KRR, "synth_news_comet")],
        11 => vec![FeedEventRow { opener: Some(3), ..edge(7, h, feed_logs::CANCELLED, MNN, KRR, "synth_dec_border") }],
        _ => Vec::new(),
    }
}

fn campaign() -> Campaign {
    let rec = recording(1, |s, ord| {
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR), holder("MNN", 1, 1, MNN)]);
        if ord != 4 {
            snapshot(s, TableId::FeedEvents, &feed(ord));
        }
    });
    Campaign {
        recording: rec,
        stretches: vec![(0, 0, 7), (0, 10, 13)],
        span: Span::new(0, 13).unwrap(),
        facts: Facts { identities: Arc::new(identities()), names: Arc::new(Names::with_source(Arc::new(Localised))), definitions: Arc::new(Definitions::with_source(Arc::new(Content))), ..Facts::default() },
        witnessed: BTreeMap::new(),
    }
}

fn all() -> Ask {
    Ask { offset: 0, limit: 10, filter: None }
}

fn words(cell: &Cell) -> Option<String> {
    cell.text().and_then(TextValue::text).map(|t| t.as_str().to_owned())
}

fn why(cell: &Cell) -> Option<String> {
    match cell {
        Cell::Text(TextValue::NotRecorded(why) | TextValue::NotApplicable(why) | TextValue::Partial { reason: why, .. }) => Some(why.as_str().to_owned()),
        _ => None,
    }
}

#[test]
fn politics_decisions_log_each_decision_once_amended_by_its_linked_events() {
    let campaign = campaign();
    let mut baked = bake::testing::log(&campaign, Registration::Stream(&DECISIONS_DATASET), &DECISIONS.instance(DECISIONS.defaults()));
    let early = baked.page(3, all());
    assert_eq!(early.total, 2, "two decisions taken");
    let bridge = &early.rows[1].occurrence;
    assert_eq!(bridge.cells[decision::ACTOR], Cell::Int(0), "the deciding country by holder slot");
    assert_eq!(words(&bridge.cells[decision::NAME]).as_deref(), Some("synth_dec_bridge"));
    assert_eq!(why(&bridge.cells[decision::NAME]).as_deref(), Some(feed_logs::DECISION_NAME), "the name rule not ported keeps the key, partial");
    assert_eq!(words(&bridge.cells[decision::CATEGORY]).as_deref(), Some("Public Works"), "the category from the recording's decision definitions");
    assert_eq!(words(&bridge.cells[decision::STATUS]).as_deref(), Some(feed_logs::ACTIVE), "a decision with a timer is active");
    let border = &early.rows[0].occurrence;
    assert_eq!(border.cells[decision::TARGET], Cell::Int(0), "the target by holder slot");
    assert_eq!(words(&border.cells[decision::STATUS]).as_deref(), Some(feed_logs::TAKEN));
    assert!(baked.page(4, all()).bounded, "an unread hour makes the count a lower bound");
    let done = baked.page(5, all());
    let bridge = done.rows.iter().find(|row| row.occurrence.born == 1).unwrap();
    assert_eq!(words(&bridge.occurrence.cells[decision::STATUS]).as_deref(), Some(feed_logs::DONE), "the linked completion amends the decision");
    assert_eq!(bridge.occurrence.children.len(), 2, "every linked event is a child");
    let later = baked.page(11, all());
    assert_eq!(later.total, 3, "an event linked to a decision opened before the stretch begins its own occurrence");
    assert!(why(&later.rows[0].occurrence.cells[decision::STATUS]).is_some_and(|why| why == feed_logs::OPENED_BEFORE), "and says so");
    let mut filtered = |slot| baked.page(5, Ask { filter: Some(Filter::one(decision::COUNTRY as u8, slot)), ..all() }).total;
    assert_eq!((filtered(0), filtered(1)), (1, 1), "the filter is the deciding country");
}

#[test]
fn politics_event_choices_log_each_fired_event_with_its_chosen_option() {
    let campaign = campaign();
    let mut baked = bake::testing::log(&campaign, Registration::Stream(&CHOICES_DATASET), &CHOICES.instance(CHOICES.defaults()));
    let awaiting = baked.page(2, all());
    let flood = &awaiting.rows[0].occurrence;
    assert_eq!(flood.cells[choice::RECEIVER], Cell::Int(1), "the receiving country by holder slot");
    assert_eq!(why(&flood.cells[choice::OPTION]).as_deref(), Some(feed_logs::AWAITING));
    assert_eq!(why(&flood.cells[choice::NAME]).as_deref(), Some(feed_logs::EVENT_NAME));
    let chosen = baked.page(3, all());
    assert_eq!(words(&chosen.rows[0].occurrence.cells[choice::OPTION]).as_deref(), Some("Option 2"), "the option by its recorded ordinal");
    assert_eq!(chosen.rows[0].occurrence.cells[choice::RESOLVED], Cell::Int(3));
    let news = baked.page(5, all());
    assert_eq!(news.total, 2);
    assert_eq!(words(&news.rows[0].occurrence.cells[choice::KIND]).as_deref(), Some("News event"));
}

fn labels(campaign: &Campaign, hour: i32) -> State {
    let countries = dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults());
    bake::testing::states(campaign, Registration::Chain(&dataset::countries::DATASET), &countries)[&hour].clone()
}

fn table(view: &'static views::View, project: fn(&views::Options, &Page, &Beside<'_>, i32) -> Result<widget_core::model::Valid<widget_table::TableModel>, String>, page: &Page, labels: State, country: Option<&str>) -> widget_table::TableModel {
    let sides = [Side::Read(Arc::new(labels))];
    let beside = Beside::new(view.beside(), &sides);
    let options = view.options(country.map(|c| ("country".to_owned(), OptionValue::Country(Some(c.into()))))).unwrap();
    (*project(&options, page, &beside, page.hour).unwrap()).clone()
}

#[test]
fn decisions_and_event_choices_views_list_occurrences_with_countries_children_gaps_and_counts() {
    assert_eq!(DECISIONS_VIEW.hosted(), Ok(()));
    assert_eq!(CHOICES_VIEW.hosted(), Ok(()));
    let campaign = campaign();
    let mut decisions = bake::testing::log(&campaign, Registration::Stream(&DECISIONS_DATASET), &DECISIONS.instance(DECISIONS.defaults()));
    let page = decisions.page(3, all());
    let model = table(&DECISIONS_VIEW, decisions_table, &page, labels(&campaign, 3), None);
    let bridge = model.rows().position(&RowKey::from("1-0")).expect("the decision's row, keyed by its birth hour and id");
    assert!(model.rows().position(&RowKey::from("1-0/0")).is_some(), "its events are child rows");
    let countries = widget_table::exact_text(&model, bridge, model.column("countries").unwrap());
    assert!(countries.contains("Korr Republic"), "the deciding country named through world.countries: {countries}");
    let left = widget_table::exact_text(&model, bridge, model.column("left").unwrap());
    assert!(left.contains("30"), "days left on the timer at the hour: {left}");
    let page = decisions.page(4, all());
    let model = table(&DECISIONS_VIEW, decisions_table, &page, labels(&campaign, 3), None);
    assert_eq!(model.spec().gaps.len(), 1, "the unread hour is placed");
    assert!(model.spec().end_note.as_deref().is_some_and(|n| n.starts_with("At least 2 decisions")));
    assert_eq!(views::log::country(&DECISIONS, "country", &DECISIONS_VIEW.options([("country".to_owned(), OptionValue::Country(Some("MNN#1".into())))]).unwrap(), "country"), Some(Filter::one(decision::COUNTRY as u8, 1)));

    let mut choices = bake::testing::log(&campaign, Registration::Stream(&CHOICES_DATASET), &CHOICES.instance(CHOICES.defaults()));
    let page = choices.page(3, all());
    let model = table(&CHOICES_VIEW, choices_table, &page, labels(&campaign, 3), None);
    let flood = model.rows().position(&RowKey::from("1-0")).expect("the event's row");
    assert_eq!(widget_table::exact_text(&model, flood, model.column("choice").unwrap()), "Option 2");
    assert!(widget_table::exact_text(&model, flood, model.column("country").unwrap()).contains("Menn Directorate"));
}

#[test]
fn politics_decisions_holds_the_bakes_property_and_its_pin() {
    let campaign = campaign();
    let instance = DECISIONS.instance(DECISIONS.defaults());
    bake::testing::check_dataset(&campaign, Registration::Stream(&DECISIONS_DATASET), &instance, &[4, 11]).unwrap();
    bake::carried::check_dataset(&campaign, Registration::Stream(&DECISIONS_DATASET), &instance, &[4, 11]).unwrap();
    bake::testing::assert_pin(&campaign, Registration::Stream(&DECISIONS_DATASET), &instance, &[4, 11], 1, "3058 bytes 992af941235134b2adb82f4be79d2c96bf744cc8b4e0971d6bf19bb7c445c7c9");
}

#[test]
fn politics_event_choices_holds_the_bakes_property_and_its_pin() {
    let campaign = campaign();
    let instance = CHOICES.instance(CHOICES.defaults());
    bake::testing::check_dataset(&campaign, Registration::Stream(&CHOICES_DATASET), &instance, &[4, 11]).unwrap();
    bake::carried::check_dataset(&campaign, Registration::Stream(&CHOICES_DATASET), &instance, &[4, 11]).unwrap();
    bake::testing::assert_pin(&campaign, Registration::Stream(&CHOICES_DATASET), &instance, &[4, 11], 1, "1957 bytes 4c2ddf69703c2657da0a256e58f3b0de21053c3b0d557436d96209f244eee232");
}
