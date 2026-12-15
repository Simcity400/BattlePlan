use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::definitions::{self, DefinitionSource, Definitions};
use dataset::log::Filter;
use dataset::log_read::{Ask, Page};
use dataset::tenures::Tenures;
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Facts, Identities, Identity, Names, Registration, State};
use native_politics::feed::{self, DATASET, FEED_LOG, column};
use native_politics::feed_view::{CARDS, DEFAULT, DETAIL, EventShown, KINDS, feed_cards, feed_table};
use widget_models::table::{Feed, feed as key};
use replay_data::event_feed_rows::{
    EventFeedCountry, EventFeedCounts, EventFeedCoverage, EventFeedEvent, EventFeedHistoryRow, EventFeedRoute, EventFeedScript, EventFeedScriptChange, EventFeedSource, EventPresentation,
    OfferedOption, WindowKind,
    decisions::{DecisionChange, Operation, TARGETED_TIMED, TIMED},
};
use replay_data::rows::{
    CapitulationRow, CountryAppearanceRow, CountryLinkRow, CountryRow, FactionMemberRow, FactionRow, FeedEventRow, LexicalTokenRow, NuclearBuildingDamage, NuclearEquipmentLoss,
    NuclearStrikePart, NuclearStrikeRefusal, NuclearStrikeRow, NuclearUnitDamage, NuclearWarSupport, NuclearWingLoss, PoliticalPartyRow, ProjectHistoryRow, ProjectRow, ProjectState, Recorded,
    SliceReadRow, SubjectRow, TableId, TagHolderRow, TagNameRow, WarRelationRow,
};
use timeline::Span;
use views::{Beside, OptionValue, Side};
use widget_data::model::{Cell, Paint, RowKey};
use widget_data::{Fixed, Text, TextValue, Value};

const ZAR: u32 = 100;
const QEL: u32 = 101;
const VOS: u32 = 102;
const NONE: u32 = TagHolderRow::NONE;
const PROJ_DEF: u32 = 777;

fn identities() -> Identities {
    let mut ids = Identities::default();
    ids.known(0, 100);
    for (tag, name, index) in [("ZAR", "Zarovian Union", 0), ("QEL", "Qeland March", 1), ("VOS", "Vossic League", 2), ("KRN", "Kornic Freeholds", 3)] {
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
        Ok((token == "synth_dec_dam").then(|| definitions::Decision { category: "synth_cat_civic".to_owned(), state_in_title: false, cost: None }))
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

    fn province_strategic_region(&self, _: u32) -> Result<Option<u32>, String> {
        Ok(None)
    }

    fn province_state(&self, province: u32) -> Result<Option<u32>, String> {
        Ok((province == 321).then_some(7))
    }

    fn sprite(&self, name: &str) -> Result<Option<definitions::Sprite>, String> {
        Ok((name == "GFX_synth_win_pic").then(|| definitions::Sprite { texture: Some("gfx/zz/win.dds".to_owned()), frames: 1 }))
    }

    fn decision_name_key(&self, token: &str, _tag: &str, cosmetic: &str, ruling_group: &str) -> Result<Option<String>, String> {
        match token {
            "synth_dec_dam" => {
                if cosmetic == "VOS_COS" && ruling_group == "zz_tidal" {
                    Ok(Some("VOS_COS_synth_dec_dam_zz_tidal".to_owned()))
                } else {
                    Ok(Some("synth_dec_dam".to_owned()))
                }
            }
            _ => Ok(None),
        }
    }

    fn event(&self, token: &str) -> Result<Option<definitions::Event>, String> {
        match token {
            "synth_news_tide" => Ok(Some(definitions::Event {
                title_key: Ok(Some("synth_news_tide.t".to_owned())),
                description_key: Ok(Some("synth_news_tide.d".to_owned())),
                picture: Ok(Some("GFX_synth_news_tide".to_owned())),
                option_keys: vec![Ok(Some("synth_news_tide.a".to_owned())), Ok(Some("synth_news_tide.b".to_owned()))],
                hidden: false,
            })),
            "synth_hidden_tick" => Ok(Some(definitions::Event { title_key: Ok(None), description_key: Ok(None), picture: Ok(None), option_keys: vec![Ok(None)], hidden: true })),
            "synth_omen" => Ok(Some(definitions::Event {
                title_key: Ok(Some("synth_omen.t".to_owned())),
                description_key: Err("events/synth.txt:1 event synth_omen has different description candidates; exact selection needs historical triggers and an unrecorded high-resolution seed".to_owned()),
                picture: Ok(None),
                option_keys: vec![Ok(Some("synth_omen.a".to_owned()))],
                hidden: false,
            })),
            "synth_quiet" => Ok(Some(definitions::Event { title_key: Ok(Some("synth_quiet.t".to_owned())), description_key: Ok(None), picture: Ok(None), option_keys: vec![Ok(None)], hidden: false })),
            "synth_ace_up" => Ok(Some(definitions::Event { title_key: Ok(Some("synth_ace_up.t".to_owned())), description_key: Ok(None), picture: Ok(None), option_keys: vec![Ok(Some("synth_ace_up.a".to_owned()))], hidden: false })),
            "synth_tally" => Ok(Some(definitions::Event {
                title_key: Ok(Some("synth_tally.t".to_owned())),
                description_key: Ok(Some("synth_tally.d".to_owned())),
                picture: Ok(None),
                option_keys: vec![Ok(None)],
                hidden: false,
            })),
            _ => Ok(None),
        }
    }

    fn ace_event(&self, token: &str) -> Result<bool, String> {
        Ok(token == "synth_ace_up")
    }

    fn decision_icon(&self, token: &str) -> Result<Option<String>, String> {
        Ok((token == "synth_dec_dam").then(|| "GFX_decision_synth_dec_dam".to_owned()))
    }

    fn digest(&self, _: &mut definitions::Hasher) {}
}

fn names() -> Names {
    let mut names = Names::default();
    names.insert("nuclear_bomb", "Sun Lance");
    names.insert("synth_cat_civic", "Civic Works");
    names.insert("synth_state_glass", "Glass Coast");
    names.insert("VOS_VICTORY_POINTS_321", "Vossic Harbor");
    names.insert("ZAR_synth_proj_prism", "Zarovian Prism");
    names.insert("VOS_COS_synth_dec_dam_zz_tidal", "Vossic Tidal Dam");
    names.insert("synth_dec_dam", "Plain Dam");
    names.insert("synth_news_tide.t", "The Great Tide");
    names.insert("synth_news_tide.d", "The sea rises along Glass Coast.");
    names.insert("synth_news_tide.a", "Brace the dikes");
    names.insert("synth_news_tide.b", "Evacuate the shore");
    names.insert("synth_omen.t", "The Omen");
    names.insert("synth_quiet.t", "A Quiet Day");
    names.insert("synth_ace_up.t", "Ace Promoted");
    names.insert("synth_ace_up.a", "Fly on");
    names.insert("synth_tally.t", "The Tally");
    names.insert("synth_tally.d", "[?synth_count] ships were lost.");
    names
}

fn base_countries() -> Vec<CountryRow> {
    vec![
        CountryRow { id: ZAR, canonical_slot: 0, tag: b"ZAR".to_vec(), ..CountryRow::default() },
        CountryRow { id: QEL, canonical_slot: 1, tag: b"QEL".to_vec(), ..CountryRow::default() },
        CountryRow { id: VOS, canonical_slot: 2, tag: b"VOS".to_vec(), ..CountryRow::default() },
    ]
}

fn base_links() -> Vec<CountryLinkRow> {
    vec![
        CountryLinkRow { id: ZAR, canonical_slot: 0 },
        CountryLinkRow { id: QEL, canonical_slot: 1 },
        CountryLinkRow { id: VOS, canonical_slot: 2 },
    ]
}

macro_rules! empty_derived {
    ($s:expr) => {
        snapshot::<CountryRow>($s, TableId::Countries, &base_countries());
        snapshot::<CountryLinkRow>($s, TableId::CountryLinks, &base_links());
        snapshot::<WarRelationRow>($s, TableId::WarRelations, &[]);
        snapshot::<CapitulationRow>($s, TableId::Capitulation, &[]);
        snapshot::<FactionRow>($s, TableId::Factions, &[]);
        snapshot::<FactionMemberRow>($s, TableId::FactionMembers, &[]);
        snapshot::<SubjectRow>($s, TableId::Subjects, &[]);
        snapshot::<SliceReadRow>($s, TableId::SliceReads, &[]);
        snapshot::<ProjectRow>($s, TableId::Projects, &[]);
        snapshot::<ProjectHistoryRow>($s, TableId::ProjectHistory, &[]);
    };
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
            FeedEventRow {
                actor_id: Recorded::Value(VOS),
                days: Some(20),
                political_power: Recorded::Value(Some(-5_000_000)),
                command_power: Recorded::Value(Some(-1_000_000)),
                ..token(native(2, h, feed::code::DECISION_SELECTED, 2, NONE), "synth_dec_dam")
            },
            token(native(3, h, 19, 2, NONE), "synth_dec_dam"),
        ],
        2 => vec![FeedEventRow { route: Recorded::Value(25), ally_slot: Recorded::Value(Some(0)), reason: Recorded::Value(Some(2)), flags: Recorded::Value(1), ..native(4, h, feed::code::WAR_JOINED, 2, 1) }],
        3 => vec![
            token(native(5, h, feed::code::NEWS_EVENT, NONE, 0), "synth_news_tide"),
            FeedEventRow { option: Some(1), ..token(native(6, h, feed::code::EVENT_OPTION, 1, 0), "synth_news_tide") },
            token(native(12, h, feed::code::SCRIPT_EVENT, NONE, 2), "synth_hidden_tick"),
            FeedEventRow { option: Some(0), ..token(native(13, h, feed::code::EVENT_OPTION, 2, 2), "synth_hidden_tick") },
        ],
        5 => vec![
            derived(7, h, FeedEventRow::GUARANTEE_GRANTED, 1, 2, 2),
            FeedEventRow { coverage: Some(1), failure: b"synthetic overflow".to_vec(), ..native(8, h, FeedEventRow::READ_INCOMPLETE, NONE, NONE) },
        ],
        6 => vec![FeedEventRow { state: Recorded::Value(Some(7)), ..native(9, h, feed::code::STATE_TRANSFERRED, 0, 2) }],
        11 => vec![derived(11, h, FeedEventRow::CEASED_TO_EXIST, 2, NONE, 10)],
        12 => vec![
            FeedEventRow { instance: Some(30), ..token(native(14, h, feed::code::SCRIPT_EVENT, NONE, 0), "synth_ace_up") },
            token(native(15, h, feed::code::SCRIPT_EVENT, NONE, 1), "synth_quiet"),
        ],
        13 => vec![FeedEventRow { instance: Some(30), option: Some(0), ..token(native(16, h, feed::code::EVENT_OPTION, 0, 0), "synth_ace_up") }],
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
            buildings: vec![
                NuclearBuildingDamage { amount_raw: 20_000_000, ..NuclearBuildingDamage::default() },
                NuclearBuildingDamage { amount_raw: 5_000_000, ..NuclearBuildingDamage::default() },
            ],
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
            refusals: vec![
                NuclearStrikeRefusal { part: NuclearStrikePart::Equipment, reason: b"synthetic refusal".to_vec(), count: 2 },
                NuclearStrikeRefusal { part: NuclearStrikePart::Buildings, reason: b"building hook unread".to_vec(), count: 1 },
            ],
            ..NuclearStrikeRow::default()
        },
    ]
}

