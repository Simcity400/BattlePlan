use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::definitions::{self, DefinitionSource, Definitions};
use dataset::log::Filter;
use dataset::log_read::{Ask, Page};
use dataset::fold::{self, Hour};
use dataset::source::{Listings, StoreInputs};
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::keyed::{NameKey, Named};
use dataset::{Arg, Facts, Holds, Identities, Identity, NameSource, Names, Registration, Scope, ScriptedSource, State, StreamDataset};
use native_politics::{feed, feed_view};
use native_politics::feed_log_views::{CHOICES_VIEW, DECISIONS_VIEW, choices_table, decisions_table};
use native_politics::feed_logs::{self, CHOICES, CHOICES_DATASET, DECISIONS, DECISIONS_DATASET, choice, decision};
use replay_data::event_feed_rows::{
    EventFeedCountry, EventFeedCounts, EventFeedCoverage, EventFeedEvent, EventFeedHistoryRow, EventFeedScope, EventFeedScript, EventFeedScriptChange, EventFeedSource, EventFeedText,
    decisions::{DecisionChange, Operation, TARGETED_TIMED, TIMED},
};
use replay_data::rows::{CountryAppearanceRow, FeedEventRow, PoliticalPartyRow, Recorded, TableId, TagNameRow};
use replay_journal::synthetic::Synthetic;
use timeline::Span;
use views::{Beside, OptionValue, Side};
use widget_data::model::{Cell, Paint, RowKey};
use widget_data::{Fixed, Text, TextValue, Value};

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
        let defined = matches!(token, "synth_dec_bridge" | "synth_dec_border" | "synth_dec_mission" | "synth_dec_abort" | "synth_dec_demand");
        let highlighted = matches!(token, "synth_dec_sweep" | "synth_dec_invite" | "synth_dec_rally");
        Ok((defined || highlighted).then(|| definitions::Decision { category: "synth_cat_works".to_owned(), state_in_title: highlighted, cost: definitions::Decision::cost_of(if token == "synth_dec_mission" { b"15" } else { b"" }) }))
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
            "synth_dec_demand" | "synth_dec_sweep" | "synth_dec_invite" | "synth_dec_rally" => Ok(Some(token.to_owned())),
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
            "synth_event_agent" | "synth_event_double" => Ok(Some(definitions::Event {
                title_key: Ok(Some(format!("{token}.t"))),
                description_key: Ok(None),
                picture: Ok(None),
                option_keys: vec![Ok(None)],
                hidden: false,
            })),
            "synth_event_envoy" => Ok(Some(definitions::Event {
                title_key: Ok(Some("synth_event_envoy.t".to_owned())),
                description_key: Ok(Some("synth_event_envoy.d".to_owned())),
                picture: Ok(None),
                option_keys: vec![Ok(Some("synth_event_envoy.a".to_owned()))],
                hidden: false,
            })),
            "synth_event_omen" => Ok(Some(definitions::Event {
                title_key: Ok(Some("synth_event_omen.t".to_owned())),
                description_key: Err("events/synth.txt:1 event synth_event_omen has different description candidates; exact selection needs historical triggers and an unrecorded high-resolution seed".to_owned()),
                picture: Ok(None),
                option_keys: vec![Ok(Some("synth_event_omen.a".to_owned()))],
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
            FeedEventRow { instance: Some(FLOOD), ..edge(2, h, feed_logs::SCRIPT_EVENT, KRR, MNN, "synth_event_flood") },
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
        3 => vec![FeedEventRow { option: Some(1), instance: Some(FLOOD), ..edge(4, h, feed_logs::EVENT_OPTION, KRR, MNN, "synth_event_flood") }],
        5 => vec![FeedEventRow { opener: Some(1), ..edge(5, h, feed_logs::COMPLETED, KRR, 0, "synth_dec_bridge") }, FeedEventRow { instance: Some(COMET), ..edge(6, h, feed_logs::NEWS_EVENT, 0, KRR, "synth_news_comet") }],
        7 => vec![FeedEventRow { instance: Some(STRANDED), ..edge(12, h, feed_logs::SCRIPT_EVENT, KRR, MNN, "synth_event_flood") }],
        11 => vec![FeedEventRow { generation: LOADED, opener: Some(3), ..edge(7, h, feed_logs::CANCELLED, MNN, KRR, "synth_dec_border") }],
        _ => Vec::new(),
    }
}

const FLOOD: u32 = 70;
const COMET: u32 = 71;
const STRANDED: u32 = 72;
const FLOOD_DUE: i32 = 40;

fn pending(sequence: u64, hour: i32, source: EventFeedSource, instance: u32, change: Option<EventFeedScriptChange>) -> EventFeedEvent {
    EventFeedEvent {
        sequence,
        generation: 1,
        hour,
        source,
        actor: EventFeedCountry::default(),
        target: EventFeedCountry::default(),
        cause: Recorded::NotRecorded,
        script: Some(EventFeedScript { instance: Some(instance), change, ..EventFeedScript::default() }),
    }
}

const LOADED: u64 = 2;

fn history(hour: u32) -> Vec<EventFeedHistoryRow> {
    let mut packs = history_in(hour);
    if hour >= 10 {
        for pack in &mut packs {
            pack.generation = LOADED;
        }
    }
    packs
}

fn history_in(hour: u32) -> Vec<EventFeedHistoryRow> {
    let h = i32::try_from(hour).unwrap();
    let stored = |sequence, instance, due_hour| pending(sequence, h, EventFeedSource::ScriptState, instance, Some(EventFeedScriptChange::PendingStored { due_hour }));
    let removed = |sequence, instance| pending(sequence, h, EventFeedSource::ScriptState, instance, Some(EventFeedScriptChange::PendingRemoved));
    match hour {
        1 => vec![history_pack(h, vec![history_ev(8, h, EventFeedSource::DecisionActivated, KRR, TIMED, 50, 0), stored(101, FLOOD, FLOOD_DUE)])],
        3 => vec![history_pack(h, vec![pending(4, h, EventFeedSource::EventOption, FLOOD, None), removed(102, FLOOD)])],
        5 => vec![history_pack(h, vec![stored(103, COMET, 6)])],
        6 => vec![history_pack(h, vec![removed(104, COMET)])],
        7 => vec![history_pack(h, vec![stored(105, STRANDED, 400)])],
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
    Ask { offset: 0, limit: 20, filter: None, sift: Default::default() }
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
    let mut baked = dataset_fixtures::log(&campaign, Registration::Stream(&DECISIONS_DATASET), &DECISIONS.instance(DECISIONS.defaults()));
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
    let mut baked = dataset_fixtures::log(&campaign, Registration::Stream(&CHOICES_DATASET), &CHOICES.instance(CHOICES.defaults()));
    let awaiting = baked.page(2, all());
    let flood = &awaiting.rows[0].occurrence;
    assert_eq!(flood.cells[choice::RECEIVER], Cell::Int(1), "the receiving country by holder slot");
    assert_eq!(flood.cells[choice::SENDER], Cell::Int(0), "the sending country by holder slot");
    assert_eq!(words(&flood.cells[choice::NAME]).as_deref(), Some("Spring Floods"), "title from event definitions");
    assert_eq!(why(&flood.cells[choice::NAME]), None);
    assert_eq!(words(&flood.cells[choice::DESCRIPTION]).as_deref(), Some("Waters rise across the basin."));
    assert!(matches!(&flood.cells[choice::ART], Cell::Art(art) if art.handle.as_ref() == "sprite/1/0/GFX_synth_flood"));
    assert!(matches!(&flood.cells[choice::OPTION], Cell::Text(TextValue::NotApplicable(why)) if why.as_str() == feed_logs::AWAITING), "the game holds it for a choice");
    assert!(matches!(&flood.cells[choice::LETTER], Cell::Text(TextValue::NotApplicable(why)) if why.as_str() == feed_logs::AWAITING), "no letter while awaiting");
    assert!(matches!(&flood.cells[choice::RESOLVED], Cell::Value(Value::NotApplicable(why)) if why.as_str() == feed_logs::AWAITING));
    assert_eq!(flood.cells[choice::EXPIRES], Cell::Int(i64::from(FLOOD_DUE)), "the hour the game's pending event falls due");
    assert_eq!(words(&flood.cells[choice::TOKEN]).as_deref(), Some("synth_event_flood"), "the event's recorded token");

    let chosen = baked.page(3, all());
    assert_eq!(chosen.total, 1, "a choice whose option names its sender, recorded with no link to its firing, joins the firing by the game's instance");
    let flood = &chosen.rows[0].occurrence;
    assert_eq!(words(&flood.cells[choice::OPTION]).as_deref(), Some("Build levees"), "the chosen option's localised text from event definitions");
    assert_eq!(why(&flood.cells[choice::OPTION]), None);
    assert_eq!(flood.cells[choice::RESOLVED], Cell::Int(3));
    assert_eq!(flood.cells[choice::RECEIVER], Cell::Int(1), "still the receiver, not the option's sender");
    assert_eq!(words(&flood.cells[choice::LETTER]).as_deref(), Some("B"), "the second option's letter from its recorded ordinal");
    assert_eq!((feed_logs::option_letter(0), feed_logs::option_letter(25), feed_logs::option_letter(26), feed_logs::option_letter(27)), ("A".to_owned(), "Z".to_owned(), "AA".to_owned(), "AB".to_owned()));

    let news = baked.page(5, all());
    assert_eq!(news.total, 2);
    let comet = &news.rows[0].occurrence;
    assert_eq!(words(&comet.cells[choice::NAME]).as_deref(), Some("Comet Sighted"));
    assert_eq!(words(&comet.cells[choice::KIND]).as_deref(), Some("News event"));
    assert_eq!(why(&comet.cells[choice::DESCRIPTION]).as_deref(), Some(feed_logs::NO_DESCRIPTION));
    assert_eq!(why(&comet.cells[choice::OPTION]).as_deref(), Some(feed_logs::AWAITING));

    let expired = baked.page(6, all());
    let comet = &expired.rows[0].occurrence;
    assert!(matches!(&comet.cells[choice::OPTION], Cell::Text(TextValue::NotApplicable(why)) if why.as_str() == feed_logs::EXPIRED), "removed by the game with no option taken");
    assert_eq!((comet.cells[choice::RESOLVED].clone(), comet.cells[choice::EXPIRES].clone()), (Cell::Int(6), Cell::Int(6)));
    assert_eq!(comet.children.iter().map(|child| words(&child.cells[choice::NAME])).collect::<Vec<_>>(), [Some("News event fired".to_owned()), Some("Expired".to_owned())]);

    let stranded = |page: &Page| page.rows.iter().find(|row| row.occurrence.born == 7).map(|row| row.occurrence.cells[choice::OPTION].clone());
    assert_eq!(why(&stranded(&baked.page(7, all())).unwrap()).as_deref(), Some(feed_logs::AWAITING), "awaiting while the recording watches");
    assert!(
        matches!(stranded(&baked.page(12, all())), Some(Cell::Text(TextValue::NotRecorded(why))) if why.as_str().starts_with("Feed events were not recorded from")),
        "once the recording stops reading the game, an event it never saw answered or expire is not recorded, never still awaiting: {:?}", stranded(&baked.page(12, all()))
    );
    assert!(feed_logs::past_due(23, 24) && !feed_logs::past_due(0, 23), "the game removes an unanswered event at its first daily check after the day it falls due");
}

const ROCKFALL: u32 = 73;

fn registered(sequence: u64, hour: i32, generation: u64, instance: u32, due_hour: i32, token: (u32, u32)) -> EventFeedEvent {
    EventFeedEvent {
        generation,
        script: Some(EventFeedScript { instance: Some(instance), token_start: token.0, token_len: token.1, change: Some(EventFeedScriptChange::PendingStored { due_hour }), ..EventFeedScript::default() }),
        ..pending(sequence, hour, EventFeedSource::ScriptState, instance, None)
    }
}

fn marked(sequence: u64, hour: i32, change: EventFeedScriptChange) -> EventFeedEvent {
    EventFeedEvent { generation: LOADED, script: Some(EventFeedScript { change: Some(change), ..EventFeedScript::default() }), ..pending(sequence, hour, EventFeedSource::ScriptState, 0, None) }
}

const SURVEY: u32 = 74;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AtLoad {
    ReadWhole,
    ReadAfterLoss,
    AnsweredWithBaseline,
}

fn across_a_load(shape: AtLoad) -> Campaign {
    let first_read_whole = shape == AtLoad::ReadWhole;
    let answered = shape == AtLoad::AnsweredWithBaseline;
    let sampled = if first_read_whole { 8 } else { 9 };
    let answer = if answered { sampled } else { 10 };
    let rec = dataset::testing::recording_runs(&[(0, 8), (8, 8)], |s, run, ord| {
        let h = i32::try_from(ord).unwrap() + if run == 0 { 0 } else { 8 };
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR), holder("MNN", 1, 1, MNN)]);
        let child = |rows: Vec<FeedEventRow>| rows.into_iter().map(|row| FeedEventRow { generation: LOADED, ..row }).collect::<Vec<_>>();
        let (feed, events, tokens): (Vec<FeedEventRow>, Vec<EventFeedEvent>, &[u8]) = match (run, h) {
            (0, 1) => (vec![FeedEventRow { instance: Some(FLOOD), ..edge(1, h, feed_logs::SCRIPT_EVENT, KRR, MNN, "synth_event_flood") }], vec![registered(1, h, 1, FLOOD, FLOOD_DUE, (0, 0))], b""),
            (0, 2) => (vec![FeedEventRow { instance: Some(COMET), ..edge(2, h, feed_logs::NEWS_EVENT, 0, KRR, "synth_news_comet") }], vec![registered(2, h, 1, COMET, 30, (0, 0))], b""),
            (0, 3) => (vec![FeedEventRow { instance: Some(ROCKFALL), ..edge(3, h, feed_logs::SCRIPT_EVENT, MNN, KRR, "synth_event_flood") }], vec![registered(3, h, 1, ROCKFALL, 11, (0, 0))], b""),
            (1, h) if h == sampled => {
                let mut events = vec![
                    marked(1, h, EventFeedScriptChange::PendingBaseline),
                    registered(2, h, LOADED, FLOOD, FLOOD_DUE, (0, 17)),
                    registered(3, h, LOADED, ROCKFALL, 11, (0, 17)),
                    marked(4, h, EventFeedScriptChange::PendingReady),
                ];
                let mut feed = Vec::new();
                if answered {
                    events.extend([
                        EventFeedEvent { generation: LOADED, ..pending(5, h, EventFeedSource::EventOption, FLOOD, None) },
                        EventFeedEvent { generation: LOADED, ..pending(6, h, EventFeedSource::ScriptState, FLOOD, Some(EventFeedScriptChange::PendingRemoved)) },
                        registered(7, h, LOADED, SURVEY, 30, (0, 17)),
                    ]);
                    feed = child(vec![
                        FeedEventRow { option: Some(1), instance: Some(FLOOD), ..edge(4, h, feed_logs::EVENT_OPTION, KRR, MNN, "synth_event_flood") },
                        FeedEventRow { instance: Some(SURVEY), ..edge(5, h, feed_logs::SCRIPT_EVENT, KRR, MNN, "synth_event_flood") },
                    ]);
                }
                (feed, events, b"synth_event_flood")
            }
            (1, h) if h == answer => (
                child(vec![FeedEventRow { option: Some(1), instance: Some(FLOOD), ..edge(4, h, feed_logs::EVENT_OPTION, KRR, MNN, "synth_event_flood") }]),
                vec![EventFeedEvent { generation: LOADED, ..pending(5, h, EventFeedSource::EventOption, FLOOD, None) }, EventFeedEvent { generation: LOADED, ..pending(6, h, EventFeedSource::ScriptState, FLOOD, Some(EventFeedScriptChange::PendingRemoved)) }],
                b"",
            ),
            (1, 12) => (Vec::new(), vec![EventFeedEvent { generation: LOADED, ..pending(7, h, EventFeedSource::ScriptState, ROCKFALL, Some(EventFeedScriptChange::PendingRemoved)) }], b""),
            _ => (Vec::new(), Vec::new(), b""),
        };
        let generation = if run == 0 { 1 } else { LOADED };
        let (coverage, script_refusals) = match (run, h) {
            (1, 8) if !first_read_whole => (EventFeedCoverage::Unavailable, 1),
            (1, h) if h == sampled && shape == AtLoad::ReadAfterLoss => (EventFeedCoverage::Partial, 0),
            _ => (EventFeedCoverage::Complete, 0),
        };
        let failure = (coverage == EventFeedCoverage::Unavailable).then(|| b"Event feed world observation unavailable".to_vec());
        snapshot(s, TableId::EventFeedHistory, &[EventFeedHistoryRow { generation, coverage, script_refusals, failure, script_tokens: tokens.to_vec(), ..history_pack(h, events) }]);
        snapshot(s, TableId::FeedEvents, &feed);
    });
    Campaign {
        recording: rec,
        stretches: vec![(0, 0, 7), (1, 8, 15)],
        span: Span::new(0, 15).unwrap(),
        facts: Facts { identities: Arc::new(identities()), names: Arc::new(Names::with_source(Arc::new(Localised))), definitions: Arc::new(Definitions::with_source(Arc::new(Content))), ..Facts::default() },
        witnessed: BTreeMap::new(),
    }
}

