use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::definitions::{self, DefinitionSource, Definitions};
use dataset::log::Filter;
use dataset::log_read::{Ask, Page};
use dataset::fold::{self, Hour};
use dataset::source::{Listings, StoreInputs};
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Arg, Facts, Identities, Identity, NameSource, Names, Registration, State, StreamDataset};
use native_politics::feed_log_views::{CHOICES_VIEW, DECISIONS_VIEW, choices_table, decisions_table};
use native_politics::feed_logs::{self, CHOICES, CHOICES_DATASET, DECISIONS, DECISIONS_DATASET, choice, decision};
use replay_data::event_feed_rows::{
    EventFeedCountry, EventFeedCounts, EventFeedCoverage, EventFeedEvent, EventFeedHistoryRow, EventFeedScript, EventFeedScriptChange, EventFeedSource,
    decisions::{DecisionChange, Operation, TARGETED_TIMED, TIMED},
};
use replay_columnar::store::Store;
use replay_data::rows::{CountryAppearanceRow, FeedEventRow, PoliticalPartyRow, Recorded, TableId, TagNameRow};
use replay_journal::synthetic::Synthetic;
use timeline::Span;
use views::{Beside, OptionValue, Side};
use widget_core::model::{Cell, Paint, RowKey};
use widget_core::{Fixed, Text, TextValue, Value};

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
        let found = match key {
            "synth_cat_works" => Some("Public Works"),
            "KRR_COS_synth_dec_bridge_zz_solar" => Some("Solar Cosmetic Bridge"),
            "synth_dec_bridge" => Some("Plain Bridge"),
            "MNN_synth_dec_border" => Some("Menn Border Decree"),
            "synth_dec_mission" => Some("Hold the Crossing"),
            "synth_dec_abort" => Some("Emergency Evacuation"),
            "synth_event_flood.t" => Some("Spring Floods"),
            "synth_event_flood.d" => Some("Waters rise across the basin."),
            "synth_event_flood.a" => Some("Send relief"),
            "synth_event_flood.b" => Some("Build levees"),
            "synth_news_comet.t" => Some("Comet Sighted"),
            "synth_news_comet.a" => Some("An omen"),
            "STATE_7" => Some("Riverlands"),
            _ => None,
        };
        Ok(found.map(str::to_owned))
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
        let defined = matches!(token, "synth_dec_bridge" | "synth_dec_border" | "synth_dec_mission" | "synth_dec_abort");
        Ok(defined.then(|| definitions::Decision { category: "synth_cat_works".to_owned() }))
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

    fn decision_name_key(&self, token: &str, tag: &str, cosmetic: &str, ruling_group: &str) -> Result<Option<String>, String> {
        match token {
            "synth_dec_bridge" => {
                if cosmetic == "KRR_COS" && ruling_group == "zz_solar" {
                    Ok(Some("KRR_COS_synth_dec_bridge_zz_solar".to_owned()))
                } else {
                    Ok(Some("synth_dec_bridge".to_owned()))
                }
            }
            "synth_dec_border" if tag == "MNN" => Ok(Some("MNN_synth_dec_border".to_owned())),
            "synth_dec_mission" => Ok(Some("synth_dec_mission".to_owned())),
            "synth_dec_abort" => Ok(Some("synth_dec_abort".to_owned())),
            _ => Ok(None),
        }
    }

    fn event(&self, token: &str) -> Result<Option<definitions::Event>, String> {
        match token {
            "synth_event_flood" => Ok(Some(definitions::Event {
                title_key: Ok(Some("synth_event_flood.t".to_owned())),
                description_key: Ok(Some("synth_event_flood.d".to_owned())),
                picture: Ok(Some("GFX_synth_flood".to_owned())),
                option_keys: vec![Ok(Some("synth_event_flood.a".to_owned())), Ok(Some("synth_event_flood.b".to_owned()))],
                hidden: false,
            })),
            "synth_news_comet" => Ok(Some(definitions::Event {
                title_key: Ok(Some("synth_news_comet.t".to_owned())),
                description_key: Ok(None),
                picture: Ok(None),
                option_keys: vec![Ok(Some("synth_news_comet.a".to_owned()))],
                hidden: false,
            })),
            _ => Ok(None),
        }
    }

    fn state(&self, id: u32) -> Result<Option<definitions::State>, String> {
        Ok((id == 7).then(|| definitions::State { name_key: Ok("STATE_7".to_owned()) }))
    }

    fn decision_icon(&self, token: &str) -> Result<Option<String>, String> {
        Ok((token == "synth_dec_bridge").then(|| "GFX_decision_synth_dec_bridge".to_owned()))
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
        actor_slot: Recorded::NotRecorded,
        target_id: Recorded::Value(target),
        target_slot: Recorded::NotRecorded,
        token: Recorded::Value(token.as_bytes().to_vec()),
        ..FeedEventRow::default()
    }
}