fn campaign() -> Campaign {
    let rec = recording(1, |s, ord| {
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"ZAR".to_vec() }, TagNameRow { number: 1, tag: b"QEL".to_vec() }, TagNameRow { number: 2, tag: b"VOS".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("ZAR", 0, 0, ZAR), holder("QEL", 1, 1, QEL), holder("VOS", 2, 2, VOS)]);
        snapshot(
            s,
            TableId::LexicalTokens,
            &[
                LexicalTokenRow { token: engine_reference_values::fixed_tokens::FixedToken::NuclearBomb.id(), literal: b"nuclear_bomb".to_vec() },
                LexicalTokenRow { token: engine_reference_values::fixed_tokens::FixedToken::Unselected.id(), literal: b"undefined".to_vec() },
            ],
        );
        snapshot(s, TableId::NuclearStrikes, &strikes(ord));
        empty_derived!(s);
        snapshot(
            s,
            TableId::CountryAppearance,
            &[CountryAppearanceRow { country: VOS, cosmetic_tag: b"VOS_COS".to_vec(), ..CountryAppearanceRow::default() }],
        );
        snapshot(
            s,
            TableId::PoliticalParties,
            &[PoliticalPartyRow { country: VOS, id: 0, is_ruling: 1, token: b"zz_tidal".to_vec(), ..PoliticalPartyRow::default() }],
        );
        snapshot::<EventFeedHistoryRow>(s, TableId::EventFeedHistory, &[]);
        if ord != 4 {
            snapshot(s, TableId::FeedEvents, &feed(ord));
        }
    });
    let stretches = vec![(0, 0, 7), (0, 10, 13)];
    let tenures = Tenures::read(&rec, &stretches);
    Campaign {
        recording: rec,
        stretches,
        span: Span::new(0, 13).unwrap(),
        facts: Facts {
            identities: Arc::new(identities()),
            names: Arc::new(names()),
            definitions: Arc::new(Definitions::with_source(Arc::new(Content))),
            tenures: Arc::new(tenures),
            ..Facts::default()
        },
        witnessed: BTreeMap::new(),
    }
}

fn all() -> Ask {
    Ask { offset: 0, limit: 40, filter: None, sift: Default::default() }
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

fn rows_of<'p>(page: &'p Page, kind: &str) -> Vec<&'p dataset::log::Occurrence> {
    page.rows.iter().map(|row| &row.occurrence).filter(|o| words(&o.cells[column::KIND]).as_deref() == Some(kind)).collect()
}

fn detail<'o>(occurrence: &'o dataset::log::Occurrence, what: &str) -> &'o [Cell] {
    &occurrence.children.iter().find(|child| words(&child.cells[column::KIND]).as_deref() == Some(what)).unwrap_or_else(|| panic!("no {what} detail")).cells
}

#[test]
fn politics_feed_logs_each_native_and_scripted_event_once_with_its_details() {
    let campaign = campaign();
    let mut baked = dataset_fixtures::log(&campaign, Registration::Stream(&DATASET), &FEED_LOG.instance(FEED_LOG.defaults()));
    let page = baked.page(3, all());
    assert_eq!(page.total, 5, "two events at hour 1 (a decision's removal effect is not listed), one at 2, two at 3 (a hidden event and its option are not listed)");
    assert!(page.rows.iter().all(|row| words(&row.occurrence.cells[column::EVENT]).as_deref() != Some("synth_hidden_tick")), "a hidden event is never listed by its id");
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
    assert_eq!(words(&decision.cells[column::EVENT]).as_deref(), Some("Vossic Tidal Dam"));
    assert_eq!(why(&decision.cells[column::EVENT]), None, "decision name resolved through cosmetic tag and ruling group");
    assert!(matches!(&decision.cells[column::ART], Cell::Art(art) if art.handle.as_ref() == "stand-in/1/GFX_decision_unknown/sprite/1/0/GFX_decision_synth_dec_dam"));
    assert_eq!(why(&decision.cells[column::TARGET]).as_deref(), Some(feed::NO_ROLE), "no target is not applicable, never a guess");
    assert_eq!(words(&detail(decision, "Decision category")[column::EVENT]).as_deref(), Some("Civic Works"), "the category from the recording's definitions");
    assert_eq!(detail(decision, "Timer, days")[column::AMOUNT], Cell::Value(Value::known(Fixed::from(20))));
    assert_eq!(detail(decision, "Political power cost")[column::AMOUNT], Cell::Value(Value::known(Fixed::new(5_000_000, 5).unwrap())));
    assert_eq!(detail(decision, "Command power cost")[column::AMOUNT], Cell::Value(Value::known(Fixed::new(1_000_000, 5).unwrap())));

    let news = row(&page, "News event");
    assert_eq!(news.cells[column::ACTOR], Cell::Int(0), "the receiving country");
    assert_eq!(words(&news.cells[column::EVENT]).as_deref(), Some("The Great Tide"));
    assert_eq!(why(&news.cells[column::EVENT]), None);
    assert!(matches!(&news.cells[column::ART], Cell::Art(art) if art.handle.as_ref() == "sprite/1/0/GFX_synth_news_tide"));
    assert_eq!(words(&detail(news, "Description")[column::EVENT]).as_deref(), Some("The sea rises along Glass Coast."));
    let option = row(&page, "Option chosen");
    assert_eq!(words(&option.cells[column::EVENT]).as_deref(), Some("The Great Tide"));
    assert_eq!(option.cells[column::ACTOR], Cell::Int(0), "the receiving country that chose, not the sender its option names");
    assert_eq!(words(&detail(option, "Chosen option")[column::EVENT]).as_deref(), Some("Evacuate the shore"));

    assert!(!page.bounded);
    assert!(baked.page(4, all()).bounded, "an hour without feed events makes the count a lower bound");
    let guaranteed = baked.page(5, all());
    let guarantee = row(&guaranteed, "Guaranteed");
    assert_eq!(guarantee.cells[column::DATE], Cell::Int(2), "dated at the recorded start when both countries held the same tags then");
    let start = detail(guarantee, "Recorded start");
    assert_eq!(start[column::DATE], Cell::Int(2), "the recorded start is a dated detail");
    assert_eq!(why(&start[column::EVENT]), None, "exact guarantee dating carries no fallback partial reason");
    assert_eq!(words(&guarantee.cells[column::CATEGORY]).as_deref(), Some(feed::DIPLOMACY));
    assert_eq!(guaranteed.total, 6, "an incomplete read is darkness, not an event");
    let read_in_part = guaranteed.gaps.iter().find(|run| run.first <= 5 && 5 <= run.last).map(|run| run.dark.reason().to_string()).expect("the hour read in part is dark");
    assert!(read_in_part.starts_with("The game's events were watched only in part in this hour (the recorder says: synthetic overflow), so some events of this hour may be missing"), "the reason is a sentence for a user: {read_in_part}");
    assert!(!read_in_part.contains("read 5") && !read_in_part.contains("at read"), "the reason shows no internal read number: {read_in_part}");
    let transferred = baked.page(6, all());
    assert_eq!(words(&detail(row(&transferred, "State transferred"), "State")[column::EVENT]).as_deref(), Some("Glass Coast"), "the state named through the recording's definitions");

    let aces = baked.page(13, all());
    assert_eq!(rows_of(&aces, feed::AIR_ACE_EVENT).len(), 1, "a country event an ace hook fires is an air ace event");
    assert_eq!(rows_of(&aces, "Country event").iter().map(|o| why(&o.cells[column::KIND])).collect::<Vec<_>>(), vec![None], "and every other country event stays one, read in full");
    let mut unread = self::campaign();
    unread.facts.definitions = Arc::new(Definitions::unavailable("synthetic: the content was not read"));
    let untold = dataset_fixtures::log(&unread, Registration::Stream(&DATASET), &FEED_LOG.instance(FEED_LOG.defaults())).page(13, all());
    assert!(rows_of(&untold, feed::AIR_ACE_EVENT).is_empty(), "without the ace hooks no event is guessed an air ace event");
    let country = rows_of(&untold, "Country event");
    assert!(!country.is_empty() && country.iter().all(|o| why(&o.cells[column::KIND]).is_some_and(|why| why == format!("{}: synthetic: the content was not read", feed::ACE_UNTOLD))), "each stays a country event, partial, naming why");
}

