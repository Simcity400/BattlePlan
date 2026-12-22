use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dataset::definitions::{Definitions, LEXICON, Lexicon};
use dataset::fold::{self, HOLDER_TABLES, Holder, Holding, Hour, In, Input, Seed};
use dataset::handover::{self, Kept, KeptSet, Scalars, i32_of, unit_of};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::log::{Amendment, Birth, Child, IndexAdd, LogOut};
use dataset::rows::reason;
use dataset::stream::Dark;
use dataset::tenures::{Tenures, unique};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Instance, Kind, Names, Scripted, Shape, Stream, StreamDataset};
use game_model::decisions::{CostAccumulator, CostReading, CurrencyCost, Lifecycle};
use game_model::factions as faction_rules;
use game_model::guarantees;
use game_model::nuclear_strikes;
use engine_reference_values::fixed_tokens::FixedToken;
use game_model::special_projects::{self, HistoryEntry};
use game_model::subjects::{self, SubjectRelation};
use game_model::war_transitions::{
    self, ATTACKING_LINK_MISSING, CapitulationReading, DEFENDING_LINK_MISSING, MissingParty, NativeParty, NativeWarEnd, WarEnd, WarParty, WarRelation,
};
use replay_data::event_feed_rows::{EventFeedCountry, EventFeedCoverage, EventFeedRoute, EventPresentation, SCRIPT_FAMILY_NAMES};
use replay_data::rows::{
    FeedEventRow, NuclearBuildingDamage, NuclearEquipmentLoss, NuclearStrikePart, NuclearStrikeRefusal, NuclearUnitDamage, NuclearWarSupport, NuclearWingLoss, Recorded, TableId, TagHolderRow,
};
use widget_data::model::{Cell, Codec, CodecError, Reader, RowKey, Writer};
use widget_data::{Bound, Fixed, Text, TextValue, Value};

use crate::feed_logs::{self, APPEARANCE_FIELDS, DecodedHistory, HISTORY_FIELDS, HistoryReader, LookTracker, NO_DESCRIPTION, NO_TOKEN, PARTY_FIELDS};
use crate::occurrence::{self, Naming};
use dataset::source::u32_of;

pub mod code {
    pub const WAR_DECLARED: u8 = 0;
    pub(crate) const WAR_JOINED: u8 = 1;
    pub(crate) const CIVIL_WAR_TRANSFERRED: u8 = 2;
    pub const ANNEXED: u8 = 3;
    pub(crate) const WAR_ENDED: u8 = 4;
    pub const RELEASED: u8 = 5;
    pub const STATE_TRANSFERRED: u8 = 6;
    pub const PEACE_CONFERENCE: u8 = 7;
    pub(crate) const SCRIPT_EVENT: u8 = 8;
    pub(crate) const NEWS_EVENT: u8 = 9;
    pub(crate) const EVENT_OPTION: u8 = 10;
    pub(crate) const DECISION_SELECTED: u8 = 11;
    pub(crate) const DECISION_REMOVED: u8 = 12;
    pub(crate) const DECISION_CANCELLED: u8 = 13;
    pub(crate) const DECISION_TIMED_OUT: u8 = 14;
    pub(crate) const MISSION_ACTIVATED: u8 = 15;
    pub(crate) const DECISION_COMPLETED: u8 = 16;
}

pub(crate) const WARS_PEACE: &str = "Wars & peace";
pub const DIPLOMACY: &str = "Diplomacy";
pub const POLITICS: &str = "Politics";
pub(crate) const MILESTONES: &str = "Milestones";

pub const WAR_STARTED: &str = "War started";
pub const CAPITULATED: &str = "Capitulated";
pub const PEACE: &str = "Peace";
pub(crate) const FACTION_JOINED: &str = "Joined faction";
pub(crate) const FACTION_LEFT: &str = "Left faction";
pub const BECAME_SUBJECT: &str = "Became subject";
pub(crate) const PROJECT_FINISHED: &str = "Project finished";
pub const NUCLEAR_STRIKE: &str = "Nuclear strike";
pub(crate) const AIR_ACE_EVENT: &str = "Air ace event";
pub(crate) const ACE_UNTOLD: &str = "Whether this country event is an air ace event is not known";

pub(crate) const NO_ITEM: &str = "This kind of event names no item";
pub const NO_ROLE: &str = "No country in this role";
pub(crate) const NOT_AN_EFFECT: &str = "Not applicable to an event's detail";
pub const NOT_A_FIGURE: &str = "This detail is not a figure";
pub const NO_STATE: &str = "The struck province has no state, so no owner";
pub(crate) const NO_PRESENTATION: &str = "The window's content was not recorded";
pub(crate) const DATED_FROM_READ: &str = "Dated at the read that saw it; the recording dates its start separately";
pub(crate) const GUARANTEE_TAGS_DIFFERED: &str = "Dated at the read that saw it because both countries did not hold the same tags at the recorded start";

const FACTION_NO_ROW: &str = "This faction's name was not recorded at this hour, so it is shown by number";
const NO_LINK: &str = "This country was not recorded at this hour";
const NO_COUNTRY: &str = "This country was not recorded at this hour";

const PROJECTS_TABLE: u32 = TableId::Projects.index() as u32;
const HISTORY_TABLE: u32 = TableId::ProjectHistory.index() as u32;

const FEED_FIELDS: [&str; 33] = [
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
    "window",
    "scopes",
    "numeric_target",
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
    version: 14,
    title: "Event feed",
    shape: Shape::Log,
    key: "One occurrence for every dated event the recording holds or derives of the kinds the feed lists: native war, peace, annexation, release, state and guarantee events, country, air ace or news events fired, options chosen, decisions, event windows, nuclear strikes, war starts, capitulations, inferred peace (amended when a late native peace arrives), faction joins and departures, subject relations and finished special projects; its child rows are the event's recorded details",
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
    missing: "An hour whose holders are not known is dark and emits no events; an hour where any input table (feed events, nuclear strikes, countries, country links, war relations, capitulation, factions, faction members, subjects, slice reads, projects or project history) is not complete is dark and skips only the kinds that need it; an hour whose feed read in part (a recorded incomplete read or refused script families), whose event windows were not recorded, or whose inferred peace or unattributed war/capitulation/subject transition could not be resolved is dark and still lists proven events; an hour no session recorded is dark; a country no slot holds is not recorded naming why; when country appearance, political parties or event feed history are unavailable at the hour, affected decision names and mission lifecycle details are marked partial or not recorded naming why; where the recorded content's air ace on_action hooks cannot be read, a country event stays a country event marked partial naming why",
};

pub static DATASET: StreamDataset = StreamDataset { descriptor: &FEED_LOG, inputs: &INPUTS, kind: Kind::Log, seed: Seed::RunStart, open, stored: dataset::Stored::Form(dataset::form::Form::new(dataset::form::Shape::Log, dataset::form::Carry::Concatenate, dataset::form::Served::Hours).display(&["date", "event"])) };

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
    pub(crate) const WAR_START: u8 = 2;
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

pub(crate) fn partial(text: &str, why: &str) -> TextValue {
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

mod words {
    pub(crate) const NO_ITEM: u8 = 1;
    pub const EVENT: u8 = 2;
    pub const DECISION: u8 = 3;
    pub const WINDOW: u8 = 4;
    pub(crate) const WEAPON: u8 = 5;
    pub const FACTION: u8 = 6;
    pub const PROJECT: u8 = 7;
    pub const STATE: u8 = 8;
    pub const CATEGORY: u8 = 9;
    pub const OPTION: u8 = 10;
    pub const DESCRIPTION: u8 = 11;
    pub const NOT_OFFERED: u8 = 12;
    pub const PROVINCE: u8 = 13;
    pub const GUARANTEE: u8 = 14;
}

const NONE: u8 = 0;

fn code(code: u8, rest: impl IntoIterator<Item = NameKey>) -> NameKey {
    NameKey::List(std::iter::once(NameKey::Code(code)).chain(rest).collect())
}

fn kept(text: &TextValue) -> NameKey {
    let mut w = Writer::default();
    text.encode(&mut w);
    NameKey::Bytes(Arc::from(w.bytes))
}

fn optional(text: Option<&str>) -> NameKey {
    text.map_or(NameKey::Code(NONE), |text| NameKey::Recorded(Arc::from(text)))
}

fn optional_of(key: &NameKey) -> Option<Option<&str>> {
    match key {
        NameKey::Code(NONE) => Some(None),
        other => other.text().map(Some),
    }
}

fn slot_key(slot: Option<u32>) -> NameKey {
    slot.map_or(NameKey::Code(NONE), |slot| NameKey::Id(u64::from(slot)))
}

fn slot_of(key: &NameKey) -> Option<Option<u32>> {
    match key {
        NameKey::Code(NONE) => Some(None),
        NameKey::Id(slot) => u32::try_from(*slot).ok().map(Some),
        _ => None,
    }
}

fn spelling(text: &str) -> NameKey {
    NameKey::Spelling(Arc::from(text))
}

fn dating(read: i32, dated: Option<i32>, at_read: &[Option<&str>; 2], at_start: Result<[Option<&str>; 2], &str>) -> (i32, Option<TextValue>) {
    match at_start {
        Err(why) => (read, dated.map(|dated| partial(&format!("Hour {dated}"), why))),
        Ok(at_start) => {
            let (date, exact) = guarantees::guarantee_date(read, dated, at_read, &at_start);
            let shown = dated.map(|dated| if exact { words(&format!("Hour {dated}")) } else { partial(&format!("Hour {dated}"), GUARANTEE_TAGS_DIFFERED) });
            (date, shown)
        }
    }
}

struct Context<'f> {
    names: &'f Names,
    scripted: &'f Scripted,
    definitions: &'f Definitions,
    tenures: &'f Tenures,
}