#[test]
fn an_event_awaiting_at_a_load_is_answered_or_expires_in_the_session_that_loaded_the_game_holding_it() {
    for shape in [AtLoad::ReadWhole, AtLoad::ReadAfterLoss, AtLoad::AnsweredWithBaseline] {
        let first_read_whole = shape == AtLoad::ReadWhole;
        let answer = if shape == AtLoad::AnsweredWithBaseline { 9 } else { 10 };
        let campaign = across_a_load(shape);
        let mut baked = dataset_fixtures::log(&campaign, Registration::Stream(&CHOICES_DATASET), &CHOICES.instance(CHOICES.defaults()));
        let born = |page: &Page, hour: i32| page.rows.iter().find(|row| row.occurrence.born == hour).map(|row| row.occurrence.clone()).unwrap();
        let held = baked.page(9, all());
        if answer == 10 {
            assert_eq!(why(&born(&held, 1).cells[choice::OPTION]).as_deref(), Some(feed_logs::AWAITING), "the loaded game holds the same pending event, so it still awaits a choice, {shape:?}");
        } else {
            assert_eq!(why(&born(&held, 9).cells[choice::OPTION]).as_deref(), Some(feed_logs::AWAITING), "an event fired after the loaded game's first read of its pending events awaits a choice");
        }
        let gone = if first_read_whole {
            format!("Answered or expired while the game was paused on {}", widget_data::date::format_day(8))
        } else {
            format!("Feed events were not recorded in full from {}", widget_data::date::format_date_time(8))
        };
        assert!(
            matches!(&born(&held, 2).cells[choice::OPTION], Cell::Text(TextValue::NotRecorded(why)) if why.as_str() == gone),
            "the loaded game no longer holds it, and the recording did not see how it ended: {:?}", born(&held, 2).cells[choice::OPTION]
        );
        let chosen = baked.page(answer, all());
        assert_eq!(chosen.total, if answer == 10 { 3 } else { 4 }, "the choice made after the load continues the event's own occurrence, {shape:?}");
        let flood = born(&chosen, 1);
        assert_eq!(words(&flood.cells[choice::OPTION]).as_deref(), Some("Build levees"), "{shape:?}");
        assert_eq!(flood.cells[choice::RESOLVED], Cell::Int(i64::from(answer)));
        assert_eq!(flood.children.iter().map(|child| words(&child.cells[choice::NAME])).collect::<Vec<_>>(), [Some("Country event fired".to_owned()), Some(feed_logs::CHOSEN.to_owned())], "with the row the earlier session wrote when it fired");
        let expired = born(&baked.page(12, all()), 3);
        assert!(matches!(&expired.cells[choice::OPTION], Cell::Text(TextValue::NotApplicable(why)) if why.as_str() == feed_logs::EXPIRED), "{:?}", expired.cells[choice::OPTION]);
        assert_eq!(expired.cells[choice::RESOLVED], Cell::Int(12));
    }
}