fn history_ev(sequence: u64, hour: i32, source: EventFeedSource, actor_id: u32, container: u8, instance: u32, lifecycle: i32) -> EventFeedEvent {
    EventFeedEvent {
        sequence,
        generation: 1,
        hour,
        source,
        actor: EventFeedCountry { reference: actor_id, id: actor_id, instance: 1 },
        target: EventFeedCountry::default(),
        cause: Recorded::NotRecorded,
        script: Some(EventFeedScript {
            instance: Some(instance),
            lifecycle: Some(lifecycle),
            change: Some(EventFeedScriptChange::Decision(DecisionChange::new(Operation::Update, container))),
            ..EventFeedScript::default()
        }),
    }
}

fn history_pack(hour: i32, events: Vec<EventFeedEvent>) -> EventFeedHistoryRow {
    let count = events.len() as u64;
    EventFeedHistoryRow {
        generation: 1,
        read_hour: hour,
        coverage: EventFeedCoverage::Complete,
        counts: Some(EventFeedCounts { acquired: count, settled: count, failed: 0, rejected: 0 }),
        outstanding: 0,
        failure: None,
        script_refusals: 0,
        events,
        script_tokens: Vec::new(),
        script_scopes: Vec::new(),
        windows: Default::default(),
    }
}

fn feed(hour: u32) -> Vec<FeedEventRow> {
    let h = i32::try_from(hour).unwrap();
    match hour {
        1 => vec![
            FeedEventRow {
                days: Some(30),
                political_power: Recorded::Value(Some(-5_000_000)),
                command_power: Recorded::Value(Some(-2_500_000)),
                numeric_target: Some(7),
                ..edge(1, h, feed_logs::SELECTED, KRR, 0, "synth_dec_bridge")
            },
            edge(2, h, feed_logs::SCRIPT_EVENT, KRR, MNN, "synth_event_flood"),
            FeedEventRow { days: Some(15), instance: Some(50), lifecycle: Some(0), numeric_target: Some(-1), ..edge(8, h, feed_logs::ACTIVATED, KRR, 0, "synth_dec_mission") },
        ],
        2 => vec![
            FeedEventRow {
                political_power: Recorded::Value(Some(-2_500_000)),
                command_power: Recorded::Value(Some(0)),
                ..edge(3, h, feed_logs::SELECTED, MNN, KRR, "synth_dec_border")
            },
            FeedEventRow { opener: Some(8), instance: Some(50), lifecycle: Some(2), ..edge(9, h, feed_logs::TIMED_OUT, KRR, 0, "synth_dec_mission") },
            FeedEventRow { days: Some(10), instance: Some(60), lifecycle: Some(4), ..edge(10, h, feed_logs::ACTIVATED, MNN, 0, "synth_dec_abort") },
        ],
        3 => vec![FeedEventRow { opener: Some(2), option: Some(1), ..edge(4, h, feed_logs::EVENT_OPTION, MNN, 0, "synth_event_flood") }],
        5 => vec![FeedEventRow { opener: Some(1), ..edge(5, h, feed_logs::COMPLETED, KRR, 0, "synth_dec_bridge") }, edge(6, h, feed_logs::NEWS_EVENT, 0, KRR, "synth_news_comet")],
        11 => vec![FeedEventRow { opener: Some(3), ..edge(7, h, feed_logs::CANCELLED, MNN, KRR, "synth_dec_border") }],
        _ => Vec::new(),
    }
}