impl Context<'_> {
    fn guarantee(&self, read: i32, dated: i32, at_read: [Option<&str>; 2], slots: [Option<u32>; 2]) -> (i32, TextValue) {
        let held = self.tenures.held_at(dated);
        let at_start = held.as_ref().map(|held| slots.map(|slot| slot.and_then(|slot| unique(held, slot)))).map_err(|why| &**why);
        let (date, shown) = dating(read, Some(dated), &at_read, at_start);
        (date, shown.unwrap_or_else(|| words(&format!("Hour {dated}"))))
    }

    fn guaranteed(&self, key: &[NameKey]) -> Option<(i32, TextValue)> {
        let [NameKey::Hour(read), NameKey::Hour(dated), actor, target, actor_slot, target_slot] = key else { return None };
        Some(self.guarantee(*read, *dated, [optional_of(actor)?, optional_of(target)?], [slot_of(actor_slot)?, slot_of(target_slot)?]))
    }

    fn date(&self, key: &NameKey) -> Option<i32> {
        match key.list() {
            [NameKey::Hour(hour)] => Some(*hour),
            [NameKey::Code(words::GUARANTEE), rest @ ..] => self.guaranteed(rest).map(|(date, _)| date),
            _ => None,
        }
    }

    fn province(&self, province: u32, state: Option<u32>, tag: &NameKey) -> Option<TextValue> {
        let found;
        let vp_tag = match tag.list() {
            [NameKey::Code(NONE)] => None,
            [NameKey::Recorded(tag)] => Some(&**tag),
            [NameKey::Id(slot), NameKey::Hour(hour), fallback] => {
                let slot = u32::try_from(*slot).ok()?;
                found = self.tenures.held_at(*hour).ok().and_then(|held| unique(&held, slot).map(str::to_owned));
                found.as_deref().or(optional_of(fallback)?)
            }
            _ => return None,
        };
        Some(dataset::definitions::province_name(dataset::definitions::ProvinceNameQuery { province, vp_tag, state, ..Default::default() }, self.names, self.definitions))
    }

    fn words(&self, key: &NameKey) -> Option<(TextValue, Cell)> {
        if let NameKey::Bytes(bytes) = key {
            return Some((TextValue::decode(&mut Reader::new(bytes)).ok()?, Cell::Empty));
        }
        let (names, definitions) = (self.names, self.definitions);
        let (list, fired) = match key.list() {
            [NameKey::Code(words::EVENT | words::DECISION | words::OPTION | words::DESCRIPTION | words::CATEGORY), _, fired] | [NameKey::Code(words::DESCRIPTION), _, fired, _] => (&key.list()[..2], occurrence::fired_ref(fired)?),
            [NameKey::Code(words::NOT_OFFERED), _, _, _, fired] => (&key.list()[..4], occurrence::fired_ref(fired)?),
            other => (other, None),
        };
        let naming = Naming::fired(names, self.scripted, fired);
        Some(match list {
            [NameKey::Code(words::NO_ITEM)] => (TextValue::NotApplicable(reason(NO_ITEM)), Cell::Empty),
            [NameKey::Code(words::EVENT), token] => match optional_of(token)? {
                Some(token) => feed_logs::resolve_event_title_art(definitions, naming, token),
                None => (TextValue::NotRecorded(reason(NO_TOKEN)), Cell::Empty),
            },
            [NameKey::Code(words::DECISION), decision] => feed_logs::decision_name_and_art(definitions, naming, decision)?,
            [NameKey::Code(words::WINDOW), title, picture] => {
                let (title, _) = self.words(title)?;
                let art = match optional_of(picture)? {
                    Some(picture) if matches!(definitions.sprite_declared(picture), Ok(true)) => Cell::Art(dataset::art::sprite(picture, title.text().map_or(picture, |text| text.as_str()))),
                    _ => Cell::Empty,
                };
                (title, art)
            }
            [NameKey::Code(words::WEAPON), NameKey::Spelling(spelled)] => (names.text(spelled), Cell::Empty),
            [NameKey::Code(words::FACTION), NameKey::Id(faction), named] => (dataset::faction_names::of_key(definitions, *faction, named)?, Cell::Empty),
            [NameKey::Code(words::PROJECT), NameKey::Spelling(token), tag] => {
                let prefixed = optional_of(tag)?.map(|tag| format!("{tag}_{token}")).filter(|prefixed| names.holds(prefixed));
                if let Some(prefixed) = prefixed.as_deref().filter(|prefixed| names.is_withheld(prefixed)) {
                    return Some((names.text(prefixed), Cell::Empty));
                }
                let localised = prefixed.and_then(|prefixed| names.get(&prefixed).ok().flatten()).filter(|localised| !localised.trim().is_empty());
                (localised.map_or_else(|| names.text(token), |localised| words(&localised)), Cell::Empty)
            }
            [NameKey::Code(words::STATE), NameKey::Id(state)] => (dataset::definitions::state_template_name(u32::try_from(*state).ok()?, names, definitions), Cell::Empty),
            [NameKey::Code(words::CATEGORY), NameKey::Spelling(token)] => match feed_logs::decision_category(definitions, naming, token) {
                Cell::Text(text) => (text, Cell::Empty),
                _ => return None,
            },
            [NameKey::Code(words::OPTION), option] => match feed_logs::option_cell(definitions, naming, option)? {
                Cell::Text(text) => (text, Cell::Empty),
                _ => return None,
            },
            [NameKey::Code(words::DESCRIPTION), NameKey::Spelling(token)] => {
                let window = key.list().get(3).unwrap_or(&feed_logs::WINDOW_UNSEEN);
                let description = feed_logs::resolve_event_description(definitions, naming, token).unwrap_or_else(|| TextValue::NotApplicable(reason(NO_DESCRIPTION)));
                (feed_logs::described(definitions, Some(token), description, window), Cell::Empty)
            }
            [NameKey::Code(words::NOT_OFFERED), NameKey::Spelling(token), NameKey::Id(ordinal), NameKey::Id(count)] => {
                (feed_logs::resolve_event_option_at(definitions, naming, token, *ordinal, *count)?, Cell::Empty)
            }
            [NameKey::Code(words::PROVINCE), NameKey::Id(province), state, tag] => (self.province(u32::try_from(*province).ok()?, slot_of(state)?, tag)?, Cell::Empty),
            [NameKey::Code(words::GUARANTEE), rest @ ..] => (self.guaranteed(rest)?.1, Cell::Empty),
            _ => return None,
        })
    }
}

pub fn hidden(facts: &Facts, key: &NameKey) -> bool {
    match key.list() {
        [_, said] => match said.list() {
            [NameKey::Code(words::EVENT), token, ..] => optional_of(token).flatten().is_some_and(|token| feed_logs::event_hidden(&facts.definitions, token)),
            _ => false,
        },
        _ => false,
    }
}

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    let [date, said] = key?.list() else { return None };
    let context = Context { names: &facts.names, scripted: &facts.scripted, definitions: &facts.definitions, tenures: &facts.tenures };
    let (text, art) = context.words(said)?;
    Some(Named::Cells(vec![Cell::Int(i64::from(context.date(date)?)), Cell::Text(text), art]))
}

pub fn date_of(facts: &Facts, key: &NameKey) -> Option<i32> {
    let [date, _] = key.list() else { return None };
    match date.list() {
        [NameKey::Hour(hour)] => Some(*hour),
        _ => {
            let context = Context { names: &facts.names, scripted: &facts.scripted, definitions: &facts.definitions, tenures: &facts.tenures };
            context.date(date)
        }
    }
}

pub fn news_dispatch_token(key: &NameKey) -> Option<&str> {
    let [_, event] = key.list() else { return None };
    let [NameKey::Code(words::EVENT), token, ..] = event.list() else { return None };
    token.text()
}

pub fn named_shallow(facts: &Facts, cells: &[Cell], key: Option<&NameKey>) -> Option<Vec<Cell>> {
    let is_news = matches!(cells.get(column::KIND), Some(Cell::Text(text)) if text.text().map(Text::as_str) == Some("News event"));
    let [date, event] = key?.list() else { return None };
    let identity = if is_news {
        let [NameKey::Code(words::EVENT), token, ..] = event.list() else { return None };
        Cell::Text(words(token.text()?))
    } else {
        Cell::Empty
    };
    let context = Context { names: &facts.names, scripted: &facts.scripted, definitions: &facts.definitions, tenures: &facts.tenures };
    Some(vec![Cell::Int(i64::from(context.date(date)?)), identity, Cell::Empty])
}

pub(crate) fn description_token(detail: &Child) -> Option<&str> {
    let [NameKey::Code(words::DESCRIPTION), token, ..] = detail.named.as_ref()?.list() else { return None };
    token.text()
}

pub const CHILD_NAMED: &[&str] = &["event"];

pub fn child_columns(_: &NameKey) -> Option<&'static [&'static str]> {
    Some(CHILD_NAMED)
}

pub fn child_named(facts: &Facts, key: &NameKey) -> Option<Vec<Cell>> {
    let context = Context { names: &facts.names, scripted: &facts.scripted, definitions: &facts.definitions, tenures: &facts.tenures };
    Some(vec![Cell::Text(context.words(key)?.0)])
}

#[derive(Default)]
struct Span {
    tag: Arc<str>,
    first: i32,
    last: Option<i32>,
}

impl Span {
    fn covers(&self, hour: i32) -> bool {
        self.first <= hour && self.last.is_none_or(|last| hour <= last)
    }
}

#[derive(Default)]
struct HolderHistory {
    held: BTreeMap<u32, Vec<Span>>,
    refused: bool,
}