const ENVOY_TITLE: &str = "[From.GetNameDef] Sends an Envoy";
const ENVOY_DESCRIPTION: &str = "The [ROOT.GetAdjective] court receives them.";
const ENVOY_OPTION: &str = "Welcome the [From.GetAdjective] envoy";
const DEMAND: &str = "Demand Tribute from [FROM.GetNameDef]";
const WORKS: &str = "[ROOT.GetAdjective] Works";
const SWEEP: &str = "Sweep [From.GetName] for [ROOT.GetAdjective] Rebels";
const INVITE: &str = "Invite [FROM.GetNameDef] to [ROOT.GetNameDef]";
const RALLY: &str = "Rally [From.GetName] for [ROOT.GetNameDef]";

struct Scripted;

impl Scripted {
    fn text(key: &str) -> Option<&'static str> {
        match key {
            "synth_event_envoy.t" => Some(ENVOY_TITLE),
            "synth_event_agent.t" | "synth_event_double.t" => Some("[This.GetName] Reports"),
            "synth_event_envoy.d" => Some(ENVOY_DESCRIPTION),
            "synth_event_envoy.a" => Some(ENVOY_OPTION),
            "synth_dec_demand" => Some(DEMAND),
            "synth_cat_works" => Some(WORKS),
            "synth_dec_sweep" => Some(SWEEP),
            "synth_dec_invite" => Some(INVITE),
            "synth_dec_rally" => Some(RALLY),
            _ => None,
        }
    }
}