#[test]
fn politics_feed_lists_nuclear_strikes_with_their_recorded_effects() {
    let campaign = campaign();
    let mut baked = dataset_fixtures::log(&campaign, Registration::Stream(&DATASET), &FEED_LOG.instance(FEED_LOG.defaults()));
    let page = baked.page(6, all());
    let strikes = rows_of(&page, feed::NUCLEAR_STRIKE);
    assert_eq!(strikes.len(), 2);
    let named = strikes.iter().find(|o| words(&o.cells[column::EVENT]).as_deref() == Some("Sun Lance")).expect("the weapon named through its recorded token");
    assert_eq!((named.cells[column::ACTOR].clone(), named.cells[column::TARGET].clone()), (Cell::Int(0), Cell::Int(2)), "launcher and owner by holder slot");
    assert_eq!(detail(named, "Units hit")[column::AMOUNT], Cell::Value(Value::known(Fixed::from(1))));
    assert_eq!(detail(named, "Manpower lost")[column::AMOUNT], Cell::Value(Value::known(Fixed::from(630))), "units and air crews");
    assert_eq!(detail(named, "Equipment lost")[column::AMOUNT], Cell::Value(Value::known(Fixed::from_i64(250_000, 5).unwrap())));
    assert_eq!(detail(named, "War support change, percentage points")[column::AMOUNT], Cell::Value(Value::known(Fixed::from_i64(-7_500, 3).unwrap())));
    assert_eq!(detail(named, "Building levels destroyed")[column::AMOUNT], Cell::Value(Value::known(Fixed::new(25_000_000, 7).unwrap())), "building damage converted through game_model::nuclear_strikes");
    assert_eq!(words(&detail(named, "State")[column::EVENT]).as_deref(), Some("Glass Coast"));
    assert_eq!(words(&detail(named, "Province")[column::EVENT]).as_deref(), Some("Vossic Harbor"));
    assert_eq!(why(&detail(named, "Province")[column::EVENT]), None);

    let unnamed = strikes.iter().find(|o| o.cells[column::ACTOR] == Cell::Int(1)).expect("the second strike");
    assert!(why(&unnamed.cells[column::EVENT]).is_some_and(|why| why.contains("not one the game names")), "an unnamed type is not recorded, naming why");
    assert_eq!(why(&unnamed.cells[column::TARGET]).as_deref(), Some(feed::NO_ROLE), "a province without a state has no owner");
    assert_eq!(words(&detail(unnamed, "Province")[column::EVENT]).as_deref(), Some("Province 400"));
    assert!(why(&detail(unnamed, "Province")[column::EVENT]).is_some_and(|why| why.contains("game content")));
    assert!(why(&detail(unnamed, "Equipment lost")[column::AMOUNT]).is_some_and(|why| why.contains("not recorded in full")), "a refused part is not recorded with its recorded reason");
    assert!(why(&detail(unnamed, "Building levels destroyed")[column::AMOUNT]).is_some_and(|why| why.contains("not recorded")), "refused building damage names its recorded refusal");
    assert!(why(&detail(unnamed, "Manpower lost")[column::AMOUNT]).is_some());
}