fn history(hour: u32) -> Vec<EventFeedHistoryRow> {
    let h = i32::try_from(hour).unwrap();
    match hour {
        1 => vec![history_pack(h, vec![history_ev(8, h, EventFeedSource::DecisionActivated, KRR, TIMED, 50, 0)])],
        2 => vec![history_pack(
            h,
            vec![
                history_ev(9, h, EventFeedSource::DecisionTimedOut, KRR, TIMED, 50, 2),
                history_ev(10, h, EventFeedSource::DecisionActivated, MNN, TARGETED_TIMED, 60, 4),
            ],
        )],
        _ => vec![history_pack(h, Vec::new())],
    }
}

fn campaign() -> Campaign {
    let rec = recording(1, |s, ord| {
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR), holder("MNN", 1, 1, MNN)]);
        snapshot(
            s,
            TableId::CountryAppearance,
            &[
                CountryAppearanceRow { country: KRR, cosmetic_tag: b"KRR_COS".to_vec(), ..CountryAppearanceRow::default() },
                CountryAppearanceRow { country: MNN, ..CountryAppearanceRow::default() },
            ],
        );
        snapshot(
            s,
            TableId::PoliticalParties,
            &[
                PoliticalPartyRow { country: KRR, id: 0, is_ruling: 1, token: b"zz_solar".to_vec(), ..PoliticalPartyRow::default() },
                PoliticalPartyRow { country: MNN, id: 0, is_ruling: 1, token: b"zz_lunar".to_vec(), ..PoliticalPartyRow::default() },
            ],
        );
        snapshot(s, TableId::EventFeedHistory, &history(ord));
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
    Ask { offset: 0, limit: 20, filter: None }
}

fn words(cell: &Cell) -> Option<String> {
    cell.text().and_then(TextValue::text).map(|t| t.as_str().to_owned())
}

fn why(cell: &Cell) -> Option<String> {
    match cell {
        Cell::Text(TextValue::NotRecorded(why) | TextValue::NotApplicable(why) | TextValue::Partial { reason: why, .. }) => Some(why.as_str().to_owned()),
        Cell::Value(Value::NotRecorded(why) | Value::NotApplicable(why) | Value::Partial { reason: why, .. }) => Some(why.as_str().to_owned()),
        _ => None,
    }
}