fn elided(text: &str) -> String {
    let mut shown = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let close = rest[open..].find(']').map_or(rest.len(), |close| open + close + 1);
        shown.push_str(&rest[..open]);
        shown.push_str(content_reader_localisation::localisation::unrecorded_part(&rest[open..close]));
        rest = &rest[close..];
    }
    shown.push_str(rest);
    shown
}

impl NameSource for Scripted {
    fn lookup(&self, key: &str) -> Result<Option<String>, String> {
        match Self::text(key) {
            Some(text) => Err(format!("localisation {key} holds the scripted expression \"{text}\"")),
            None => Localised.lookup(key),
        }
    }

    fn format(&self, key: &str, _: &[(&str, Arg<'_>)]) -> Result<Option<String>, String> {
        self.lookup(key)
    }

    fn elided(&self, key: &str, _: &[(&str, Arg<'_>)]) -> Option<String> {
        Self::text(key).map(elided)
    }

    fn scripted(&self, key: &str, _: &[(&str, Arg<'_>)]) -> Option<String> {
        Self::text(key).map(str::to_owned)
    }

    fn digest(&self, _: &mut definitions::Hasher) {}
}

struct InScopes;

impl ScriptedSource for InScopes {
    fn expand(&self, scope: Scope<'_>, hour: i32, key: &str, text: &str) -> Result<String, String> {
        let Scope::Occurrence(fired) = scope else { return Err(format!("{key} was not given an occurrence")) };
        let name = |link: u32, which: usize| -> Result<String, String> {
            let held = fired.scopes.get(link as usize).ok_or("a link outside the graph")?;
            match (&held.holds, &held.names) {
                (Holds::Country(_), Some(names)) => Ok(names[which].to_string()),
                (Holds::Country(slot), None) => Ok(format!("slot {slot} at hour {hour}")),
                (Holds::State(state), _) => Ok(format!("state {state} at hour {hour}")),
                (Holds::Character(character), _) => Ok(format!("character {character} at hour {hour}")),
                (other, _) => Err(format!("{key}: {other:?}")),
            }
        };
        let this = &fired.scopes[0];
        Ok(text
            .replace("[From.GetNameDef]", &name(this.from, 1)?)
            .replace("[FROM.GetNameDef]", &name(this.from, 1)?)
            .replace("[From.GetAdjective]", &name(this.from, 2)?)
            .replace("[ROOT.GetAdjective]", &name(this.root, 2)?)
            .replace("[ROOT.GetNameDef]", &name(this.root, 1)?)
            .replace("[From.GetName]", &name(this.from, 0)?)
            .replace("[This.GetName]", &name(0, 0)?))
    }
}

fn recorded_scope(id: u32, bindings: [u32; 3], names: Option<[&str; 3]>) -> EventFeedScope {
    EventFeedScope {
        country: id + 7,
        bindings,
        country_attempted: true,
        country_id: Some(id),
        country_names: names.map(|names| names.map(|name| EventFeedText::new(name.as_bytes()).unwrap())),
        ..EventFeedScope::default()
    }
}

fn carried(country: u32) -> EventFeedScope {
    let held = (country != 0).then(|| recorded_scope(country, [0, 0, 0], None));
    EventFeedScope { references: [(7_u64 << 32) | 73, 0, 0, 0, 0, 0, 0, 0, 0], bindings: [0, 0, 0], ..held.unwrap_or_default() }
}

fn envoys(hour: u32) -> Vec<FeedEventRow> {
    let h = i32::try_from(hour).unwrap();
    let graph = vec![
        recorded_scope(KRR, [0, 1, 0], Some(["Korr Republic", "the Korr Republic", "Korran"])),
        recorded_scope(MNN, [1, 1, 1], Some(["Menn Directorate", "the Menn Directorate", "Mennish"])),
    ];
    match hour {
        1 => vec![
            FeedEventRow { scopes: Recorded::Value(graph), instance: Some(80), ..edge(1, h, feed_logs::SCRIPT_EVENT, MNN, KRR, "synth_event_envoy") },
            FeedEventRow { instance: Some(81), ..edge(2, h, feed_logs::SCRIPT_EVENT, MNN, KRR, "synth_event_envoy") },
            FeedEventRow { country_target: Some(MNN), ..edge(3, h, feed_logs::SELECTED, KRR, 0, "synth_dec_demand") },
            FeedEventRow { numeric_target: Some(7), ..edge(5, h, feed_logs::SELECTED, KRR, 0, "synth_dec_sweep") },
            FeedEventRow { scopes: Recorded::Value(vec![carried(0)]), instance: Some(82), ..edge(8, h, feed_logs::SCRIPT_EVENT, KRR, KRR, "synth_event_agent") },
            FeedEventRow { scopes: Recorded::Value(vec![carried(KRR)]), instance: Some(83), ..edge(9, h, feed_logs::SCRIPT_EVENT, KRR, KRR, "synth_event_double") },
            FeedEventRow { country_target: Some(MNN), ..edge(6, h, feed_logs::SELECTED, KRR, 0, "synth_dec_invite") },
            FeedEventRow { numeric_target: Some(-1), ..edge(7, h, feed_logs::SELECTED, KRR, 0, "synth_dec_rally") },
        ],
        2 => vec![FeedEventRow { opener: Some(1), option: Some(0), instance: Some(80), ..edge(4, h, feed_logs::EVENT_OPTION, MNN, KRR, "synth_event_envoy") }],
        4 => vec![FeedEventRow { option: Some(0), instance: Some(81), ..edge(10, h, feed_logs::EVENT_OPTION, MNN, KRR, "synth_event_envoy") }],
        _ => Vec::new(),
    }
}

fn envoy_campaign() -> Campaign {
    let rec = recording(1, |s, ord| {
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR), holder("MNN", 1, 1, MNN)]);
        snapshot(s, TableId::CountryAppearance, &[CountryAppearanceRow { country: KRR, ..CountryAppearanceRow::default() }, CountryAppearanceRow { country: MNN, ..CountryAppearanceRow::default() }]);
        snapshot(s, TableId::PoliticalParties, &[PoliticalPartyRow { country: KRR, id: 0, is_ruling: 1, token: b"zz_solar".to_vec(), ..PoliticalPartyRow::default() }]);
        snapshot(s, TableId::EventFeedHistory, &history(ord));
        snapshot(s, TableId::FeedEvents, &envoys(ord));
    });
    Campaign {
        recording: rec,
        stretches: vec![(0, 0, 2), (0, 4, 4)],
        span: Span::new(0, 4).unwrap(),
        facts: Facts {
            identities: Arc::new(identities()),
            names: Arc::new(Names::with_source(Arc::new(Scripted))),
            scripted: Arc::new(dataset::Scripted::with_source(Arc::new(InScopes))),
            definitions: Arc::new(Definitions::with_source(Arc::new(Content))),
            ..Facts::default()
        },
        witnessed: BTreeMap::new(),
    }
}

fn partial(cell: &Cell) -> Option<String> {
    match cell {
        Cell::Text(TextValue::Partial { text, .. }) => Some(text.as_str().to_owned()),
        _ => None,
    }
}

#[test]
fn event_and_decision_text_is_named_in_the_scopes_its_occurrence_recorded() {
    let campaign = envoy_campaign();
    let mut choices = dataset_fixtures::log(&campaign, Registration::Stream(&CHOICES_DATASET), &CHOICES.instance(CHOICES.defaults()));
    let chosen = choices.page(2, all());
    let scoped = &chosen.rows.iter().find(|row| row.occurrence.cells[choice::RESOLVED] == Cell::Int(2)).unwrap().occurrence;
    assert_eq!(words(&scoped.cells[choice::NAME]).as_deref(), Some("the Menn Directorate Sends an Envoy"), "FROM is the sender the occurrence recorded, named as recorded");
    assert_eq!(why(&scoped.cells[choice::NAME]), None);
    assert_eq!(words(&scoped.cells[choice::DESCRIPTION]).as_deref(), Some("The Korran court receives them."), "ROOT is the receiver");
    assert_eq!(words(&scoped.cells[choice::OPTION]).as_deref(), Some("Welcome the Mennish envoy"), "the chosen option is named in the scopes its event fired with");
    let unscoped = &chosen.rows.iter().find(|row| row.occurrence.cells[choice::RESOLVED] != Cell::Int(2) && words(&row.occurrence.cells[choice::TOKEN]).as_deref() == Some("synth_event_envoy")).unwrap().occurrence;
    assert_eq!(partial(&unscoped.cells[choice::NAME]).as_deref(), Some("\u{2039}name\u{203a} Sends an Envoy"), "an event whose scopes were not recorded keeps its expressions elided");
    assert!(matches!(&unscoped.cells[choice::OPTION], Cell::Text(TextValue::NotRecorded(why)) if why.as_str() == feed_logs::UNSEEN), "an event the recording never saw the game hold for a choice says so");
    let mut events = dataset_fixtures::log(&campaign, Registration::Stream(&feed::DATASET), &feed::FEED_LOG.instance(feed::FEED_LOG.defaults()));
    let options = feed_view::DEFAULT.options([]).unwrap();
    let country = Ask { filter: Some(Filter::one(feed::column::COUNTRY as u8, 0)), ..all() };
    for page in [events.page(1, all()), events.page(2, all()), events.page(2, Ask { offset: 1, ..country }), events.page(4, all())] {
        let model = feed_view::feed_table(&options, &page, &Beside::NONE, page.hour).unwrap();
        let opened = |key: &str| {
            let row = model.rows().position(&RowKey::from(key)).unwrap();
            feed_view::EventShown::of(&model.rows().info(row).detail.as_ref().unwrap().subject).unwrap()
        };
        let envoy = opened("1-0");
        assert_eq!(envoy.title.as_deref(), Ok("the Menn Directorate Sends an Envoy"));
        if page.hour == 1 {
            assert!(envoy.options.is_empty(), "the answer has not been recorded yet");
        } else {
            assert_eq!(envoy.options, vec![(Ok("Welcome the Mennish envoy".to_owned()), true)], "the choice follows the firing even on a page without the option row");
        }
        assert!(opened("1-1").options.is_empty(), "a choice after a recording break does not answer the other envoy");
    }
    let titled = |token: &str| chosen.rows.iter().find(|row| words(&row.occurrence.cells[choice::TOKEN]).as_deref() == Some(token)).unwrap().occurrence.cells[choice::NAME].clone();
    assert_eq!(words(&titled("synth_event_agent")).as_deref(), Some("character 7 at hour 1 Reports"), "a scope that holds only a character is that character");
    assert_eq!(partial(&titled("synth_event_double")).as_deref(), Some("\u{2039}name\u{203a} Reports"), "a scope that holds a country and a character stays a part not recorded");

    let mut decisions = dataset_fixtures::log(&campaign, Registration::Stream(&DECISIONS_DATASET), &DECISIONS.instance(DECISIONS.defaults()));
    let taken = decisions.page(1, all());
    let named = |token: &str| taken.rows.iter().find(|row| words(&row.occurrence.cells[decision::TOKEN]).as_deref() == Some(token)).unwrap().occurrence.cells[decision::NAME].clone();
    assert_eq!(words(&named("synth_dec_demand")).as_deref(), Some("Demand Tribute from slot 1 at hour 1"), "a targeted decision's FROM is its target at the hour it was taken");
    let demand = &taken.rows.iter().find(|row| words(&row.occurrence.cells[decision::TOKEN]).as_deref() == Some("synth_dec_demand")).unwrap().occurrence;
    assert_eq!(words(&demand.cells[decision::CATEGORY]).as_deref(), Some("slot 0 at hour 1 Works"), "a category is named for the deciding country");
    assert_eq!(words(&named("synth_dec_sweep")).as_deref(), Some("Sweep state 7 at hour 1 for slot 0 at hour 1 Rebels"), "a decision taken on a state names it as FROM, and its owner stays ROOT though a state joins its title");
    assert_eq!(words(&named("synth_dec_invite")).as_deref(), Some("Invite slot 1 at hour 1 to slot 0 at hour 1"), "a highlighted decision on a country keeps its owner and its target");
    let rally = named("synth_dec_rally");
    assert_eq!(partial(&rally).as_deref(), Some("Rally \u{2039}name\u{203a} for \u{2039}name\u{203a}"), "an untargeted decision whose title takes a highlighted state the recording does not hold keeps that part a pill");
}

fn omens(hour: u32) -> Vec<FeedEventRow> {
    let h = i32::try_from(hour).unwrap();
    let verdict = |verdict: replay_data::event_feed_rows::WindowVerdict| Recorded::Value(Some(u32::from(verdict.code())));
    match hour {
        1 => vec![
            FeedEventRow { window: verdict(replay_data::event_feed_rows::WindowVerdict::AiControlled), instance: Some(90), ..edge(1, h, feed_logs::SCRIPT_EVENT, MNN, MNN, "synth_event_omen") },
            FeedEventRow { window: verdict(replay_data::event_feed_rows::WindowVerdict::Requested), instance: Some(91), ..edge(2, h, feed_logs::SCRIPT_EVENT, KRR, KRR, "synth_event_omen") },
            FeedEventRow { window: Recorded::NotRecorded, instance: Some(92), ..edge(3, h, feed_logs::SCRIPT_EVENT, KRR, KRR, "synth_event_omen") },
            FeedEventRow { window: verdict(replay_data::event_feed_rows::WindowVerdict::ExistingInstance), instance: Some(93), ..edge(4, h, feed_logs::SCRIPT_EVENT, KRR, KRR, "synth_event_omen") },
        ],
        2 => vec![
            FeedEventRow { window: verdict(replay_data::event_feed_rows::WindowVerdict::AiControlled), instance: Some(90), ..edge(5, h, feed_logs::SCRIPT_EVENT, MNN, MNN, "synth_event_omen") },
            FeedEventRow {
                generation: FeedEventRow::DERIVED,
                sequence: 7,
                kind: FeedEventRow::WINDOW_PRESENTED,
                instance: Some(91),
                presentation: Recorded::Value(Some(replay_data::event_feed_rows::EventPresentation {
                    instance: 91,
                    token: Recorded::Value(b"synth_event_omen".to_vec()),
                    description: Recorded::Value(b"The omen is read aloud in the Korran court.".to_vec()),
                    ..Default::default()
                })),
                ..edge(7, h, FeedEventRow::WINDOW_PRESENTED, KRR, 0, "synth_event_omen")
            },
        ],
        _ => Vec::new(),
    }
}

#[test]
fn a_description_the_game_picks_by_triggers_is_the_shown_window_or_was_never_written() {
    let rec = recording(1, |s, ord| {
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR), holder("MNN", 1, 1, MNN)]);
        snapshot(s, TableId::EventFeedHistory, &history(ord));
        snapshot(s, TableId::FeedEvents, &omens(ord));
    });
    let campaign = Campaign {
        recording: rec,
        stretches: vec![(0, 0, 3)],
        span: Span::new(0, 3).unwrap(),
        facts: Facts { identities: Arc::new(identities()), names: Arc::new(Names::with_source(Arc::new(Localised))), definitions: Arc::new(Definitions::with_source(Arc::new(Content))), ..Facts::default() },
        witnessed: BTreeMap::new(),
    };
    let mut choices = dataset_fixtures::log(&campaign, Registration::Stream(&CHOICES_DATASET), &CHOICES.instance(CHOICES.defaults()));
    let page = choices.page(3, all());
    let described = |id: u64| page.rows.iter().find(|row| row.occurrence.id == id).expect("each firing is an occurrence").occurrence.cells[choice::DESCRIPTION].clone();
    let ai = described(0);
    assert!(matches!(&ai, Cell::Text(TextValue::NotApplicable(why)) if why.as_str() == feed_logs::NOT_WRITTEN), "a country the game runs never had this text written: {ai:?}");
    assert_eq!(words(&described(1)).as_deref(), Some("The omen is read aloud in the Korran court."), "the player's window shows the text the game picked");
    assert!(matches!(described(2), Cell::Text(TextValue::NotRecorded(_))), "without the firing's window decision the text stays not recorded");
    assert!(!matches!(described(3), Cell::Text(TextValue::NotApplicable(_))), "a firing whose window the player already has is not a text the game never wrote");
    let model = table(&CHOICES_VIEW, choices_table, &page, labels(&campaign, 3), None);
    assert!(model.column("description").is_none(), "the event's text is read in its event window, not drawn as a column or a hover paragraph");
    let child = |key: &str| widget_models::table::exact_text(&model, model.rows().position(&RowKey::from(key)).expect(key), model.column("event").unwrap());
    assert_eq!(child("1-1/0"), "Country event fired", "a firing the game made a new pending event for reads as fired");
    assert_eq!(child("1-3/0"), feed_logs::FIRED_AGAIN, "a firing whose window gate found the pending event the country already held reads as fired again");
    assert_eq!((page.total, child("1-0/0"), child("1-0/1")), (4, "Country event fired".to_owned(), feed_logs::FIRED_AGAIN.to_owned()), "a second firing on the event its country still holds joins that occurrence and reads as fired again, whatever its window verdict");
}