impl HolderHistory {
    fn update(&mut self, hour: i32, rescan: bool, changed: BTreeSet<u32>, holding: &Holding) {
        if holding.refused().is_some() {
            for span in self.held.values_mut().flatten().filter(|span| span.last.is_none()) {
                span.last = Some(hour - 1);
            }
            self.refused = true;
            return;
        }
        let slots: BTreeSet<u32> = if rescan || self.refused { self.held.iter().filter(|(_, spans)| spans.iter().any(|span| span.last.is_none())).map(|(&slot, _)| slot).chain(holding.slots()).collect() } else { changed };
        self.refused = false;
        for slot in slots {
            let now: Vec<&str> = match holding.holder(slot) {
                None => Vec::new(),
                Some(Holder::One { tag, .. }) => vec![tag],
                Some(Holder::Many(tags)) => tags,
            };
            let spans = self.held.entry(slot).or_default();
            for span in spans.iter_mut().filter(|span| span.last.is_none() && !now.contains(&&*span.tag)) {
                span.last = Some(hour - 1);
            }
            for tag in now {
                if !spans.iter().any(|span| span.last.is_none() && &*span.tag == tag) {
                    spans.push(Span { tag: Arc::from(tag), first: hour, last: None });
                }
            }
            if spans.is_empty() {
                self.held.remove(&slot);
            }
        }
    }

    fn covers(&self, slot: u32, hour: i32) -> bool {
        self.held.get(&slot).is_some_and(|spans| spans.iter().any(|span| span.covers(hour)))
    }

    fn unique(&self, slot: u32, hour: i32) -> Option<&str> {
        let mut found: Option<&str> = None;
        for span in self.held.get(&slot)?.iter().filter(|span| span.covers(hour)) {
            match found {
                None => found = Some(&span.tag),
                Some(prev) if prev == &*span.tag => {}
                Some(_) => return None,
            }
        }
        found
    }

    fn put(&self, w: &mut Writer) {
        w.bool(self.refused);
        w.usize(self.held.len());
        for (&slot, spans) in &self.held {
            w.u64(u64::from(slot));
            w.list(spans, |w, span| {
                w.str(&span.tag);
                w.i64(i64::from(span.first));
                w.opt(&span.last, |w, last| w.i64(i64::from(*last)));
            });
        }
    }

    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let refused = r.bool()?;
        let mut held = BTreeMap::new();
        for _ in 0..r.usize()? {
            let slot = u32_of(r)?;
            held.insert(slot, r.list(|r| Ok(Span { tag: r.str()?, first: i32_of(r)?, last: r.opt(i32_of)? }))?);
        }
        Ok(Self { held, refused })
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

    fn put(&self, w: &mut Writer) {
        match self {
            Party::Held(slot) => {
                w.u8(0);
                w.u64(u64::from(*slot));
            }
            Party::Nobody => w.u8(1),
            Party::Unheld(why) => {
                w.u8(2);
                w.str(why);
            }
        }
    }

    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(match r.u8()? {
            0 => Party::Held(u32_of(r)?),
            1 => Party::Nobody,
            2 => Party::Unheld(r.str()?.to_string()),
            tag => return Err(CodecError::BadTag(tag)),
        })
    }
}

struct Occurrence {
    date: i32,
    dated: NameKey,
    kind: TextValue,
    category: &'static str,
    event: NameKey,
    parties: [Party; 2],
    involved: Vec<u32>,
    details: Vec<Detail>,
    pending: Option<(PendingEvent, u8)>,
}

impl Occurrence {
    fn new(date: i32, kind: &str, category: &'static str, event: NameKey, parties: [Party; 2], involved: Vec<u32>) -> Self {
        Self { date, dated: NameKey::Hour(date), kind: words(kind), category, event, parties, involved, details: Vec::new(), pending: None }
    }

    fn answer(&mut self, option: &mut Occurrence, ordinal: Option<i64>) {
        let [NameKey::Code(words::EVENT), token, fired] = self.event.list() else { return };
        let token = token.text().or_else(|| option.event.list().get(1)?.text());
        let key = code(words::OPTION, [feed_logs::option_key(token, ordinal), fired.clone()]);
        self.details.push(Detail::named(option.date, "Chosen option", key.clone()));
        self.pending = None;
        option.details = vec![Detail::named(option.date, "Chosen option", key)];
        option.event = code(words::EVENT, [optional(token), fired.clone()]);
    }
}

struct Detail {
    hour: i32,
    what: &'static str,
    text: NameKey,
    party: Option<Party>,
    amount: Cell,
}

impl Detail {
    fn text(hour: i32, what: &'static str, text: TextValue) -> Self {
        Self::named(hour, what, kept(&text))
    }

    fn named(hour: i32, what: &'static str, text: NameKey) -> Self {
        Self { hour, what, text, party: None, amount: not_applicable(NOT_A_FIGURE) }
    }

    fn amount(hour: i32, what: &'static str, amount: Cell) -> Self {
        Self { hour, what, text: kept(&TextValue::NotApplicable(reason(NOT_AN_EFFECT))), party: None, amount }
    }
}

fn no_item() -> NameKey {
    code(words::NO_ITEM, [])
}

fn involved(parties: impl IntoIterator<Item = Option<u32>>) -> Vec<u32> {
    let mut involved: Vec<u32> = parties.into_iter().flatten().collect();
    involved.sort_unstable();
    involved.dedup();
    involved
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

type PendingEvent = (u64, u32);

#[derive(Clone, PartialEq)]
struct Firing {
    born: i32,
    id: u64,
    date: i32,
    kind: u8,
    receiver: Party,
    event: NameKey,
}

impl Firing {
    fn put(&self, w: &mut Writer) {
        w.i64(i64::from(self.born));
        w.u64(self.id);
        w.i64(i64::from(self.date));
        w.u8(self.kind);
        self.receiver.put(w);
        self.event.put(w);
    }

    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(Self { born: i32_of(r)?, id: r.u64()?, date: i32_of(r)?, kind: r.u8()?, receiver: Party::take(r)?, event: NameKey::take(r)? })
    }

    fn answered(self, kind: TextValue, option: &mut Occurrence, ordinal: Option<i64>) -> AmendEntry {
        let slots: Vec<_> = self.receiver.slot().into_iter().collect();
        let prior_index = slots.iter().copied().map(u64::from).collect();
        let mut occurrence = Occurrence { kind, ..Occurrence::new(self.date, label(self.kind).unwrap_or("Recorded event"), POLITICS, self.event, [self.receiver, Party::Nobody], slots) };
        occurrence.answer(option, ordinal);
        AmendEntry { born: self.born, id: self.id, prior_index, occurrence }
    }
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

    fn put(&self, w: &mut Writer) {
        put_pairs(w, &self.links);
        put_pairs(w, &self.country_slot);
        let mut countries: Vec<(&u32, &Vec<u32>)> = self.slot_countries.iter().collect();
        countries.sort_unstable_by_key(|(slot, _)| **slot);
        w.list(&countries, |w, (slot, ids)| {
            w.u64(u64::from(**slot));
            w.list(ids, |w, id| w.u64(u64::from(*id)));
        });
        w.list(&self.active, |w, (a, b)| {
            w.u64(u64::from(*a));
            w.u64(u64::from(*b));
        });
        let mut held: Vec<u32> = self.held_slots.iter().copied().collect();
        held.sort_unstable();
        w.list(&held, |w, slot| w.u64(u64::from(*slot)));
    }

    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            links: pairs_of(r)?,
            country_slot: pairs_of(r)?,
            slot_countries: r.list(|r| Ok((u32_of(r)?, r.list(u32_of)?)))?.into_iter().collect(),
            active: r.list(|r| Ok((u32_of(r)?, u32_of(r)?)))?,
            held_slots: r.list(u32_of)?.into_iter().collect(),
        })
    }
}

fn put_pairs(w: &mut Writer, map: &HashMap<u32, u32>) {
    let mut pairs: Vec<(u32, u32)> = map.iter().map(|(&a, &b)| (a, b)).collect();
    pairs.sort_unstable();
    w.list(&pairs, |w, (a, b)| {
        w.u64(u64::from(*a));
        w.u64(u64::from(*b));
    });
}

fn pairs_of(r: &mut Reader<'_>) -> Result<HashMap<u32, u32>, CodecError> {
    Ok(r.list(|r| Ok((u32_of(r)?, u32_of(r)?)))?.into_iter().collect())
}

struct FactionHourState {
    members: BTreeMap<u32, u64>,
    names: HashMap<u64, NameKey>,
    parties: HashMap<u32, Party>,
}

impl FactionHourState {
    fn put(&self, w: &mut Writer) {
        w.list(&self.members.iter().collect::<Vec<_>>(), |w, (country, faction)| {
            w.u64(u64::from(**country));
            w.u64(**faction);
        });
        let mut names: Vec<(&u64, &NameKey)> = self.names.iter().collect();
        names.sort_unstable_by_key(|(faction, _)| **faction);
        w.list(&names, |w, (faction, name)| {
            w.u64(**faction);
            name.put(w);
        });
        let mut parties: Vec<(&u32, &Party)> = self.parties.iter().collect();
        parties.sort_unstable_by_key(|(country, _)| **country);
        w.list(&parties, |w, (country, party)| {
            w.u64(u64::from(**country));
            party.put(w);
        });
    }

    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            members: r.list(|r| Ok((u32_of(r)?, r.u64()?)))?.into_iter().collect(),
            names: r.list(|r| Ok((r.u64()?, NameKey::take(r)?)))?.into_iter().collect(),
            parties: r.list(|r| Ok((u32_of(r)?, Party::take(r)?)))?.into_iter().collect(),
        })
    }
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
    window: usize,
    scopes: usize,
    numeric_target: usize,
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
            window: f("window"),
            scopes: f("scopes"),
            numeric_target: f("numeric_target"),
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
    scripted: Arc<Scripted>,
    definitions: Arc<Definitions>,
    show_hidden: bool,
    tenures: Arc<Tenures>,
    holders: HolderHistory,
    rescan: bool,
    keyed: Keyed,
    holding: Holding,
    look: LookTracker,
    history: HistoryReader,
    lexicon: Lexicon,
    feed: FeedFields,
    strike: StrikeFields,
    derived: DerivedFields,
    seen: KeptSet<u128>,
    pending: Kept<PendingEvent, Firing>,
    partial_reads: Kept<i32, ()>,
    struck: KeptSet<u128>,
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
    prev_factions: Option<FactionHourState>,
    used_faction_tokens: HashSet<u32>,
    used_faction_tokens_ready: bool,
    prev_faction_links_ok: Option<bool>,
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
    told: [Scalars; 5],
}