#[test]
fn politics_decisions_log_each_decision_once_amended_by_its_linked_events() {
    let campaign = campaign();
    let mut baked = bake::testing::log(&campaign, Registration::Stream(&DECISIONS_DATASET), &DECISIONS.instance(DECISIONS.defaults()));
    let early = baked.page(3, all());
    assert_eq!(early.total, 4, "bridge, mission, border and abort");
    fn find<'p>(page: &'p Page, name: &str) -> &'p dataset::log::Occurrence {
        &page.rows.iter().find(|row| words(&row.occurrence.cells[decision::NAME]).as_deref() == Some(name)).unwrap().occurrence
    }

    let bridge = find(&early, "Solar Cosmetic Bridge");
    assert_eq!(bridge.cells[decision::ACTOR], Cell::Int(0), "the deciding country by holder slot");
    assert_eq!(why(&bridge.cells[decision::NAME]), None, "exact decision name via cosmetic tag and ruling group override");
    assert_eq!(words(&bridge.cells[decision::PLACE]).as_deref(), Some("Riverlands"), "the targeted state named through the recording's state definitions");
    assert_eq!(words(&bridge.cells[decision::TOKEN]).as_deref(), Some("synth_dec_bridge"), "the decision's recorded token");
    assert!(matches!(&find(&early, "Hold the Crossing").cells[decision::PLACE], Cell::Text(TextValue::NotRecorded(why)) if why.as_str() == feed_logs::PLACE_NOT_RECORDED), "a state target that was not recorded");
    assert!(matches!(&find(&early, "Menn Border Decree").cells[decision::PLACE], Cell::Text(TextValue::NotApplicable(why)) if why.as_str() == feed_logs::NO_PLACE), "a decision with no state target has no place");
    assert_eq!(words(&bridge.cells[decision::CATEGORY]).as_deref(), Some("Public Works"), "the category from the recording's decision definitions");
    assert_eq!(words(&bridge.cells[decision::STATUS]).as_deref(), Some(feed_logs::ACTIVE), "a decision with a timer is active");
    assert_eq!(bridge.cells[decision::PP_COST], Cell::Value(Value::known(Fixed::new(5_000_000, 5).unwrap())), "50 PP spent");
    assert_eq!(bridge.cells[decision::CP_COST], Cell::Value(Value::known(Fixed::new(2_500_000, 5).unwrap())), "25 CP spent");
    assert!(matches!(&bridge.cells[decision::ART], Cell::Art(art) if art.handle.as_ref() == "stand-in/1/GFX_decision_unknown/sprite/1/0/GFX_decision_synth_dec_bridge"));

    let border = find(&early, "Menn Border Decree");
    assert_eq!(border.cells[decision::TARGET], Cell::Int(0), "the target by holder slot");
    assert_eq!(words(&border.cells[decision::STATUS]).as_deref(), Some(feed_logs::TAKEN));
    assert_eq!(border.cells[decision::PP_COST], Cell::Value(Value::known(Fixed::new(2_500_000, 5).unwrap())));
    assert_eq!(why(&border.cells[decision::CP_COST]).as_deref(), Some(game_model::decisions::NO_CP_COST));

    let mission = find(&early, "Hold the Crossing");
    assert_eq!(words(&mission.cells[decision::STATUS]).as_deref(), Some(feed_logs::FAILED_WORD), "timed-out mission resolved to Failed through EventFeedHistory");

    let aborted = find(&early, "Emergency Evacuation");
    assert_eq!(words(&aborted.cells[decision::STATUS]).as_deref(), Some(feed_logs::ABORTED_WORD), "targeted timed mission resolved to Aborted through EventFeedHistory");

    assert!(baked.page(4, all()).bounded, "an unread hour makes the count a lower bound");
    let done = baked.page(5, all());
    let bridge = find(&done, "Solar Cosmetic Bridge");
    assert_eq!(words(&bridge.cells[decision::STATUS]).as_deref(), Some(feed_logs::DONE), "the linked completion amends the decision");
    assert_eq!(bridge.children.len(), 2, "every linked event is a child");

    let later = baked.page(11, all());
    assert_eq!(later.total, 5, "an event linked to a decision opened before the stretch begins its own occurrence");
    assert!(why(&later.rows[0].occurrence.cells[decision::STATUS]).is_some_and(|why| why == feed_logs::OPENED_BEFORE), "and says so");
    let mut filtered = |slot| baked.page(5, Ask { filter: Some(Filter::one(decision::COUNTRY as u8, slot)), ..all() }).total;
    assert_eq!((filtered(0), filtered(1)), (2, 2), "the filter is the deciding country");
}

#[test]
fn politics_event_choices_log_each_fired_event_with_its_chosen_option() {
    let campaign = campaign();
    let mut baked = bake::testing::log(&campaign, Registration::Stream(&CHOICES_DATASET), &CHOICES.instance(CHOICES.defaults()));
    let awaiting = baked.page(2, all());
    let flood = &awaiting.rows[0].occurrence;
    assert_eq!(flood.cells[choice::RECEIVER], Cell::Int(1), "the receiving country by holder slot");
    assert_eq!(flood.cells[choice::SENDER], Cell::Int(0), "the sending country by holder slot");
    assert_eq!(words(&flood.cells[choice::NAME]).as_deref(), Some("Spring Floods"), "title from event definitions");
    assert_eq!(why(&flood.cells[choice::NAME]), None);
    assert_eq!(words(&flood.cells[choice::DESCRIPTION]).as_deref(), Some("Waters rise across the basin."));
    assert!(matches!(&flood.cells[choice::ART], Cell::Art(art) if art.handle.as_ref() == "sprite/1/0/GFX_synth_flood"));
    assert_eq!(why(&flood.cells[choice::OPTION]).as_deref(), Some(feed_logs::AWAITING));
    assert!(matches!(&flood.cells[choice::LETTER], Cell::Text(TextValue::NotApplicable(why)) if why.as_str() == feed_logs::AWAITING), "no letter while awaiting");
    assert_eq!(words(&flood.cells[choice::TOKEN]).as_deref(), Some("synth_event_flood"), "the event's recorded token");

    let chosen = baked.page(3, all());
    assert_eq!(words(&chosen.rows[0].occurrence.cells[choice::OPTION]).as_deref(), Some("Build levees"), "the chosen option's localised text from event definitions");
    assert_eq!(why(&chosen.rows[0].occurrence.cells[choice::OPTION]), None);
    assert_eq!(chosen.rows[0].occurrence.cells[choice::RESOLVED], Cell::Int(3));
    assert_eq!(words(&chosen.rows[0].occurrence.cells[choice::LETTER]).as_deref(), Some("B"), "the second option's letter from its recorded ordinal");
    assert_eq!((feed_logs::option_letter(0), feed_logs::option_letter(25), feed_logs::option_letter(26), feed_logs::option_letter(27)), ("A".to_owned(), "Z".to_owned(), "AA".to_owned(), "AB".to_owned()));

    let news = baked.page(5, all());
    assert_eq!(news.total, 2);
    let comet = &news.rows[0].occurrence;
    assert_eq!(words(&comet.cells[choice::NAME]).as_deref(), Some("Comet Sighted"));
    assert_eq!(words(&comet.cells[choice::KIND]).as_deref(), Some("News event"));
    assert_eq!(why(&comet.cells[choice::DESCRIPTION]).as_deref(), Some(feed_logs::NO_DESCRIPTION));
}