#[test]
fn politics_feed_is_found_under_any_country_involved_once_and_keeps_counting_across_a_gap() {
    let campaign = campaign();
    let mut baked = dataset_fixtures::log(&campaign, Registration::Stream(&DATASET), &FEED_LOG.instance(FEED_LOG.defaults()));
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

fn wars_and_projects(unselected: &'static [u8]) -> Campaign {
    let history_table = u32::try_from(TableId::ProjectHistory.index()).unwrap();
    let projects_table = u32::try_from(TableId::Projects.index()).unwrap();
    let rec = recording(1, |s, ord| {
        let h = i32::try_from(ord).unwrap();
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"ZAR".to_vec() }, TagNameRow { number: 1, tag: b"QEL".to_vec() }, TagNameRow { number: 2, tag: b"VOS".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("ZAR", 0, 0, ZAR), holder("QEL", 1, 1, QEL), holder("VOS", 2, 2, VOS)]);
        snapshot(
            s,
            TableId::LexicalTokens,
            &[
                LexicalTokenRow { token: PROJ_DEF, literal: b"synth_proj_prism".to_vec() },
                LexicalTokenRow { token: engine_reference_values::fixed_tokens::FixedToken::Unselected.id(), literal: unselected.to_vec() },
            ],
        );
        snapshot::<NuclearStrikeRow>(s, TableId::NuclearStrikes, &[]);
        snapshot(s, TableId::Countries, &base_countries());
        snapshot(s, TableId::CountryLinks, &base_links());
        let wars = match ord {
            1 => vec![
                WarRelationRow { first_country: ZAR, second_country: QEL, start_hour: 1, end_hour: 0, first_was_instigator: 0, ..WarRelationRow::default() },
                WarRelationRow { first_country: ZAR, second_country: VOS, start_hour: 1, end_hour: 0, first_was_instigator: 1, ..WarRelationRow::default() },
            ],
            2 => vec![WarRelationRow { first_country: ZAR, second_country: QEL, start_hour: 1, end_hour: 0, first_was_instigator: 0, ..WarRelationRow::default() }],
            _ => Vec::new(),
        };
        snapshot(s, TableId::WarRelations, &wars);
        let caps = if ord >= 2 {
            vec![CapitulationRow { country: QEL, capitulated: 1, capitulated_hour: 2, ..CapitulationRow::default() }]
        } else {
            Vec::new()
        };
        snapshot(s, TableId::Capitulation, &caps);
        let factions = if ord <= 3 {
            vec![FactionRow { id: 10, name: b"Solstice Accord".to_vec(), ..FactionRow::default() }]
        } else {
            Vec::new()
        };
        let members = if (2..=3).contains(&ord) {
            vec![FactionMemberRow { country: QEL, faction: 10, ordinal: 0 }]
        } else {
            Vec::new()
        };
        snapshot(s, TableId::Factions, &factions);
        snapshot(s, TableId::FactionMembers, &members);
        let subjects = if ord >= 2 {
            vec![
                SubjectRow { overlord: ZAR, subject: QEL, start_hour: -5, end_hour: 0, cancel: 0, ..SubjectRow::default() },
                SubjectRow { overlord: ZAR, subject: VOS, start_hour: 2, end_hour: 0, cancel: 0, ..SubjectRow::default() },
            ]
        } else {
            vec![SubjectRow { overlord: ZAR, subject: QEL, start_hour: -5, end_hour: 0, cancel: 0, ..SubjectRow::default() }]
        };
        snapshot(s, TableId::Subjects, &subjects);
        let projects = if ord >= 3 {
            vec![ProjectRow {
                owner: ZAR,
                local_id: 1,
                definition_id: PROJ_DEF,
                state: ProjectState { current_offset: game_model::special_projects::PHASE_COMPLETED, not_completed: 0, ..ProjectState::default() },
                ..ProjectRow::default()
            }]
        } else {
            Vec::new()
        };
        let history = if ord >= 3 {
            vec![ProjectHistoryRow {
                owner: ZAR,
                project: 1,
                ordinal: 0,
                prototype_reward_handle: engine_reference_values::fixed_tokens::FixedToken::Unselected.id(),
                option_handle: engine_reference_values::fixed_tokens::FixedToken::Unselected.id(),
                date: 3,
                ..ProjectHistoryRow::default()
            }]
        } else {
            Vec::new()
        };
        let slices = if ord >= 3 {
            vec![
                SliceReadRow { table: projects_table, owner: ZAR, sample_hour: 3 },
                SliceReadRow { table: history_table, owner: ZAR, sample_hour: 3 },
            ]
        } else {
            Vec::new()
        };
        snapshot(s, TableId::Projects, &projects);
        snapshot(s, TableId::ProjectHistory, &history);
        snapshot(s, TableId::SliceReads, &slices);
        let feed_events = match ord {
            2 => vec![FeedEventRow {
                generation: 1,
                sequence: 1,
                hour: 2,
                read_hour: 2,
                kind: feed::code::WAR_ENDED,
                actor_reference: ZAR,
                actor_id: Recorded::Value(ZAR),
                actor_slot: Recorded::Value(0),
                target_reference: VOS,
                target_id: Recorded::Value(VOS),
                target_slot: Recorded::Value(2),
                route: Recorded::Value(EventFeedRoute::PeaceEnd as u8),
                ..FeedEventRow::default()
            }],
            5 => vec![FeedEventRow {
                generation: 1,
                sequence: 2,
                hour: 3,
                read_hour: h,
                kind: feed::code::WAR_ENDED,
                actor_reference: ZAR,
                actor_id: Recorded::Value(ZAR),
                actor_slot: Recorded::Value(0),
                target_reference: QEL,
                target_id: Recorded::Value(QEL),
                target_slot: Recorded::Value(1),
                route: Recorded::Value(EventFeedRoute::PeaceEnd as u8),
                ..FeedEventRow::default()
            }],
            _ => Vec::new(),
        };
        snapshot(s, TableId::FeedEvents, &feed_events);
    });
    let stretches = vec![(0, 0, 6)];
    let tenures = Tenures::read(&rec, &stretches);
    let camp = Campaign {
        recording: rec,
        stretches,
        span: Span::new(0, 6).unwrap(),
        facts: Facts {
            identities: Arc::new(identities()),
            names: Arc::new(names()),
            definitions: Arc::new(Definitions::with_source(Arc::new(Content))),
            tenures: Arc::new(tenures),
            ..Facts::default()
        },
        witnessed: BTreeMap::new(),
    };
    camp
}

#[test]
fn politics_feed_derives_wars_capitulations_peace_factions_subjects_and_projects() {
    let instance = FEED_LOG.instance(FEED_LOG.defaults());
    let mut renamed = dataset_fixtures::log(&wars_and_projects(b"none"), Registration::Stream(&DATASET), &instance);
    let refused = renamed.page(3, all());
    assert!(refused.bounded, "a completion marker that does not spell its word refuses the hour");
    assert!(rows_of(&refused, feed::PROJECT_FINISHED).is_empty());

    let camp = wars_and_projects(b"undefined");
    let mut baked = dataset_fixtures::log(&camp, Registration::Stream(&DATASET), &instance);
    let at3 = baked.page(3, all());
    assert!(!at3.bounded);
    let starts = rows_of(&at3, feed::WAR_STARTED);
    assert_eq!(starts.len(), 2, "both war starts at hour 1");
    assert!(starts.iter().any(|o| o.cells[column::ACTOR] == Cell::Int(1) && o.cells[column::TARGET] == Cell::Int(0)), "instigator second puts QEL as attacker");
    let cap = row(&at3, feed::CAPITULATED);
    assert_eq!((cap.cells[column::DATE].clone(), cap.cells[column::ACTOR].clone()), (Cell::Int(2), Cell::Int(1)));
    let join = row(&at3, feed::FACTION_JOINED);
    assert_eq!((join.cells[column::ACTOR].clone(), words(&join.cells[column::EVENT]).as_deref()), (Cell::Int(1), Some("Solstice Accord")));
    let subject = row(&at3, feed::BECAME_SUBJECT);
    assert_eq!((subject.cells[column::ACTOR].clone(), subject.cells[column::TARGET].clone()), (Cell::Int(2), Cell::Int(0)), "subject first, overlord second");
    let project = row(&at3, feed::PROJECT_FINISHED);
    assert_eq!((project.cells[column::ACTOR].clone(), words(&project.cells[column::EVENT]).as_deref(), words(&project.cells[column::CATEGORY]).as_deref()), (Cell::Int(0), Some("Zarovian Prism"), Some(feed::MILESTONES)));
    let peaces_at3 = rows_of(&at3, feed::PEACE);
    assert_eq!(peaces_at3.len(), 2, "one native peace for ZAR-VOS at 2 (superseding inferred), one inferred peace for ZAR-QEL at 3");
    let inferred = peaces_at3.iter().find(|o| o.cells[column::DATE] == Cell::Int(3)).expect("inferred peace at 3");
    assert!(inferred.children.is_empty(), "inferred peace has no native cause details before late read");

    let at4 = baked.page(4, all());
    let left = row(&at4, feed::FACTION_LEFT);
    assert_eq!((left.cells[column::ACTOR].clone(), words(&left.cells[column::EVENT]).as_deref()), (Cell::Int(1), Some("Solstice Accord")), "dissolved faction keeps its previous hour name");
    let total_at4 = at4.total;

    let at5 = baked.page(5, all());
    assert_eq!(at5.total, total_at4, "late native war end amends the inferred peace row instead of duplicating it");
    let peaces_at5 = rows_of(&at5, feed::PEACE);
    assert_eq!(peaces_at5.len(), 2);
    let amended = peaces_at5.iter().find(|o| o.cells[column::DATE] == Cell::Int(3)).expect("amended peace at 3");
    assert_eq!(words(&detail(amended, "How")[column::EVENT]).as_deref(), Some("a peace conference"), "late native cause details attached to the inferred peace");

    dataset_fixtures::shapes::property(&camp, Registration::Stream(&DATASET), &instance, 16).unwrap();
}