#[test]
fn a_stored_form_from_before_scopes_were_kept_reads_as_it_did() {
    let campaign = envoy_campaign();
    let facts = &campaign.facts;
    let event = NameKey::Recorded(Arc::from("synth_event_envoy"));
    let option = NameKey::List(vec![event.clone(), NameKey::Id(0)]);
    let old_choice = NameKey::List(vec![NameKey::Code(5), event.clone(), NameKey::Code(0), option.clone()]);
    let Some(Named::Cells(cells)) = feed_logs::choices_named(facts, "", Some(&old_choice), 0) else { panic!("an old choice key reads") };
    assert_eq!(partial(&cells[0]).as_deref(), Some("\u{2039}name\u{203a} Sends an Envoy"), "title");
    assert_eq!(partial(&cells[1]).as_deref(), Some("Welcome the \u{2039}adjective\u{203a} envoy"), "option");
    assert_eq!(partial(&cells[2]).as_deref(), Some("The \u{2039}adjective\u{203a} court receives them."), "description");
    let Some(child) = feed_logs::child_named(facts, &option) else { panic!("an old option key reads") };
    assert_eq!(partial(&child[0]).as_deref(), Some("Welcome the \u{2039}adjective\u{203a} envoy"));

    let old_decision = NameKey::List(vec![NameKey::List(vec![NameKey::Code(3), NameKey::Spelling(Arc::from("synth_dec_demand")), NameKey::Recorded(Arc::from("KRR")), NameKey::Code(0), NameKey::Recorded(Arc::from("")), NameKey::Recorded(Arc::from("zz_solar"))]), NameKey::Code(0)]);
    let Some(Named::Cells(cells)) = feed_logs::decisions_named(facts, "", Some(&old_decision), 0) else { panic!("an old decision key reads") };
    assert_eq!(partial(&cells[0]).as_deref(), Some("Demand Tribute from \u{2039}name\u{203a}"));
    assert_eq!(partial(&cells[1]).as_deref(), Some("\u{2039}adjective\u{203a} Works"));

    let old_feed = NameKey::List(vec![NameKey::Hour(1), NameKey::List(vec![NameKey::Code(2), event])]);
    let Some(Named::Cells(cells)) = native_politics::feed::named(facts, "", Some(&old_feed), 0) else { panic!("an old feed key reads") };
    assert_eq!(partial(&cells[1]).as_deref(), Some("\u{2039}name\u{203a} Sends an Envoy"));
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
    let mut baked = dataset_fixtures::log(&camp, Registration::Stream(&DECISIONS_DATASET), &DECISIONS.instance(DECISIONS.defaults()));
    let page = baked.page(1, all());
    let bridge = &page.rows[0].occurrence;
    assert_eq!(words(&bridge.cells[decision::NAME]).as_deref(), Some("Plain Bridge"));
    assert!(why(&bridge.cells[decision::NAME]).is_some_and(|w| w.contains("Country appearance")), "missing appearance marks decision name partial: {:?}", bridge.cells[decision::NAME]);
    assert_eq!(why(&bridge.cells[decision::PP_COST]).as_deref(), Some(game_model::decisions::PP_COST_NOT_RECORDED), "partial read withholds PP cost");
    assert_eq!(why(&bridge.cells[decision::CP_COST]).as_deref(), Some(game_model::decisions::CP_COST_NOT_RECORDED), "partial read withholds CP cost");
}

