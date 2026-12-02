use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dataset::definitions::{Definitions, LEXICON, Lexicon};
use dataset::fold::{self, HOLDER_TABLES, Holder, Holding, Hour, In, Input, Seed};
use dataset::log::{Amendment, Birth, Child, IndexAdd, LogOut};
use dataset::rows::reason;
use dataset::stream::Dark;
use dataset::tenures::Tenures;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Instance, Kind, Names, Shape, Stream, StreamDataset};
use game_model::decisions::{self, CostAccumulator, CostReading, CurrencyCost, Lifecycle};
use game_model::factions as faction_rules;
use game_model::guarantees;
use game_model::nuclear_strikes;
use game_model::special_projects::{self, HistoryEntry};
use game_model::subjects::{self, SubjectRelation};
use game_model::war_transitions::{
    self, ATTACKING_LINK_MISSING, CapitulationReading, DEFENDING_LINK_MISSING, MissingParty, NativeParty, NativeWarEnd, WarEnd, WarParty, WarRelation,
};
use replay_data::event_feed_rows::{EventFeedCountry, EventFeedCoverage, EventFeedRoute, EventPresentation, SCRIPT_FAMILY_NAMES};
use replay_data::rows::{
    FeedEventRow, NuclearBuildingDamage, NuclearEquipmentLoss, NuclearStrikePart, NuclearStrikeRefusal, NuclearUnitDamage, NuclearWarSupport, NuclearWingLoss, Recorded, TableId, TagHolderRow,
};
use widget_core::model::Cell;
use widget_core::{Bound, Fixed, Text, TextValue, Value};

use crate::feed_logs::{self, APPEARANCE_FIELDS, DecodedHistory, HISTORY_FIELDS, HistoryReader, LookTracker, NO_TOKEN, PARTY_FIELDS};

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
pub const MILESTONES: &str = "Milestones";

pub const WAR_STARTED: &str = "War started";
pub const CAPITULATED: &str = "Capitulated";
pub const PEACE: &str = "Peace";
pub const FACTION_JOINED: &str = "Joined faction";
pub const FACTION_LEFT: &str = "Left faction";
pub const BECAME_SUBJECT: &str = "Became subject";
pub const PROJECT_FINISHED: &str = "Project finished";
pub const NUCLEAR_STRIKE: &str = "Nuclear strike";

pub const NO_ITEM: &str = "This kind of event names no item";
pub const NO_ROLE: &str = "No country in this role";
pub const NOT_AN_EFFECT: &str = "Not applicable to an event's detail";
pub const NOT_A_FIGURE: &str = "This detail is not a figure";
pub const NO_STATE: &str = "The struck province has no state, so no owner";
pub const NO_PRESENTATION: &str = "The window's content was not recorded";
pub const DATED_FROM_READ: &str = "Dated at the read that saw it; the recording dates its start separately";
pub const GUARANTEE_TAGS_DIFFERED: &str = "Dated at the read that saw it because both countries did not hold the same tags at the recorded start";

const FACTION_NO_ROW: &str = "Factions holds no row for this faction at this hour, so it is shown by its id";
const FACTION_NOT_TEXT: &str = "The faction's recorded name is not text";
const FACTION_NO_NAME: &str = "The game stored no name and no template for this faction";
const FACTION_EMPTY_TEMPLATE: &str = "The faction's template in the recording's content gives it no name";
const NO_LINK: &str = "Country link was not recorded at this hour";
const NO_COUNTRY: &str = "Country was not recorded in the countries table at this hour";

const PROJECTS_TABLE: u32 = TableId::Projects.index() as u32;
const HISTORY_TABLE: u32 = TableId::ProjectHistory.index() as u32;

const FEED_FIELDS: [&str; 30] = [
    "hour",
    "read_hour",
    "kind",
    "actor_reference",
    "actor_id",
    "actor_slot",
    "target_reference",
    "target_id",
    "target_slot",
    "route",
    "within",
    "conference",
    "state",
    "ally_id",
    "ally_slot",
    "reason",
    "flags",
    "token",
    "instance",
    "option",
    "country_target",
    "lifecycle",
    "days",
    "dated",
    "political_power",
    "command_power",
    "coverage",
    "refusals",
    "failure",
    "presentation",
];
const STRIKE_FIELDS: [&str; 12] = [
    "hour",
    "launcher",
    "nuke_type",
    "province",
    "state",
    "owner",
    "war_support",
    "buildings",
    "units",
    "equipment",
    "refusals",
    "wings",
];
const COUNTRY_FIELDS: [&str; 1] = ["canonical_slot"];
const LINK_FIELDS: [&str; 1] = ["canonical_slot"];
const WAR_FIELDS: [&str; 3] = ["start_hour", "end_hour", "first_was_instigator"];
const CAPITULATION_FIELDS: [&str; 2] = ["capitulated", "capitulated_hour"];
const FACTION_FIELDS: [&str; 2] = ["name", "template_token"];
const FACTION_MEMBER_FIELDS: [&str; 1] = ["faction"];
const SUBJECT_FIELDS: [&str; 3] = ["start_hour", "end_hour", "cancel"];
const SLICE_FIELDS: [&str; 1] = ["sample_hour"];
const PROJECT_FIELDS: [&str; 3] = ["definition_id", "state.current_offset", "state.not_completed"];
const PROJECT_HISTORY_FIELDS: [&str; 3] = ["prototype_reward_handle", "option_handle", "date"];

const FEED: usize = HOLDER_TABLES.len();
const STRIKES: usize = FEED + 1;
const TOKENS: usize = FEED + 2;
const COUNTRIES: usize = FEED + 3;
const LINKS: usize = FEED + 4;
const WARS: usize = FEED + 5;
const CAPITULATIONS: usize = FEED + 6;
const FACTIONS: usize = FEED + 7;
const FACTION_MEMBERS: usize = FEED + 8;
const SUBJECTS: usize = FEED + 9;
const SLICES: usize = FEED + 10;
const PROJECTS: usize = FEED + 11;
const PROJECT_HISTORY: usize = FEED + 12;
const APPEARANCE: usize = FEED + 13;
const PARTIES: usize = FEED + 14;
const HISTORY: usize = FEED + 15;

const INPUTS: [Input; 18] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::FeedEvents, columns: &FEED_FIELDS, keyed: false },
    Input { table: TableId::NuclearStrikes, columns: &STRIKE_FIELDS, keyed: false },
    LEXICON,
    Input { table: TableId::Countries, columns: &COUNTRY_FIELDS, keyed: false },
    Input { table: TableId::CountryLinks, columns: &LINK_FIELDS, keyed: true },
    Input { table: TableId::WarRelations, columns: &WAR_FIELDS, keyed: false },
    Input { table: TableId::Capitulation, columns: &CAPITULATION_FIELDS, keyed: false },
    Input { table: TableId::Factions, columns: &FACTION_FIELDS, keyed: true },
    Input { table: TableId::FactionMembers, columns: &FACTION_MEMBER_FIELDS, keyed: false },
    Input { table: TableId::Subjects, columns: &SUBJECT_FIELDS, keyed: false },
    Input { table: TableId::SliceReads, columns: &SLICE_FIELDS, keyed: true },
    Input { table: TableId::Projects, columns: &PROJECT_FIELDS, keyed: true },
    Input { table: TableId::ProjectHistory, columns: &PROJECT_HISTORY_FIELDS, keyed: false },
    Input { table: TableId::CountryAppearance, columns: &APPEARANCE_FIELDS, keyed: true },
    Input { table: TableId::PoliticalParties, columns: &PARTY_FIELDS, keyed: false },
    Input { table: TableId::EventFeedHistory, columns: &HISTORY_FIELDS, keyed: true },
];