#[test]
fn politics_feed_handles_guarantee_dating_when_tags_change_or_tenures_are_unavailable() {
    let make_rec = || {
        recording(1, |s, ord| {
            let h = i32::try_from(ord).unwrap();
            snapshot(s, TableId::TagNames, &[TagNameRow { number: 1, tag: b"QEL".to_vec() }, TagNameRow { number: 2, tag: b"VOS".to_vec() }, TagNameRow { number: 3, tag: b"KRN".to_vec() }]);
            let slot2 = if ord < 3 { holder("VOS", 2, 2, VOS) } else { holder("KRN", 3, 2, VOS) };
            snapshot(s, TableId::TagHolders, &[holder("QEL", 1, 1, QEL), slot2]);
            snapshot::<LexicalTokenRow>(s, TableId::LexicalTokens, &[]);
            snapshot::<NuclearStrikeRow>(s, TableId::NuclearStrikes, &[]);
            empty_derived!(s);
            let events = if ord == 4 {
                vec![derived(1, h, FeedEventRow::GUARANTEE_GRANTED, 1, 2, 1)]
            } else {
                Vec::new()
            };
            snapshot(s, TableId::FeedEvents, &events);
        })
    };
    let rec = make_rec();
    let stretches = vec![(0, 0, 5)];
    let tenures = Tenures::read(&rec, &stretches);
    let with_tenures = Campaign {
        recording: rec,
        stretches: stretches.clone(),
        span: Span::new(0, 5).unwrap(),
        facts: Facts { identities: Arc::new(identities()), names: Arc::new(names()), tenures: Arc::new(tenures), ..Facts::default() },
        witnessed: BTreeMap::new(),
    };
    let instance = FEED_LOG.instance(FEED_LOG.defaults());
    let mut baked = dataset_fixtures::log(&with_tenures, Registration::Stream(&DATASET), &instance);
    let page = baked.page(4, all());
    let g = row(&page, "Guaranteed");
    assert_eq!(g.cells[column::DATE], Cell::Int(4), "changed tag between start and read falls back to read hour");
    assert_eq!(why(&detail(g, "Recorded start")[column::EVENT]).as_deref(), Some(feed::GUARANTEE_TAGS_DIFFERED));

    let without_tenures = Campaign {
        recording: make_rec(),
        stretches: stretches.clone(),
        span: Span::new(0, 5).unwrap(),
        facts: Facts { identities: Arc::new(identities()), names: Arc::new(names()), ..Facts::default() },
        witnessed: BTreeMap::new(),
    };
    let mut baked_no_tenures = dataset_fixtures::log(&without_tenures, Registration::Stream(&DATASET), &instance);
    let page_no = baked_no_tenures.page(4, all());
    let g_no = row(&page_no, "Guaranteed");
    assert_eq!(g_no.cells, g.cells, "a start inside the fold's own hours is dated from the holders the fold saw, whether or not the branch's holder history was read");
    assert_eq!(detail(g_no, "Recorded start"), detail(g, "Recorded start"));

    let later = vec![(0, 2, 5)];
    let before_its_hours = |tenures: Tenures| Campaign {
        recording: make_rec(),
        stretches: later.clone(),
        span: Span::new(2, 5).unwrap(),
        facts: Facts { identities: Arc::new(identities()), names: Arc::new(names()), tenures: Arc::new(tenures), ..Facts::default() },
        witnessed: BTreeMap::new(),
    };
    let rec = make_rec();
    let mut earlier = dataset_fixtures::log(&before_its_hours(Tenures::read(&rec, &stretches)), Registration::Stream(&DATASET), &instance);
    let page_earlier = earlier.page(4, all());
    let g_earlier = row(&page_earlier, "Guaranteed");
    assert_eq!(g_earlier.cells[column::DATE], Cell::Int(4), "a start before the fold's own hours whose tags changed falls back to the read hour through the branch's holder history");
    assert_eq!(why(&detail(g_earlier, "Recorded start")[column::EVENT]).as_deref(), Some(feed::GUARANTEE_TAGS_DIFFERED));
    let mut unread = dataset_fixtures::log(&before_its_hours(Tenures::default()), Registration::Stream(&DATASET), &instance);
    let page_unread = unread.page(4, all());
    let g_unread = row(&page_unread, "Guaranteed");
    assert_eq!(g_unread.cells[column::DATE], Cell::Int(4), "a start before the fold's own hours with no holder history falls back to the read hour");
    assert!(why(&detail(g_unread, "Recorded start")[column::EVENT]).is_some_and(|w| w.contains("held this over time")));
}

#[test]
fn politics_feed_withholds_inferred_peace_on_unread_countries_and_ambiguity() {
    let rec = recording(1, |s, ord| {
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"ZAR".to_vec() }, TagNameRow { number: 1, tag: b"QEL".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("ZAR", 0, 0, ZAR), holder("QEL", 1, 1, QEL)]);
        snapshot::<LexicalTokenRow>(s, TableId::LexicalTokens, &[]);
        snapshot::<NuclearStrikeRow>(s, TableId::NuclearStrikes, &[]);
        snapshot::<FeedEventRow>(s, TableId::FeedEvents, &[]);
        snapshot::<CapitulationRow>(s, TableId::Capitulation, &[]);
        snapshot::<SubjectRow>(s, TableId::Subjects, &[]);
        snapshot::<SliceReadRow>(s, TableId::SliceReads, &[]);
        snapshot::<ProjectRow>(s, TableId::Projects, &[]);
        snapshot::<ProjectHistoryRow>(s, TableId::ProjectHistory, &[]);
        snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: ZAR, canonical_slot: 0 }, CountryLinkRow { id: QEL, canonical_slot: 1 }]);
        if ord != 1 {
            snapshot(
                s,
                TableId::Countries,
                &[
                    CountryRow { id: ZAR, canonical_slot: 0, tag: b"ZAR".to_vec(), ..CountryRow::default() },
                    CountryRow { id: QEL, canonical_slot: 1, tag: b"QEL".to_vec(), ..CountryRow::default() },
                ],
            );
        }
        snapshot(s, TableId::Factions, &[FactionRow { id: 20, name: b"Northern Accord".to_vec(), ..FactionRow::default() }]);
        let members = if ord >= 1 { vec![FactionMemberRow { country: ZAR, faction: 20, ordinal: 0 }] } else { Vec::new() };
        snapshot(s, TableId::FactionMembers, &members);
        let wars = match ord {
            0 => vec![WarRelationRow { first_country: ZAR, second_country: QEL, start_hour: 0, end_hour: 0, first_was_instigator: 1, ..WarRelationRow::default() }],
            1 => Vec::new(),
            2 => vec![WarRelationRow { first_country: ZAR, second_country: QEL, start_hour: 2, end_hour: 0, first_was_instigator: 1, ..WarRelationRow::default() }],
            _ => vec![WarRelationRow { first_country: ZAR, second_country: 9999, start_hour: 2, end_hour: 0, first_was_instigator: 1, ..WarRelationRow::default() }],
        };
        snapshot(s, TableId::WarRelations, &wars);
    });
    let stretches = vec![(0, 0, 4)];
    let tenures = Tenures::read(&rec, &stretches);
    let camp = Campaign {
        recording: rec,
        stretches,
        span: Span::new(0, 4).unwrap(),
        facts: Facts { identities: Arc::new(identities()), names: Arc::new(names()), tenures: Arc::new(tenures), ..Facts::default() },
        witnessed: BTreeMap::new(),
    };
    let mut baked = dataset_fixtures::log(&camp, Registration::Stream(&DATASET), &FEED_LOG.instance(FEED_LOG.defaults()));
    let at1 = baked.page(1, all());
    assert!(at1.bounded, "unread countries at hour 1 marks the log bounded");
    assert!(rows_of(&at1, feed::PEACE).is_empty(), "unread countries must withhold inferred peace");
    assert_eq!(rows_of(&at1, feed::FACTION_JOINED).len(), 1, "faction join still emits when only Countries is unread");
    let at3 = baked.page(3, all());
    assert!(at3.bounded, "ambiguous unlinked active war at hour 3 marks the log bounded");
    assert!(rows_of(&at3, feed::PEACE).is_empty(), "ambiguous unlinked active war must withhold inferred peace");
}

fn labels(campaign: &Campaign, hour: i32) -> State {
    let countries = dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults());
    dataset_fixtures::states(campaign, Registration::Chain(&dataset::countries::DATASET), &countries)[&hour].clone()
}