fn labels(campaign: &Campaign, hour: i32) -> State {
    let countries = dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults());
    dataset_fixtures::states(campaign, Registration::Chain(&dataset::countries::DATASET), &countries)[&hour].clone()
}

fn table(view: &'static views::View, project: fn(&views::Options, &Page, &Beside<'_>, i32) -> Result<widget_data::model::Valid<widget_models::table::TableModel>, views::Blocked>, page: &Page, labels: State, country: Option<&str>) -> widget_models::table::TableModel {
    let sides = [Side::Read(Arc::new(labels))];
    let beside = Beside::new(view.beside(), &sides);
    let options = view.options(country.map(|c| ("country".to_owned(), OptionValue::Country(Some(c.into()))))).unwrap();
    (*project(&options, page, &beside, page.hour).unwrap()).clone()
}

fn shown(view: &'static views::View, page: &Page, labels: State, hour: i32) -> widget_models::table::TableModel {
    let sides = [Side::Read(Arc::new(labels))];
    let beside = Beside::new(view.beside(), &sides);
    let options = view.options(Vec::new()).unwrap();
    let model = match view.program {
        views::Program::Log(program) => (program.project)(&options, page, &beside, hour),
        views::Program::Stamped(views::Stamped::Log(program)) => views::log::stamped(program.project, &options, page, &beside, hour),
        _ => panic!("{} is a log view", view.kind),
    };
    (*model.unwrap()).clone()
}