pub static FEED_LOG: Descriptor = Descriptor {
    name: "politics.feed",
    version: 1,
    title: "Event feed",
    shape: Shape::Log,
    key: "One occurrence for every dated event the recording holds or derives of the kinds the feed lists: native war, peace, annexation, release, state and guarantee events, country or news events fired, options chosen, decisions, event windows, nuclear strikes, war starts, capitulations, inferred peace (amended when a late native peace arrives), faction joins and departures, subject relations and finished special projects; its child rows are the event's recorded details",
    columns: &[
        ColumnSpec::new("date", CellKind::Value, "The game hour of the event; on a child row, the hour the detail is dated").label("Date"),
        ColumnSpec::new("kind", CellKind::Text, "What happened, as the feed words it; on a child row, which detail").label("Kind"),
        ColumnSpec::new("category", CellKind::Text, "Wars & peace, Diplomacy, Politics or Milestones; not applicable on a child row").label("Category"),
        ColumnSpec::new("event", CellKind::Text, "The event's item: a decision's or event's localised name from the recording's own content (or partial naming why), a window's recorded title, a nuclear weapon's localised name, a faction's name, or a special project's name; not applicable for a kind that names none; on a child row, the detail in words").label("Event"),
        ColumnSpec::new("actor", CellKind::Value, "The acting country's holder slot at the event's hour; on a child row, the country the detail names; not applicable naming why, or not recorded naming why").label("Country"),
        ColumnSpec::new("target", CellKind::Value, "The target country's holder slot at the event's hour; not applicable naming why, or not recorded naming why").label("Target"),
        ColumnSpec::new("amount", CellKind::Value, "On a child row, the detail's figure in the unit its kind names; not recorded naming why; not applicable where the detail is no figure").label("Amount"),
        ColumnSpec::new("country", CellKind::Value, "Every holder slot the event involves: the column a view filters on").indexed(),
        ColumnSpec::new("art", CellKind::Art, "The decision icon or event picture sprite handle from the recording's own definitions; empty for other kinds or when absent or refused").label("Icon"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "An hour whose holders are not known is dark and emits no events; an hour where any input table (feed events, nuclear strikes, countries, country links, war relations, capitulation, factions, faction members, subjects, slice reads, projects or project history) is not complete is dark and skips only the kinds that need it; an hour whose feed read in part (a recorded incomplete read or refused script families), whose event windows were not recorded, or whose inferred peace or unattributed war/capitulation/subject transition could not be resolved is dark and still lists proven events; an hour no session recorded is dark; a country no slot holds is not recorded naming why; when country appearance, political parties or event feed history are unavailable at the hour, affected decision names and mission lifecycle details are marked partial or not recorded naming why",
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
    pub const ART: usize = 8;
}

mod source_order {
    pub const FEED: u8 = 0;
    pub const STRIKE: u8 = 1;
    pub const WAR_START: u8 = 2;
    pub const CAPITULATION: u8 = 3;
    pub const PEACE: u8 = 4;
    pub const FACTION: u8 = 5;
    pub const SUBJECT: u8 = 6;
    pub const PROJECT: u8 = 7;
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
        code::WAR_ENDED => PEACE,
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

fn faction_text(faction: u64, stored: Option<&[u8]>, template: Option<Result<Option<String>, String>>) -> TextValue {
    let shown = |why: &str| partial(&format!("Faction {faction}"), why);
    if let Some(name) = stored.filter(|name| !name.is_empty()) {
        return std::str::from_utf8(name).ok().and_then(|name| Text::new(name).ok()).map_or_else(|| shown(FACTION_NOT_TEXT), TextValue::Known);
    }
    match template {
        None => shown(FACTION_NO_ROW),
        Some(Ok(None)) => shown(FACTION_NO_NAME),
        Some(Ok(Some(name))) => Text::new(name).map_or_else(|_| shown(FACTION_EMPTY_TEMPLATE), TextValue::Known),
        Some(Err(why)) => shown(&why),
    }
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
    art: Cell,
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

struct BornEntry {
    order: (u8, u128),
    occurrence: Occurrence,
    inferred_peace: Option<WarEnd>,
}

struct AmendEntry {
    born: i32,
    id: u64,
    prior_index: Vec<u64>,
    occurrence: Occurrence,
}

struct InferredPeace {
    born: i32,
    id: u64,
    end: WarEnd,
    prior_index: Vec<u64>,
    superseded: bool,
}

struct WarHourState {
    links: HashMap<u32, u32>,
    country_slot: HashMap<u32, u32>,
    slot_countries: HashMap<u32, Vec<u32>>,
    active: Vec<(u32, u32)>,
    held_slots: HashSet<u32>,
}

impl WarHourState {
    fn resolve(&self, raw: u32) -> WarParty {
        war_transitions::resolve_war_party(
            raw,
            |r| self.links.get(&r).copied(),
            |slot, pref| self.slot_countries.get(&slot).and_then(|ids| war_transitions::country_for_slot(ids, pref)),
        )
    }

    fn slot_of(&self, party: &WarParty) -> Option<u32> {
        match party.id {
            Some(id) => self.country_slot.get(&id).copied(),
            None => self.links.get(&party.raw).copied(),
        }
    }
}

struct FactionHourState {
    members: BTreeMap<u32, u64>,
    names: HashMap<u64, TextValue>,
    parties: HashMap<u32, Party>,
}

struct FeedFields {
    hour: usize,
    read: usize,
    kind: usize,
    actor_reference: usize,
    actor_id: usize,
    actor_slot: usize,
    target_reference: usize,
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
    instance: usize,
    option: usize,
    country_target: usize,
    lifecycle: usize,
    days: usize,
    dated: usize,
    political_power: usize,
    command_power: usize,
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
            actor_reference: f("actor_reference"),
            actor_id: f("actor_id"),
            actor_slot: f("actor_slot"),
            target_reference: f("target_reference"),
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
            instance: f("instance"),
            option: f("option"),
            country_target: f("country_target"),
            lifecycle: f("lifecycle"),
            days: f("days"),
            dated: f("dated"),
            political_power: f("political_power"),
            command_power: f("command_power"),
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
    buildings: usize,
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
            buildings: f("buildings"),
            units: f("units"),
            equipment: f("equipment"),
            refusals: f("refusals"),
            wings: f("wings"),
        }
    }
}

struct DerivedFields {
    country_slot: usize,
    link_slot: usize,
    war_start: usize,
    war_end: usize,
    war_instigator: usize,
    cap_flag: usize,
    cap_hour: usize,
    faction_name: usize,
    faction_template: usize,
    member_faction: usize,
    subject_start: usize,
    subject_end: usize,
    subject_cancel: usize,
    slice_hour: usize,
    project_def: usize,
    project_offset: usize,
    project_not_completed: usize,
    history_reward: usize,
    history_option: usize,
    history_date: usize,
}

impl DerivedFields {
    fn new() -> Self {
        Self {
            country_slot: fold::column(TableId::Countries, "canonical_slot"),
            link_slot: fold::column(TableId::CountryLinks, "canonical_slot"),
            war_start: fold::column(TableId::WarRelations, "start_hour"),
            war_end: fold::column(TableId::WarRelations, "end_hour"),
            war_instigator: fold::column(TableId::WarRelations, "first_was_instigator"),
            cap_flag: fold::column(TableId::Capitulation, "capitulated"),
            cap_hour: fold::column(TableId::Capitulation, "capitulated_hour"),
            faction_name: fold::column(TableId::Factions, "name"),
            faction_template: fold::column(TableId::Factions, "template_token"),
            member_faction: fold::column(TableId::FactionMembers, "faction"),
            subject_start: fold::column(TableId::Subjects, "start_hour"),
            subject_end: fold::column(TableId::Subjects, "end_hour"),
            subject_cancel: fold::column(TableId::Subjects, "cancel"),
            slice_hour: fold::column(TableId::SliceReads, "sample_hour"),
            project_def: fold::column(TableId::Projects, "definition_id"),
            project_offset: fold::column(TableId::Projects, "state.current_offset"),
            project_not_completed: fold::column(TableId::Projects, "state.not_completed"),
            history_reward: fold::column(TableId::ProjectHistory, "prototype_reward_handle"),
            history_option: fold::column(TableId::ProjectHistory, "option_handle"),
            history_date: fold::column(TableId::ProjectHistory, "date"),
        }
    }
}

pub struct Feed {
    out: LogOut,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    tenures: Arc<Tenures>,
    tenures_by_slot: HashMap<u32, Vec<usize>>,
    holding: Holding,
    look: LookTracker,
    history: HistoryReader,
    lexicon: Lexicon,
    feed: FeedFields,
    strike: StrikeFields,
    derived: DerivedFields,
    seen: HashSet<u128>,
    partial_reads: HashSet<i32>,
    struck: HashSet<u128>,
    seen_war_starts: HashSet<(u32, u32, i32)>,
    seen_capitulations: HashSet<(u32, i32)>,
    seen_subjects: HashSet<(u32, u32, i32)>,
    seen_completions: HashSet<(u32, u32, HistoryEntry)>,
    native_war_ends: Vec<NativeWarEnd>,
    inferred_peaces: Vec<InferredPeace>,
    prev_wars: Option<WarHourState>,
    war_starts_synced: bool,
    caps_synced: bool,
    subjects_synced: bool,
    next_war_deadline: Option<i32>,
    seen_holding_for_wars: u64,
    prev_factions: Option<FactionHourState>,
    projects: HashMap<(u32, u32), (u32, u32, u8)>,
    projects_synced: bool,
    recent_projects_complete: BTreeSet<i32>,
    project_history: BTreeMap<(u32, u32), BTreeMap<u32, HistoryEntry>>,
    history_synced: bool,
    recent_history_complete: BTreeSet<i32>,
    last_history_stamp: HashMap<u32, i32>,
    slices_synced: bool,
    next: u64,
    first: Option<i32>,
}

impl Feed {
    fn new(facts: &Facts) -> Self {
        let mut tenures_by_slot: HashMap<u32, Vec<usize>> = HashMap::new();
        for (idx, tenure) in facts.tenures.list().iter().enumerate() {
            tenures_by_slot.entry(tenure.slot).or_default().push(idx);
        }
        Self {
            out: LogOut::new(&FEED_LOG),
            names: Arc::clone(&facts.names),
            definitions: Arc::clone(&facts.definitions),
            tenures: Arc::clone(&facts.tenures),
            tenures_by_slot,
            holding: Holding::default(),
            look: LookTracker::new(),
            history: HistoryReader::new(),
            lexicon: Lexicon::default(),
            feed: FeedFields::new(),
            strike: StrikeFields::new(),
            derived: DerivedFields::new(),
            seen: HashSet::new(),
            partial_reads: HashSet::new(),
            struck: HashSet::new(),
            seen_war_starts: HashSet::new(),
            seen_capitulations: HashSet::new(),
            seen_subjects: HashSet::new(),
            seen_completions: HashSet::new(),
            native_war_ends: Vec::new(),
            inferred_peaces: Vec::new(),
            prev_wars: None,
            war_starts_synced: false,
            caps_synced: false,
            subjects_synced: false,
            next_war_deadline: None,
            seen_holding_for_wars: u64::MAX,
            prev_factions: None,
            projects: HashMap::new(),
            projects_synced: false,
            recent_projects_complete: BTreeSet::new(),
            project_history: BTreeMap::new(),
            history_synced: false,
            recent_history_complete: BTreeSet::new(),
            last_history_stamp: HashMap::new(),
            slices_synced: false,
            next: 0,
            first: None,
        }
    }

    fn invalidate_step_state(&mut self) {
        self.prev_wars = None;
        self.war_starts_synced = false;
        self.caps_synced = false;
        self.subjects_synced = false;
        self.next_war_deadline = None;
        self.prev_factions = None;
        self.projects_synced = false;
        self.history_synced = false;
        self.slices_synced = false;
    }

    fn reset(&mut self) {
        self.holding = Holding::default();
        self.look.reset();
        self.lexicon.forget();
        self.seen.clear();
        self.partial_reads.clear();
        self.struck.clear();
        self.seen_war_starts.clear();
        self.seen_capitulations.clear();
        self.seen_subjects.clear();
        self.seen_completions.clear();
        self.native_war_ends.clear();
        self.inferred_peaces.clear();
        self.prev_wars = None;
        self.war_starts_synced = false;
        self.caps_synced = false;
        self.subjects_synced = false;
        self.next_war_deadline = None;
        self.seen_holding_for_wars = u64::MAX;
        self.prev_factions = None;
        self.projects.clear();
        self.projects_synced = false;
        self.recent_projects_complete.clear();
        self.project_history.clear();
        self.history_synced = false;
        self.recent_history_complete.clear();
        self.last_history_stamp.clear();
        self.slices_synced = false;
        self.next = 0;
        self.first = None;
    }

    fn unique_tag_at(&self, slot: u32, hour: i32) -> Option<&str> {
        if self.tenures.why().is_some() {
            return None;
        }
        let indices = self.tenures_by_slot.get(&slot)?;
        let list = self.tenures.list();
        let mut found: Option<&str> = None;
        for &idx in indices {
            let tenure = &list[idx];
            if tenure.covers(hour) {
                match found {
                    None => found = Some(&tenure.tag),
                    Some(prev) if prev == &*tenure.tag => {}
                    Some(_) => return None,
                }
            }
        }
        found
    }

    fn slot_held_at(&self, slot: u32, hour: i32) -> bool {
        self.holding.held(slot)
            || (self.tenures.why().is_none()
                && self.tenures_by_slot.get(&slot).is_some_and(|indices| indices.iter().any(|&idx| self.tenures.list()[idx].covers(hour))))
    }

    fn link(&self, links: &In<'_>, raw: u32) -> Option<u32> {
        let row = links.find(u128::from(raw)).filter(|_| raw != 0)?;
        links.number(self.derived.link_slot, row).and_then(|slot| u32::try_from(slot).ok())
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

    fn faction_name(&mut self, factions: &In<'_>, tokens: &In<'_>, faction: u64) -> TextValue {
        let row = factions.find(u128::from(faction));
        let stored = row.and_then(|at| factions.text(self.derived.faction_name, at));
        let template = row.map(|at| match factions.number(self.derived.faction_template, at).and_then(|token| u32::try_from(token).ok()) {
            None => Ok(None),
            Some(token) => match self.lexicon.spelling(tokens, token) {
                Ok(Some(spelling)) => match self.definitions.faction_template(spelling, &mut self.lexicon, tokens) {
                    Ok(Some(name)) => Ok(Some(name)),
                    Ok(None) => Err(format!("Faction template {spelling} is not in the recording's content, so it is shown by its id")),
                    Err(why) => Err(why),
                },
                Ok(None) => Err(format!("Faction template token {token} has no recorded spelling, so it is shown by its id")),
                Err(why) => Err(why),
            },
        });
        faction_text(faction, stored, template)
    }

    fn project_name(&self, tokens: &In<'_>, definition: Option<u32>, owner_slot: Option<u32>, at_hour: i32) -> TextValue {
        let Some(def_id) = definition else {
            return TextValue::NotRecorded(reason("The completed project's definition was not recorded at its completion read"));
        };
        let token = match self.lexicon.spelling(tokens, def_id) {
            Ok(Some(token)) => token,
            Ok(None) => return TextValue::NotRecorded(reason(&format!("Project definition {def_id} is not recorded in LexicalTokens"))),
            Err(why) => return TextValue::NotRecorded(reason(&why)),
        };
        let owner_tag = owner_slot.and_then(|slot| {
            self.unique_tag_at(slot, at_hour).or_else(|| match self.holding.holder(slot) {
                Some(Holder::One { tag, .. }) => Some(tag),
                _ => None,
            })
        });
        if let Some(tag) = owner_tag {
            let prefixed = format!("{tag}_{token}");
            if let Ok(Some(localised)) = self.names.get(&prefixed)
                && !localised.trim().is_empty()
            {
                return words(&localised);
            }
        }
        self.names.text(token)
    }

    fn incomplete(&self, events: &In<'_>, at: u32) -> Option<String> {
        let f = &self.feed;
        let coverage = events.number(f.coverage, at);
        let refused = events.number(f.refusals, at).and_then(|bits| u8::try_from(bits).ok()).unwrap_or(0);
        let failure = events.text(f.failure, at).and_then(utf8).filter(|failure| !failure.trim().is_empty());
        let mut parts = Vec::new();
        if coverage != Some(i64::from(EventFeedCoverage::Complete as u32)) {
            let how = if coverage == Some(i64::from(EventFeedCoverage::Partial as u32)) { "were watched only in part" } else { "were not watched" };
            parts.push(match failure {
                Some(failure) => format!("The game's events {how} in this hour (the recorder says: {failure}), so some events of this hour may be missing"),
                None => format!("The game's events {how} in this hour, so some events of this hour may be missing"),
            });
        }
        for (family, name) in SCRIPT_FAMILY_NAMES {
            if refused & family as u8 != 0 {
                parts.push(format!("Changes to {name} were not all watched in this hour, so some may be missing"));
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
        Occurrence { date, kind: words(label(kind).unwrap_or("Recorded event")), category: category(kind), event: TextValue::NotApplicable(reason(NO_ITEM)), art: Cell::Empty, parties: [actor, target], involved, details }
    }

    fn native_war_end(&self, events: &In<'_>, at: u32, date: i32, read: i32) -> NativeWarEnd {
        let f = &self.feed;
        let party = |ref_col: usize, id_col: usize, slot_col: usize| NativeParty {
            reference: events.number(ref_col, at).and_then(|v| u32::try_from(v).ok()).unwrap_or(0),
            id: events.number(id_col, at).and_then(|v| u32::try_from(v).ok()).filter(|&id| id != 0),
            slot: events.number(slot_col, at).and_then(|v| u32::try_from(v).ok()).filter(|&slot| slot != TagHolderRow::NONE),
        };
        NativeWarEnd {
            hour: date,
            observed: read,
            actor: party(f.actor_reference, f.actor_id, f.actor_slot),
            target: party(f.target_reference, f.target_id, f.target_slot),
        }
    }

    fn derived(&self, events: &In<'_>, at: u32, kind: u8, read: i32) -> Occurrence {
        let f = &self.feed;
        let n = |column: usize| events.number(column, at);
        let actor = self.party(n(f.actor_slot), n(f.actor_id), "The recording names no country");
        let target = if kind == FeedEventRow::GUARANTEE_GRANTED { self.party(n(f.target_slot), n(f.target_id), "The recording names no guaranteed country") } else { Party::Nobody };
        let dated = n(f.dated).and_then(|dated| i32::try_from(dated).ok());
        let mut details = Vec::new();
        let date = if kind == FeedEventRow::GUARANTEE_GRANTED {
            if let Some(why) = self.tenures.why() {
                if let Some(dated) = dated {
                    details.push(Detail::text(dated, "Recorded start", partial(&format!("Hour {dated}"), why)));
                }
                read
            } else {
                let start = dated.unwrap_or(read);
                let at_read = [actor.slot().and_then(|s| self.unique_tag_at(s, read)), target.slot().and_then(|s| self.unique_tag_at(s, read))];
                let at_start = [actor.slot().and_then(|s| self.unique_tag_at(s, start)), target.slot().and_then(|s| self.unique_tag_at(s, start))];
                let (date, exact) = guarantees::guarantee_date(read, dated, &at_read, &at_start);
                if exact {
                    if let Some(dated) = dated {
                        details.push(Detail::text(dated, "Recorded start", words(&format!("Hour {dated}"))));
                    }
                } else if let Some(dated) = dated {
                    details.push(Detail::text(dated, "Recorded start", partial(&format!("Hour {dated}"), GUARANTEE_TAGS_DIFFERED)));
                }
                date
            }
        } else {
            if let Some(dated) = dated {
                details.push(Detail::text(dated, "Last read with states", partial(&format!("Hour {dated}"), DATED_FROM_READ)));
            }
            read
        };
        let mut involved: Vec<u32> = [actor.slot(), target.slot()].into_iter().flatten().collect();
        involved.sort_unstable();
        involved.dedup();
        Occurrence { date, kind: words(label(kind).unwrap_or("Recorded event")), category: category(kind), event: TextValue::NotApplicable(reason(NO_ITEM)), art: Cell::Empty, parties: [actor, target], involved, details }
    }

    #[expect(clippy::too_many_arguments, reason = "Scripted event presentation needs the event row, country appearance, political parties and event feed history together")]
    fn scripted(
        &self,
        events: &In<'_>,
        at: u32,
        key: u128,
        kind: u8,
        date: i32,
        read: i32,
        appearance: &In<'_>,
        parties_in: &In<'_>,
        history: &In<'_>,
        history_cache: &mut Option<Result<DecodedHistory, &'static str>>,
    ) -> Occurrence {
        let f = &self.feed;
        let n = |column: usize| events.number(column, at);
        let token = events.text(f.token, at).and_then(utf8).map(str::to_owned);
        let decision = (code::DECISION_SELECTED..=code::DECISION_COMPLETED).contains(&kind);
        let actor = self.party(n(f.actor_slot), n(f.actor_id), "The recording names no acting country");
        let target = self.party(n(f.target_slot), n(f.target_id), "The recording names no target country");
        let actor_id = n(f.actor_id).and_then(|id| u32::try_from(id).ok()).filter(|&id| id != 0);
        let mut details = Vec::new();
        let (event, art, parties) = if decision {
            let aimed = match n(f.country_target).filter(|&id| id != 0) {
                Some(id) => self.party(None, Some(id), "The recording names no target country"),
                None => target,
            };
            let aimed = if aimed.slot().is_some() && aimed == actor { Party::Nobody } else { aimed };
            let (event, art) = match &token {
                Some(token) => {
                    let name = self.look.decision_name(&self.definitions, &self.names, &self.holding, appearance, parties_in, actor.slot(), actor_id, token);
                    let art = feed_logs::decision_art(&self.definitions, token, &name);
                    let category = match self.definitions.decision(token) {
                        Ok(Some(decision)) => self.names.text(&decision.category),
                        Ok(None) => TextValue::NotRecorded(reason("The decision is not defined in the recording's content")),
                        Err(why) => TextValue::NotRecorded(reason(&why)),
                    };
                    details.push(Detail::text(date, "Decision category", category));
                    (name, art)
                }
                None => (TextValue::NotRecorded(reason(NO_TOKEN)), Cell::Empty),
            };
            if matches!(kind, code::DECISION_SELECTED | code::MISSION_ACTIVATED)
                && let Some(days) = n(f.days).filter(|&days| days > 0)
            {
                details.push(Detail::amount(date, "Timer, days", figure(Fixed::from(days))));
            }
            let generation = (key >> 64) as u64;
            let sequence = key as u64;
            let instance = n(f.instance).and_then(|v| u32::try_from(v).ok());
            let lifecycle_raw = n(f.lifecycle).and_then(|v| i32::try_from(v).ok());
            let state = self.history.resolve(history, history_cache, generation, sequence, read, kind, actor_id, instance, lifecycle_raw);
            let report_lifecycle = match state {
                Lifecycle::NotApplicable { .. } => false,
                Lifecycle::NotRecorded { reason: why } => {
                    matches!(kind, code::DECISION_TIMED_OUT | code::DECISION_COMPLETED | code::MISSION_ACTIVATED)
                        || lifecycle_raw.is_some()
                        || why != decisions::EVENT_FEED_HISTORY_NOT_RECORDED
                }
                _ => true,
            };
            if report_lifecycle
                && let Some(text) = feed_logs::lifecycle_text(state)
            {
                details.push(Detail::text(date, "Lifecycle", text));
            }
            let reading = CostReading {
                chargeable: kind == code::DECISION_SELECTED,
                partial_read: self.partial_reads.contains(&read),
                political: feed_logs::read_optional_i64(events, f.political_power, at),
                command: feed_logs::read_optional_i64(events, f.command_power, at),
            };
            let mut cost = CostAccumulator::default();
            cost.push(reading);
            for (what, currency) in [("Political power cost", cost.political()), ("Command power cost", cost.command())] {
                if !matches!(currency, CurrencyCost::NotApplicable(_)) {
                    details.push(Detail::amount(date, what, feed_logs::cost_cell(currency)));
                }
            }
            (event, art, [actor, aimed])
        } else if kind == code::EVENT_OPTION {
            let (event, art) = match &token {
                Some(token) => {
                    let resolved = feed_logs::resolve_event(&self.definitions, &self.names, token);
                    (resolved.title, resolved.art)
                }
                None => (TextValue::NotRecorded(reason(NO_TOKEN)), Cell::Empty),
            };
            let chosen = feed_logs::resolve_event_option(&self.definitions, &self.names, token.as_deref(), n(f.option));
            details.push(Detail::text(date, "Chosen option", chosen));
            (event, art, [actor, Party::Nobody])
        } else {
            let (event, art) = match &token {
                Some(token) => {
                    let resolved = feed_logs::resolve_event(&self.definitions, &self.names, token);
                    if let Some(description) = resolved.description {
                        details.push(Detail::text(date, "Description", description));
                    }
                    (resolved.title, resolved.art)
                }
                None => (TextValue::NotRecorded(reason(NO_TOKEN)), Cell::Empty),
            };
            let receiver = if target == Party::Nobody { actor } else { target };
            (event, art, [receiver, Party::Nobody])
        };
        let mut involved: Vec<u32> = parties.iter().filter_map(Party::slot).collect();
        involved.sort_unstable();
        involved.dedup();
        Occurrence { date, kind: words(label(kind).unwrap_or("Recorded event")), category: category(kind), event, art, parties, involved, details }
    }

    fn window(&self, events: &In<'_>, at: u32, date: i32) -> Occurrence {
        let f = &self.feed;
        let n = |column: usize| events.number(column, at);
        let actor = self.party(n(f.actor_slot), n(f.actor_id), "The recording names no receiving country");
        let mut details = Vec::new();
        let mut art = Cell::Empty;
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
                let token = match &shown.token {
                    Recorded::Value(token) => utf8(token).map(str::to_owned),
                    Recorded::NotRecorded => None,
                };
                match &shown.options {
                    Recorded::Value(options) => {
                        for option in options {
                            let label = option.label.as_deref().and_then(utf8).map_or_else(|| TextValue::NotRecorded(reason("The option's label was not recorded")), words);
                            let what = if option.ordinal.is_some() { "Option offered" } else { "Fallback button" };
                            details.push(Detail::text(date, what, label));
                        }
                        if let Some(token) = token.as_deref()
                            && let Ok(authored) = feed_logs::resolve_event(&self.definitions, &self.names, token).options
                            && authored.len() == shown.option_count as usize
                        {
                            for (ordinal, label) in authored.into_iter().enumerate() {
                                let ord = u32::try_from(ordinal).ok();
                                if ord.is_some() && !options.iter().any(|shown| shown.ordinal == ord) {
                                    details.push(Detail::text(date, "Option not offered", label));
                                }
                            }
                        }
                    }
                    Recorded::NotRecorded => details.push(Detail::text(date, "Option offered", TextValue::NotRecorded(reason("The offered options were not recorded")))),
                }
                let title = match (&shown.title, &token) {
                    (Recorded::Value(title), _) if utf8(title).is_some() => words(utf8(title).unwrap_or_default()),
                    (_, Some(token)) => partial(token, "The window's title was not recorded; shown by the event's key"),
                    _ => TextValue::NotRecorded(reason("The window's title was not recorded")),
                };
                if let Recorded::Value(Some(pic_bytes)) = &shown.picture
                    && let Some(pic) = utf8(pic_bytes)
                    && matches!(self.definitions.sprite(pic), Ok(Some(_)))
                {
                    let short = title.text().map_or(pic, |t| t.as_str());
                    art = Cell::Art(dataset::art::sprite(pic, short));
                }
                title
            }
        };
        let involved = actor.slot().into_iter().collect();
        Occurrence { date, kind: words(label(FeedEventRow::WINDOW_PRESENTED).unwrap_or("Event window")), category: POLITICS, event, art, parties: [actor, Party::Nobody], involved, details }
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
        if let Some(province) = n(f.province).and_then(|province| u32::try_from(province).ok()) {
            let vp_tag = owner.slot().and_then(|slot| {
                self.unique_tag_at(slot, date).or_else(|| match self.holding.holder(slot)? {
                    Holder::One { tag, .. } => Some(tag),
                    Holder::Many(_) => None,
                })
            });
            let place = dataset::definitions::province_name(
                dataset::definitions::ProvinceNameQuery {
                    province,
                    vp_tag,
                    state: (state != 0).then_some(state),
                    ..Default::default()
                },
                &self.names,
                &self.definitions,
            );
            details.push(Detail::text(date, "Province", place));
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
        let buildings = match refused(NuclearStrikePart::Buildings, "building damage") {
            Some(why) => unrecorded(&why),
            None => match strikes.opaque::<Vec<NuclearBuildingDamage>>(f.buildings, at) {
                Some(Ok(damage)) => {
                    let raw = nuclear_strikes::building_damage_raw(damage.iter().map(|entry| entry.amount_raw));
                    Fixed::new(raw, nuclear_strikes::BUILDING_LEVEL_SCALE)
                        .map_or_else(|_| unrecorded("The strike's building damage is too large to give exactly"), figure)
                }
                Some(Err(error)) => unrecorded(&format!("The strike's building damage does not decode: {error}")),
                None => unrecorded("The strike's building damage was not recorded"),
            },
        };
        details.push(Detail::amount(date, "Building levels destroyed", buildings));
        let mut involved: Vec<u32> = [launcher.slot(), owner.slot()].into_iter().flatten().collect();
        involved.sort_unstable();
        involved.dedup();
        Some(Occurrence { date, kind: words(NUCLEAR_STRIKE), category: WARS_PEACE, event: self.weapon(tokens, n(f.nuke_type)), art: Cell::Empty, parties: [launcher, owner], involved, details })
    }

    #[expect(clippy::too_many_arguments, reason = "Feed row scanning processes feed events alongside country appearance, political parties and event feed history")]
    fn feed_rows(
        &mut self,
        events: &In<'_>,
        appearance: &In<'_>,
        parties_in: &In<'_>,
        history: &In<'_>,
        at_hour: i32,
        first: i32,
        born: &mut Vec<BornEntry>,
        amended: &mut Vec<AmendEntry>,
        dark: &mut Vec<String>,
    ) {
        let mut rows = if events.whole { events.rows() } else { events.touched() };
        rows.sort_unstable_by_key(|&(_, key)| key);
        let complete_code = i64::from(EventFeedCoverage::Complete as u32);
        let mut fresh = Vec::new();
        for (at, key) in rows {
            if !self.seen.insert(key) {
                continue;
            }
            let f = &self.feed;
            let Some(kind) = events.number(f.kind, at).and_then(|kind| u8::try_from(kind).ok()) else { continue };
            let Some(read) = events.number(f.read, at).and_then(|read| i32::try_from(read).ok()) else { continue };
            if kind == FeedEventRow::READ_INCOMPLETE {
                if events.number(f.coverage, at) != Some(complete_code) {
                    self.partial_reads.insert(read);
                }
                if read >= first {
                    dark.extend(self.incomplete(events, at));
                }
                continue;
            }
            if read < first {
                continue;
            }
            fresh.push((at, key, kind, read));
        }
        let mut history_cache = None;
        for (at, key, kind, read) in fresh {
            let f = &self.feed;
            let date = events.number(f.hour, at).and_then(|hour| i32::try_from(hour).ok()).map_or(at_hour, |hour| hour.min(at_hour));
            let occurrence = match kind {
                FeedEventRow::WINDOWS_UNRECORDED => {
                    let failure = events.text(f.failure, at).and_then(utf8).unwrap_or("no reason recorded");
                    dark.push(format!("Event windows were not recorded from this hour on: {failure}"));
                    continue;
                }
                0..=7 => {
                    let occurrence = self.native(events, at, kind, date);
                    if kind == code::WAR_ENDED {
                        let native_end = self.native_war_end(events, at, date, read);
                        self.native_war_ends.push(native_end);
                        if let Some(inferred) = self.inferred_peaces.iter_mut().find(|held| !held.superseded && war_transitions::war_end_matches_native(&held.end, &native_end)) {
                            inferred.superseded = true;
                            amended.push(AmendEntry { born: inferred.born, id: inferred.id, prior_index: inferred.prior_index.clone(), occurrence });
                            continue;
                        }
                    }
                    occurrence
                }
                FeedEventRow::CEASED_TO_EXIST | FeedEventRow::GUARANTEE_GRANTED => self.derived(events, at, kind, read),
                code::SCRIPT_EVENT..=code::DECISION_COMPLETED => self.scripted(events, at, key, kind, date, read, appearance, parties_in, history, &mut history_cache),
                FeedEventRow::WINDOW_PRESENTED => self.window(events, at, date),
                _ => continue,
            };
            born.push(BornEntry { order: (source_order::FEED, key), occurrence, inferred_peace: None });
        }
    }

    fn strike_rows(&mut self, strikes: &In<'_>, tokens: &In<'_>, born: &mut Vec<BornEntry>) {
        let mut rows = if strikes.whole { strikes.rows() } else { strikes.touched() };
        rows.sort_unstable_by_key(|&(_, key)| key);
        for (at, key) in rows {
            if !self.struck.insert(key) {
                continue;
            }
            if let Some(occurrence) = self.strike(strikes, tokens, at) {
                born.push(BornEntry { order: (source_order::STRIKE, key), occurrence, inferred_peace: None });
            }
        }
    }

    fn war_rows(&mut self, wars: &In<'_>, countries: &In<'_>, links: &In<'_>, at_hour: i32, first: i32, born: &mut Vec<BornEntry>, dark: &mut Vec<String>) {
        let (wars_ok, countries_ok, links_ok) = (wars.complete(), countries.complete(), links.complete());
        if !wars_ok {
            dark.push(format!("War relations are not known at this hour: {}", wars.refusal(TableId::WarRelations)));
        }
        if !countries_ok {
            dark.push(format!("Countries are not known at this hour: {}", countries.refusal(TableId::Countries)));
        }
        if !links_ok {
            dark.push(format!("Country links are not known at this hour: {}", links.refusal(TableId::CountryLinks)));
        }
        if wars_ok && links_ok {
            let scan = if wars.whole || !self.war_starts_synced || wars.moved || links.moved { wars.rows() } else { wars.touched() };
            self.war_starts_synced = true;
            let relations = scan.into_iter().filter_map(|(row, key)| {
                let start = wars.number(self.derived.war_start, row).and_then(|v| i32::try_from(v).ok())?;
                let end = wars.number(self.derived.war_end, row).and_then(|v| i32::try_from(v).ok())?;
                let instigator = wars.number(self.derived.war_instigator, row).and_then(|v| u8::try_from(v).ok()).unwrap_or(0);
                Some(WarRelation { first_country: (key >> 32) as u32, second_country: key as u32, start_hour: start, end_hour: end, first_was_instigator: instigator })
            });
            for start in war_transitions::war_starts(&mut self.seen_war_starts, first, relations) {
                let date = start.hour.min(at_hour);
                let resolve_side = |raw: u32| self.link(links, raw).filter(|&slot| self.slot_held_at(slot, date));
                let a_slot = resolve_side(start.attacking);
                let d_slot = resolve_side(start.defending);
                let Some([a_miss, d_miss]) = war_transitions::war_start_missing(&a_slot, &d_slot) else {
                    dark.push(format!("A war start at hour {date} names no country with a resolved link and holder"));
                    continue;
                };
                let attacking = match a_slot {
                    Some(slot) => Party::Held(slot),
                    None => Party::Unheld(a_miss.unwrap_or(ATTACKING_LINK_MISSING).to_owned()),
                };
                let defending = match d_slot {
                    Some(slot) => Party::Held(slot),
                    None => Party::Unheld(d_miss.unwrap_or(DEFENDING_LINK_MISSING).to_owned()),
                };
                let mut involved: Vec<u32> = [attacking.slot(), defending.slot()].into_iter().flatten().collect();
                involved.sort_unstable();
                involved.dedup();
                let key = (u128::from(start.attacking) << 32) | u128::from(start.defending);
                born.push(BornEntry {
                    order: (source_order::WAR_START, key),
                    occurrence: Occurrence {
                        date,
                        kind: words(WAR_STARTED),
                        category: WARS_PEACE,
                        event: TextValue::NotApplicable(reason(NO_ITEM)),
                        art: Cell::Empty,
                        parties: [attacking, defending],
                        involved,
                        details: Vec::new(),
                    },
                    inferred_peace: None,
                });
            }
        } else {
            self.war_starts_synced = false;
        }
        if !wars_ok || !countries_ok || !links_ok {
            self.prev_wars = None;
            self.next_war_deadline = None;
            return;
        }
        let deadline_hit = self.next_war_deadline.is_some_and(|deadline| at_hour >= deadline);
        let quiet = self.prev_wars.is_some()
            && wars.quiet()
            && !wars.moved
            && countries.quiet()
            && !countries.moved
            && links.quiet()
            && !links.moved
            && self.holding.version() == self.seen_holding_for_wars
            && !deadline_hit;
        if quiet {
            return;
        }
        self.seen_holding_for_wars = self.holding.version();
        let mut link_map = HashMap::new();
        for (row, key) in links.rows() {
            if let Some(slot) = links.number(self.derived.link_slot, row).and_then(|v| u32::try_from(v).ok()) {
                link_map.insert(key as u32, slot);
            }
        }
        let mut country_slot = HashMap::new();
        let mut slot_countries: HashMap<u32, Vec<u32>> = HashMap::new();
        for (row, key) in countries.rows() {
            if let Some(slot) = countries.number(self.derived.country_slot, row).and_then(|v| u32::try_from(v).ok()) {
                let id = key as u32;
                country_slot.insert(id, slot);
                slot_countries.entry(slot).or_default().push(id);
            }
        }
        let mut active = Vec::new();
        let mut next_deadline: Option<i32> = None;
        for (row, key) in wars.rows() {
            let (Some(start), Some(end)) = (
                wars.number(self.derived.war_start, row).and_then(|v| i32::try_from(v).ok()),
                wars.number(self.derived.war_end, row).and_then(|v| i32::try_from(v).ok()),
            ) else {
                continue;
            };
            if end > start && end > at_hour {
                next_deadline = Some(next_deadline.map_or(end, |held| held.min(end)));
            }
            if war_transitions::relation_ongoing(start, end, at_hour) {
                active.push(((key >> 32) as u32, key as u32));
            }
        }
        active.sort_unstable();
        let curr = WarHourState {
            links: link_map,
            country_slot,
            slot_countries,
            active,
            held_slots: self.holding.slots().collect(),
        };
        self.next_war_deadline = next_deadline;
        if let Some(prev) = &self.prev_wars {
            let step = war_transitions::war_ends(
                at_hour,
                &prev.active,
                &curr.active,
                |raw| prev.resolve(raw),
                |raw| curr.resolve(raw),
                |party| curr.slot_of(party),
            );
            if step.ambiguous {
                dark.push(format!("A peace at hour {at_hour} could not be proven because an active war has an unresolved country link"));
            }
            for end in step.ends {
                if war_transitions::superseded_by_native(&end, &self.native_war_ends).is_some_and(|observed| observed <= at_hour) {
                    continue;
                }
                let to_party = |wp: WarParty| match wp.slot {
                    Some(slot) if prev.held_slots.contains(&slot) => Party::Held(slot),
                    _ => match wp.missing {
                        Some(MissingParty::NoLink) => Party::Unheld(NO_LINK.to_owned()),
                        Some(MissingParty::NoCountry) => Party::Unheld(NO_COUNTRY.to_owned()),
                        None => match wp.slot {
                            Some(slot) => Party::Unheld(format!("No country held slot {slot} at the previous hour")),
                            None => Party::Unheld(NO_LINK.to_owned()),
                        },
                    },
                };
                let pa = to_party(end.parties[0]);
                let pb = to_party(end.parties[1]);
                let mut involved: Vec<u32> = [pa.slot(), pb.slot()].into_iter().flatten().collect();
                involved.sort_unstable();
                involved.dedup();
                let k0 = end.parties[0].id.unwrap_or(end.parties[0].raw);
                let k1 = end.parties[1].id.unwrap_or(end.parties[1].raw);
                let key = (u128::from(k0.min(k1)) << 32) | u128::from(k0.max(k1));
                born.push(BornEntry {
                    order: (source_order::PEACE, key),
                    occurrence: Occurrence {
                        date: at_hour,
                        kind: words(PEACE),
                        category: WARS_PEACE,
                        event: TextValue::NotApplicable(reason(NO_ITEM)),
                        art: Cell::Empty,
                        parties: [pa, pb],
                        involved,
                        details: Vec::new(),
                    },
                    inferred_peace: Some(end),
                });
            }
        }
        self.prev_wars = Some(curr);
    }

    fn capitulation_rows(&mut self, caps: &In<'_>, links: &In<'_>, at_hour: i32, first: i32, born: &mut Vec<BornEntry>, dark: &mut Vec<String>) {
        if !caps.complete() {
            self.caps_synced = false;
            dark.push(format!("Capitulations are not known at this hour: {}", caps.refusal(TableId::Capitulation)));
            return;
        }
        if !links.complete() {
            self.caps_synced = false;
            return;
        }
        let scan = if caps.whole || !self.caps_synced || caps.moved || links.moved { caps.rows() } else { caps.touched() };
        self.caps_synced = true;
        let readings = scan.into_iter().filter_map(|(row, key)| {
            let flag = caps.number(self.derived.cap_flag, row).and_then(|v| u8::try_from(v).ok())?;
            let when = caps.number(self.derived.cap_hour, row).and_then(|v| i32::try_from(v).ok())?;
            Some(CapitulationReading { country: key as u32, capitulated: flag, capitulated_hour: when })
        });
        for event in war_transitions::capitulations(&mut self.seen_capitulations, first, readings) {
            let date = event.hour.min(at_hour);
            let slot = self.link(links, event.country).filter(|&slot| self.slot_held_at(slot, date));
            let Some(slot) = slot else {
                dark.push(format!("A capitulation at hour {date} names no country with a resolved link and holder"));
                continue;
            };
            born.push(BornEntry {
                order: (source_order::CAPITULATION, u128::from(event.country)),
                occurrence: Occurrence {
                    date,
                    kind: words(CAPITULATED),
                    category: WARS_PEACE,
                    event: TextValue::NotApplicable(reason(NO_ITEM)),
                    art: Cell::Empty,
                    parties: [Party::Held(slot), Party::Nobody],
                    involved: vec![slot],
                    details: Vec::new(),
                },
                inferred_peace: None,
            });
        }
    }

    fn faction_rows(&mut self, factions: &In<'_>, members: &In<'_>, links: &In<'_>, tokens: &In<'_>, at_hour: i32, born: &mut Vec<BornEntry>, dark: &mut Vec<String>) {
        let (factions_ok, members_ok) = (factions.complete(), members.complete());
        if !factions_ok {
            dark.push(format!("Factions are not known at this hour: {}", factions.refusal(TableId::Factions)));
        }
        if !members_ok {
            dark.push(format!("Faction members are not known at this hour: {}", members.refusal(TableId::FactionMembers)));
        }
        if !factions_ok || !members_ok {
            self.prev_factions = None;
            return;
        }
        let quiet = self.prev_factions.is_some()
            && factions.quiet()
            && !factions.moved
            && members.quiet()
            && !members.moved
            && tokens.quiet()
            && !tokens.moved
            && links.quiet()
            && !links.moved;
        if quiet {
            let ids: Vec<u32> = self.prev_factions.as_ref().map(|prev| prev.members.keys().copied().collect()).unwrap_or_default();
            let links_ok = links.complete();
            let mut updated = HashMap::with_capacity(ids.len());
            for id in ids {
                let slot = links_ok.then(|| self.link(links, id)).flatten().map(i64::from);
                updated.insert(id, self.party(slot, Some(i64::from(id)), "The recording names no faction member"));
            }
            if let Some(prev) = &mut self.prev_factions {
                prev.parties = updated;
            }
            return;
        }
        let mut present = HashSet::new();
        let mut curr_names = HashMap::new();
        for (_, key) in factions.rows() {
            let id = key as u64;
            present.insert(id);
            let name = self.faction_name(factions, tokens, id);
            curr_names.insert(id, name);
        }
        let raw_members = members.rows().into_iter().filter_map(|(row, key)| {
            let faction = members.number(self.derived.member_faction, row).map(|v| v as u64)?;
            Some((key as u32, faction))
        });
        let curr_members = faction_rules::active_membership(raw_members, &present);
        let links_ok = links.complete();
        let mut curr_parties = HashMap::with_capacity(curr_members.len());
        for &country in curr_members.keys() {
            let slot = links_ok.then(|| self.link(links, country)).flatten().map(i64::from);
            curr_parties.insert(country, self.party(slot, Some(i64::from(country)), "The recording names no faction member"));
        }
        if let Some(prev) = &self.prev_factions {
            for change in faction_rules::membership_changes(&prev.members, &curr_members) {
                let (kind_str, party, name) = if change.joined {
                    (
                        FACTION_JOINED,
                        curr_parties.get(&change.country).cloned().unwrap_or_else(|| Party::Unheld(NO_COUNTRY.to_owned())),
                        curr_names.get(&change.faction).cloned().unwrap_or_else(|| partial(&format!("Faction {}", change.faction), FACTION_NO_ROW)),
                    )
                } else {
                    (
                        FACTION_LEFT,
                        prev.parties.get(&change.country).cloned().unwrap_or_else(|| Party::Unheld(NO_COUNTRY.to_owned())),
                        prev.names.get(&change.faction).cloned().unwrap_or_else(|| partial(&format!("Faction {}", change.faction), FACTION_NO_ROW)),
                    )
                };
                let involved: Vec<u32> = party.slot().into_iter().collect();
                let key = (u128::from(change.faction) << 64) | (u128::from(change.country) << 1) | u128::from(change.joined);
                born.push(BornEntry {
                    order: (source_order::FACTION, key),
                    occurrence: Occurrence {
                        date: at_hour,
                        kind: words(kind_str),
                        category: DIPLOMACY,
                        event: name,
                        art: Cell::Empty,
                        parties: [party, Party::Nobody],
                        involved,
                        details: Vec::new(),
                    },
                    inferred_peace: None,
                });
            }
        }
        self.prev_factions = Some(FactionHourState { members: curr_members, names: curr_names, parties: curr_parties });
    }

    fn subject_rows(&mut self, subjects_in: &In<'_>, links: &In<'_>, at_hour: i32, first: i32, born: &mut Vec<BornEntry>, dark: &mut Vec<String>) {
        if !subjects_in.complete() {
            self.subjects_synced = false;
            dark.push(format!("Subject relations are not known at this hour: {}", subjects_in.refusal(TableId::Subjects)));
            return;
        }
        let scan = if subjects_in.whole || !self.subjects_synced || subjects_in.moved || links.moved { subjects_in.rows() } else { subjects_in.touched() };
        self.subjects_synced = true;
        let relations = scan.into_iter().filter_map(|(row, key)| {
            let start = subjects_in.number(self.derived.subject_start, row).and_then(|v| i32::try_from(v).ok())?;
            let end = subjects_in.number(self.derived.subject_end, row).and_then(|v| i32::try_from(v).ok())?;
            let cancel = subjects_in.number(self.derived.subject_cancel, row).and_then(|v| u8::try_from(v).ok())?;
            Some(SubjectRelation { overlord: (key >> 32) as u32, subject: key as u32, start_hour: start, end_hour: end, cancel })
        });
        let links_ok = links.complete();
        for start in subjects::subject_starts(&mut self.seen_subjects, first, at_hour, relations) {
            let date = start.hour.min(at_hour);
            let resolve = |raw: u32| {
                links_ok
                    .then(|| self.link(links, raw))
                    .flatten()
                    .filter(|&slot| self.slot_held_at(slot, date))
                    .or_else(|| self.holding.slots_of_id(raw).find(|&slot| self.holding.held(slot)))
            };
            let (Some(sub_slot), Some(over_slot)) = (resolve(start.subject), resolve(start.overlord)) else {
                dark.push(format!("A subject relation at hour {date} names a country without a resolved link and holder"));
                continue;
            };
            let mut involved = vec![sub_slot, over_slot];
            involved.sort_unstable();
            involved.dedup();
            let key = (u128::from(start.overlord) << 32) | u128::from(start.subject);
            born.push(BornEntry {
                order: (source_order::SUBJECT, key),
                occurrence: Occurrence {
                    date,
                    kind: words(BECAME_SUBJECT),
                    category: DIPLOMACY,
                    event: TextValue::NotApplicable(reason(NO_ITEM)),
                    art: Cell::Empty,
                    parties: [Party::Held(sub_slot), Party::Held(over_slot)],
                    involved,
                    details: Vec::new(),
                },
                inferred_peace: None,
            });
        }
    }

    fn project_rows(&mut self, slices: &In<'_>, projects: &In<'_>, history: &In<'_>, links: &In<'_>, tokens: &In<'_>, at_hour: i32, first: i32, born: &mut Vec<BornEntry>, dark: &mut Vec<String>) {
        let cutoff = at_hour.saturating_sub(special_projects::STAGGER_PERIOD);
        self.recent_history_complete.retain(|&h| h >= cutoff);
        self.recent_projects_complete.retain(|&h| h >= cutoff);

        let history_recovered = !self.history_synced && history.complete();
        if history.complete() {
            self.recent_history_complete.insert(at_hour);
            if history.whole || !self.history_synced {
                self.project_history.clear();
                for (row, key) in history.rows() {
                    if let (Some(reward), Some(option), Some(date)) = (
                        history.number(self.derived.history_reward, row).and_then(|v| u32::try_from(v).ok()),
                        history.number(self.derived.history_option, row).and_then(|v| u32::try_from(v).ok()),
                        history.number(self.derived.history_date, row).and_then(|v| i32::try_from(v).ok()),
                    ) {
                        let owner = (key >> 64) as u32;
                        let local = (key >> 32) as u32;
                        let ordinal = key as u32;
                        self.project_history.entry((owner, local)).or_default().insert(ordinal, HistoryEntry { ordinal, reward, option, date });
                    }
                }
            } else if !history.quiet() {
                for &(_, key) in history.deleted() {
                    let owner = (key >> 64) as u32;
                    let local = (key >> 32) as u32;
                    let ordinal = key as u32;
                    if let Some(entries) = self.project_history.get_mut(&(owner, local)) {
                        entries.remove(&ordinal);
                        if entries.is_empty() {
                            self.project_history.remove(&(owner, local));
                        }
                    }
                }
                for (row, key) in history.touched() {
                    let owner = (key >> 64) as u32;
                    let local = (key >> 32) as u32;
                    let ordinal = key as u32;
                    if let (Some(reward), Some(option), Some(date)) = (
                        history.number(self.derived.history_reward, row).and_then(|v| u32::try_from(v).ok()),
                        history.number(self.derived.history_option, row).and_then(|v| u32::try_from(v).ok()),
                        history.number(self.derived.history_date, row).and_then(|v| i32::try_from(v).ok()),
                    ) {
                        self.project_history.entry((owner, local)).or_default().insert(ordinal, HistoryEntry { ordinal, reward, option, date });
                    }
                }
            }
            self.history_synced = true;
        } else {
            self.history_synced = false;
            dark.push(format!("Special project history is not known at this hour: {}", history.refusal(TableId::ProjectHistory)));
        }

        if projects.complete() {
            self.recent_projects_complete.insert(at_hour);
            if projects.whole || !self.projects_synced {
                self.projects.clear();
                for (row, key) in projects.rows() {
                    if let (Some(def), Some(offset), Some(not_completed)) = (
                        projects.number(self.derived.project_def, row).and_then(|v| u32::try_from(v).ok()),
                        projects.number(self.derived.project_offset, row).and_then(|v| u32::try_from(v).ok()),
                        projects.number(self.derived.project_not_completed, row).and_then(|v| u8::try_from(v).ok()),
                    ) {
                        self.projects.insert(((key >> 32) as u32, key as u32), (def, offset, not_completed));
                    }
                }
            } else if !projects.quiet() {
                for &(_, key) in projects.deleted() {
                    self.projects.remove(&((key >> 32) as u32, key as u32));
                }
                for (row, key) in projects.touched() {
                    if let (Some(def), Some(offset), Some(not_completed)) = (
                        projects.number(self.derived.project_def, row).and_then(|v| u32::try_from(v).ok()),
                        projects.number(self.derived.project_offset, row).and_then(|v| u32::try_from(v).ok()),
                        projects.number(self.derived.project_not_completed, row).and_then(|v| u8::try_from(v).ok()),
                    ) {
                        self.projects.insert(((key >> 32) as u32, key as u32), (def, offset, not_completed));
                    }
                }
            }
            self.projects_synced = true;
        } else {
            self.projects_synced = false;
            dark.push(format!("Special projects are not known at this hour: {}", projects.refusal(TableId::Projects)));
        }

        if !slices.complete() {
            self.slices_synced = false;
            dark.push(format!("Project read hours are not known at this hour: {}", slices.refusal(TableId::SliceReads)));
            return;
        }
        let scan_all = slices.whole || !self.slices_synced || history_recovered;
        self.slices_synced = true;
        if !history.complete() {
            return;
        }
        let slice_rows = if scan_all { slices.rows() } else { slices.touched() };
        let mut updated_owners: Vec<(u32, i32)> = Vec::new();
        for (row, key) in slice_rows {
            if (key >> 32) as u32 != HISTORY_TABLE {
                continue;
            }
            let Some(h_stamp) = slices.number(self.derived.slice_hour, row).and_then(|v| i32::try_from(v).ok()) else { continue };
            updated_owners.push((key as u32, h_stamp));
        }
        updated_owners.sort_unstable();
        let links_ok = links.complete();
        for (owner, h_stamp) in updated_owners {
            if !special_projects::read_is_current(h_stamp, at_hour) || !self.recent_history_complete.contains(&h_stamp) {
                continue;
            }
            if self.last_history_stamp.get(&owner) == Some(&h_stamp) {
                continue;
            }
            self.last_history_stamp.insert(owner, h_stamp);
            let p_stamp = slices
                .find((u128::from(PROJECTS_TABLE) << 32) | u128::from(owner))
                .and_then(|row| slices.number(self.derived.slice_hour, row))
                .and_then(|v| i32::try_from(v).ok())
                .filter(|&ps| special_projects::read_is_current(ps, at_hour) && self.recent_projects_complete.contains(&ps));
            let locals: Vec<(u32, Vec<HistoryEntry>)> = self
                .project_history
                .range((owner, 0)..=(owner, u32::MAX))
                .map(|(&(_, local), map)| (local, map.values().copied().collect()))
                .collect();
            for (local, entries) in locals {
                let completed_project = p_stamp.and_then(|ps| {
                    self.projects
                        .get(&(owner, local))
                        .filter(|&&(_, offset, not_completed)| special_projects::is_project_completed(offset, not_completed))
                        .map(|&(def, _, _)| (def, ps))
                });
                for completion in special_projects::collect_completions(&mut self.seen_completions, first, h_stamp, owner, local, &entries, completed_project) {
                    let date = completion.date.min(at_hour);
                    let actor = if links_ok {
                        match self.link(links, owner) {
                            Some(slot) if self.slot_held_at(slot, date) => Party::Held(slot),
                            Some(slot) => Party::Unheld(format!("No country held slot {slot} at hour {date}")),
                            None => self.party(None, Some(i64::from(owner)), &format!("Raw owner {owner} had no country link at this hour")),
                        }
                    } else {
                        self.party(None, Some(i64::from(owner)), "Country links were not recorded at this hour")
                    };
                    let event = self.project_name(tokens, completion.definition, actor.slot(), date);
                    let involved: Vec<u32> = actor.slot().into_iter().collect();
                    let key = (u128::from(completion.owner) << 64) | (u128::from(completion.local) << 32) | u128::from(completion.ordinal);
                    born.push(BornEntry {
                        order: (source_order::PROJECT, key),
                        occurrence: Occurrence {
                            date,
                            kind: words(PROJECT_FINISHED),
                            category: MILESTONES,
                            event,
                            art: Cell::Empty,
                            parties: [actor, Party::Nobody],
                            involved,
                            details: Vec::new(),
                        },
                        inferred_peace: None,
                    });
                }
            }
        }
    }

    fn build_cells(occurrence: Occurrence) -> (Vec<Cell>, Vec<Child>, Vec<u64>) {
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
            occurrence.art,
        ];
        let children = occurrence
            .details
            .into_iter()
            .map(|detail| Child {
                hour: detail.hour,
                cells: vec![
                    Cell::Int(i64::from(detail.hour)),
                    Cell::Text(words(detail.what)),
                    blank(),
                    Cell::Text(detail.text),
                    detail.party.map_or_else(blank, |party| party.cell()),
                    blank(),
                    detail.amount,
                    Cell::Empty,
                    Cell::Empty,
                ],
            })
            .collect();
        let slots: Vec<u64> = occurrence.involved.into_iter().map(u64::from).collect();
        (cells, children, slots)
    }

    fn emit(&mut self, at_hour: i32, entry: BornEntry) {
        let id = self.next;
        self.next += 1;
        let (cells, children, slots) = Self::build_cells(entry.occurrence);
        if let Some(end) = entry.inferred_peace {
            self.inferred_peaces.push(InferredPeace { born: at_hour, id, end, prior_index: slots.clone(), superseded: false });
        }
        let index = slots.into_iter().map(|slot| (column::COUNTRY as u8, slot)).collect();
        self.out.born(Birth { id, index, cells, children });
    }

    fn emit_amend(&mut self, entry: AmendEntry) {
        let (cells, children, slots) = Self::build_cells(entry.occurrence);
        let index = IndexAdd::of(column::COUNTRY as u8, &entry.prior_index, &slots).into_iter().collect();
        self.out.amend(Amendment { born: entry.born, id: entry.id, index, cells, children });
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
        let countries = at.input(COUNTRIES);
        let links = at.input(LINKS);
        let wars = at.input(WARS);
        let caps = at.input(CAPITULATIONS);
        let factions = at.input(FACTIONS);
        let faction_members = at.input(FACTION_MEMBERS);
        let subjects = at.input(SUBJECTS);
        let slices = at.input(SLICES);
        let projects = at.input(PROJECTS);
        let project_history = at.input(PROJECT_HISTORY);
        let appearance = at.input(APPEARANCE);
        let parties = at.input(PARTIES);
        let history = at.input(HISTORY);
        self.lexicon.hour(&tokens);
        self.look.update_parties(&parties);
        if let Some(why) = self.holding.refused() {
            let reason = format!("Who holds each tag is not known at this hour: {why}");
            self.invalidate_step_state();
            self.out.dark(Dark::Blind(Arc::from(reason)));
            return;
        }
        let mut dark = Vec::new();
        let mut born = Vec::new();
        let mut amended = Vec::new();
        if events.complete() {
            self.feed_rows(&events, &appearance, &parties, &history, at.hour, first, &mut born, &mut amended, &mut dark);
        } else {
            dark.push(format!("Feed events are not known at this hour: {}", events.refusal(TableId::FeedEvents)));
        }
        if strikes.complete() {
            self.strike_rows(&strikes, &tokens, &mut born);
        } else {
            dark.push(format!("Nuclear strikes are not known at this hour: {}", strikes.refusal(TableId::NuclearStrikes)));
        }
        self.war_rows(&wars, &countries, &links, at.hour, first, &mut born, &mut dark);
        self.capitulation_rows(&caps, &links, at.hour, first, &mut born, &mut dark);
        self.faction_rows(&factions, &faction_members, &links, &tokens, at.hour, &mut born, &mut dark);
        self.subject_rows(&subjects, &links, at.hour, first, &mut born, &mut dark);
        self.project_rows(&slices, &projects, &project_history, &links, &tokens, at.hour, first, &mut born, &mut dark);
        self.native_war_ends.retain(|n| n.hour >= at.hour - 1);
        if dark.is_empty() {
            self.out.lit();
        } else {
            dark.dedup();
            self.out.dark(Dark::Blind(Arc::from(dark.join("; "))));
        }
        for entry in amended {
            self.emit_amend(entry);
        }
        born.sort_by_key(|entry| (entry.occurrence.date, entry.order));
        for entry in born {
            self.emit(at.hour, entry);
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