#[test]
fn event_feed_view_shows_country_events_world_news_and_merged_war_and_diplomacy_moments() {
    assert_eq!((DEFAULT.hosted(), CARDS.hosted()), (Ok(()), Ok(())));
    assert_eq!((DEFAULT.kind, DEFAULT.view, DEFAULT.label, CARDS.kind, CARDS.view, CARDS.label), ("event-feed", "default", "Day", "event-feed", "cards", "Cards"));
    let campaign = campaign();
    let mut baked = dataset_fixtures::log(&campaign, Registration::Stream(&DATASET), &FEED_LOG.instance(FEED_LOG.defaults()));
    let page = baked.page(13, all());
    let sides = [Side::Read(Arc::new(labels(&campaign, 13)))];
    let beside = Beside::new(DEFAULT.beside(), &sides);
    let options = DEFAULT.options(std::iter::empty()).unwrap();
    let model = (*feed_table(&options, &page, &beside, 13).unwrap()).clone();
    assert_eq!(model.spec().log.and_then(|l| l.feed), Some(Feed::Day));
    assert_eq!((*feed_cards(&options, &page, &beside, 13).unwrap()).spec().log.and_then(|l| l.feed), Some(Feed::Cards), "Cards reads the same moments");
    let at = |key: &str| model.rows().position(&RowKey::from(key));
    let text = |key: &str, column: &str| widget_models::table::exact_text(&model, at(key).unwrap_or_else(|| panic!("no row {key}")), model.column(column).unwrap());
    let tops: Vec<&str> = (0..model.len()).filter(|&r| model.rows().info(r).parent.is_none()).map(|r| model.rows().key(r).as_str()).collect();
    assert!(at("1-1").is_none(), "a decision leaves the feed: {tops:?}");
    assert!(at("3-4").is_none(), "an option is folded into its event, never a row of its own");
    assert_eq!((text("1-0", key::TITLE), text("1-0", key::KIND)), ("Zarovian Union Declares War On Qeland March".to_owned(), "War Declared".to_owned()));
    assert!(text("1-0", key::ACTOR).contains("Zarovian Union") && text("1-0", key::TARGETS).contains("Qeland March"), "attacker, then the defender among the targets");
    assert_eq!(text("3-3", key::TITLE), "The Great Tide", "world news once");
    assert!(text("3-3", key::SEEN).contains("Zarovian Union"), "with the countries that saw it");
    let opened = model.rows().info(at("3-3").unwrap()).detail.clone().expect("world news opens as the game's window");
    assert_eq!(&*opened.detail, DETAIL);
    let shown = EventShown::of(&opened.subject).expect("the window's subject reads back");
    assert!(shown.news && !shown.offered && shown.title.as_deref() == Ok("The Great Tide"), "{shown:?}");
    assert_eq!(shown.options, vec![(Ok("Evacuate the shore".to_owned()), true)], "with no window recorded, only the chosen option is known: {shown:?}");
    assert!(model.rows().info(at("1-0").unwrap()).detail.is_none(), "a war row opens no event window");
    assert!(text("6-7", key::TITLE).contains("Sun Lance"), "a nuclear strike is a war moment named by its weapon");
    let shown = widget_models::table::default_sorted_keys(&model);
    assert!(shown.windows(2).all(|w| model.rows().info(at(w[0].as_str()).unwrap()).hour >= model.rows().info(at(w[1].as_str()).unwrap()).hour), "newest first: {shown:?}");
    assert_eq!(model.spec().end_note, None, "the feed has no foot note");
    assert!(!model.spec().gaps.is_empty(), "the unread hours are placed");

    let defaults = DEFAULT.options(std::iter::empty()).unwrap();
    assert!(KINDS.iter().all(|(spec, kind)| defaults.toggle(spec.name) == !["Peace conference", feed::AIR_ACE_EVENT].contains(kind)), "every kind is on by default except Peace Conference and Air Ace Events");
    let every_on = || KINDS.iter().map(|(spec, _)| (spec.name.to_owned(), OptionValue::Toggle(true)));
    let drawn = |options: &views::Options| -> BTreeSet<String> {
        let model = feed_table(options, &page, &beside, 13).unwrap();
        (0..model.len()).filter(|&r| model.rows().info(r).parent.is_none()).map(|r| model.rows().key(r).as_str().to_owned()).collect()
    };
    let titled = |options: &views::Options, title: &str| -> Option<(String, String)> {
        let model = feed_table(options, &page, &beside, 13).unwrap();
        let shown = |r: usize, column: &str| widget_models::table::exact_text(&model, r, model.column(column).unwrap());
        (0..model.len()).find(|&r| model.rows().info(r).parent.is_none() && shown(r, key::TITLE) == title).map(|r| (model.rows().key(r).as_str().to_owned(), shown(r, key::CHOSEN)))
    };
    assert_eq!(titled(&defaults, "Ace Promoted"), None, "an air ace event is not drawn by default");
    assert!(titled(&defaults, "A Quiet Day").is_some(), "a country event no ace hook fires stays a country event");
    let every = drawn(&DEFAULT.options(every_on()).unwrap());
    let (ace, chosen) = titled(&DEFAULT.options(every_on()).unwrap(), "Ace Promoted").expect("an air ace event is drawn when its switch is on");
    assert_eq!(chosen, "Fly on", "the option chosen is folded into the air ace event, under the same switch");
    let without_aces = drawn(&DEFAULT.options(every_on().chain([(views::table::kinds::AIR_ACE_EVENTS.to_owned(), OptionValue::Toggle(false))])).unwrap());
    assert_eq!(every.difference(&without_aces).cloned().collect::<Vec<_>>(), vec![ace], "the Air Ace Events switch hides only the air ace event");
    let mut explained = BTreeSet::new();
    let counted = native_politics::feed_view::count_occurrences(page.rows.iter().map(|row| &row.occurrence));
    for (spec, kind) in &KINDS {
        let without = drawn(&DEFAULT.options(every_on().chain([(spec.name.to_owned(), OptionValue::Toggle(false))])).unwrap());
        assert!(without.is_subset(&every), "turning {kind} off adds no row of another kind");
        let gone: BTreeSet<String> = every.difference(&without).cloned().collect();
        assert!(gone.is_disjoint(&explained), "{kind}'s switch hides only its own kind");
        let expected_count = gone.len() as u64;
        let got_count = counted.iter().find(|(name, _)| name.as_ref() == spec.name).map_or(0, |(_, n)| *n);
        assert_eq!(got_count, expected_count, "count_occurrences matches grouped moment count for {kind}");
        explained.extend(gone);
    }
    assert_eq!(explained, every, "every row the feed draws is explained by exactly one switch");

    let chosen = DEFAULT.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("QEL#1"), Arc::from("ZAR#0")]))]).unwrap();
    assert_eq!(views::log::countries(&FEED_LOG, "country", &chosen, "countries"), Some(Filter::new(column::COUNTRY as u8, [0, 1])), "the standard several-countries filter");
}

#[test]
fn politics_feed_records_decision_failed_aborted_lifecycle_and_window_art() {
    let rec = recording(1, |s, ord| {
        let h = i32::try_from(ord).unwrap();
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"ZAR".to_vec() }, TagNameRow { number: 2, tag: b"VOS".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("ZAR", 0, 0, ZAR), holder("VOS", 2, 2, VOS)]);
        snapshot::<LexicalTokenRow>(s, TableId::LexicalTokens, &[]);
        snapshot::<NuclearStrikeRow>(s, TableId::NuclearStrikes, &[]);
        empty_derived!(s);
        snapshot::<CountryAppearanceRow>(s, TableId::CountryAppearance, &[]);
        snapshot::<PoliticalPartyRow>(s, TableId::PoliticalParties, &[]);
        let events = if ord == 1 {
            vec![
                FeedEventRow {
                    actor_id: Recorded::Value(VOS),
                    instance: Some(10),
                    lifecycle: Some(2),
                    ..token(native(1, h, feed::code::DECISION_TIMED_OUT, 2, NONE), "synth_dec_dam")
                },
                FeedEventRow {
                    actor_id: Recorded::Value(VOS),
                    instance: Some(20),
                    lifecycle: Some(4),
                    ..token(native(2, h, feed::code::MISSION_ACTIVATED, 2, NONE), "synth_dec_dam")
                },
                FeedEventRow {
                    presentation: Recorded::Value(Some(EventPresentation {
                        instance: 7,
                        event_kind: 0,
                        event_id: 1,
                        actor: 0,
                        kind: WindowKind::News,
                        shown: Some(true),
                        rebuild: false,
                        native_hour: Some(h),
                        token: Recorded::Value(b"synth_news_tide".to_vec()),
                        title: Recorded::Value(b"The Great Tide".to_vec()),
                        description: Recorded::Value(b"Waters rise.".to_vec()),
                        picture: Recorded::Value(Some(b"GFX_synth_win_pic".to_vec())),
                        option_count: 2,
                        options: Recorded::Value(vec![OfferedOption { ordinal: Some(0), label: Some(b"Brace the dikes".to_vec()) }]),
                    })),
                    ..native(3, h, FeedEventRow::WINDOW_PRESENTED, 0, NONE)
                },
            ]
        } else {
            Vec::new()
        };
        let history = if ord == 1 {
            vec![EventFeedHistoryRow {
                generation: 1,
                read_hour: h,
                coverage: EventFeedCoverage::Complete,
                counts: Some(EventFeedCounts { acquired: 2, settled: 2, failed: 0, rejected: 0 }),
                outstanding: 0,
                failure: None,
                script_refusals: 0,
                events: vec![
                    EventFeedEvent {
                        sequence: 1,
                        generation: 1,
                        hour: h,
                        source: EventFeedSource::DecisionTimedOut,
                        actor: country(VOS),
                        target: EventFeedCountry::default(),
                        cause: Recorded::NotRecorded,
                        script: Some(EventFeedScript {
                            instance: Some(10),
                            lifecycle: Some(2),
                            change: Some(EventFeedScriptChange::Decision(DecisionChange::new(Operation::Update, TIMED))),
                            ..EventFeedScript::default()
                        }),
                    },
                    EventFeedEvent {
                        sequence: 2,
                        generation: 1,
                        hour: h,
                        source: EventFeedSource::DecisionActivated,
                        actor: country(VOS),
                        target: EventFeedCountry::default(),
                        cause: Recorded::NotRecorded,
                        script: Some(EventFeedScript {
                            instance: Some(20),
                            lifecycle: Some(4),
                            change: Some(EventFeedScriptChange::Decision(DecisionChange::new(Operation::Update, TARGETED_TIMED))),
                            ..EventFeedScript::default()
                        }),
                    },
                ],
                script_tokens: Vec::new(),
                script_scopes: Vec::new(),
                windows: Default::default(),
            }]
        } else {
            Vec::new()
        };
        snapshot(s, TableId::EventFeedHistory, &history);
        snapshot(s, TableId::FeedEvents, &events);
    });
    let camp = Campaign {
        recording: rec,
        stretches: vec![(0, 0, 2)],
        span: Span::new(0, 2).unwrap(),
        facts: Facts { identities: Arc::new(identities()), names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(Content))), ..Facts::default() },
        witnessed: BTreeMap::new(),
    };
    let mut baked = dataset_fixtures::log(&camp, Registration::Stream(&DATASET), &FEED_LOG.instance(FEED_LOG.defaults()));
    let page = baked.page(1, all());
    let timed = row(&page, "Decision timed out");
    assert_eq!(words(&detail(timed, "Lifecycle")[column::EVENT]).as_deref(), Some("Failed"));
    let activated = row(&page, "Mission activated");
    assert_eq!(words(&detail(activated, "Lifecycle")[column::EVENT]).as_deref(), Some("Aborted"));
    let win = row(&page, "Event window");
    assert!(matches!(&win.cells[column::ART], Cell::Art(art) if art.handle.as_ref() == "sprite/1/0/GFX_synth_win_pic"));
    assert_eq!(words(&detail(win, "Option not offered")[column::EVENT]).as_deref(), Some("Evacuate the shore"));

    let tagged = Campaign {
        recording: camp.recording.clone(),
        stretches: camp.stretches.clone(),
        span: camp.span,
        facts: Facts { names: Arc::new(Names::with_source(Arc::new(Tagged))), scripted: Arc::new(dataset::Scripted::with_source(Arc::new(AtTheHour))), ..camp.facts },
        witnessed: BTreeMap::new(),
    };
    let mut baked = dataset_fixtures::log(&tagged, Registration::Stream(&DATASET), &FEED_LOG.instance(FEED_LOG.defaults()));
    let page = baked.page(1, all());
    let win = row(&page, "Event window");
    assert_eq!(words(&detail(win, "Option not offered")[column::EVENT]).as_deref(), Some("Evacuate the Vossic shore"), "an option the window did not offer names a fixed tag at the window's hour");
}