#[test]
fn decisions_withhold_overrides_when_appearance_unread_and_costs_on_partial_read() {
    let rec = recording(1, |s, ord| {
        let h = i32::try_from(ord).unwrap();
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR)]);
        let events = if ord == 1 {
            vec![
                FeedEventRow {
                    generation: 1,
                    sequence: 1,
                    hour: h,
                    read_hour: h,
                    kind: FeedEventRow::READ_INCOMPLETE,
                    coverage: Some(EventFeedCoverage::Partial as u32),
                    ..FeedEventRow::default()
                },
                FeedEventRow {
                    political_power: Recorded::Value(Some(-5_000_000)),
                    command_power: Recorded::Value(Some(-1_000_000)),
                    ..edge(2, h, feed_logs::SELECTED, KRR, 0, "synth_dec_bridge")
                },
            ]
        } else {
            Vec::new()
        };
        snapshot(s, TableId::FeedEvents, &events);
    });
    let camp = Campaign {
        recording: rec,
        stretches: vec![(0, 0, 2)],
        span: Span::new(0, 2).unwrap(),
        facts: Facts { identities: Arc::new(identities()), names: Arc::new(Names::with_source(Arc::new(Localised))), definitions: Arc::new(Definitions::with_source(Arc::new(Content))), ..Facts::default() },
        witnessed: BTreeMap::new(),
    };
    let mut baked = bake::testing::log(&camp, Registration::Stream(&DECISIONS_DATASET), &DECISIONS.instance(DECISIONS.defaults()));
    let page = baked.page(1, all());
    let bridge = &page.rows[0].occurrence;
    assert_eq!(words(&bridge.cells[decision::NAME]).as_deref(), Some("Plain Bridge"));
    assert!(why(&bridge.cells[decision::NAME]).is_some_and(|w| w.contains("Country appearance")), "missing appearance marks decision name partial: {:?}", bridge.cells[decision::NAME]);
    assert_eq!(why(&bridge.cells[decision::PP_COST]).as_deref(), Some(game_model::decisions::PP_COST_NOT_RECORDED), "partial read withholds PP cost");
    assert_eq!(why(&bridge.cells[decision::CP_COST]).as_deref(), Some(game_model::decisions::CP_COST_NOT_RECORDED), "partial read withholds CP cost");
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
    assert_eq!(widget_table::exact_text(&model, bridge, model.column("decision").unwrap()), "Solar Cosmetic Bridge");
    let countries = widget_table::exact_text(&model, bridge, model.column("countries").unwrap());
    assert!(countries.contains("Korr Republic"), "the deciding country named through world.countries: {countries}");
    let left = widget_table::exact_text(&model, bridge, model.column("left").unwrap());
    assert!(left.contains("30"), "days left on the timer at the hour: {left}");
    let cost = widget_table::exact_text(&model, bridge, model.column("cost").unwrap());
    assert!(cost.starts_with("50") && cost.contains(" PP, 25") && cost.ends_with(" CP"), "both recorded costs in one Cost cell: {cost}");
    assert!(model.column("pp-cost").is_none() && model.column("cp-cost").is_none());
    assert_eq!(widget_table::exact_text(&model, bridge, model.column("place").unwrap()), "Riverlands");
    let info = |model: &widget_table::TableModel, row: usize| match model.rows().cell(row, 0) {
        widget_table::TableCell::Info(info) => (**info).clone(),
        other => panic!("no row info: {other:?}"),
    };
    let tip = |model: &widget_table::TableModel, row: usize, label: &str| {
        info(model, row).tips.iter().find(|tip| &*tip.label == label).map(|tip| match &tip.figure {
            widget_table::TipFigure::Text(TextValue::Known(t)) => t.as_str().to_owned(),
            other => panic!("{label} is known text: {other:?}"),
        })
    };
    assert_eq!(tip(&model, bridge, "Lifecycle").as_deref(), Some("30-day timer \u{b7} 30 days left"), "a running decision's lifecycle line");
    assert_eq!(tip(&model, bridge, "Content Identity").as_deref(), Some("synth_dec_bridge"));
    assert_eq!(tip(&model, bridge, "Failure observed"), None);
    let detail = model.rows().info(bridge).detail.clone().expect("a decision row opens the decision window");
    assert_eq!(&*detail.detail, native_politics::feed_log_views::DECISION_DETAIL);
    let position = page.rows.iter().find(|row| (row.occurrence.born, row.occurrence.id) == (1, 0)).unwrap().position;
    assert_eq!(native_politics::feed_log_views::parse_subject(&detail.subject), Some((1, 0, position)), "the subject names the occurrence and its position in the log");
    assert!(model.rows().info(model.rows().position(&RowKey::from("1-0/0")).unwrap()).detail.is_none(), "an event of a decision opens nothing");
    let mission = model.rows().position(&RowKey::from("1-1")).expect("the failed mission's row");
    assert_eq!(widget_table::exact_text(&model, mission, model.column("status").unwrap()), "Failed");
    assert_eq!(tip(&model, mission, "Lifecycle").as_deref(), Some("Failed \u{b7} Timed out the same day"), "a timed-out mission's lifecycle line");
    assert_eq!(tip(&model, mission, "Failure observed"), Some(widget_core::date::format_date_time(2)), "the hour the failure was recorded");
    let aborted = model.rows().position(&RowKey::from("2-3")).expect("the aborted mission's row");
    assert_eq!(widget_table::exact_text(&model, aborted, model.column("status").unwrap()), "Aborted");

    let page = decisions.page(4, all());
    let model = table(&DECISIONS_VIEW, decisions_table, &page, labels(&campaign, 3), None);
    assert_eq!(model.spec().gaps.len(), 1, "the unread hour is placed");
    assert!(model.spec().end_note.as_deref().is_some_and(|n| n == "4 Decisions"));
    assert_eq!(views::log::country(&DECISIONS, "country", &DECISIONS_VIEW.options([("country".to_owned(), OptionValue::Country(Some("MNN#1".into())))]).unwrap(), "country"), Some(Filter::one(decision::COUNTRY as u8, 1)));

    let mut choices = bake::testing::log(&campaign, Registration::Stream(&CHOICES_DATASET), &CHOICES.instance(CHOICES.defaults()));
    let page = choices.page(3, all());
    let model = table(&CHOICES_VIEW, choices_table, &page, labels(&campaign, 3), None);
    let flood = model.rows().position(&RowKey::from("1-0")).expect("the event's row");
    assert_eq!(widget_table::exact_text(&model, flood, model.column("event").unwrap()), "Spring Floods");
    assert_eq!(widget_table::exact_text(&model, flood, model.column("choice").unwrap()), "B \u{b7} Build levees", "the chosen option's letter with its text");
    assert_eq!(widget_table::exact_text(&model, flood, model.column("description").unwrap()), "Waters rise across the basin.");
    let choice_countries = widget_table::exact_text(&model, flood, model.column("country").unwrap());
    assert!(choice_countries.contains("Menn Directorate") && choice_countries.contains("Korr Republic"), "both receiver and sender flags shown: {choice_countries}");
    let detail = model.rows().info(flood).detail.clone().expect("an event row opens the event window");
    assert_eq!((&*detail.detail, native_politics::feed_log_views::parse_subject(&detail.subject).map(|(born, id, _)| (born, id))), (native_politics::feed_log_views::EVENT_DETAIL, Some((1, 0))));
    assert_eq!(tip(&model, flood, "Content Identity").as_deref(), Some("synth_event_flood"), "the event's token in its hover");
    let timing = info(&model, flood).tips.iter().find(|tip| &*tip.label == "Timing").map(|tip| tip.figure.clone());
    assert!(
        matches!(&timing, Some(widget_table::TipFigure::Text(TextValue::Known(t))) if t.as_str().contains("\u{2192} chosen") && t.as_str().ends_with("same day")),
        "a chosen event's hover gives when it fired and when it was chosen: {timing:?}"
    );
    assert!(matches!(model.rows().cell(flood, model.column("kind").unwrap()), widget_table::TableCell::Who(_)), "the event's picture sits in its Kind cell");
    assert!(matches!(model.rows().cell(flood, model.column("event").unwrap()), widget_table::TableCell::Who(who) if who.art.is_none()), "and not beside its title");

    let page = decisions.page(3, all());
    let sides = [Side::Read(Arc::new(labels(&campaign, 3)))];
    let beside = Beside::new(DECISIONS_VIEW.beside(), &sides);
    let plain = DECISIONS_VIEW.options([("art".to_owned(), OptionValue::Toggle(false))]).unwrap();
    let bare = decisions_table(&plain, &page, &beside, page.hour).unwrap();
    let kind = bare.column("kind").unwrap();
    assert!((0..bare.len()).all(|row| matches!(bare.rows().cell(row, kind), widget_table::TableCell::Icons(widget_table::Icons::Listed(icons, _)) if icons.is_empty())), "Game artwork switched off leaves the Kind cells empty");
    let model = table(&DECISIONS_VIEW, decisions_table, &page, labels(&campaign, 3), None);
    let left = model.column("left").unwrap();
    assert_eq!(model.look(left).kind, widget_table::Kind::Track, "a running timer is drawn as a track");
    match model.rows().cell(bridge, left) {
        widget_table::TableCell::Figure(f) => assert!(f.bar.as_ref().and_then(Value::measured).is_some_and(|b| b > Fixed::ZERO && b <= Fixed::from(1i64)), "the track fills by the time already run: {:?}", f.bar),
        other => panic!("days left is a figure: {other:?}"),
    }
}

