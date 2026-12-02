use std::collections::HashSet;
use std::sync::Arc;

use dataset::definitions::{Definitions, LEXICON, Lexicon};
use dataset::fold::{self, HOLDER_TABLES, Holding, Hour, In, Input, Seed};
use dataset::log::{Birth, Child, LogOut};
use dataset::rows::reason;
use dataset::stream::Dark;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Instance, Kind, Names, Shape, Stream, StreamDataset};
use replay_data::event_feed_rows::{EventFeedCountry, EventFeedCoverage, EventFeedRoute, EventPresentation, SCRIPT_FAMILY_NAMES};
use replay_data::rows::{FeedEventRow, NuclearEquipmentLoss, NuclearStrikePart, NuclearStrikeRefusal, NuclearUnitDamage, NuclearWarSupport, NuclearWingLoss, Recorded, TableId, TagHolderRow};
use widget_core::model::Cell;
use widget_core::{Bound, Fixed, Text, TextValue, Value};

use crate::feed_logs::{DECISION_NAME, EVENT_NAME, NO_OPTION, NO_TOKEN};

pub mod code {
    pub const WAR_DECLARED: u8 = 0;
    pub const WAR_JOINED: u8 = 1;
    pub const CIVIL_WAR_TRANSFERRED: u8 = 2;
    pub const ANNEXED: u8 = 3;
    pub const WAR_ENDED: u8 = 4;
    pub const RELEASED: u8 = 5;
    pub const STATE_TRANSFERRED: u8 = 6;
    pub const PEACE_CONFERENCE: u8 = 7;
    pub const SCRIPT_EVENT: u8 = 8;
    pub const NEWS_EVENT: u8 = 9;
    pub const EVENT_OPTION: u8 = 10;
    pub const DECISION_SELECTED: u8 = 11;
    pub const DECISION_REMOVED: u8 = 12;
    pub const DECISION_CANCELLED: u8 = 13;
    pub const DECISION_TIMED_OUT: u8 = 14;
    pub const MISSION_ACTIVATED: u8 = 15;
    pub const DECISION_COMPLETED: u8 = 16;
}

pub const WARS_PEACE: &str = "Wars & peace";
pub const DIPLOMACY: &str = "Diplomacy";
pub const POLITICS: &str = "Politics";

pub const NUCLEAR_STRIKE: &str = "Nuclear strike";
pub const NO_ITEM: &str = "This kind of event names no item";
pub const NO_ROLE: &str = "No country in this role";
pub const NOT_AN_EFFECT: &str = "Not applicable to an event's detail";
pub const NOT_A_FIGURE: &str = "This detail is not a figure";
pub const PROVINCE_NAME: &str = "Province names are not read by the feed; shown by the province's number";
pub const BUILDING_LEVELS: &str = "How much damage one building level holds is a rule game-model does not carry yet (it would be game_model::nukes::building_levels), so destroyed building levels are not given";
pub const NO_STATE: &str = "The struck province has no state, so no owner";
pub const NO_PRESENTATION: &str = "The window's content was not recorded";
pub const DATED_FROM_READ: &str = "Dated at the read that saw it; the recording dates its start separately";

const FEED_FIELDS: [&str; 24] = [
    "hour", "read_hour", "kind", "actor_id", "actor_slot", "target_id", "target_slot", "route", "within", "conference", "state", "ally_id", "ally_slot", "reason", "flags", "token", "option", "country_target", "days", "dated", "coverage", "refusals", "failure", "presentation",
];
const STRIKE_FIELDS: [&str; 11] = ["hour", "launcher", "nuke_type", "province", "state", "owner", "war_support", "units", "equipment", "refusals", "wings"];

const FEED: usize = HOLDER_TABLES.len();
const STRIKES: usize = FEED + 1;
const TOKENS: usize = FEED + 2;

const INPUTS: [Input; 5] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::FeedEvents, columns: &FEED_FIELDS, keyed: false },
    Input { table: TableId::NuclearStrikes, columns: &STRIKE_FIELDS, keyed: false },
    LEXICON,
];