const SCALARS: u8 = handover::OWN;
const SEEN: u8 = handover::OWN + 1;
const STRUCK: u8 = handover::OWN + 2;
const PARTIAL_READS: u8 = handover::OWN + 3;
const HOLDERS: u8 = handover::OWN + 4;
const WAR_STATE: u8 = handover::OWN + 5;
const FACTION_STATE: u8 = handover::OWN + 6;
const PROJECT_STATE: u8 = handover::OWN + 7;
const PENDING: u8 = handover::OWN + 8;
const BLOBS: [u8; 5] = [SCALARS, HOLDERS, WAR_STATE, FACTION_STATE, PROJECT_STATE];

fn put_unit(_: &(), _: &mut Writer) {}

fn put_war_party(w: &mut Writer, party: &WarParty) {
    w.u64(u64::from(party.raw));
    w.opt(&party.id, |w, id| w.u64(u64::from(*id)));
    w.opt(&party.slot, |w, slot| w.u64(u64::from(*slot)));
    w.opt(&party.missing, |w, missing| w.u8(u8::from(*missing == MissingParty::NoCountry)));
}

fn war_party_of(r: &mut Reader<'_>) -> Result<WarParty, CodecError> {
    Ok(WarParty { raw: u32_of(r)?, id: r.opt(u32_of)?, slot: r.opt(u32_of)?, missing: r.opt(|r| Ok(if r.u8()? == 0 { MissingParty::NoLink } else { MissingParty::NoCountry }))? })
}

fn put_native_party(w: &mut Writer, party: &NativeParty) {
    w.u64(u64::from(party.reference));
    w.opt(&party.id, |w, id| w.u64(u64::from(*id)));
    w.opt(&party.slot, |w, slot| w.u64(u64::from(*slot)));
}

fn native_party_of(r: &mut Reader<'_>) -> Result<NativeParty, CodecError> {
    Ok(NativeParty { reference: u32_of(r)?, id: r.opt(u32_of)?, slot: r.opt(u32_of)? })
}

fn put_entry(w: &mut Writer, entry: &HistoryEntry) {
    w.u64(u64::from(entry.ordinal));
    w.u64(u64::from(entry.reward));
    w.u64(u64::from(entry.option));
    w.i64(i64::from(entry.date));
}

fn entry_of(r: &mut Reader<'_>) -> Result<HistoryEntry, CodecError> {
    Ok(HistoryEntry { ordinal: u32_of(r)?, reward: u32_of(r)?, option: u32_of(r)?, date: i32_of(r)? })
}

fn sorted<T: Ord + Clone>(set: &HashSet<T>) -> Vec<T> {
    let mut held: Vec<T> = set.iter().cloned().collect();
    held.sort_unstable();
    held
}

impl Feed {
    fn new(facts: &Facts) -> Self {
        Self {
            out: LogOut::new(&FEED_LOG),
            names: Arc::clone(&facts.names),
            scripted: Arc::clone(&facts.scripted),
            definitions: Arc::clone(&facts.definitions),
            show_hidden: facts.show_hidden,
            tenures: Arc::clone(&facts.tenures),
            holders: HolderHistory::default(),
            rescan: false,
            keyed: Keyed::default(),
            holding: Holding::default(),
            look: LookTracker::new(),
            history: HistoryReader::new(),
            lexicon: Lexicon::default(),
            feed: FeedFields::new(),
            strike: StrikeFields::new(),
            derived: DerivedFields::new(),
            seen: KeptSet::new(),
            pending: Kept::new(),
            partial_reads: Kept::new(),
            struck: KeptSet::new(),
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
            prev_factions: None,
            used_faction_tokens: HashSet::new(),
            used_faction_tokens_ready: false,
            prev_faction_links_ok: None,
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
            told: Default::default(),
        }
    }