#[test]
fn decisions_and_event_choices_views_list_occurrences_with_countries_children_gaps_and_counts() {
    assert_eq!(DECISIONS_VIEW.hosted(), Ok(()));
    assert_eq!(CHOICES_VIEW.hosted(), Ok(()));
    let campaign = campaign();
    let mut decisions = dataset_fixtures::log(&campaign, Registration::Stream(&DECISIONS_DATASET), &DECISIONS.instance(DECISIONS.defaults()));
    let page = decisions.page(3, all());
    let model = table(&DECISIONS_VIEW, decisions_table, &page, labels(&campaign, 3), None);
    let bridge = model.rows().position(&RowKey::from("1-0")).expect("the decision's row, keyed by its birth hour and id");
    assert!(model.rows().position(&RowKey::from("1-0/0")).is_some(), "its events are child rows");
    assert_eq!(widget_models::table::exact_text(&model, bridge, model.column("decision").unwrap()), "Solar Cosmetic Bridge");
    assert!(["date", "decision", "status"].iter().all(|c| !model.look(model.column(c).unwrap()).hideable), "a compact log keeps each decision's name and status beside its date");
    assert!(model.column("kind").is_none(), "no Kind column whose card would name the decision as its kind: the picture sits beside the name");
    let countries = widget_models::table::exact_text(&model, bridge, model.column("countries").unwrap());
    assert!(countries.contains("Korr Republic"), "the deciding country named through world.countries: {countries}");
    let left = widget_models::table::exact_text(&model, bridge, model.column("left").unwrap());
    assert!(left.contains("30"), "days left on the timer at the hour: {left}");
    let cost = widget_models::table::exact_text(&model, bridge, model.column("cost").unwrap());
    assert!(cost.starts_with("50") && cost.contains(" PP, 25") && cost.ends_with(" CP"), "both recorded costs in one Cost cell: {cost}");
    assert!(model.column("pp-cost").is_none() && model.column("cp-cost").is_none());
    assert_eq!(widget_models::table::exact_text(&model, bridge, model.column("place").unwrap()), "Riverlands");
    let info = |model: &widget_models::table::TableModel, row: usize| match model.rows().cell(row, 0) {
        widget_models::table::TableCell::Info(info) => (**info).clone(),
        other => panic!("no row info: {other:?}"),
    };
    let tip = |model: &widget_models::table::TableModel, row: usize, label: &str| {
        info(model, row).tips.iter().find(|tip| &*tip.label == label).map(|tip| match &tip.figure {
            widget_models::table::TipFigure::Text(TextValue::Known(t)) => t.as_str().to_owned(),
            other => panic!("{label} is known text: {other:?}"),
        })
    };
    assert_eq!(tip(&model, bridge, "Lifecycle").as_deref(), Some("30-day timer \u{b7} 30 days left"), "a running decision's lifecycle line");
    assert_eq!(tip(&model, bridge, "Content Identity"), None, "a card names no developer identity");
    assert_eq!(tip(&model, bridge, "Failure Observed"), None);
    assert!(model.column("view").is_none() && model.rows().info(bridge).detail.is_none(), "a decision row opens no popup: the row and its hover already show the decision");
    assert!(model.rows().info(model.rows().position(&RowKey::from("1-0/0")).unwrap()).detail.is_none(), "an event of a decision opens nothing");
    let mission = model.rows().position(&RowKey::from("1-1")).expect("the failed mission's row");
    assert_eq!(widget_models::table::exact_text(&model, mission, model.column("status").unwrap()), "Failed");
    assert_eq!(widget_models::table::exact_text(&model, mission, model.column("cost").unwrap()), "15 PP", "a decision nothing was charged for shows the price its definition sets");
    assert!(matches!(model.rows().cell(mission, model.column("cost").unwrap()), widget_models::table::TableCell::Text(TextValue::Known(_), _)), "and the price is a plain known figure, never a partial one");
    assert_eq!(tip(&model, mission, "Lifecycle").as_deref(), Some("Failed \u{b7} Timed out the same day"), "a timed-out mission's lifecycle line");
    assert_eq!(tip(&model, mission, "Failure Observed"), Some(widget_data::date::format_date_time(2)), "the hour the failure was recorded");
    let aborted = model.rows().position(&RowKey::from("2-3")).expect("the aborted mission's row");
    assert_eq!(widget_models::table::exact_text(&model, aborted, model.column("status").unwrap()), "Aborted");

    let page = decisions.page(4, all());
    let model = table(&DECISIONS_VIEW, decisions_table, &page, labels(&campaign, 3), None);
    assert!(model.spec().gaps.is_empty(), "an unread hour is not a gap in the recording, so the log places none");
    assert!(model.spec().end_note.as_deref().is_some_and(|n| n == "4 Decisions"));
    assert_eq!(views::log::country(&DECISIONS, "country", &DECISIONS_VIEW.options([("country".to_owned(), OptionValue::Country(Some("MNN#1".into())))]).unwrap(), "country"), Some(Filter::one(decision::COUNTRY as u8, 1)));

    let mut choices = dataset_fixtures::log(&campaign, Registration::Stream(&CHOICES_DATASET), &CHOICES.instance(CHOICES.defaults()));
    let page = choices.page(3, all());
    let model = table(&CHOICES_VIEW, choices_table, &page, labels(&campaign, 3), None);
    let flood = model.rows().position(&RowKey::from("1-0")).expect("the event's row");
    assert_eq!(widget_models::table::exact_text(&model, flood, model.column("event").unwrap()), "Spring Floods");
    assert!(["date", "event", "choice"].iter().all(|c| !model.look(model.column(c).unwrap()).hideable), "a compact log keeps each event's name and its choice beside its date");
    assert_eq!(widget_models::table::exact_text(&model, flood, model.column("choice").unwrap()), "B \u{b7} Build levees", "the chosen option's letter with its text");
    assert!(model.column("description").is_none(), "the event's text is in its event window, below");
    let choice_countries = widget_models::table::exact_text(&model, flood, model.column("country").unwrap());
    assert!(choice_countries.contains("Menn Directorate") && choice_countries.contains("Korr Republic"), "both receiver and sender flags shown: {choice_countries}");
    let detail = model.rows().info(flood).detail.clone().expect("an event row opens the game's own event window");
    let opened = native_politics::feed_view::EventShown::of(&detail.subject).expect("the subject is one the event window reads");
    assert_eq!(
        (&*detail.detail, opened.news, opened.offered, opened.title.as_deref(), opened.description.as_deref(), opened.options.clone(), opened.seen.is_empty()),
        (native_politics::feed_view::DETAIL, false, false, Ok("Spring Floods"), Ok("Waters rise across the basin."), vec![(Ok("Build levees".to_owned()), true)], true),
        "the row opens the game's event window, as the Event Feed does, with the chosen option and no claim about the options offered"
    );
    assert_eq!(tip(&model, flood, "Content Identity"), None, "a card names no developer identity");
    assert_eq!(info(&model, flood).hour, Some(1), "the event's card is dated when it fired, the row's own date, never when it was resolved");
    let timing = info(&model, flood).tips.iter().find(|tip| &*tip.label == native_politics::feed_log_views::CHOSEN_AFTER).map(|tip| tip.figure.clone());
    assert!(
        matches!(&timing, Some(widget_models::table::TipFigure::Text(TextValue::Known(t))) if t.as_str() == "The day it fired"),
        "a chosen event's hover gives how long after it fired it was chosen, never the dates its row and Resolved column give: {timing:?}"
    );
    let comet = |model: &widget_models::table::TableModel| (0..model.len()).find(|&row| widget_models::table::exact_text(model, row, model.column("event").unwrap()) == "Comet Sighted").expect("the news event's row");
    let waiting = choices.page(5, all());
    let waited = shown(&CHOICES_VIEW, &waiting, labels(&campaign, 3), 5);
    let row = comet(&waited);
    assert_eq!(widget_models::table::exact_text(&waited, row, waited.column("choice").unwrap()), feed_logs::AWAITING, "the game holds it for a choice");
    assert_eq!(tip(&waited, row, native_politics::feed_log_views::SINCE_FIRED).as_deref(), Some("Under a day"), "aged to the hour shown");
    assert_eq!(tip(&waited, row, native_politics::feed_log_views::EXPIRES), Some(format!("{} \u{b7} today", widget_data::date::format_day(6))), "and when the game lets it expire");
    let news = native_politics::feed_view::EventShown::of(&waited.rows().info(row).detail.clone().expect("a news event opens the event window").subject).unwrap();
    assert_eq!((news.news, news.options.is_empty(), news.seen.as_slice()), (true, true, ["Korr Republic".to_owned()].as_slice()), "a news event awaiting a choice opens the news window, seen by its receiver, with no option chosen");
    let page = choices.page(13, all());
    let ended = shown(&CHOICES_VIEW, &page, labels(&campaign, 3), 13);
    let row = comet(&ended);
    assert_eq!(widget_models::table::exact_text(&ended, row, ended.column("choice").unwrap()), feed_logs::EXPIRED);
    assert!(tip(&ended, row, native_politics::feed_log_views::EXPIRED_AFTER).is_some_and(|timing| timing.ends_with("after it fired") || timing == "The day it fired"), "an expired event's hover gives how long it waited, not the dates its row gives");
    assert_eq!(tip(&ended, row, native_politics::feed_log_views::SINCE_FIRED), None, "it is no longer aged");
    let fired = match ended.rows().cell(row, ended.column("date").unwrap()) {
        widget_models::table::TableCell::Hour(at) => at.measured().and_then(|at| i32::try_from(at.trunc()).ok()),
        other => panic!("the date is an hour: {other:?}"),
    };
    let resolved = match ended.rows().cell(row, ended.column("resolved").unwrap()) {
        widget_models::table::TableCell::Hour(at) => at.measured().and_then(|at| i32::try_from(at.trunc()).ok()),
        other => panic!("the resolution is an hour: {other:?}"),
    };
    assert!(fired != resolved && info(&ended, row).hour == fired, "an event resolved on a later day keeps its card dated when it fired: fired {fired:?}, resolved {resolved:?}, card {:?}", info(&ended, row).hour);
    assert!(matches!(model.rows().cell(flood, model.column("kind").unwrap()), widget_models::table::TableCell::Who(_)), "the event's picture sits in its Kind cell");
    assert!(matches!(model.rows().cell(flood, model.column("event").unwrap()), widget_models::table::TableCell::Who(who) if who.art.is_none()), "and not beside its title");

    let page = decisions.page(3, all());
    let sides = [Side::Read(Arc::new(labels(&campaign, 3)))];
    let beside = Beside::new(DECISIONS_VIEW.beside(), &sides);
    let plain = DECISIONS_VIEW.options([("art".to_owned(), OptionValue::Toggle(false))]).unwrap();
    let bare = decisions_table(&plain, &page, &beside, page.hour).unwrap();
    let named = bare.column("decision").unwrap();
    assert!((0..bare.len()).all(|row| matches!(bare.rows().cell(row, named), widget_models::table::TableCell::Who(who) if who.art.is_none())), "Game artwork switched off leaves the names bare");
    let model = table(&DECISIONS_VIEW, decisions_table, &page, labels(&campaign, 3), None);
    let left = model.column("left").unwrap();
    assert_eq!(model.look(left).kind, widget_models::table::Kind::Track, "a running timer is drawn as a track");
    match model.rows().cell(bridge, left) {
        widget_models::table::TableCell::Figure(f) => assert!(f.bar.as_ref().and_then(Value::measured).is_some_and(|b| b > Fixed::ZERO && b <= Fixed::from(1i64)), "the track fills by the time already run: {:?}", f.bar),
        other => panic!("days left is a figure: {other:?}"),
    }
}