#[test]
fn politics_decisions_holds_the_bakes_property_and_its_pin() {
    let campaign = campaign();
    let instance = DECISIONS.instance(DECISIONS.defaults());
    bake::testing::check_dataset(&campaign, Registration::Stream(&DECISIONS_DATASET), &instance, &[4, 11]).unwrap();
    bake::carried::check_dataset(&campaign, Registration::Stream(&DECISIONS_DATASET), &instance, &[4, 11]).unwrap();
    bake::shapes::property(&campaign, Registration::Stream(&DECISIONS_DATASET), &instance, 16).unwrap();
    bake::testing::assert_pin(&campaign, Registration::Stream(&DECISIONS_DATASET), &instance, &[4, 11], 2, "5119 bytes ff4cc3839ab09255b1ba2bff637415ee160845973f78d76f76a645e0ed28b475");
}

#[test]
fn politics_event_choices_holds_the_bakes_property_and_its_pin() {
    let campaign = campaign();
    let instance = CHOICES.instance(CHOICES.defaults());
    bake::testing::check_dataset(&campaign, Registration::Stream(&CHOICES_DATASET), &instance, &[4, 11]).unwrap();
    bake::carried::check_dataset(&campaign, Registration::Stream(&CHOICES_DATASET), &instance, &[4, 11]).unwrap();
    bake::shapes::property(&campaign, Registration::Stream(&CHOICES_DATASET), &instance, 16).unwrap();
    bake::testing::assert_pin(&campaign, Registration::Stream(&CHOICES_DATASET), &instance, &[4, 11], 2, "2561 bytes dc0d97d23538128e94072b2ffa38c3ae92401d9931acabe99f274192f89f94bd");
}