pub static FEED_LOG: Descriptor = Descriptor {
    name: "politics.feed",
    version: 1,
    title: "Event feed",
    shape: Shape::Log,
    key: "One occurrence for every dated event the recording holds of the kinds the feed lists: each native war, peace, annexation, release, state and guarantee event, each country or news event fired, option chosen, decision selected, removed, cancelled, timed out, activated or completed, each event window shown and each nuclear strike; born at its hour, never amended; its child rows are the event's recorded details",
    columns: &[
        ColumnSpec::new("date", CellKind::Value, "The game hour of the event; on a child row, the hour the detail is dated").label("Date"),
        ColumnSpec::new("kind", CellKind::Text, "What happened, as the feed words it; on a child row, which detail").label("Kind"),
        ColumnSpec::new("category", CellKind::Text, "Wars & peace, Diplomacy or Politics; not applicable on a child row").label("Category"),
        ColumnSpec::new("event", CellKind::Text, "The event's item: a decision's or event's key (partial naming why), a window's recorded title, a nuclear weapon's localised name; not applicable for a kind that names none; on a child row, the detail in words").label("Event"),
        ColumnSpec::new("actor", CellKind::Value, "The acting country's holder slot at the event's hour; on a child row, the country the detail names; not applicable naming why, or not recorded naming why").label("Country"),
        ColumnSpec::new("target", CellKind::Value, "The target country's holder slot at the event's hour; not applicable naming why, or not recorded naming why").label("Target"),
        ColumnSpec::new("amount", CellKind::Value, "On a child row, the detail's figure in the unit its kind names; not recorded naming why; not applicable where the detail is no figure").label("Amount"),
        ColumnSpec::new("country", CellKind::Value, "Every holder slot the event involves: the column a view filters on").indexed(),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "An hour whose holders are not known, or whose feed events or nuclear strikes are not complete, is dark and its unreadable events are not listed; an hour whose feed read in part (a recorded incomplete read or refused script families) or whose event windows were not recorded is dark and its recorded events are still listed; an hour no session recorded is dark; a country no slot holds is not recorded naming why; peace, war starts, capitulations, faction joins and departures, subjects and finished special projects are not listed because the rules that recognise them are not in game-model yet; destroyed building levels of a nuclear strike are not given for the same reason",
};

pub static DATASET: StreamDataset = StreamDataset { descriptor: &FEED_LOG, inputs: &INPUTS, kind: Kind::Log, seed: Seed::RunStart, open };

pub mod column {
    pub const DATE: usize = 0;
    pub const KIND: usize = 1;
    pub const CATEGORY: usize = 2;
    pub const EVENT: usize = 3;
    pub const ACTOR: usize = 4;
    pub const TARGET: usize = 5;
    pub const AMOUNT: usize = 6;
    pub const COUNTRY: usize = 7;
}

fn open(_: &Instance, facts: &Facts) -> Box<dyn Stream> {
    Box::new(Feed::new(facts))
}

pub fn label(kind: u8) -> Option<&'static str> {
    Some(match kind {
        code::WAR_DECLARED => "War declared",
        code::WAR_JOINED => "Joined a war",
        code::CIVIL_WAR_TRANSFERRED => "Civil war transferred",
        code::ANNEXED => "Annexed",
        code::WAR_ENDED => "Peace",
        code::RELEASED => "Released",
        code::STATE_TRANSFERRED => "State transferred",
        code::PEACE_CONFERENCE => "Peace conference",
        code::SCRIPT_EVENT => "Country event",
        code::NEWS_EVENT => "News event",
        code::EVENT_OPTION => "Option chosen",
        code::DECISION_SELECTED => "Decision selected",
        code::DECISION_REMOVED => "Decision removed",
        code::DECISION_CANCELLED => "Decision cancelled",
        code::DECISION_TIMED_OUT => "Decision timed out",
        code::MISSION_ACTIVATED => "Mission activated",
        code::DECISION_COMPLETED => "Decision completed",
        FeedEventRow::CEASED_TO_EXIST => "Ceased to exist",
        FeedEventRow::GUARANTEE_GRANTED => "Guaranteed",
        FeedEventRow::WINDOW_PRESENTED => "Event window",
        _ => return None,
    })
}

fn category(kind: u8) -> &'static str {
    match kind {
        0..=7 | FeedEventRow::CEASED_TO_EXIST => WARS_PEACE,
        FeedEventRow::GUARANTEE_GRANTED => DIPLOMACY,
        _ => POLITICS,
    }
}

fn route_words(code: i64) -> Option<&'static str> {
    use EventFeedRoute::*;
    let route = EventFeedRoute::ALL.into_iter().find(|route| i64::from(*route as u8) == code)?;
    Some(match route {
        None => return Option::None,
        DiplomaticCommand => "a diplomatic action",
        DeclareWarEffect => "a declare_war_on effect",
        CivilWarDeclaration => "a civil war's declaration",
        GiveGuaranteeEffect => "a give_guarantee effect",
        GiveMilitaryAccessEffect => "a give_military_access effect",
        EmbargoEffect => "an embargo effect",
        GiveMarketAccessEffect => "a market access effect",
        OfferJoinFaction => "an offer to join a faction",
        ConsoleDiplomacy | ConsoleCivilWar | ConsoleCivilWarSecond | ConsolePeace | ConsoleAnnex | ConsoleAnnexSecond | ConsoleStateOwner => "a console command",
        StartCivilWarEffect => "a start_civil_war effect",
        Coup => "a coup",
        DeclarationJoin => "its overlord's war declaration",
        AddToWarEffect => "an add_to_war effect",
        SubjectJoinsOverlord => "becoming a subject",
        OverlordJoinsSubject => "gaining a subject",
        JoinAlly => "a request to join an ally's war",
        CallAlly => "a call to arms",
        CivilWarTransferEnd => "a civil war taking over the old country's wars",
        AnnexEnd | StateAnnex => "an annexation",
        SubjectOverlordEnd => "becoming the subject of its enemy",
        SubjectWarsEnd => "a subject relation ending the subject's wars",
        StatusResetEnd => "a diplomatic status reset",
        PeaceEnd => "a peace conference",
        StartPeaceConferenceEffect => "a start_peace_conference effect",
        WhitePeaceEffect => "a white_peace effect",
        Surrender => "a capitulation",
        PeaceProposal => "an accepted peace proposal",
        PeaceApplication => "a peace conference's outcome",
        CivilWarAnnex => "a civil war's resolution",
        Integration => "integration at the lowest autonomy",
        BorderWarAnnex | BorderWarAnnexSecond | StateBorderWar | StateBorderWarSecond => "a border war",
        PeaceAnnex => "a peace conference annexing a loser left without states",
        AnnexEffect => "an annex_country effect",
        TransferStateToAnnex | TransferStateToEffect => "a transfer_state_to effect",
        TransferStateAnnex | TransferStateEffect => "a transfer_state effect",
        ReleasePuppetEffect => "a release_puppet effect",
        ReleasePuppetOnControlledEffect => "a release_puppet_on_controlled effect",
        ReleaseEffect => "a release effect",
        ReleaseOnControlledEffect => "a release_on_controlled effect",
        ReleaseAutonomyEffect => "a release_autonomy effect",
        ReleaseCommand => "a release command",
        StateOwnerFix => "the owner and controller consistency fix",
        SetStateOwnerEffect | SetStateOwnerToEffect => "a state owner effect",
        StatePeaceWinner => "a peace conference giving a winner its state",
        StateDaily => "the daily state update",
        StateRead => "loading a save",
        StateCivilWar | StateCivilWarSecond | StateCivilWarTransfer => "a civil war",
        StatePeaceLiberated => "a peace conference liberating a country",
        StateRelease => "a release",
        StatePeaceBeneficiary => "a peace conference giving a beneficiary its state",
        StateImpassable => "an impassable state following its neighbours",
        StateHistory => "a history owner change",
        Decision | TargetedDecision => "a decision",
        DecisionTimeout => "a decision timing out",
        ScriptedDiplomacy => "a scripted diplomatic action",
        OnAction => "an on_action",
    })
}