    fn context(&self) -> Context<'_> {
        Context { names: &self.names, scripted: &self.scripted, definitions: &self.definitions, tenures: &self.tenures }
    }

    fn within(&self, hour: i32, now: i32) -> bool {
        self.first.is_some_and(|first| first <= hour && hour <= now)
    }

    fn flags(&self) -> u8 {
        [self.war_starts_synced, self.caps_synced, self.subjects_synced, self.projects_synced, self.history_synced, self.slices_synced].iter().enumerate().fold(0u8, |flags, (at, &on)| flags | (u8::from(on) << at))
    }

    fn blob(&self, part: u8) -> Vec<u8> {
        handover::bytes(|w| match part {
            SCALARS => {
                w.u64(self.next);
                w.opt(&self.first, |w, first| w.i64(i64::from(*first)));
                w.opt(&self.next_war_deadline, |w, deadline| w.i64(i64::from(*deadline)));
                w.u8(self.flags());
            }
            HOLDERS => self.holders.put(w),
            WAR_STATE => {
                w.list(&sorted(&self.seen_war_starts), |w, &(a, b, hour)| {
                    w.u64(u64::from(a));
                    w.u64(u64::from(b));
                    w.i64(i64::from(hour));
                });
                w.list(&sorted(&self.seen_capitulations), |w, &(country, hour)| {
                    w.u64(u64::from(country));
                    w.i64(i64::from(hour));
                });
                w.list(&sorted(&self.seen_subjects), |w, &(a, b, hour)| {
                    w.u64(u64::from(a));
                    w.u64(u64::from(b));
                    w.i64(i64::from(hour));
                });
                w.list(&self.native_war_ends, |w, end| {
                    w.i64(i64::from(end.hour));
                    w.i64(i64::from(end.observed));
                    put_native_party(w, &end.actor);
                    put_native_party(w, &end.target);
                });
                w.list(&self.inferred_peaces, |w, peace| {
                    w.i64(i64::from(peace.born));
                    w.u64(peace.id);
                    w.i64(i64::from(peace.end.hour));
                    for party in &peace.end.parties {
                        put_war_party(w, party);
                    }
                    for slot in &peace.end.slots_at_end {
                        w.opt(slot, |w, slot| w.u64(u64::from(*slot)));
                    }
                    w.list(&peace.prior_index, |w, slot| w.u64(*slot));
                    w.bool(peace.superseded);
                });
                w.opt(&self.prev_wars, |w, wars| wars.put(w));
            }
            FACTION_STATE => w.opt(&self.prev_factions, |w, factions| factions.put(w)),
            _ => {
                w.list(&sorted(&self.seen_completions), |w, (owner, local, entry)| {
                    w.u64(u64::from(*owner));
                    w.u64(u64::from(*local));
                    put_entry(w, entry);
                });
                let mut projects: Vec<(&(u32, u32), &(u32, u32, u8))> = self.projects.iter().collect();
                projects.sort_unstable_by_key(|(key, _)| **key);
                w.list(&projects, |w, ((owner, local), (definition, offset, not_completed))| {
                    for value in [owner, local, definition, offset] {
                        w.u64(u64::from(*value));
                    }
                    w.u8(*not_completed);
                });
                w.list(&self.recent_projects_complete.iter().collect::<Vec<_>>(), |w, hour| w.i64(i64::from(**hour)));
                w.list(&self.project_history.iter().collect::<Vec<_>>(), |w, ((owner, local), entries)| {
                    w.u64(u64::from(*owner));
                    w.u64(u64::from(*local));
                    w.list(&entries.values().collect::<Vec<_>>(), |w, entry| put_entry(w, entry));
                });
                w.list(&self.recent_history_complete.iter().collect::<Vec<_>>(), |w, hour| w.i64(i64::from(**hour)));
                let mut stamps: Vec<(u32, i32)> = self.last_history_stamp.iter().map(|(&owner, &hour)| (owner, hour)).collect();
                stamps.sort_unstable();
                w.list(&stamps, |w, (owner, hour)| {
                    w.u64(u64::from(*owner));
                    w.i64(i64::from(*hour));
                });
            }
        })
    }

    fn import_blob(&mut self, part: u8, bytes: &[u8]) -> Result<(), String> {
        let what = "event feed's state";
        match part {
            SCALARS => {
                let (next, first, deadline, flags) = handover::read(what, bytes, |r| Ok((r.u64()?, r.opt(i32_of)?, r.opt(i32_of)?, r.u8()?)))?;
                (self.next, self.first, self.next_war_deadline) = (next, first, deadline);
                let on = |at: u8| flags & (1 << at) != 0;
                (self.war_starts_synced, self.caps_synced, self.subjects_synced, self.projects_synced, self.history_synced, self.slices_synced) = (on(0), on(1), on(2), on(3), on(4), on(5));
            }
            HOLDERS => self.holders = handover::read(what, bytes, HolderHistory::take)?,
            WAR_STATE => handover::read(what, bytes, |r| {
                self.seen_war_starts = r.list(|r| Ok((u32_of(r)?, u32_of(r)?, i32_of(r)?)))?.into_iter().collect();
                self.seen_capitulations = r.list(|r| Ok((u32_of(r)?, i32_of(r)?)))?.into_iter().collect();
                self.seen_subjects = r.list(|r| Ok((u32_of(r)?, u32_of(r)?, i32_of(r)?)))?.into_iter().collect();
                self.native_war_ends = r.list(|r| Ok(NativeWarEnd { hour: i32_of(r)?, observed: i32_of(r)?, actor: native_party_of(r)?, target: native_party_of(r)? }))?;
                self.inferred_peaces = r.list(|r| {
                    let (born, id, hour) = (i32_of(r)?, r.u64()?, i32_of(r)?);
                    let parties = [war_party_of(r)?, war_party_of(r)?];
                    let slots_at_end = [r.opt(u32_of)?, r.opt(u32_of)?];
                    Ok(InferredPeace { born, id, end: WarEnd { hour, parties, slots_at_end }, prior_index: r.list(Reader::u64)?, superseded: r.bool()? })
                })?;
                self.prev_wars = r.opt(WarHourState::take)?;
                Ok(())
            })?,
            FACTION_STATE => {
                self.prev_factions = handover::read(what, bytes, |r| r.opt(FactionHourState::take))?;
                self.used_faction_tokens.clear();
                self.used_faction_tokens_ready = false;
                self.prev_faction_links_ok = None;
            }
            _ => handover::read(what, bytes, |r| {
                self.seen_completions = r.list(|r| Ok((u32_of(r)?, u32_of(r)?, entry_of(r)?)))?.into_iter().collect();
                self.projects = r.list(|r| Ok(((u32_of(r)?, u32_of(r)?), (u32_of(r)?, u32_of(r)?, r.u8()?))))?.into_iter().collect();
                self.recent_projects_complete = r.list(i32_of)?.into_iter().collect();
                self.project_history = r.list(|r| Ok(((u32_of(r)?, u32_of(r)?), r.list(entry_of)?.into_iter().map(|entry| (entry.ordinal, entry)).collect())))?.into_iter().collect();
                self.recent_history_complete = r.list(i32_of)?.into_iter().collect();
                self.last_history_stamp = r.list(|r| Ok((u32_of(r)?, i32_of(r)?)))?.into_iter().collect();
                Ok(())
            })?,
        }
        Ok(())
    }

    fn invalidate_step_state(&mut self) {
        self.prev_wars = None;
        self.war_starts_synced = false;
        self.caps_synced = false;
        self.subjects_synced = false;
        self.next_war_deadline = None;
        self.prev_factions = None;
        self.used_faction_tokens.clear();
        self.used_faction_tokens_ready = false;
        self.prev_faction_links_ok = None;
        self.projects_synced = false;
        self.history_synced = false;
        self.slices_synced = false;
    }

    fn reset(&mut self) {
        self.holding = Holding::default();
        self.holders = HolderHistory::default();
        self.look.reset();
        self.lexicon.forget();
        self.seen.clear();
        for (_, firing) in self.pending.iter() {
            self.out.close(firing.born, firing.id);
        }
        self.pending.clear();
        self.partial_reads.clear();
        self.struck.clear();
        self.seen_war_starts.clear();
        self.seen_capitulations.clear();
        self.seen_subjects.clear();
        self.seen_completions.clear();
        self.native_war_ends.clear();
        for peace in self.inferred_peaces.iter().filter(|peace| !peace.superseded) {
            self.out.close(peace.born, peace.id);
        }
        self.inferred_peaces.clear();
        self.prev_wars = None;
        self.war_starts_synced = false;
        self.caps_synced = false;
        self.subjects_synced = false;
        self.next_war_deadline = None;
        self.prev_factions = None;
        self.used_faction_tokens.clear();
        self.used_faction_tokens_ready = false;
        self.prev_faction_links_ok = None;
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

    fn held_tag(&self, slot: u32) -> Option<&str> {
        match self.holding.holder(slot) {
            Some(Holder::One { tag, .. }) => Some(tag),
            _ => None,
        }
    }

    fn slot_held_at(&self, slot: u32, hour: i32) -> bool {
        self.holding.held(slot) || self.holders.covers(slot, hour)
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
                None => Party::Unheld("This country was not held at this hour".to_owned()),
            },
            None => match slot.and_then(|slot| u32::try_from(slot).ok()) {
                Some(_) => Party::Unheld("This country was not held at this hour".to_owned()),
                None => Party::Unheld(none.to_owned()),
            },
        }
    }

    fn country(&self, country: Option<std::io::Result<EventFeedCountry>>, role: &str) -> Party {
        match country {
            None => Party::Unheld(format!("The {role} was not recorded")),
            Some(Err(_)) => Party::Unheld(format!("The {role} could not be read from the recording")),
            Some(Ok(country)) if country.id == 0 => Party::Unheld(format!("The recording names no {role}")),
            Some(Ok(country)) => self.party(None, Some(i64::from(country.id)), role),
        }
    }

    fn state_name(state: u32) -> NameKey {
        code(words::STATE, [NameKey::Id(u64::from(state))])
    }

    fn faction_name(&mut self, factions: &In<'_>, tokens: &In<'_>, faction: u64) -> NameKey {
        let Some(row) = factions.find(u128::from(faction)) else { return kept(&dataset::faction_names::name(faction, None, None)) };
        let stored = factions.text(self.derived.faction_name, row);
        let template = factions.number(self.derived.faction_template, row).and_then(|token| u32::try_from(token).ok());
        if let Some(tok) = template {
            self.used_faction_tokens.insert(tok);
        }
        let (_, named) = dataset::faction_names::keyed(&self.definitions, &mut self.lexicon, tokens, stored, template);
        code(words::FACTION, [NameKey::Id(faction), named])
    }

    fn project_name(&self, tokens: &In<'_>, definition: Option<u32>, owner_slot: Option<u32>, at_hour: i32) -> NameKey {
        let Some(def_id) = definition else {
            return kept(&TextValue::NotRecorded(reason("This project's kind was not recorded when it was completed")));
        };
        let token = match self.lexicon.spelling(tokens, def_id) {
            Ok(Some(token)) => token,
            Ok(None) => return kept(&TextValue::NotRecorded(reason("This project's name was not recorded"))),
            Err(why) => return kept(&TextValue::NotRecorded(reason(&why))),
        };
        let owner_tag = owner_slot.and_then(|slot| self.holders.unique(slot, at_hour).or_else(|| self.held_tag(slot)));
        code(words::PROJECT, [spelling(token), optional(owner_tag)])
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
            details.push(Detail::named(date, "State", Self::state_name(state)));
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
        let involved = involved([actor.slot(), target.slot(), ally.as_ref().and_then(Party::slot)]);
        Occurrence { details, ..Occurrence::new(date, label(kind).unwrap_or("Recorded event"), category(kind), no_item(), [actor, target], involved) }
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

    fn derived(&self, events: &In<'_>, at: u32, kind: u8, read: i32, now: i32) -> Occurrence {
        let f = &self.feed;
        let n = |column: usize| events.number(column, at);
        let actor = self.party(n(f.actor_slot), n(f.actor_id), "The recording names no country");
        let target = if kind == FeedEventRow::GUARANTEE_GRANTED { self.party(n(f.target_slot), n(f.target_id), "The recording names no guaranteed country") } else { Party::Nobody };
        let dated = n(f.dated).and_then(|dated| i32::try_from(dated).ok());
        let slots = [actor.slot(), target.slot()];
        let mut details = Vec::new();
        let (date, key) = if kind == FeedEventRow::GUARANTEE_GRANTED {
            let start = dated.unwrap_or(read);
            let at_read = slots.map(|slot| slot.and_then(|slot| self.holders.unique(slot, read)));
            match dated.filter(|_| !self.within(start, now)) {
                Some(dated) => {
                    let key = code(words::GUARANTEE, [NameKey::Hour(read), NameKey::Hour(dated), optional(at_read[0]), optional(at_read[1]), slot_key(slots[0]), slot_key(slots[1])]);
                    details.push(Detail::named(dated, "Recorded start", key.clone()));
                    (dated, key)
                }
                None => {
                    let at_start = slots.map(|slot| slot.and_then(|slot| self.holders.unique(slot, start)));
                    let (date, shown) = dating(read, dated, &at_read, Ok(at_start));
                    if let (Some(dated), Some(shown)) = (dated, shown) {
                        details.push(Detail::text(dated, "Recorded start", shown));
                    }
                    (date, NameKey::Hour(date))
                }
            }
        } else {
            if let Some(dated) = dated {
                details.push(Detail::text(dated, "Last read with states", partial(&format!("Hour {dated}"), DATED_FROM_READ)));
            }
            (read, NameKey::Hour(read))
        };
        let involved = involved(slots);
        Occurrence { dated: key, details, ..Occurrence::new(date, label(kind).unwrap_or("Recorded event"), category(kind), no_item(), [actor, target], involved) }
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
        presented: &HashMap<u32, EventPresentation>,
    ) -> Occurrence {
        let f = &self.feed;
        let n = |column: usize| events.number(column, at);
        let token = events.text(f.token, at).and_then(utf8).map(str::to_owned);
        let decision = (code::DECISION_SELECTED..=code::DECISION_COMPLETED).contains(&kind);
        let actor = self.party(n(f.actor_slot), n(f.actor_id), "The recording names no acting country");
        let target = self.party(n(f.target_slot), n(f.target_id), "The recording names no target country");
        let actor_id = n(f.actor_id).and_then(|id| u32::try_from(id).ok()).filter(|&id| id != 0);
        let mut details = Vec::new();
        let (event, parties) = if decision {
            let country_target = n(f.country_target).filter(|&id| id != 0);
            let title_target = country_target.map(|id| self.party(None, Some(id), "The recording names no target country").slot());
            let aimed = match country_target {
                Some(id) => self.party(None, Some(id), "The recording names no target country"),
                None => target,
            };
            let aimed = if aimed.slot().is_some() && aimed == actor { Party::Nobody } else { aimed };
            let look = token.as_ref().map(|_| self.look.decision_look(&self.holding, appearance, parties_in, actor.slot(), actor_id));
            let scope = feed_logs::decision_scope(&self.definitions, token.as_deref(), actor.slot(), title_target, n(f.numeric_target));
            let event = code(words::DECISION, [feed_logs::decision_key(token.as_deref(), look.as_ref()), occurrence::decision_key(date, scope)]);
            if let Some(token) = &token {
                details.push(Detail::named(date, "Decision category", code(words::CATEGORY, [spelling(token), occurrence::country_key(date, actor.slot())])));
            }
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
                Lifecycle::NotRecorded { .. } => {
                    matches!(kind, code::DECISION_TIMED_OUT | code::DECISION_COMPLETED | code::MISSION_ACTIVATED)
                        || lifecycle_raw.is_some()
                        || actor_id.is_none()
                        || !feed_logs::HistoryReader::unread(history)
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
                partial_read: self.partial_reads.contains_key(&read),
                political: feed_logs::read_optional_i64(events, f.political_power, at),
                command: feed_logs::read_optional_i64(events, f.command_power, at),
            };
            let mut cost = CostAccumulator::default();
            cost.push(reading);
            for (what, currency) in [("Political power cost", cost.political()), ("Command power cost", cost.command())] {
                if !matches!(currency, CurrencyCost::NoSelectionCost | CurrencyCost::NotApplicable(_)) {
                    details.push(Detail::amount(date, what, feed_logs::cost_cell(currency)));
                }
            }
            (event, [actor, aimed])
        } else if kind == code::EVENT_OPTION {
            let fired = occurrence::event_key(date, occurrence::scopes(events, f.scopes, at).as_deref(), &self.holding);
            details.push(Detail::named(date, "Chosen option", code(words::OPTION, [feed_logs::option_key(token.as_deref(), n(f.option)), fired.clone()])));
            (code(words::EVENT, [optional(token.as_deref()), fired]), [target, Party::Nobody])
        } else {
            let fired = occurrence::event_key(date, occurrence::scopes(events, f.scopes, at).as_deref(), &self.holding);
            if let Some(token) = &token {
                let shown = n(f.instance).and_then(|instance| u32::try_from(instance).ok()).and_then(|instance| presented.get(&instance)).and_then(|shown| feed_logs::window_shown(shown, Some(token)));
                let window = shown.unwrap_or_else(|| feed_logs::window_decided(n(f.window).and_then(|verdict| u32::try_from(verdict).ok())));
                details.push(Detail::named(date, "Description", code(words::DESCRIPTION, [spelling(token), fired.clone(), window])));
            }
            let receiver = if target == Party::Nobody { actor } else { target };
            (code(words::EVENT, [optional(token.as_deref()), fired]), [receiver, Party::Nobody])
        };
        let involved = involved(parties.iter().map(Party::slot));
        Occurrence { details, kind: self.scripted_kind(kind, token.as_deref()), ..Occurrence::new(date, label(kind).unwrap_or("Recorded event"), category(kind), event, parties, involved) }
    }

    fn scripted_kind(&self, kind: u8, token: Option<&str>) -> TextValue {
        let worded = label(kind).unwrap_or("Recorded event");
        let Some(token) = token.filter(|_| kind == code::SCRIPT_EVENT) else { return words(worded) };
        match self.definitions.ace_event(token) {
            Ok(true) => words(AIR_ACE_EVENT),
            Ok(false) => words(worded),
            Err(why) => partial(worded, &format!("{ACE_UNTOLD}: {why}")),
        }
    }

    fn window(&self, events: &In<'_>, at: u32, date: i32) -> Occurrence {
        let f = &self.feed;
        let n = |column: usize| events.number(column, at);
        let actor = self.party(n(f.actor_slot), n(f.actor_id), "The recording names no receiving country");
        let mut details = Vec::new();
        let event = match events.opaque::<Option<EventPresentation>>(f.presentation, at) {
            None | Some(Ok(None)) => kept(&TextValue::NotRecorded(reason(NO_PRESENTATION))),
            Some(Err(_)) => kept(&TextValue::NotRecorded(reason("This event window could not be read from the recording"))),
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
                        if let Some(token) = token.as_deref() {
                            for ordinal in (0..shown.option_count).filter(|&ordinal| !options.iter().any(|shown| shown.ordinal == Some(ordinal))) {
                                details.push(Detail::named(date, "Option not offered", code(words::NOT_OFFERED, [spelling(token), NameKey::Id(u64::from(ordinal)), NameKey::Id(u64::from(shown.option_count)), occurrence::unscoped_key(date)])));
                            }
                        }
                    }
                    Recorded::NotRecorded => details.push(Detail::text(date, "Option offered", TextValue::NotRecorded(reason("The offered options were not recorded")))),
                }
                let title = match (&shown.title, &token) {
                    (Recorded::Value(title), _) if utf8(title).is_some() => kept(&words(utf8(title).unwrap_or_default())),
                    (_, Some(token)) => code(words::EVENT, [optional(Some(token)), occurrence::unscoped_key(date)]),
                    _ => kept(&TextValue::NotRecorded(reason("The window's title was not recorded"))),
                };
                let picture = match &shown.picture {
                    Recorded::Value(Some(picture)) => utf8(picture),
                    _ => None,
                };
                code(words::WINDOW, [title, optional(picture)])
            }
        };
        let involved = actor.slot().into_iter().collect();
        Occurrence { details, ..Occurrence::new(date, label(FeedEventRow::WINDOW_PRESENTED).unwrap_or("Event window"), POLITICS, event, [actor, Party::Nobody], involved) }
    }

    fn weapon(&self, tokens: &In<'_>, nuke_type: Option<i64>) -> NameKey {
        let Some(ordinal) = nuke_type.and_then(|ordinal| u32::try_from(ordinal).ok()) else { return kept(&TextValue::NotRecorded(reason("The strike's nuclear type was not recorded"))) };
        let Some(token) = game_model::nukes::type_token(ordinal) else { return kept(&TextValue::NotRecorded(reason("This nuclear weapon is not one the game names"))) };
        match self.lexicon.spelling(tokens, token.id()) {
            Ok(Some(spelled)) if !token.spells(spelled.as_bytes()) => kept(&TextValue::NotRecorded(reason(token.mismatch()))),
            Ok(Some(spelled)) => code(words::WEAPON, [spelling(spelled)]),
            Ok(None) => kept(&TextValue::NotRecorded(reason("This nuclear weapon's name was not recorded"))),
            Err(why) => kept(&TextValue::NotRecorded(reason(&why))),
        }
    }

    fn strike(&self, strikes: &In<'_>, tokens: &In<'_>, at: u32, now: i32) -> Option<Occurrence> {
        let f = &self.strike;
        let n = |column: usize| strikes.number(column, at);
        let date = i32::try_from(n(f.hour)?).ok()?;
        let state = n(f.state).and_then(|state| u32::try_from(state).ok()).unwrap_or(0);
        let launcher = self.country(strikes.opaque::<EventFeedCountry>(f.launcher, at), "launching country");
        let owner = if state == 0 { Party::Nobody } else { self.country(strikes.opaque::<EventFeedCountry>(f.owner, at), "struck state's owner") };
        let mut details = Vec::new();
        if let Some(province) = n(f.province).and_then(|province| u32::try_from(province).ok()) {
            let tag = match owner.slot() {
                None => NameKey::Code(NONE),
                Some(slot) if !self.within(date, now) => NameKey::List(vec![NameKey::Id(u64::from(slot)), NameKey::Hour(date), optional(self.held_tag(slot))]),
                Some(slot) => optional(self.holders.unique(slot, date).or_else(|| self.held_tag(slot))),
            };
            let state = if state == 0 { NameKey::Code(NONE) } else { NameKey::Id(u64::from(state)) };
            details.push(Detail::named(date, "Province", code(words::PROVINCE, [NameKey::Id(u64::from(province)), state, tag])));
        }
        details.push(if state == 0 { Detail::text(date, "State", TextValue::NotApplicable(reason(NO_STATE))) } else { Detail::named(date, "State", Self::state_name(state)) });
        let refusals = strikes.opaque::<Vec<NuclearStrikeRefusal>>(f.refusals, at);
        let refused = |part: NuclearStrikePart, words: &str| -> Option<String> {
            match &refusals {
                None => Some(format!("The strike's refusals were not recorded, so its {words} cannot be proven complete")),
                Some(Err(_)) => Some("The strike could not be read from the recording".to_owned()),
                Some(Ok(list)) => {
                    let found: Vec<String> = list.iter().filter(|refusal| refusal.part == part).map(|refusal| format!("{} ({}×)", String::from_utf8_lossy(&refusal.reason), refusal.count)).collect();
                    (!found.is_empty()).then(|| format!("The strike's {words} were not recorded in full"))
                }
            }
        };
        let decoded = |what: &str, value: Option<std::io::Result<i64>>| -> Cell {
            match value {
                None => unrecorded(&format!("The strike's {what} were not recorded")),
                Some(Err(_)) => unrecorded(&format!("The strike's {what} could not be read from the recording")),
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
                (Some(Err(_)), _) | (_, Some(Err(_))) => unrecorded("The strike's units or air crews could not be read from the recording"),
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
                Some(Err(_)) => unrecorded("The strike's equipment losses could not be read from the recording"),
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
                Some(Err(_)) => unrecorded("The strike's war support changes could not be read from the recording"),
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
                Some(Err(_)) => unrecorded("The strike's building damage could not be read from the recording"),
                None => unrecorded("The strike's building damage was not recorded"),
            },
        };
        details.push(Detail::amount(date, "Building levels destroyed", buildings));
        let involved = involved([launcher.slot(), owner.slot()]);
        Some(Occurrence { details, ..Occurrence::new(date, NUCLEAR_STRIKE, WARS_PEACE, self.weapon(tokens, n(f.nuke_type)), [launcher, owner], involved) })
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
        let mut rows = if events.whole && !events.resumed { events.rows() } else { events.touched() };
        rows.sort_unstable_by_key(|&(_, key)| key);
        let complete_code = i64::from(EventFeedCoverage::Complete as u32);
        let mut fresh = Vec::new();
        for (at, key) in rows {
            if self.seen.insert(key, ()).is_some() {
                continue;
            }
            let f = &self.feed;
            let Some(kind) = events.number(f.kind, at).and_then(|kind| u8::try_from(kind).ok()) else { continue };
            let Some(read) = events.number(f.read, at).and_then(|read| i32::try_from(read).ok()) else { continue };
            if kind == FeedEventRow::READ_INCOMPLETE {
                if events.number(f.coverage, at) != Some(complete_code) {
                    self.partial_reads.insert(read, ());
                }
                if read >= first {
                    dark.extend(self.incomplete(events, at));
                }
                continue;
            }
            if read < first || self.hidden(events, at, kind) {
                continue;
            }
            fresh.push((at, key, kind, read));
        }
        let mut history_cache = None;
        let mut presented = HashMap::new();
        for &(at, _, kind, _) in &fresh {
            if kind == FeedEventRow::WINDOW_PRESENTED
                && let Some(Ok(Some(shown))) = events.opaque::<Option<EventPresentation>>(self.feed.presentation, at)
            {
                presented.entry(shown.instance).or_insert(shown);
            }
        }
        let mut just_fired = HashMap::<PendingEvent, usize>::new();
        let mut immediate = HashMap::<_, Option<usize>>::new();
        for (at, key, kind, read) in fresh {
            let f = &self.feed;
            let date = events.number(f.hour, at).and_then(|hour| i32::try_from(hour).ok()).map_or(at_hour, |hour| hour.min(at_hour));
            let mut occurrence = match kind {
                FeedEventRow::WINDOWS_UNRECORDED => {
                    dark.push("Event windows were not recorded from this hour on".to_owned());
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
                FeedEventRow::CEASED_TO_EXIST | FeedEventRow::GUARANTEE_GRANTED => self.derived(events, at, kind, read, at_hour),
                code::SCRIPT_EVENT..=code::DECISION_COMPLETED => self.scripted(events, at, key, kind, date, read, appearance, parties_in, history, &mut history_cache, &presented),
                FeedEventRow::WINDOW_PRESENTED => self.window(events, at, date),
                _ => continue,
            };
            if matches!(kind, code::SCRIPT_EVENT | code::NEWS_EVENT | code::EVENT_OPTION) {
                let generation = (key >> 64) as u64;
                let instance = events.number(f.instance, at).and_then(|n| u32::try_from(n).ok()).map(|n| (generation, n));
                let direct = || {
                    let receiver = occurrence.parties[0].slot()?;
                    let token = events.text(f.token, at).filter(|token| !token.is_empty())?;
                    Some((generation, date, receiver, token))
                };
                if kind == code::EVENT_OPTION {
                    let ordinal = events.number(f.option, at);
                    let current = match instance {
                        Some(key) => just_fired.remove(&key),
                        None => direct().and_then(|key| immediate.remove(&key)).flatten(),
                    };
                    if let Some(index) = current {
                        born[index].occurrence.answer(&mut occurrence, ordinal);
                    } else if let Some(firing) = instance.and_then(|key| self.pending.remove(&key)) {
                        let kind = self.scripted_kind(firing.kind, firing.event.list().get(1).and_then(NameKey::text));
                        amended.push(firing.answered(kind, &mut occurrence, ordinal));
                    }
                } else if let Some(key) = instance {
                    just_fired.insert(key, born.len());
                    occurrence.pending = Some((key, kind));
                } else if let Some(key) = direct() {
                    immediate.entry(key).and_modify(|slot| *slot = None).or_insert(Some(born.len()));
                }
            }
            born.push(BornEntry { order: (source_order::FEED, key), occurrence, inferred_peace: None });
        }
    }

    fn hidden(&self, events: &In<'_>, at: u32, kind: u8) -> bool {
        if self.show_hidden || !matches!(kind, code::SCRIPT_EVENT | code::NEWS_EVENT | code::EVENT_OPTION) {
            return false;
        }
        let Some(token) = events.text(self.feed.token, at).and_then(utf8) else { return false };
        feed_logs::event_hidden(&self.definitions, token)
    }

    fn strike_rows(&mut self, strikes: &In<'_>, tokens: &In<'_>, now: i32, born: &mut Vec<BornEntry>) {
        let mut rows = if strikes.whole && !strikes.resumed { strikes.rows() } else { strikes.touched() };
        rows.sort_unstable_by_key(|&(_, key)| key);
        for (at, key) in rows {
            if self.struck.insert(key, ()).is_some() {
                continue;
            }
            if let Some(occurrence) = self.strike(strikes, tokens, at, now) {
                born.push(BornEntry { order: (source_order::STRIKE, key), occurrence, inferred_peace: None });
            }
        }
    }

    fn war_rows(&mut self, wars: &In<'_>, countries: &In<'_>, links: &In<'_>, at_hour: i32, first: i32, born: &mut Vec<BornEntry>, dark: &mut Vec<String>) {
        let (wars_ok, countries_ok, links_ok) = (wars.complete(), countries.complete(), links.complete());
        if !wars_ok {
            dark.push((wars.refused("War relations are")).to_string());
        }
        if !countries_ok {
            dark.push((countries.refused("Countries are")).to_string());
        }
        if !links_ok {
            dark.push((links.refused("Countries are")).to_string());
        }
        if wars_ok && links_ok {
            let scan = if (wars.whole && !wars.resumed) || !self.war_starts_synced || wars.moved || links.moved { wars.rows() } else { wars.touched() };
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
                    dark.push("This war's start names no country the recording knows".to_owned());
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
                    occurrence: Occurrence::new(date, WAR_STARTED, WARS_PEACE, no_item(), [attacking, defending], involved),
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
        let quiet = self.prev_wars.as_ref().is_some_and(|prev| {
            prev.held_slots.len() == self.holding.slots().count()
                && self.holding.slots().all(|slot| prev.held_slots.contains(&slot))
                && prev.active.iter().all(|&(a, b)| prev.resolve(a).id.is_some() && prev.resolve(b).id.is_some())
                && !countries.whole
                && !countries.moved
                && (countries.quiet()
                    || (countries.deleted().iter().all(|&(_, key)| !prev.country_slot.contains_key(&(key as u32)))
                        && countries.touched().into_iter().all(|(row, key)| {
                            countries.number(self.derived.country_slot, row).and_then(|v| u32::try_from(v).ok()) == prev.country_slot.get(&(key as u32)).copied()
                        })))
        })
            && wars.unchanged()
            && !wars.moved
            && links.unchanged()
            && !links.moved
            && !deadline_hit;
        if quiet {
            return;
        }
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
                dark.push("This peace could not be confirmed because a country at war is not known".to_owned());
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
                            Some(_) => Party::Unheld("This country was not held at the previous hour".to_owned()),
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
                    occurrence: Occurrence::new(at_hour, PEACE, WARS_PEACE, no_item(), [pa, pb], involved),
                    inferred_peace: Some(end),
                });
            }
        }
        self.prev_wars = Some(curr);
    }

    fn capitulation_rows(&mut self, caps: &In<'_>, links: &In<'_>, at_hour: i32, first: i32, born: &mut Vec<BornEntry>, dark: &mut Vec<String>) {
        if !caps.complete() {
            self.caps_synced = false;
            dark.push((caps.refused("Capitulations are")).to_string());
            return;
        }
        if !links.complete() {
            self.caps_synced = false;
            return;
        }
        let scan = if (caps.whole && !caps.resumed) || !self.caps_synced || caps.moved || links.moved { caps.rows() } else { caps.touched() };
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
                dark.push("This capitulation names no country the recording knows".to_owned());
                continue;
            };
            born.push(BornEntry {
                order: (source_order::CAPITULATION, u128::from(event.country)),
                occurrence: Occurrence::new(date, CAPITULATED, WARS_PEACE, no_item(), [Party::Held(slot), Party::Nobody], vec![slot]),
                inferred_peace: None,
            });
        }
    }

    #[expect(clippy::too_many_arguments, reason = "Faction transition scanning compares current factions, members, links, tokens and holder changes against the previous hour")]
    fn faction_rows(&mut self, factions: &In<'_>, members: &In<'_>, links: &In<'_>, tokens: &In<'_>, holders_changed: bool, at_hour: i32, born: &mut Vec<BornEntry>, dark: &mut Vec<String>) {
        let (factions_ok, members_ok) = (factions.complete(), members.complete());
        if !factions_ok {
            dark.push((factions.refused("Factions are")).to_string());
        }
        if !members_ok {
            dark.push((members.refused("Faction members are")).to_string());
        }
        if !factions_ok || !members_ok {
            self.prev_factions = None;
            self.used_faction_tokens.clear();
            self.used_faction_tokens_ready = false;
            self.prev_faction_links_ok = None;
            return;
        }
        let tokens_dirty = !self.used_faction_tokens_ready
            || tokens.whole
            || tokens.moved
            || (!tokens.quiet()
                && tokens.deleted().iter().copied().chain(tokens.touched()).any(|(_, key)| u32::try_from(key).is_ok_and(|tok| self.used_faction_tokens.contains(&tok))));
        let quiet = self.prev_factions.is_some()
            && factions.quiet()
            && !factions.moved
            && members.quiet()
            && !members.moved
            && !tokens_dirty
            && links.quiet()
            && !links.moved;
        if quiet {
            let links_ok = links.complete();
            if !holders_changed && self.prev_faction_links_ok == Some(links_ok) {
                return;
            }
            let ids: Vec<u32> = self.prev_factions.as_ref().map(|prev| prev.members.keys().copied().collect()).unwrap_or_default();
            let mut updated = HashMap::with_capacity(ids.len());
            for id in ids {
                let slot = links_ok.then(|| self.link(links, id)).flatten().map(i64::from);
                updated.insert(id, self.party(slot, Some(i64::from(id)), "The recording names no faction member"));
            }
            if let Some(prev) = &mut self.prev_factions {
                prev.parties = updated;
            }
            self.prev_faction_links_ok = Some(links_ok);
            return;
        }
        self.used_faction_tokens.clear();
        self.used_faction_tokens_ready = true;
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
                        curr_names.get(&change.faction).cloned().unwrap_or_else(|| kept(&partial(&format!("Faction {}", change.faction), FACTION_NO_ROW))),
                    )
                } else {
                    (
                        FACTION_LEFT,
                        prev.parties.get(&change.country).cloned().unwrap_or_else(|| Party::Unheld(NO_COUNTRY.to_owned())),
                        prev.names.get(&change.faction).cloned().unwrap_or_else(|| kept(&partial(&format!("Faction {}", change.faction), FACTION_NO_ROW))),
                    )
                };
                let involved: Vec<u32> = party.slot().into_iter().collect();
                let key = (u128::from(change.faction) << 64) | (u128::from(change.country) << 1) | u128::from(change.joined);
                born.push(BornEntry {
                    order: (source_order::FACTION, key),
                    occurrence: Occurrence::new(at_hour, kind_str, DIPLOMACY, name, [party, Party::Nobody], involved),
                    inferred_peace: None,
                });
            }
        }
        self.prev_factions = Some(FactionHourState { members: curr_members, names: curr_names, parties: curr_parties });
        self.prev_faction_links_ok = Some(links_ok);
    }

    fn subject_rows(&mut self, subjects_in: &In<'_>, links: &In<'_>, at_hour: i32, first: i32, born: &mut Vec<BornEntry>, dark: &mut Vec<String>) {
        if !subjects_in.complete() {
            self.subjects_synced = false;
            dark.push((subjects_in.refused("Subject relations are")).to_string());
            return;
        }
        let scan = if (subjects_in.whole && !subjects_in.resumed) || !self.subjects_synced || subjects_in.moved || links.moved { subjects_in.rows() } else { subjects_in.touched() };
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
                dark.push("This subject relation names a country the recording does not know".to_owned());
                continue;
            };
            let mut involved = vec![sub_slot, over_slot];
            involved.sort_unstable();
            involved.dedup();
            let key = (u128::from(start.overlord) << 32) | u128::from(start.subject);
            born.push(BornEntry {
                order: (source_order::SUBJECT, key),
                occurrence: Occurrence::new(date, BECAME_SUBJECT, DIPLOMACY, no_item(), [Party::Held(sub_slot), Party::Held(over_slot)], involved),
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
            dark.push((history.refused("Special project history is")).to_string());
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
            dark.push((projects.refused("Special projects are")).to_string());
        }

        if !slices.complete() {
            self.slices_synced = false;
            dark.push((slices.refused("Special projects are")).to_string());
            return;
        }
        let scan_all = (slices.whole && !slices.resumed) || !self.slices_synced || history_recovered;
        self.slices_synced = true;
        if !history.complete() {
            return;
        }
        let marker = match self.lexicon.fixed(tokens, FixedToken::Unselected) {
            Ok(marker) => marker,
            Err(why) => {
                dark.push(why);
                return;
            }
        };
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
                for completion in special_projects::collect_completions(&mut self.seen_completions, first, h_stamp, owner, local, &entries, completed_project, marker) {
                    let date = completion.date.min(at_hour);
                    let actor = if links_ok {
                        match self.link(links, owner) {
                            Some(slot) if self.slot_held_at(slot, date) => Party::Held(slot),
                            Some(_) => Party::Unheld("This country was not held on this date".to_owned()),
                            None => self.party(None, Some(i64::from(owner)), "This owner's country is not known at this hour"),
                        }
                    } else {
                        self.party(None, Some(i64::from(owner)), "Countries were not recorded at this hour")
                    };
                    let event = self.project_name(tokens, completion.definition, actor.slot(), date);
                    let involved: Vec<u32> = actor.slot().into_iter().collect();
                    let key = (u128::from(completion.owner) << 64) | (u128::from(completion.local) << 32) | u128::from(completion.ordinal);
                    born.push(BornEntry {
                        order: (source_order::PROJECT, key),
                        occurrence: Occurrence::new(date, PROJECT_FINISHED, MILESTONES, event, [actor, Party::Nobody], involved),
                        inferred_peace: None,
                    });
                }
            }
        }
    }

    fn build_cells(&self, occurrence: Occurrence) -> (Vec<Cell>, Vec<Child>, Vec<u64>, NameKey) {
        let context = self.context();
        let blank = || not_applicable(NOT_AN_EFFECT);
        let said = |key: &NameKey| context.words(key).expect("a feed key the fold just made reads");
        let date = context.date(&occurrence.dated).expect("a feed date key the fold just made reads");
        let (event, art) = said(&occurrence.event);
        let cells = vec![
            Cell::Int(i64::from(date)),
            Cell::Text(occurrence.kind),
            Cell::Text(words(occurrence.category)),
            Cell::Text(event),
            occurrence.parties[0].cell(),
            occurrence.parties[1].cell(),
            not_applicable(NOT_A_FIGURE),
            Cell::Empty,
            art,
        ];
        let named = NameKey::List(vec![occurrence.dated, occurrence.event]);
        let children = occurrence
            .details
            .into_iter()
            .map(|detail| {
                let (text, _) = said(&detail.text);
                Child {
                    hour: detail.hour,
                    cells: vec![
                        Cell::Int(i64::from(detail.hour)),
                        Cell::Text(words(detail.what)),
                        blank(),
                        Cell::Text(text),
                        detail.party.map_or_else(blank, |party| party.cell()),
                        blank(),
                        detail.amount,
                        Cell::Empty,
                        Cell::Empty,
                    ],
                    named: Some(detail.text),
                }
            })
            .collect();
        let slots: Vec<u64> = occurrence.involved.into_iter().map(u64::from).collect();
        (cells, children, slots, named)
    }

    fn keep(&mut self, id: u64, named: NameKey) {
        self.keyed.set(&RowKey::new(id.to_string()), named);
    }

    fn emit(&mut self, at_hour: i32, entry: BornEntry) {
        let id = self.next;
        self.next += 1;
        let pending = entry.occurrence.pending;
        if let Some((key, kind)) = pending {
            let firing = Firing {
                born: at_hour, id, kind, date: entry.occurrence.date,
                receiver: entry.occurrence.parties[0].clone(), event: entry.occurrence.event.clone(),
            };
            if let Some(old) = self.pending.insert(key, firing) {
                self.out.close(old.born, old.id);
            }
        }
        let (cells, children, slots, named) = self.build_cells(entry.occurrence);
        self.keep(id, named);
        let index = slots.iter().map(|&slot| (column::COUNTRY as u8, slot)).collect();
        let birth = Birth { id, index, cells, children };
        match entry.inferred_peace {
            Some(end) => {
                self.inferred_peaces.push(InferredPeace { born: at_hour, id, end, prior_index: slots, superseded: false });
                self.out.born(birth);
            }
            None if pending.is_some() => self.out.born(birth),
            None => self.out.born_closed(birth),
        }
    }

    fn emit_amend(&mut self, entry: AmendEntry) {
        let (cells, children, slots, named) = self.build_cells(entry.occurrence);
        self.keep(entry.id, named);
        let index = IndexAdd::of(column::COUNTRY as u8, &entry.prior_index, &slots).into_iter().collect();
        self.out.amend(Amendment { born: entry.born, id: entry.id, index, cells, children });
        self.out.close(entry.born, entry.id);
    }
}