fn stores(hours: u32, mut write: impl FnMut(&mut Synthetic, u32), seen: &mut dyn FnMut(&Store, i32)) {
    let writers = recorder_derive_framework::framework::Writers::new(Vec::new());
    let mut file = replay_journal::fixtures::writer(writers, replay_journal::fixtures::identity(b"feed log take-up", 0), |_| {});
    file.start_run(1, replay_columnar::envelope::epoch::START, 0).unwrap();
    let mut synthetic = Synthetic::new(1, 0).unwrap();
    for ordinal in 0..replay_columnar::envelope::UNIT_ORDINALS {
        write(&mut synthetic, ordinal);
        let recorded = ordinal < hours;
        synthetic.end_encoded(|manifest, sections| file.hour_seen(manifest, sections, &mut |store, hour| if recorded { seen(store, hour) })).unwrap().unwrap();
    }
}

fn log_taken_up_after(dataset: &'static StreamDataset, hours: u32, write: fn(&mut Synthetic, u32), stop: Option<usize>) -> Vec<(i32, Vec<u8>)> {
    let facts = Facts::default();
    let instance = dataset.descriptor.instance(dataset.descriptor.defaults());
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
    let mut log = (dataset.open)(&instance, &facts);
    let mut inputs: Option<StoreInputs> = None;
    let mut before = Vec::new();
    let mut held: Option<(Listings, Vec<_>)> = None;
    let mut recorded = 0usize;
    let mut took = Vec::new();
    stores(hours, write, &mut |store, hour| {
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
        log.hour(&if resumed { at.resuming() } else { at });
        held_inputs.statuses(store, &mut before);
        let mut bytes = Vec::new();
        log.take(&mut bytes);
        took.push((hour, bytes));
        recorded += 1;
        if stop == Some(recorded) {
            let mut records = Vec::new();
            assert!(log.export(&mut |key, bytes| records.push((key, bytes.to_vec()))), "{} hands over its state", dataset.descriptor.name);
            log = (dataset.open)(&instance, &facts);
            log.import(&records).unwrap_or_else(|why| panic!("hour {hour}: {why}"));
            held = Some((held_inputs.listings(), before.clone()));
            inputs = None;
        }
    });
    took
}