fn route_note(route: i64) -> Option<&'static str> {
    match route {
        20..=29 => Some("against every enemy of the ally's side"),
        30..=39 => Some("with a truce"),
        50..=59 => Some("taking over its units"),
        _ => None,
    }
}

fn join_reason(code: i64) -> String {
    match code {
        0 => "war".to_owned(),
        1 => "puppet".to_owned(),
        2 => "ally".to_owned(),
        3 => "asked to join".to_owned(),
        4 => "guarantee".to_owned(),
        5 => "not applicable".to_owned(),
        other => format!("native reason {other}"),
    }
}

fn words(text: &str) -> TextValue {
    Text::new(text).map_or_else(|_| TextValue::NotRecorded(reason(NO_TOKEN)), TextValue::Known)
}

fn partial(text: &str, why: &str) -> TextValue {
    match Text::new(text) {
        Ok(text) => TextValue::Partial { text, reason: reason(why), bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(reason(why)),
    }
}

fn utf8(bytes: &[u8]) -> Option<&str> {
    std::str::from_utf8(bytes).ok().filter(|text| !text.is_empty())
}

fn not_applicable(why: &str) -> Cell {
    Cell::Value(Value::NotApplicable(reason(why)))
}

fn figure(value: Fixed) -> Cell {
    Cell::Value(Value::known(value))
}

fn unrecorded(why: &str) -> Cell {
    Cell::Value(Value::NotRecorded(reason(why)))
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Party {
    Held(u32),
    Nobody,
    Unheld(String),
}

impl Party {
    fn cell(&self) -> Cell {
        match self {
            Party::Held(slot) => Cell::Int(i64::from(*slot)),
            Party::Nobody => Cell::Text(TextValue::NotApplicable(reason(NO_ROLE))),
            Party::Unheld(why) => Cell::Text(TextValue::NotRecorded(reason(why))),
        }
    }

    fn slot(&self) -> Option<u32> {
        match self {
            Party::Held(slot) => Some(*slot),
            _ => None,
        }
    }
}

struct Occurrence {
    date: i32,
    kind: TextValue,
    category: &'static str,
    event: TextValue,
    parties: [Party; 2],
    involved: Vec<u32>,
    details: Vec<Detail>,
}

struct Detail {
    hour: i32,
    what: &'static str,
    text: TextValue,
    party: Option<Party>,
    amount: Cell,
}

impl Detail {
    fn text(hour: i32, what: &'static str, text: TextValue) -> Self {
        Self { hour, what, text, party: None, amount: not_applicable(NOT_A_FIGURE) }
    }

    fn amount(hour: i32, what: &'static str, amount: Cell) -> Self {
        Self { hour, what, text: TextValue::NotApplicable(reason(NOT_AN_EFFECT)), party: None, amount }
    }
}

struct FeedFields {
    hour: usize,
    read: usize,
    kind: usize,
    actor_id: usize,
    actor_slot: usize,
    target_id: usize,
    target_slot: usize,
    route: usize,
    within: usize,
    conference: usize,
    state: usize,
    ally_id: usize,
    ally_slot: usize,
    reason: usize,
    flags: usize,
    token: usize,
    option: usize,
    country_target: usize,
    days: usize,
    dated: usize,
    coverage: usize,
    refusals: usize,
    failure: usize,
    presentation: usize,
}

impl FeedFields {
    fn new() -> Self {
        let f = |name: &str| fold::column(TableId::FeedEvents, name);
        Self {
            hour: f("hour"),
            read: f("read_hour"),
            kind: f("kind"),
            actor_id: f("actor_id"),
            actor_slot: f("actor_slot"),
            target_id: f("target_id"),
            target_slot: f("target_slot"),
            route: f("route"),
            within: f("within"),
            conference: f("conference"),
            state: f("state"),
            ally_id: f("ally_id"),
            ally_slot: f("ally_slot"),
            reason: f("reason"),
            flags: f("flags"),
            token: f("token"),
            option: f("option"),
            country_target: f("country_target"),
            days: f("days"),
            dated: f("dated"),
            coverage: f("coverage"),
            refusals: f("refusals"),
            failure: f("failure"),
            presentation: f("presentation"),
        }
    }
}

struct StrikeFields {
    hour: usize,
    launcher: usize,
    nuke_type: usize,
    province: usize,
    state: usize,
    owner: usize,
    war_support: usize,
    units: usize,
    equipment: usize,
    refusals: usize,
    wings: usize,
}

impl StrikeFields {
    fn new() -> Self {
        let f = |name: &str| fold::column(TableId::NuclearStrikes, name);
        Self {
            hour: f("hour"),
            launcher: f("launcher"),
            nuke_type: f("nuke_type"),
            province: f("province"),
            state: f("state"),
            owner: f("owner"),
            war_support: f("war_support"),
            units: f("units"),
            equipment: f("equipment"),
            refusals: f("refusals"),
            wings: f("wings"),
        }
    }
}

pub struct Feed {
    out: LogOut,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    holding: Holding,
    lexicon: Lexicon,
    feed: FeedFields,
    strike: StrikeFields,
    seen: HashSet<u128>,
    struck: HashSet<u128>,
    next: u64,
    first: Option<i32>,
}

impl Feed {
    fn new(facts: &Facts) -> Self {
        Self {
            out: LogOut::new(&FEED_LOG),
            names: Arc::clone(&facts.names),
            definitions: Arc::clone(&facts.definitions),
            holding: Holding::default(),
            lexicon: Lexicon::default(),
            feed: FeedFields::new(),
            strike: StrikeFields::new(),
            seen: HashSet::new(),
            struck: HashSet::new(),
            next: 0,
            first: None,
        }
    }

    fn reset(&mut self) {
        self.holding = Holding::default();
        self.lexicon.forget();
        self.seen.clear();
        self.struck.clear();
        self.next = 0;
        self.first = None;
    }

    fn party(&self, slot: Option<i64>, id: Option<i64>, none: &str) -> Party {
        let id = id.and_then(|id| u32::try_from(id).ok()).filter(|&id| id != 0);
        match slot.and_then(|slot| u32::try_from(slot).ok()) {
            Some(TagHolderRow::NONE) => return Party::Nobody,
            Some(slot) if self.holding.held(slot) => return Party::Held(slot),
            _ => {}
        }
        match id {
            Some(id) => match self.holding.slots_of_id(id).find(|&slot| self.holding.held(slot)) {
                Some(slot) => Party::Held(slot),
                None => Party::Unheld(format!("No country held the recorded country {id} at this hour")),
            },
            None => match slot.and_then(|slot| u32::try_from(slot).ok()) {
                Some(slot) => Party::Unheld(format!("No country held slot {slot} at this hour")),
                None => Party::Unheld(none.to_owned()),
            },
        }
    }

    fn country(&self, country: Option<std::io::Result<EventFeedCountry>>, role: &str) -> Party {
        match country {
            None => Party::Unheld(format!("The {role} was not recorded")),
            Some(Err(error)) => Party::Unheld(format!("The {role} does not decode: {error}")),
            Some(Ok(country)) if country.id == 0 => Party::Unheld(format!("The recording names no {role}")),
            Some(Ok(country)) => self.party(None, Some(i64::from(country.id)), role),
        }
    }

    fn state_name(&self, state: u32) -> TextValue {
        let fallback = format!("State {state}");
        match self.definitions.state(state) {
            Ok(Some(defined)) => match defined.name_key {
                Ok(key) => match self.names.text(&key) {
                    TextValue::Known(text) => TextValue::Known(text),
                    TextValue::Partial { reason: why, .. } | TextValue::NotRecorded(why) | TextValue::NotApplicable(why) | TextValue::Pending(why) => partial(&fallback, why.as_str()),
                },
                Err(why) => partial(&fallback, &why),
            },
            Ok(None) => partial(&fallback, "The state is not defined in the recording's content"),
            Err(why) => partial(&fallback, &why),
        }
    }

    fn incomplete(&self, events: &In<'_>, at: u32) -> Option<String> {
        let f = &self.feed;
        let read = events.number(f.read, at).unwrap_or_default();
        let coverage = events.number(f.coverage, at);
        let refused = events.number(f.refusals, at).and_then(|bits| u8::try_from(bits).ok()).unwrap_or(0);
        let failure = events.text(f.failure, at).and_then(utf8).map(str::to_owned);
        let mut parts = Vec::new();
        if coverage != Some(i64::from(EventFeedCoverage::Complete as u32)) {
            let how = if coverage == Some(i64::from(EventFeedCoverage::Partial as u32)) { "read in part" } else { "unavailable" };
            parts.push(match &failure {
                Some(failure) => format!("Feed events {how} at read {read}: {failure}; missing rows do not prove no event occurred"),
                None => format!("Feed events {how} at read {read}; missing rows do not prove no event occurred"),
            });
        }
        for (family, name) in SCRIPT_FAMILY_NAMES {
            if refused & family as u8 != 0 {
                parts.push(format!("{name}: the interval ending at read {read} has unobserved writers"));
            }
        }
        (!parts.is_empty()).then(|| parts.join("; "))
    }

    fn native(&self, events: &In<'_>, at: u32, kind: u8, date: i32) -> Occurrence {
        let f = &self.feed;
        let n = |column: usize| events.number(column, at);
        let actor = self.party(n(f.actor_slot), n(f.actor_id), "The recording names no acting country");
        let target = self.party(n(f.target_slot), n(f.target_id), "The recording names no target country");
        let mut details = Vec::new();
        let route = n(f.route);
        if let Some(how) = route.and_then(route_words) {
            details.push(Detail::text(date, "How", words(how)));
        }
        if let Some(within) = n(f.within).and_then(route_words) {
            details.push(Detail::text(date, "Within", words(within)));
        }
        if let Some(conference) = n(f.conference) {
            details.push(Detail::text(date, "Peace conference", words(&format!("Conference {conference}"))));
        }
        if let Some(state) = n(f.state).and_then(|state| u32::try_from(state).ok()) {
            details.push(Detail::text(date, "State", self.state_name(state)));
        }
        let ally = (n(f.ally_slot).is_some() || n(f.ally_id).is_some()).then(|| self.party(n(f.ally_slot), n(f.ally_id), "The recording names no ally"));
        if let Some(ally) = &ally {
            details.push(Detail { party: Some(ally.clone()), ..Detail::text(date, "Ally", TextValue::NotApplicable(reason(NOT_AN_EFFECT))) });
        }
        if let Some(code) = n(f.reason) {
            details.push(Detail::text(date, "Reason", words(&join_reason(code))));
        }
        if n(f.flags).is_some_and(|flags| flags & 1 != 0)
            && let Some(note) = route.and_then(route_note)
        {
            details.push(Detail::text(date, "Note", words(note)));
        }
        let mut involved: Vec<u32> = [actor.slot(), target.slot(), ally.as_ref().and_then(Party::slot)].into_iter().flatten().collect();
        involved.sort_unstable();
        involved.dedup();
        Occurrence { date, kind: words(label(kind).unwrap_or("Recorded event")), category: category(kind), event: TextValue::NotApplicable(reason(NO_ITEM)), parties: [actor, target], involved, details }
    }

    fn derived(&self, events: &In<'_>, at: u32, kind: u8, read: i32) -> Occurrence {
        let f = &self.feed;
        let n = |column: usize| events.number(column, at);
        let actor = self.party(n(f.actor_slot), n(f.actor_id), "The recording names no country");
        let target = if kind == FeedEventRow::GUARANTEE_GRANTED { self.party(n(f.target_slot), n(f.target_id), "The recording names no guaranteed country") } else { Party::Nobody };
        let mut details = Vec::new();
        if let Some(dated) = n(f.dated).and_then(|dated| i32::try_from(dated).ok()) {
            let what = if kind == FeedEventRow::CEASED_TO_EXIST { "Last read with states" } else { "Recorded start" };
            details.push(Detail::text(dated, what, partial(&format!("Hour {dated}"), DATED_FROM_READ)));
        }
        let mut involved: Vec<u32> = [actor.slot(), target.slot()].into_iter().flatten().collect();
        involved.sort_unstable();
        involved.dedup();
        Occurrence { date: read, kind: words(label(kind).unwrap_or("Recorded event")), category: category(kind), event: TextValue::NotApplicable(reason(NO_ITEM)), parties: [actor, target], involved, details }
    }

    fn scripted(&self, events: &In<'_>, at: u32, kind: u8, date: i32) -> Occurrence {
        let f = &self.feed;
        let n = |column: usize| events.number(column, at);
        let token = events.text(f.token, at).and_then(utf8).map(str::to_owned);
        let decision = (code::DECISION_SELECTED..=code::DECISION_COMPLETED).contains(&kind);
        let event = match (&token, decision) {
            (Some(token), true) => partial(token, DECISION_NAME),
            (Some(token), false) => partial(token, EVENT_NAME),
            (None, _) => TextValue::NotRecorded(reason(NO_TOKEN)),
        };
        let actor = self.party(n(f.actor_slot), n(f.actor_id), "The recording names no acting country");
        let target = self.party(n(f.target_slot), n(f.target_id), "The recording names no target country");
        let mut details = Vec::new();
        let parties = if decision {
            let aimed = match n(f.country_target).filter(|&id| id != 0) {
                Some(id) => self.party(None, Some(id), "The recording names no target country"),
                None => target,
            };
            let aimed = if aimed.slot().is_some() && aimed == actor { Party::Nobody } else { aimed };
            if let Some(token) = &token {
                let category = match self.definitions.decision(token) {
                    Ok(Some(decision)) => self.names.text(&decision.category),
                    Ok(None) => TextValue::NotRecorded(reason("The decision is not defined in the recording's content")),
                    Err(why) => TextValue::NotRecorded(reason(&why)),
                };
                details.push(Detail::text(date, "Decision category", category));
            }
            if matches!(kind, code::DECISION_SELECTED | code::MISSION_ACTIVATED)
                && let Some(days) = n(f.days).filter(|&days| days > 0)
            {
                details.push(Detail::amount(date, "Timer, days", figure(Fixed::from(days))));
            }
            [actor, aimed]
        } else if kind == code::EVENT_OPTION {
            let chosen = match n(f.option).filter(|&option| option >= 0) {
                Some(option) => words(&format!("Option {}", option + 1)),
                None => TextValue::NotRecorded(reason(NO_OPTION)),
            };
            details.push(Detail::text(date, "Chosen option", chosen));
            [actor, Party::Nobody]
        } else {
            let receiver = if target == Party::Nobody { actor } else { target };
            [receiver, Party::Nobody]
        };
        let mut involved: Vec<u32> = parties.iter().filter_map(Party::slot).collect();
        involved.sort_unstable();
        involved.dedup();
        Occurrence { date, kind: words(label(kind).unwrap_or("Recorded event")), category: category(kind), event, parties, involved, details }
    }

    fn window(&self, events: &In<'_>, at: u32, date: i32) -> Occurrence {
        let f = &self.feed;
        let n = |column: usize| events.number(column, at);
        let actor = self.party(n(f.actor_slot), n(f.actor_id), "The recording names no receiving country");
        let mut details = Vec::new();
        let event = match events.opaque::<Option<EventPresentation>>(f.presentation, at) {
            None | Some(Ok(None)) => TextValue::NotRecorded(reason(NO_PRESENTATION)),
            Some(Err(error)) => TextValue::NotRecorded(reason(&format!("The window's content does not decode: {error}"))),
            Some(Ok(Some(shown))) => {
                details.push(Detail::text(
                    date,
                    "Shown",
                    match shown.shown {
                        Some(true) => words("Shown"),
                        Some(false) => words("Hidden by the popup settings"),
                        None => TextValue::NotRecorded(reason("Whether the window was shown was not recorded")),
                    },
                ));
                if shown.rebuild {
                    details.push(Detail::text(date, "Rebuilt", words("Built again by an interface reload")));
                }
                match &shown.description {
                    Recorded::Value(text) => {
                        if let Some(text) = utf8(text) {
                            details.push(Detail::text(date, "Description", words(text)));
                        }
                    }
                    Recorded::NotRecorded => details.push(Detail::text(date, "Description", TextValue::NotRecorded(reason("The window's description was not recorded")))),
                }
                match &shown.options {
                    Recorded::Value(options) => {
                        for option in options {
                            let label = option.label.as_deref().and_then(utf8).map_or_else(|| TextValue::NotRecorded(reason("The option's label was not recorded")), words);
                            let what = if option.ordinal.is_some() { "Option offered" } else { "Fallback button" };
                            details.push(Detail::text(date, what, label));
                        }
                    }
                    Recorded::NotRecorded => details.push(Detail::text(date, "Option offered", TextValue::NotRecorded(reason("The offered options were not recorded")))),
                }
                let token = match &shown.token {
                    Recorded::Value(token) => utf8(token).map(str::to_owned),
                    Recorded::NotRecorded => None,
                };
                match (&shown.title, token) {
                    (Recorded::Value(title), _) if utf8(title).is_some() => words(utf8(title).unwrap_or_default()),
                    (_, Some(token)) => partial(&token, "The window's title was not recorded; shown by the event's key"),
                    _ => TextValue::NotRecorded(reason("The window's title was not recorded")),
                }
            }
        };
        let involved = actor.slot().into_iter().collect();
        Occurrence { date, kind: words(label(FeedEventRow::WINDOW_PRESENTED).unwrap_or("Event window")), category: POLITICS, event, parties: [actor, Party::Nobody], involved, details }
    }

    fn weapon(&self, tokens: &In<'_>, nuke_type: Option<i64>) -> TextValue {
        let Some(ordinal) = nuke_type.and_then(|ordinal| u32::try_from(ordinal).ok()) else { return TextValue::NotRecorded(reason("The strike's nuclear type was not recorded")) };
        let Some(token) = game_model::nukes::type_token(ordinal) else { return TextValue::NotRecorded(reason(&format!("Nuclear type {ordinal} is not one the game names"))) };
        match self.lexicon.spelling(tokens, token) {
            Ok(Some(spelling)) => self.names.text(spelling),
            Ok(None) => TextValue::NotRecorded(reason(&format!("Nuclear type {ordinal}'s token has no recorded spelling"))),
            Err(why) => TextValue::NotRecorded(reason(&why)),
        }
    }

    fn strike(&self, strikes: &In<'_>, tokens: &In<'_>, at: u32) -> Option<Occurrence> {
        let f = &self.strike;
        let n = |column: usize| strikes.number(column, at);
        let date = i32::try_from(n(f.hour)?).ok()?;
        let state = n(f.state).and_then(|state| u32::try_from(state).ok()).unwrap_or(0);
        let launcher = self.country(strikes.opaque::<EventFeedCountry>(f.launcher, at), "launching country");
        let owner = if state == 0 { Party::Nobody } else { self.country(strikes.opaque::<EventFeedCountry>(f.owner, at), "struck state's owner") };
        let mut details = Vec::new();
        if let Some(province) = n(f.province) {
            details.push(Detail::text(date, "Province", partial(&format!("Province {province}"), PROVINCE_NAME)));
        }
        details.push(Detail::text(date, "State", if state == 0 { TextValue::NotApplicable(reason(NO_STATE)) } else { self.state_name(state) }));
        let refusals = strikes.opaque::<Vec<NuclearStrikeRefusal>>(f.refusals, at);
        let refused = |part: NuclearStrikePart, words: &str| -> Option<String> {
            match &refusals {
                None => Some(format!("The strike's refusals were not recorded, so its {words} cannot be proven complete")),
                Some(Err(error)) => Some(format!("The strike's refusals do not decode: {error}")),
                Some(Ok(list)) => {
                    let found: Vec<String> = list.iter().filter(|refusal| refusal.part == part).map(|refusal| format!("{} ({}×)", String::from_utf8_lossy(&refusal.reason), refusal.count)).collect();
                    (!found.is_empty()).then(|| format!("The strike's {words} were not recorded in full: {}", found.join("; ")))
                }
            }
        };
        let decoded = |what: &str, value: Option<std::io::Result<i64>>| -> Cell {
            match value {
                None => unrecorded(&format!("The strike's {what} were not recorded")),
                Some(Err(error)) => unrecorded(&format!("The strike's {what} do not decode: {error}")),
                Some(Ok(sum)) => Cell::Value(Value::known(Fixed::from(sum))),
            }
        };
        let units = strikes.opaque::<Vec<NuclearUnitDamage>>(f.units, at);
        let wings = strikes.opaque::<Vec<NuclearWingLoss>>(f.wings, at);
        let units_hit = match refused(NuclearStrikePart::Units, "units") {
            Some(why) => unrecorded(&why),
            None => decoded("units", units.as_ref().map(|units| units.as_ref().map(|units| i64::try_from(units.len()).unwrap_or(i64::MAX)).map_err(|e| std::io::Error::other(e.to_string())))),
        };
        details.push(Detail::amount(date, "Units hit", units_hit));
        let manpower = match refused(NuclearStrikePart::Units, "units").or_else(|| refused(NuclearStrikePart::Equipment, "equipment")) {
            Some(why) => unrecorded(&why),
            None => match (&units, &wings) {
                (Some(Ok(units)), Some(Ok(wings))) => {
                    let lost: i64 = units.iter().map(|unit| unit.manpower_before.saturating_sub(unit.manpower_after)).chain(wings.iter().map(|wing| wing.manpower_before.saturating_sub(wing.manpower_after))).fold(0i64, i64::saturating_add);
                    figure(Fixed::from(lost))
                }
                (Some(Err(error)), _) | (_, Some(Err(error))) => unrecorded(&format!("The strike's units or air crews do not decode: {error}")),
                _ => unrecorded("The strike's units or air crews were not recorded"),
            },
        };
        details.push(Detail::amount(date, "Manpower lost", manpower));
        let equipment = match refused(NuclearStrikePart::Equipment, "equipment losses") {
            Some(why) => unrecorded(&why),
            None => match strikes.opaque::<Vec<NuclearEquipmentLoss>>(f.equipment, at) {
                Some(Ok(losses)) => {
                    let raw = losses.iter().map(|loss| loss.amount_raw).fold(0i64, i64::saturating_add);
                    Fixed::from_i64(raw, 5).map_or_else(|_| unrecorded("The strike's equipment losses are too large to give exactly"), figure)
                }
                Some(Err(error)) => unrecorded(&format!("The strike's equipment losses do not decode: {error}")),
                None => unrecorded("The strike's equipment losses were not recorded"),
            },
        };
        details.push(Detail::amount(date, "Equipment lost", equipment));
        let support = match refused(NuclearStrikePart::WarSupport, "war support changes") {
            Some(why) => unrecorded(&why),
            None => match strikes.opaque::<Vec<NuclearWarSupport>>(f.war_support, at) {
                Some(Ok(changes)) => {
                    let raw = changes.iter().map(|change| change.after_raw.saturating_sub(change.before_raw)).fold(0i64, i64::saturating_add);
                    Fixed::from_i64(raw, 3).map_or_else(|_| unrecorded("The strike's war support change is too large to give exactly"), figure)
                }
                Some(Err(error)) => unrecorded(&format!("The strike's war support changes do not decode: {error}")),
                None => unrecorded("The strike's war support changes were not recorded"),
            },
        };
        details.push(Detail::amount(date, "War support change, percentage points", support));
        details.push(Detail::amount(date, "Building levels destroyed", unrecorded(&refused(NuclearStrikePart::Buildings, "building damage").map_or_else(|| BUILDING_LEVELS.to_owned(), |why| format!("{BUILDING_LEVELS}; {why}")))));
        let mut involved: Vec<u32> = [launcher.slot(), owner.slot()].into_iter().flatten().collect();
        involved.sort_unstable();
        involved.dedup();
        Some(Occurrence { date, kind: words(NUCLEAR_STRIKE), category: WARS_PEACE, event: self.weapon(tokens, n(f.nuke_type)), parties: [launcher, owner], involved, details })
    }

    fn feed_rows(&mut self, events: &In<'_>, at_hour: i32, first: i32, born: &mut Vec<(u128, Occurrence)>, dark: &mut Vec<String>) {
        let mut rows = if events.whole { events.rows() } else { events.touched() };
        rows.sort_unstable_by_key(|&(_, key)| key);
        for (at, key) in rows {
            if !self.seen.insert(key) {
                continue;
            }
            let f = &self.feed;
            let Some(kind) = events.number(f.kind, at).and_then(|kind| u8::try_from(kind).ok()) else { continue };
            let Some(read) = events.number(f.read, at).and_then(|read| i32::try_from(read).ok()) else { continue };
            if read < first {
                continue;
            }
            let date = events.number(f.hour, at).and_then(|hour| i32::try_from(hour).ok()).map_or(at_hour, |hour| hour.min(at_hour));
            let occurrence = match kind {
                FeedEventRow::READ_INCOMPLETE => {
                    dark.extend(self.incomplete(events, at));
                    continue;
                }
                FeedEventRow::WINDOWS_UNRECORDED => {
                    let failure = events.text(f.failure, at).and_then(utf8).unwrap_or("no reason recorded");
                    dark.push(format!("Event windows were not recorded from read {read}: {failure}"));
                    continue;
                }
                0..=7 => self.native(events, at, kind, date),
                FeedEventRow::CEASED_TO_EXIST | FeedEventRow::GUARANTEE_GRANTED => self.derived(events, at, kind, read),
                code::SCRIPT_EVENT..=code::DECISION_COMPLETED => self.scripted(events, at, kind, date),
                FeedEventRow::WINDOW_PRESENTED => self.window(events, at, date),
                _ => continue,
            };
            born.push((key, occurrence));
        }
    }

    fn strike_rows(&mut self, strikes: &In<'_>, tokens: &In<'_>, born: &mut Vec<(u128, Occurrence)>) {
        let mut rows = if strikes.whole { strikes.rows() } else { strikes.touched() };
        rows.sort_unstable_by_key(|&(_, key)| key);
        for (at, key) in rows {
            if !self.struck.insert(key) {
                continue;
            }
            if let Some(occurrence) = self.strike(strikes, tokens, at) {
                born.push((key, occurrence));
            }
        }
    }

    fn emit(&mut self, occurrence: Occurrence) {
        let id = self.next;
        self.next += 1;
        let blank = || not_applicable(NOT_AN_EFFECT);
        let cells = vec![
            Cell::Int(i64::from(occurrence.date)),
            Cell::Text(occurrence.kind),
            Cell::Text(words(occurrence.category)),
            Cell::Text(occurrence.event),
            occurrence.parties[0].cell(),
            occurrence.parties[1].cell(),
            not_applicable(NOT_A_FIGURE),
            Cell::Empty,
        ];
        let children = occurrence
            .details
            .into_iter()
            .map(|detail| Child {
                hour: detail.hour,
                cells: vec![Cell::Int(i64::from(detail.hour)), Cell::Text(words(detail.what)), blank(), Cell::Text(detail.text), detail.party.map_or_else(blank, |party| party.cell()), blank(), detail.amount, Cell::Empty],
            })
            .collect();
        let index = occurrence.involved.into_iter().map(|slot| (column::COUNTRY as u8, u64::from(slot))).collect();
        self.out.born(Birth { id, index, cells, children });
    }
}

impl Stream for Feed {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        if at.fresh {
            self.reset();
        }
        let first = *self.first.get_or_insert(at.hour);
        self.holding.update(&at.input(0), &at.input(1));
        let events = at.input(FEED);
        let strikes = at.input(STRIKES);
        let tokens = at.input(TOKENS);
        self.lexicon.hour(&tokens);
        if let Some(why) = self.holding.refused() {
            self.out.dark(Dark::Blind(Arc::from(format!("Who holds each tag is not known at this hour: {why}"))));
            return;
        }
        let mut dark = Vec::new();
        let mut born = Vec::new();
        if events.complete() {
            self.feed_rows(&events, at.hour, first, &mut born, &mut dark);
        } else {
            dark.push(format!("Feed events are not known at this hour: {}", events.refusal(TableId::FeedEvents)));
        }
        if strikes.complete() {
            self.strike_rows(&strikes, &tokens, &mut born);
        } else {
            dark.push(format!("Nuclear strikes are not known at this hour: {}", strikes.refusal(TableId::NuclearStrikes)));
        }
        if dark.is_empty() {
            self.out.lit();
        } else {
            dark.dedup();
            self.out.dark(Dark::Blind(Arc::from(dark.join("; "))));
        }
        born.sort_by_key(|(key, occurrence)| (occurrence.date, *key));
        for (_, occurrence) in born {
            self.emit(occurrence);
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour);
        self.reset();
        self.out.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }
}