#[test]
fn politics_decisions_holds_the_bakes_property_and_its_pin() {
    let campaign = campaign();
    let instance = DECISIONS.instance(DECISIONS.defaults());
    dataset_fixtures::shapes::property(&campaign, Registration::Stream(&DECISIONS_DATASET), &instance, 16).unwrap();
}

#[test]
fn politics_event_choices_holds_the_bakes_property_and_its_pin() {
    let campaign = campaign();
    let instance = CHOICES.instance(CHOICES.defaults());
    dataset_fixtures::shapes::property(&campaign, Registration::Stream(&CHOICES_DATASET), &instance, 16).unwrap();
}

use replay_journal::synthetic::stores;

type LogHour = (i32, Vec<u8>, Vec<(u128, Vec<u8>)>);

fn log_taken_up_after(dataset: &'static StreamDataset, hours: u32, write: fn(&mut Synthetic, u32), stop: Option<usize>) -> Vec<LogHour> {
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
        log.hour(&if resumed { at.resuming() } else { at });
        held_inputs.statuses(store, &mut before);
        let mut bytes = Vec::new();
        log.take(&mut bytes);
        let mut records = Vec::new();
        assert!(log.export(&mut |key, bytes| records.push((key, bytes.to_vec()))), "{} hands over its state", dataset.descriptor.name);
        recorded += 1;
        if stop == Some(recorded) {
            log = (dataset.open)(&instance, &facts);
            log.import(&records).unwrap_or_else(|why| panic!("hour {hour}: {why}"));
            held = Some((held_inputs.listings(), before.clone()));
            inputs = None;
        }
        took.push((hour, bytes, records));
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
    if ord >= 6 {
        events.drain(..2);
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