fn refused_holders(s: &mut Synthetic, ord: u32) {
    snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
    if !(3..=4).contains(&ord) {
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR), holder("MNN", 1, 1, MNN)]);
    }
    snapshot(s, TableId::CountryAppearance, &[CountryAppearanceRow { country: KRR, ..CountryAppearanceRow::default() }, CountryAppearanceRow { country: MNN, ..CountryAppearanceRow::default() }]);
    snapshot(s, TableId::PoliticalParties, &[PoliticalPartyRow { country: KRR, id: 0, is_ruling: 1, token: b"zz_solar".to_vec(), ..PoliticalPartyRow::default() }]);
    snapshot(s, TableId::EventFeedHistory, &[history_pack(i32::try_from(ord).unwrap(), Vec::new())]);
    let mut events = vec![edge(1, 1, feed_logs::SELECTED, KRR, 0, "synth_dec_bridge"), edge(2, 1, feed_logs::SCRIPT_EVENT, KRR, MNN, "synth_event_flood")];
    if ord >= 3 {
        events.push(edge(3, 3, feed_logs::SELECTED, MNN, KRR, "synth_dec_border"));
        events.push(edge(4, 3, feed_logs::NEWS_EVENT, 0, KRR, "synth_news_comet"));
    }
    snapshot(s, TableId::FeedEvents, &events);
}

#[test]
fn decisions_and_event_choices_taken_up_after_a_holder_refusal_publish_what_the_unbroken_log_does() {
    for dataset in [&DECISIONS_DATASET, &CHOICES_DATASET] {
        let unbroken = log_taken_up_after(dataset, 8, refused_holders, None);
        for stop in 1..unbroken.len() {
            let resumed = log_taken_up_after(dataset, 8, refused_holders, Some(stop));
            for (kept, continued) in unbroken.iter().zip(&resumed) {
                assert!(kept == continued, "{}, taken up after {stop} recorded hours: the logs differ at hour {}", dataset.descriptor.name, kept.0);
            }
        }
    }
}