const TAGGED_OPTION: &str = "Evacuate the [VOS.GetAdjective] shore";

struct Tagged;

impl dataset::NameSource for Tagged {
    fn lookup(&self, key: &str) -> Result<Option<String>, String> {
        match key {
            "synth_news_tide.b" => Err(format!("localisation {key} holds the scripted expression \"{TAGGED_OPTION}\"")),
            "synth_news_tide.t" => Ok(Some("The Great Tide".to_owned())),
            _ => Ok(None),
        }
    }

    fn format(&self, key: &str, _: &[(&str, dataset::Arg<'_>)]) -> Result<Option<String>, String> {
        self.lookup(key)
    }

    fn elided(&self, key: &str, _: &[(&str, dataset::Arg<'_>)]) -> Option<String> {
        (key == "synth_news_tide.b").then(|| content_reader_localisation::localisation::elide_scripted(TAGGED_OPTION)).flatten()
    }

    fn scripted(&self, key: &str, _: &[(&str, dataset::Arg<'_>)]) -> Option<String> {
        (key == "synth_news_tide.b").then(|| TAGGED_OPTION.to_owned())
    }

    fn digest(&self, _: &mut definitions::Hasher) {}
}

struct AtTheHour;

impl dataset::ScriptedSource for AtTheHour {
    fn expand(&self, scope: dataset::Scope<'_>, _: i32, key: &str, text: &str) -> Result<String, String> {
        let dataset::Scope::Occurrence(_) = scope else { return Err(format!("{key} was not given an hour to be named at")) };
        Ok(text.replace("[VOS.GetAdjective]", "Vossic"))
    }
}

#[test]
fn a_country_event_whose_title_the_content_cannot_word_takes_the_title_its_window_showed() {
    let rec = recording(1, |s, ord| {
        let h = i32::try_from(ord).unwrap();
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"ZAR".to_vec() }, TagNameRow { number: 2, tag: b"VOS".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("ZAR", 0, 0, ZAR), holder("VOS", 2, 2, VOS)]);
        snapshot::<LexicalTokenRow>(s, TableId::LexicalTokens, &[]);
        snapshot::<NuclearStrikeRow>(s, TableId::NuclearStrikes, &[]);
        empty_derived!(s);
        snapshot::<CountryAppearanceRow>(s, TableId::CountryAppearance, &[]);
        snapshot::<PoliticalPartyRow>(s, TableId::PoliticalParties, &[]);
        let window = |sequence: u64, actor: u32, title: &[u8]| FeedEventRow {
            presentation: Recorded::Value(Some(EventPresentation {
                instance: 7,
                event_kind: 0,
                event_id: 1,
                actor,
                kind: WindowKind::Normal,
                shown: Some(true),
                rebuild: false,
                native_hour: Some(h),
                token: Recorded::Value(b"synth_film".to_vec()),
                title: Recorded::Value(title.to_vec()),
                description: Recorded::NotRecorded,
                picture: Recorded::Value(None),
                option_count: 1,
                options: Recorded::Value(Vec::new()),
            })),
            ..native(sequence, h, FeedEventRow::WINDOW_PRESENTED, actor, NONE)
        };
        let events = if ord == 1 {
            vec![
                token(native(1, h, feed::code::SCRIPT_EVENT, 2, NONE), "synth_film"),
                window(2, 2, b"Front of Steel"),
                token(native(3, h, feed::code::SCRIPT_EVENT, 0, NONE), "synth_film"),
            ]
        } else {
            Vec::new()
        };
        snapshot::<EventFeedHistoryRow>(s, TableId::EventFeedHistory, &[]);
        snapshot(s, TableId::FeedEvents, &events);
    });
    let camp = Campaign {
        recording: rec,
        stretches: vec![(0, 0, 2)],
        span: Span::new(0, 2).unwrap(),
        facts: Facts { identities: Arc::new(identities()), names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(Content))), ..Facts::default() },
        witnessed: BTreeMap::new(),
    };
    let mut baked = dataset_fixtures::log(&camp, Registration::Stream(&DATASET), &FEED_LOG.instance(FEED_LOG.defaults()));
    let page = baked.page(1, all());
    let options = DEFAULT.options(std::iter::empty()).unwrap();
    let model = (*feed_table(&options, &page, &Beside::NONE, 1).unwrap()).clone();
    let titles: Vec<String> = (0..model.len())
        .filter(|&r| model.rows().info(r).parent.is_none())
        .map(|r| widget_models::table::exact_text(&model, r, model.column(key::TITLE).unwrap()))
        .collect();
    assert!(titles.iter().any(|t| t.contains("Front of Steel")), "the event the game wrote from a scripted name reads as its window showed it: {titles:?}");
    assert_eq!(titles.iter().filter(|t| t.contains("synth_film")).count(), 1, "another country's event, with no window of its own, keeps its key: {titles:?}");
}

#[test]
fn a_description_the_game_picks_by_triggers_reads_as_the_window_it_showed_or_never_written() {
    use native_politics::feed_logs::{NO_DESCRIPTION, NOT_WRITTEN};
    use replay_data::event_feed_rows::WindowVerdict;
    let rec = recording(1, |s, ord| {
        let h = i32::try_from(ord).unwrap();
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"ZAR".to_vec() }, TagNameRow { number: 2, tag: b"VOS".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("ZAR", 0, 0, ZAR), holder("VOS", 2, 2, VOS)]);
        snapshot::<LexicalTokenRow>(s, TableId::LexicalTokens, &[]);
        snapshot::<NuclearStrikeRow>(s, TableId::NuclearStrikes, &[]);
        empty_derived!(s);
        snapshot::<CountryAppearanceRow>(s, TableId::CountryAppearance, &[]);
        snapshot::<PoliticalPartyRow>(s, TableId::PoliticalParties, &[]);
        let fired = |sequence: u64, actor: u32, name: &str, verdict: Option<WindowVerdict>, instance: u32| FeedEventRow {
            window: verdict.map_or(Recorded::NotRecorded, |verdict| Recorded::Value(Some(u32::from(verdict.code())))),
            instance: Some(instance),
            ..token(native(sequence, h, feed::code::SCRIPT_EVENT, actor, NONE), name)
        };
        let events = if ord == 1 {
            vec![
                fired(1, 2, "synth_omen", Some(WindowVerdict::AiControlled), 40),
                fired(2, 0, "synth_omen", Some(WindowVerdict::Requested), 41),
                FeedEventRow { window: Recorded::Value(Some(u32::from(WindowVerdict::AiControlled.code()))), instance: Some(42), ..token(native(3, h, feed::code::NEWS_EVENT, 2, NONE), "synth_news_tide") },
                fired(4, 2, "synth_omen", None, 43),
                fired(5, 0, "synth_omen", Some(WindowVerdict::ExistingInstance), 46),
                fired(6, 2, "synth_quiet", Some(WindowVerdict::AiControlled), 44),
                fired(7, 2, "synth_tally", Some(WindowVerdict::AiControlled), 45),
                FeedEventRow { instance: Some(42), option: Some(0), ..token(native(8, h, feed::code::EVENT_OPTION, 2, 2), "synth_news_tide") },
                FeedEventRow { instance: Some(47), ..token(native(10, h, feed::code::NEWS_EVENT, 0, NONE), "synth_news_tide") },
                FeedEventRow { instance: Some(47), option: Some(1), ..token(native(11, h, feed::code::EVENT_OPTION, 0, 0), "synth_news_tide") },
                FeedEventRow {
                    generation: FeedEventRow::DERIVED,
                    instance: Some(47),
                    presentation: Recorded::Value(Some(EventPresentation {
                        instance: 47,
                        actor: 0,
                        kind: WindowKind::News,
                        shown: Some(true),
                        native_hour: Some(h),
                        token: Recorded::Value(b"synth_news_tide".to_vec()),
                        title: Recorded::Value(b"The Great Tide".to_vec()),
                        description: Recorded::Value(b"The Zarovian coast floods.".to_vec()),
                        option_count: 2,
                        options: Recorded::Value(vec![
                            OfferedOption { ordinal: Some(0), label: Some(b"Brace the dikes".to_vec()) },
                            OfferedOption { ordinal: Some(1), label: Some(b"Evacuate the shore".to_vec()) },
                        ]),
                        ..EventPresentation::default()
                    })),
                    ..native(12, h, FeedEventRow::WINDOW_PRESENTED, 0, NONE)
                },
                FeedEventRow {
                    generation: FeedEventRow::DERIVED,
                    instance: Some(41),
                    presentation: Recorded::Value(Some(EventPresentation {
                        instance: 41,
                        actor: 0,
                        shown: Some(true),
                        native_hour: Some(h),
                        token: Recorded::Value(b"synth_omen".to_vec()),
                        title: Recorded::Value(b"The Omen".to_vec()),
                        description: Recorded::Value(b"The omen is read aloud in the Zarovian court.".to_vec()),
                        picture: Recorded::Value(None),
                        option_count: 1,
                        options: Recorded::Value(Vec::new()),
                        ..EventPresentation::default()
                    })),
                    ..native(9, h, FeedEventRow::WINDOW_PRESENTED, 0, NONE)
                },
            ]
        } else {
            Vec::new()
        };
        snapshot::<EventFeedHistoryRow>(s, TableId::EventFeedHistory, &[]);
        snapshot(s, TableId::FeedEvents, &events);
    });
    let camp = Campaign {
        recording: rec,
        stretches: vec![(0, 0, 2)],
        span: Span::new(0, 2).unwrap(),
        facts: Facts { identities: Arc::new(identities()), names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(Content))), ..Facts::default() },
        witnessed: BTreeMap::new(),
    };
    let mut baked = dataset_fixtures::log(&camp, Registration::Stream(&DATASET), &FEED_LOG.instance(FEED_LOG.defaults()));
    let page = baked.page(1, all());
    let described = |id: u64| {
        let occurrence = &page.rows.iter().find(|row| row.occurrence.id == id).unwrap_or_else(|| panic!("no occurrence {id}")).occurrence;
        detail(occurrence, "Description")[column::EVENT].clone()
    };
    let ai = described(0);
    assert!(matches!(&ai, Cell::Text(TextValue::NotApplicable(why)) if why.as_str() == NOT_WRITTEN), "a country the game runs never had this text written: {ai:?}");
    assert_eq!(words(&described(1)).as_deref(), Some("The omen is read aloud in the Zarovian court."), "the player's window gives the text the game picked");
    assert_eq!(words(&described(2)).as_deref(), Some("The sea rises along Glass Coast."), "a plain description reads as before, shown or not");
    assert_eq!(words(&described(8)).as_deref(), Some("The Zarovian coast floods."), "the recorded window takes precedence over the authored default");
    assert!(matches!(described(3), Cell::Text(TextValue::NotRecorded(_))), "without the firing's window decision the text stays not recorded");
    assert!(!matches!(described(4), Cell::Text(TextValue::NotApplicable(_))), "a firing whose window the player already has is not a text the game never wrote");
    assert!(matches!(&described(5), Cell::Text(TextValue::NotApplicable(why)) if why.as_str() == NO_DESCRIPTION), "an event with no description in its files says so, as before");
    let tally = described(6);
    assert!(!matches!(tally, Cell::Text(TextValue::NotApplicable(_))) && tally.text().and_then(TextValue::text).is_some(), "a single description whose text needs a variable keeps its own reading, never Not Written: {tally:?}");

    let options = DEFAULT.options(std::iter::empty()).unwrap();
    let model = (*feed_table(&options, &page, &Beside::NONE, 1).unwrap()).clone();
    let opened = |key: &str| {
        let at = model.rows().position(&RowKey::from(key)).unwrap_or_else(|| panic!("no row {key}"));
        EventShown::of(&model.rows().info(at).detail.clone().expect("a country event opens as the game's window").subject).expect("the window's subject reads back")
    };
    let sides = [Side::Read(Arc::new(labels(&camp, 1)))];
    let beside = Beside::new(DEFAULT.beside(), &sides);
    for project in [feed_table, feed_cards] {
        for (tag, countries, answer, description) in [
            (Some("ZAR#0"), vec![], Some("Evacuate the shore"), "The Zarovian coast floods."),
            (Some("VOS#2"), vec![Arc::from("ZAR#0"), Arc::from("VOS#2")], Some("Brace the dikes"), "The sea rises along Glass Coast."),
            (None, vec![Arc::from("ZAR#0"), Arc::from("VOS#2")], None, "The Zarovian coast floods."),
            (Some("QEL#1"), vec![], None, "The Zarovian coast floods."),
        ] {
            let selected = DEFAULT.options([("follow".into(), OptionValue::Country(tag.map(Arc::from))), ("countries".into(), OptionValue::Countries(countries))]).unwrap();
            let model = project(&selected, &page, &beside, 1).unwrap();
            let news: Vec<_> = (0..model.len()).filter_map(|r| {
                let shown = EventShown::of(&model.rows().info(r).detail.as_ref()?.subject)?;
                shown.news.then_some((r, shown))
            }).collect();
            assert_eq!(news.len(), 1, "one dispatch even when the recipients made different decisions");
            let (row, shown) = &news[0];
            if let Some(answer) = answer {
                assert!(shown.options_note.is_none());
                assert_eq!(shown.options, vec![(Ok(answer.to_owned()), true)], "only the response for {tag:?}");
                assert_eq!(widget_models::table::exact_text(&model, *row, model.column(key::CHOSEN).unwrap()), answer);
            } else {
                assert!(shown.options.is_empty() && !shown.offered, "a shared dispatch cannot supply a different country's response");
                let cell = model.rows().cell(*row, model.column(key::CHOSEN).unwrap());
                assert_eq!(shown.options_note.as_deref(), Some("Select a recipient to see their response"));
                assert!(matches!(cell, widget_models::table::TableCell::Text(TextValue::NotApplicable(why), _) if Some(why.as_str()) == shown.options_note.as_deref()), "{cell:?}");
            }
            assert_eq!(shown.seen.len(), 2, "a perspective is independent of the recipient list");
            assert_eq!(shown.description.as_deref(), Ok(description));
            let other = model.rows().position(&RowKey::from("1-1")).unwrap();
            let country = EventShown::of(&model.rows().info(other).detail.as_ref().unwrap().subject).unwrap();
            assert_eq!(country.description.as_deref(), Ok("The omen is read aloud in the Zarovian court."), "another country's own event always uses its own window");
        }
    }
    assert_eq!(opened("1-0").description, Err(NOT_WRITTEN.to_owned()), "a reason is not the event's description");
    assert_eq!(opened("1-1").description, Ok("The omen is read aloud in the Zarovian court.".to_owned()));
    assert_eq!(opened("1-5").description, Err(NO_DESCRIPTION.to_owned()));
}

#[test]
fn politics_feed_satisfies_the_log_shape() {
    let campaign = campaign();
    let instance = FEED_LOG.instance(FEED_LOG.defaults());
    dataset_fixtures::shapes::property(&campaign, Registration::Stream(&DATASET), &instance, 16).unwrap();
}