impl Stream for Feed {
    fn joined(&mut self, seam: dataset::fold::Seam) {
        self.out.joined(seam);
    }

    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        self.keyed.clear();
        if at.fresh {
            self.reset();
        }
        let begun = self.first.is_none();
        let first = *self.first.get_or_insert(at.hour);
        let changed = self.holding.update(&at.input(0), &at.input(1));
        let holders_changed = begun || self.rescan || !changed.is_empty();
        self.holders.update(at.hour, begun || self.rescan, changed, &self.holding);
        self.rescan = false;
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
            let reason = why.to_owned();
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
            dark.push((events.refused("Events are")).to_string());
        }
        if strikes.complete() {
            self.strike_rows(&strikes, &tokens, at.hour, &mut born);
        } else {
            dark.push((strikes.refused("Nuclear strikes are")).to_string());
        }
        self.war_rows(&wars, &countries, &links, at.hour, first, &mut born, &mut dark);
        self.capitulation_rows(&caps, &links, at.hour, first, &mut born, &mut dark);
        self.faction_rows(&factions, &faction_members, &links, &tokens, holders_changed, at.hour, &mut born, &mut dark);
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
        self.keyed.clear();
        self.reset();
        self.out.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.seen.settle();
        self.pending.settle();
        self.struck.settle();
        self.partial_reads.settle();
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        for part in BLOBS {
            out(handover::key(part, 0), self.blob(part).as_slice());
        }
        self.out.export(handover::LOG, out) && self.seen.export(SEEN, out, put_unit) && self.struck.export(STRUCK, out, put_unit) && self.partial_reads.export(PARTIAL_READS, out, put_unit)
            && self.pending.export(PENDING, out, Firing::put)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::LOG, SCALARS, SEEN, STRUCK, PARTIAL_READS, HOLDERS, WAR_STATE, FACTION_STATE, PROJECT_STATE, PENDING])?;
        for part in BLOBS {
            let mut held = handover::of(records, part);
            let (Some((0, bytes)), None) = (held.next(), held.next()) else {
                return Err(format!("the event feed's state part {part} is not one record"));
            };
            self.import_blob(part, bytes)?;
        }
        for told in &mut self.told {
            told.import();
        }
        self.rescan = true;
        self.out.import(handover::LOG, records)?;
        self.seen.import(SEEN, records, unit_of)?;
        self.pending.import(PENDING, records, Firing::take)?;
        self.struck.import(STRUCK, records, unit_of)?;
        self.partial_reads.import(PARTIAL_READS, records, unit_of)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let mut said = true;
        for (at, part) in BLOBS.into_iter().enumerate() {
            let now = self.blob(part);
            said &= self.told[at].changed(handover::key(part, 0), now, out);
        }
        let log = self.out.changed(handover::LOG, out);
        let seen = self.seen.changed(SEEN, out, put_unit);
        let pending = self.pending.changed(PENDING, out, Firing::put);
        let struck = self.struck.changed(STRUCK, out, put_unit);
        let partial_reads = self.partial_reads.changed(PARTIAL_READS, out, put_unit);
        said && log && seen && pending && struck && partial_reads
    }

    fn closed(&mut self, out: &mut dyn FnMut(i32, u64)) {
        self.out.closed(out);
    }

    fn shed(&mut self) {
        self.seen.freeze_cold();
        self.struck.freeze_cold();
    }
}
