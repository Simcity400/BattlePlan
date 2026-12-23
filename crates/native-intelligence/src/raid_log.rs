use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use dataset::definitions::{Definitions, LEXICON, Lexicon, PlaceQuery};
use dataset::fold::{self, Facts, HOLDER_TABLES, Holder, Holding, Hour, In, Input, Seed};
use dataset::handover::{self, Kept, Scalars};
use dataset::keyed::{Keyed, NameKey, Named, Spelled};
use dataset::log::{Amendment, Birth, IndexAdd, LogOut};
use dataset::rows::{label, reason};
use dataset::stream::{Dark, Kind, Stream, StreamDataset};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape};
use game_model::raids::{OUTCOME_CRITICAL_SUCCESS, OUTCOME_SUCCESS, PHASE_ENDED, PHASE_IN_PROGRESS};
use replay_data::rows::{RaidRow, RaidScope, TableId};
use widget_data::model::{Cell, Codec, CodecError, Reader, RowKey, Writer};
use widget_data::{Bound, Fixed, Text, TextValue, Value};

pub(crate) static RAID_LOG: Descriptor = Descriptor {
    name: "intelligence.raid-log",
    version: 7,
    title: "Raid log",
    shape: Shape::Log,
    key: "One occurrence for every raid episode observed in Raids, across a load too by the game's raid id, which the save keeps; a change of raider or backwards phase starts a new episode",
    columns: &[
        ColumnSpec::new("date", CellKind::Value, "The raid's current milestone game hour: first seen while active, end hour when ended, or disappearance hour when no longer seen").label("Date"),
        ColumnSpec::new("raid-type", CellKind::Text, "The raid type's localised name from RaidTargets.raid_type, LexicalTokens and raid_type_<spelling> in recorded names; partial or not recorded naming why").label("Raid"),
        ColumnSpec::new("raider", CellKind::Value, "The raiding country's canonical holder slot from Raids.parent_slot").label("Raider"),
        ColumnSpec::new("victim", CellKind::Value, "The target country's canonical holder slot from completion_country, fixed building_country, leader_country, or target province/state controller; not recorded naming why when absent").label("Target"),
        ColumnSpec::new("place", CellKind::Text, "The target province, state or strategic region name from the recording's place tables and definitions; partial with its numeric id and reason when unavailable").label("Place"),
        ColumnSpec::new("preparation", CellKind::Value, "Recorded preparation hours while preparing or ready to launch; not applicable once under way or ended; not recorded when absent").label("Preparation").unit("Hours"),
        ColumnSpec::new("status", CellKind::Text, "Assembling, Preparing, Ready To Launch, In Progress, Succeeded, Critical Success, Limited Success, Failed, Cancelled, or not recorded naming why").label("Status"),
        ColumnSpec::new("country", CellKind::Value, "The raider and target country holder slots known when the raid was born: the indexed column a view filters on").indexed(),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "An hour where Raids is not complete, or that no session recorded, is dark and placed as a gap; raids open while Raids is blind become not recorded until seen again or closed as outcome not recorded; a raid open when a session joins the one before it goes on in its own episode when the joining session reads the same raid, and ends with its outcome not recorded when it does not; raids open across hours no session recorded begin again after them",
};

pub const DATE: usize = 0;
pub const RAID_TYPE: usize = 1;
pub const RAIDER: usize = 2;
pub(crate) const VICTIM: usize = 3;
pub const PLACE: usize = 4;
pub const PREPARATION: usize = 5;
pub const STATUS: usize = 6;
pub const COUNTRY: usize = 7;

pub const PHASE_ASSEMBLING: i32 = 1;
pub const PHASE_PREPARING: i32 = 2;
pub const PHASE_PREPARED: i32 = 3;

pub const OUTCOME_NONE: i32 = 0;
pub const OUTCOME_FAILURE: i32 = 1;
pub const OUTCOME_LIMITED_SUCCESS: i32 = 2;
pub const OUTCOME_CANCELED: i32 = 5;

pub(crate) const STATUS_ASSEMBLING: &str = "Assembling";
pub(crate) const STATUS_PREPARING: &str = "Preparing";
pub(crate) const STATUS_PREPARED: &str = "Ready To Launch";
pub(crate) const STATUS_IN_PROGRESS: &str = "In Progress";
pub(crate) const STATUS_FAILED: &str = "Failed";
pub(crate) const STATUS_LIMITED_SUCCESS: &str = "Limited Success";
pub(crate) const STATUS_SUCCEEDED: &str = "Succeeded";
pub(crate) const STATUS_CRITICAL_SUCCESS: &str = "Critical Success";
pub(crate) const STATUS_CANCELLED: &str = "Cancelled";

const TYPE_NOT_RECORDED: &str = "The raid's type is not recorded";
const TARGET_NOT_RECORDED: &str = "The raid's target country is not recorded";
const PLACE_NOT_RECORDED: &str = "The raid's target place is not recorded";
const NOT_PREPARING: &str = "Not preparing";
pub const OUTCOME_NOT_RECORDED: &str = "Raid outcome was not recorded";
const BLIND_ENDED: &str = "Raid outcome was not recorded while raids were not recorded";

const RAID_FIELDS: [&str; 7] = ["parent_slot", "phase", "outcome", "preparation_hours", "end_hour", "completion_country", "completion_recorded"];
const TARGET_FIELDS: [&str; 9] = [
    "scope.province",
    "scope.state",
    "scope.leader_province",
    "scope.building_type",
    "scope.building_location",
    "scope.building_flags",
    "scope.building_country",
    "scope.leader_country",
    "raid_type",
];
const PROVINCE_FIELDS: [&str; 2] = ["state", "controller"];
const STATE_FIELDS: [&str; 4] = ["controller", "owner", "custom_name", "owner_name"];

const INPUTS: [Input; 9] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: false },
    LEXICON,
    Input { table: TableId::Raids, columns: &RAID_FIELDS, keyed: false },
    Input { table: TableId::RaidTargets, columns: &TARGET_FIELDS, keyed: true },
    Input { table: TableId::Provinces, columns: &PROVINCE_FIELDS, keyed: true },
    Input { table: TableId::States, columns: &STATE_FIELDS, keyed: true },
    Input { table: TableId::ProvinceNames, columns: &["name"], keyed: true },
];

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &RAID_LOG,
    inputs: &INPUTS,
    kind: Kind::Log,
    seed: Seed::BranchStart,
    open: |_, facts| Box::new(RaidLog::new(facts)),
    stored: dataset::Stored::Form(dataset::form::Form::new(dataset::form::Shape::Log, dataset::form::Carry::None, dataset::form::Served::Hours).display(&["raid-type", "place"])),
};

fn known_text(s: &str) -> TextValue {
    TextValue::Known(Text::new(s).expect("fixed raid word"))
}

pub(crate) fn raid_status(phase: i32, outcome: i32) -> TextValue {
    if phase == PHASE_ENDED {
        match outcome {
            OUTCOME_FAILURE => known_text(STATUS_FAILED),
            OUTCOME_LIMITED_SUCCESS => known_text(STATUS_LIMITED_SUCCESS),
            OUTCOME_SUCCESS => known_text(STATUS_SUCCEEDED),
            OUTCOME_CRITICAL_SUCCESS => known_text(STATUS_CRITICAL_SUCCESS),
            OUTCOME_CANCELED => known_text(STATUS_CANCELLED),
            OUTCOME_NONE => TextValue::NotRecorded(reason(OUTCOME_NOT_RECORDED)),
            other => TextValue::NotRecorded(reason(&format!("Unsupported raid outcome ({other})"))),
        }
    } else {
        match phase {
            PHASE_ASSEMBLING => known_text(STATUS_ASSEMBLING),
            PHASE_PREPARING => known_text(STATUS_PREPARING),
            PHASE_PREPARED => known_text(STATUS_PREPARED),
            PHASE_IN_PROGRESS => known_text(STATUS_IN_PROGRESS),
            other => TextValue::NotRecorded(reason(&format!("Unsupported raid phase ({other})"))),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RawRaid {
    raider: u32,
    phase: i32,
    outcome: i32,
    preparation_hours: Option<i32>,
    end_hour: Option<i32>,
    completion_country: Option<u32>,
    completion_recorded: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RaidEpisode {
    born: i32,
    log_id: u64,
    raider: u32,
    phase: i32,
    ended: bool,
    went_blind: bool,
    date: i32,
    raid_type: Cell,
    victim: Cell,
    place: Cell,
    place_known: bool,
    preparation: Cell,
    status: Cell,
    indexed: Vec<u64>,
    last_cells: Vec<Cell>,
    named: NameKey,
}

const NONE: u8 = 0;
const PROVINCE_PLACE: u8 = 1;
const STATE_PLACE: u8 = 2;

fn raid_type_cell(names: &Names, key: &NameKey) -> Option<Cell> {
    Some(match key {
        NameKey::Code(NONE) => Cell::Text(TextValue::NotRecorded(reason(TYPE_NOT_RECORDED))),
        spelled => match spelled.spelled()? {
            Spelled::Spelling(spelling) => {
                let key_name = format!("raid_type_{spelling}");
                match names.text(&key_name) {
                    TextValue::Known(t) => Cell::Text(TextValue::Known(t)),
                    TextValue::Pending(why) => Cell::Text(TextValue::Pending(why)),
                    TextValue::NotRecorded(reason) => Cell::Text(TextValue::NotRecorded(reason)),
                    TextValue::Partial { reason, .. } | TextValue::NotApplicable(reason) => match Text::new(spelling) {
                        Ok(text) => Cell::Text(TextValue::Partial { text, reason, bound: Bound::Partial }),
                        Err(_) => Cell::Text(TextValue::NotRecorded(reason)),
                    },
                }
            }
            Spelled::Unspelled(_) => Cell::Text(TextValue::NotRecorded(reason("This raid type's name was not recorded"))),
            Spelled::Unread(why) => Cell::Text(TextValue::NotRecorded(reason(why))),
        },
    })
}

fn optional_bytes(key: &NameKey) -> Option<Option<&[u8]>> {
    match key {
        NameKey::Code(NONE) => Some(None),
        NameKey::Bytes(bytes) => Some(Some(bytes)),
        _ => None,
    }
}

fn state_place(names: &Names, definitions: &Definitions, state_id: u32, custom: Option<&[u8]>, owner: Option<&[u8]>) -> TextValue {
    if custom.is_some_and(|b| !b.is_empty()) || owner.is_some_and(|b| !b.is_empty()) {
        return dataset::definitions::state_name(state_id, custom, owner, names, definitions);
    }
    dataset::definitions::state_template_name(state_id, names, definitions)
}

fn raid_place_cell(names: &Names, definitions: &Definitions, key: &NameKey) -> Option<Cell> {
    Some(match key.list() {
        [NameKey::Code(NONE)] => Cell::Text(TextValue::NotRecorded(reason(PLACE_NOT_RECORDED))),
        [NameKey::Code(PROVINCE_PLACE), query] => Cell::Text(PlaceQuery::of_key(query)?.name(names, definitions)),
        [NameKey::Code(STATE_PLACE), NameKey::Id(state), custom, owner] => Cell::Text(state_place(names, definitions, u32::try_from(*state).ok()?, optional_bytes(custom)?, optional_bytes(owner)?)),
        _ => return None,
    })
}

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    let [raid_type, place] = key?.list() else { return None };
    Some(Named::Cells(vec![raid_type_cell(&facts.names, raid_type)?, raid_place_cell(&facts.names, &facts.definitions, place)?]))
}

impl RaidEpisode {
    fn cells(&self) -> Vec<Cell> {
        vec![
            Cell::Int(i64::from(self.date)),
            self.raid_type.clone(),
            Cell::Int(i64::from(self.raider)),
            self.victim.clone(),
            self.place.clone(),
            self.preparation.clone(),
            self.status.clone(),
            Cell::Empty,
        ]
    }
}

pub(crate) struct RaidLog {
    out: LogOut,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    lexicon: Lexicon,
    link_col: usize,
    raid_cols: [usize; 7],
    target_cols: [usize; 9],
    province_cols: [usize; 2],
    state_cols: [usize; 4],
    province_name_col: usize,
    links: HashMap<u32, u32>,
    links_complete: bool,
    live_raids: BTreeMap<u128, RawRaid>,
    raids_complete: bool,
    open: Kept<u128, RaidEpisode>,
    keyed: Keyed,
    next_id: u64,
    told: Scalars,
}

const SCALARS: u8 = handover::OWN;
const OPEN: u8 = handover::OWN + 1;

fn put_episode(ep: &RaidEpisode, w: &mut Writer) {
    w.i64(i64::from(ep.born));
    w.u64(ep.log_id);
    w.u64(u64::from(ep.raider));
    w.i64(i64::from(ep.phase));
    w.bool(ep.ended);
    w.bool(ep.went_blind);
    w.i64(i64::from(ep.date));
    ep.raid_type.encode(w);
    ep.victim.encode(w);
    ep.place.encode(w);
    w.bool(ep.place_known);
    ep.preparation.encode(w);
    ep.status.encode(w);
    w.list(&ep.indexed, |w, &slot| w.u64(slot));
    ep.named.put(w);
}

fn small(r: &mut Reader<'_>) -> Result<i32, CodecError> {
    i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)
}

fn episode_of(r: &mut Reader<'_>) -> Result<RaidEpisode, CodecError> {
    let born = small(r)?;
    let log_id = r.u64()?;
    let raider = u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)?;
    let phase = small(r)?;
    let ended = r.bool()?;
    let went_blind = r.bool()?;
    let date = small(r)?;
    let raid_type = Cell::decode(r)?;
    let victim = Cell::decode(r)?;
    let place = Cell::decode(r)?;
    let place_known = r.bool()?;
    let preparation = Cell::decode(r)?;
    let status = Cell::decode(r)?;
    let indexed = r.list(Reader::u64)?;
    let named = NameKey::take(r)?;
    let mut ep = RaidEpisode { born, log_id, raider, phase, ended, went_blind, date, raid_type, victim, place, place_known, preparation, status, indexed, last_cells: Vec::new(), named };
    ep.last_cells = ep.cells();
    Ok(ep)
}

impl RaidLog {
    pub fn new(facts: &Facts) -> Self {
        Self {
            out: LogOut::new(&RAID_LOG),
            names: Arc::clone(&facts.names),
            definitions: Arc::clone(&facts.definitions),
            lexicon: Lexicon::default(),
            link_col: fold::column(TableId::CountryLinks, "canonical_slot"),
            raid_cols: RAID_FIELDS.map(|name| fold::column(TableId::Raids, name)),
            target_cols: TARGET_FIELDS.map(|name| fold::column(TableId::RaidTargets, name)),
            province_cols: PROVINCE_FIELDS.map(|name| fold::column(TableId::Provinces, name)),
            state_cols: STATE_FIELDS.map(|name| fold::column(TableId::States, name)),
            province_name_col: fold::column(TableId::ProvinceNames, "name"),
            links: HashMap::new(),
            links_complete: false,
            live_raids: BTreeMap::new(),
            raids_complete: false,
            open: Kept::new(),
            keyed: Keyed::default(),
            next_id: 0,
            told: Scalars::default(),
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| w.u64(self.next_id))
    }

    fn forget_world(&mut self) {
        self.lexicon.forget();
        self.links.clear();
        self.links_complete = false;
        self.live_raids.clear();
        self.raids_complete = false;
    }

    fn reset(&mut self) {
        self.forget_world();
        for (_, ep) in self.open.iter() {
            self.out.close(ep.born, ep.log_id);
        }
        self.open.clear();
        self.next_id = 0;
    }

    fn update_links(&mut self, links_in: &In<'_>) {
        if !links_in.complete() {
            self.links.clear();
            self.links_complete = false;
            return;
        }
        if links_in.whole || !self.links_complete {
            self.links.clear();
            for (slot, key) in links_in.rows() {
                if let Some(canonical) = links_in.number(self.link_col, slot).and_then(|v| u32::try_from(v).ok()) {
                    self.links.insert(key as u32, canonical);
                }
            }
            self.links_complete = true;
            return;
        }
        for &(_, key) in links_in.deleted() {
            self.links.remove(&(key as u32));
        }
        for (slot, key) in links_in.touched() {
            let id = key as u32;
            match links_in.number(self.link_col, slot).and_then(|v| u32::try_from(v).ok()) {
                Some(v) => {
                    self.links.insert(id, v);
                }
                None => {
                    self.links.remove(&id);
                }
            }
        }
    }

    fn resolve_country(&self, holding: &Holding, raw: u32) -> (Cell, Option<u64>) {
        if raw == 0 {
            return (Cell::Text(TextValue::NotRecorded(reason(TARGET_NOT_RECORDED))), None);
        }
        if let Some(why) = holding.refused() {
            return (Cell::Text(TextValue::NotRecorded(reason(why))), None);
        }
        let slot = self
            .links_complete
            .then(|| self.links.get(&raw).copied().filter(|&s| holding.held(s)))
            .flatten()
            .or_else(|| holding.slots_of_id(raw).find(|&s| holding.held(s)));
        match slot {
            Some(slot) => (Cell::Int(i64::from(slot)), Some(u64::from(slot))),
            None => (Cell::Text(TextValue::NotRecorded(reason(TARGET_NOT_RECORDED))), None),
        }
    }

    fn tag_of_country<'a>(&self, holding: &'a Holding, raw: u32) -> Option<&'a str> {
        if raw == 0 || holding.refused().is_some() {
            return None;
        }
        let slot = self
            .links_complete
            .then(|| self.links.get(&raw).copied().filter(|&s| holding.held(s)))
            .flatten()
            .or_else(|| holding.slots_of_id(raw).find(|&s| holding.held(s)))?;
        match holding.holder(slot)? {
            Holder::One { tag, .. } => Some(tag),
            Holder::Many(_) => None,
        }
    }

    fn state_key(&self, state_id: u32, states: &In<'_>) -> NameKey {
        let (custom, owner) = match states.complete().then(|| states.find(u128::from(state_id))).flatten() {
            Some(slot) => (states.text(self.state_cols[2], slot), states.text(self.state_cols[3], slot)),
            None => (None, None),
        };
        let bytes = |bytes: Option<&[u8]>| bytes.map_or(NameKey::Code(NONE), |bytes| NameKey::Bytes(bytes.into()));
        NameKey::List(vec![NameKey::Code(STATE_PLACE), NameKey::Id(u64::from(state_id)), bytes(custom), bytes(owner)])
    }

    #[expect(clippy::too_many_arguments, reason = "raid target resolution reads distinct hourly input tables")]
    fn resolve_target(
        &mut self,
        key: u128,
        raw: &RawRaid,
        holding: &Holding,
        tokens: &In<'_>,
        targets: &In<'_>,
        provinces: &In<'_>,
        states: &In<'_>,
        province_names: &In<'_>,
    ) -> (Cell, (Cell, Option<u64>), (Cell, bool), [NameKey; 2]) {
        let mut raid_type_key = NameKey::Code(NONE);
        let mut place_key = NameKey::List(vec![NameKey::Code(NONE)]);
        let mut place_known = false;
        let mut victim_raw: Option<u32> = None;

        if raw.phase == PHASE_ENDED && (raw.completion_recorded & RaidRow::COMPLETION_COUNTRY_RECORDED != 0) {
            victim_raw = raw.completion_country;
        }

        if targets.complete()
            && let Some(slot) = targets.find(key)
        {
            let [c_prov, c_state, c_lprov, c_btype, c_bloc, c_bflags, c_bcntry, c_lcntry, c_rtype] = self.target_cols;
            if let Some(token) = targets.number(c_rtype, slot).and_then(|v| u32::try_from(v).ok()).filter(|&t| t != 0) {
                let found = self.lexicon.spelling(tokens, token);
                raid_type_key = Spelled::of(&found, token).key();
            }

            let scope = RaidScope {
                province: targets.number(c_prov, slot).unwrap_or(0) as u32,
                state: targets.number(c_state, slot).unwrap_or(0) as u32,
                leader_reference: 0,
                leader_province: targets.number(c_lprov, slot).unwrap_or(0) as u32,
                building_type: targets.number(c_btype, slot).unwrap_or(0) as u32,
                building_location: targets.number(c_bloc, slot).unwrap_or(0) as u32,
                building_flags: targets.number(c_bflags, slot).unwrap_or(0) as u32,
                building_country: targets.number(c_bcntry, slot).unwrap_or(0) as i32,
                leader_country: targets.number(c_lcntry, slot).map(|v| v as i32),
            };

            let [p_state_col, p_ctrl_col] = self.province_cols;
            let s_ctrl_col = self.state_cols[0];
            let province_state = |p: u32| -> Result<u32, ()> {
                Ok(if provinces.complete()
                    && let Some(pslot) = provinces.find(u128::from(p))
                {
                    provinces.number(p_state_col, pslot).and_then(|v| u32::try_from(v).ok()).unwrap_or(0)
                } else {
                    0
                })
            };
            let province_controller = |p: u32| -> Result<u32, ()> {
                Ok(if provinces.complete()
                    && let Some(pslot) = provinces.find(u128::from(p))
                {
                    provinces.number(p_ctrl_col, pslot).and_then(|v| u32::try_from(v).ok()).unwrap_or(0)
                } else {
                    0
                })
            };
            let state_controller = |st: u32| -> Result<u32, ()> {
                Ok(if states.complete()
                    && let Some(sslot) = states.find(u128::from(st))
                {
                    states.number(s_ctrl_col, sslot).and_then(|v| u32::try_from(v).ok()).unwrap_or(0)
                } else {
                    0
                })
            };

            let resolved_state = scope.state_with(province_state).ok().flatten();
            let fallback_prov = if scope.province != 0 {
                Some(scope.province)
            } else if scope.leader_province != 0 {
                Some(scope.leader_province)
            } else if scope.building_type != 0 && (scope.building_flags & 1 != 0) && scope.building_location != 0 {
                Some(scope.building_location)
            } else {
                None
            };

            if let Some(p) = fallback_prov {
                let rename = province_names
                    .complete()
                    .then(|| province_names.find(u128::from(p)).and_then(|pslot| province_names.text(self.province_name_col, pslot)))
                    .flatten();
                let (state_custom, state_owner, vp_tag) = if let Some(st) = resolved_state
                    && states.complete()
                    && let Some(sslot) = states.find(u128::from(st))
                {
                    let custom = states.text(self.state_cols[2], sslot);
                    let owner_name = states.text(self.state_cols[3], sslot);
                    let owner_raw = states.number(self.state_cols[1], sslot).and_then(|v| u32::try_from(v).ok()).unwrap_or(0);
                    (custom, owner_name, self.tag_of_country(holding, owner_raw))
                } else {
                    (None, None, None)
                };
                let provinces_refusal = (!provinces.complete()).then(|| provinces.refusal());
                let query = PlaceQuery {
                    province: p,
                    rename: rename.map(<[u8]>::to_vec),
                    vp_tag: vp_tag.map(str::to_owned),
                    state: resolved_state,
                    state_custom: state_custom.map(<[u8]>::to_vec),
                    state_owner: state_owner.map(<[u8]>::to_vec),
                    provinces_refusal: provinces_refusal.map(String::from),
                };
                place_key = NameKey::List(vec![NameKey::Code(PROVINCE_PLACE), query.key()]);
                place_known = true;
            } else if let Some(st) = resolved_state {
                place_key = self.state_key(st, states);
                place_known = true;
            }

            if victim_raw.is_none() {
                victim_raw = scope.country_with(province_controller, state_controller).ok().flatten();
            }
        }

        let victim = match victim_raw {
            Some(raw_id) => self.resolve_country(holding, raw_id),
            None => (Cell::Text(TextValue::NotRecorded(reason(TARGET_NOT_RECORDED))), None),
        };
        let raid_type_cell = raid_type_cell(&self.names, &raid_type_key).unwrap_or_else(|| Cell::Text(TextValue::NotRecorded(reason(TYPE_NOT_RECORDED))));
        let place_cell = raid_place_cell(&self.names, &self.definitions, &place_key).unwrap_or_else(|| Cell::Text(TextValue::NotRecorded(reason(PLACE_NOT_RECORDED))));
        (raid_type_cell, victim, (place_cell, place_known), [raid_type_key, place_key])
    }

    fn read_raid(&self, raids: &In<'_>, slot: u32) -> Option<RawRaid> {
        let [c_raider, c_phase, c_outcome, c_prep, c_end, c_comp_cntry, c_comp_rec] = self.raid_cols;
        let raider = raids.number(c_raider, slot).and_then(|v| u32::try_from(v).ok())?;
        let phase = raids.number(c_phase, slot).and_then(|v| i32::try_from(v).ok())?;
        let outcome = raids.number(c_outcome, slot).and_then(|v| i32::try_from(v).ok())?;
        Some(RawRaid {
            raider,
            phase,
            outcome,
            preparation_hours: raids.number(c_prep, slot).and_then(|v| i32::try_from(v).ok()),
            end_hour: raids.number(c_end, slot).and_then(|v| i32::try_from(v).ok()),
            completion_country: raids.number(c_comp_cntry, slot).and_then(|v| u32::try_from(v).ok()),
            completion_recorded: raids.number(c_comp_rec, slot).map_or(0, |v| v as u8),
        })
    }

    fn update_raids(&mut self, raids: &In<'_>) {
        if !raids.complete() {
            self.live_raids.clear();
            self.raids_complete = false;
            return;
        }
        if raids.whole || raids.moved || !self.raids_complete {
            self.live_raids.clear();
            for (slot, key) in raids.rows() {
                if let Some(raw) = self.read_raid(raids, slot) {
                    self.live_raids.insert(key, raw);
                }
            }
            self.raids_complete = true;
            return;
        }
        for &(_, key) in raids.deleted() {
            self.live_raids.remove(&key);
        }
        for (slot, key) in raids.touched() {
            match self.read_raid(raids, slot) {
                Some(raw) => {
                    self.live_raids.insert(key, raw);
                }
                None => {
                    self.live_raids.remove(&key);
                }
            }
        }
    }

    fn emit_if_changed(out: &mut LogOut, keyed: &mut Keyed, ep: &mut RaidEpisode, index: Vec<IndexAdd>, renamed: bool) {
        let cells = ep.cells();
        if cells != ep.last_cells || !index.is_empty() || renamed {
            ep.last_cells.clone_from(&cells);
            keyed.set(&RowKey::new(ep.log_id.to_string()), ep.named.clone());
            out.amend(Amendment { index, born: ep.born, id: ep.log_id, cells, children: Vec::new() });
        }
    }
}

impl Stream for RaidLog {
    fn next_wake(&self) -> Option<i32> {
        None
    }

    fn joined(&mut self, seam: dataset::fold::Seam) {
        self.out.joined(seam);
    }

    fn takes_up_load_hour(&self) -> bool {
        true
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }

    fn hour(&mut self, at: &Hour<'_>) {
        self.keyed.clear();
        self.out.begin(at.hour);
        if at.fresh {
            self.forget_world();
        }
        let holding = at.holders().holding();
        let links_in = at.input(2);
        let tokens = at.input(3);
        let raids = at.input(4);
        let targets = at.input(5);
        let provinces = at.input(6);
        let states = at.input(7);
        let province_names = at.input(8);

        self.lexicon.hour(&tokens);
        self.update_links(&links_in);
        self.update_raids(&raids);

        if !self.raids_complete {
            let why = raids.refused("Raids are");
            self.out.dark(Dark::Blind(Arc::from(why.as_str())));
            let mut keys: Vec<u128> = self.open.keys().copied().collect();
            keys.sort_unstable();
            for key in keys {
                if let Some(held) = self.open.get(&key)
                    && !held.ended
                {
                    let mut ep = held.clone();
                    ep.went_blind = true;
                    ep.status = Cell::Text(TextValue::NotRecorded(reason(&why)));
                    Self::emit_if_changed(&mut self.out, &mut self.keyed, &mut ep, Vec::new(), false);
                    if self.open.get(&key) != Some(&ep) {
                        self.open.insert(key, ep);
                    }
                }
            }
            return;
        }
        self.out.lit();

        let keys: Vec<u128> = self.live_raids.keys().copied().collect();
        for key in keys {
            let raw = self.live_raids[&key];
            let restart = self.open.get(&key).is_some_and(|ep| ep.raider != raw.raider || raw.phase < ep.phase);
            if restart && let Some(mut old) = self.open.remove(&key) {
                self.out.close(old.born, old.log_id);
                if !old.ended {
                    old.date = at.hour;
                    old.status = Cell::Text(TextValue::NotRecorded(reason(OUTCOME_NOT_RECORDED)));
                    old.preparation = Cell::Value(Value::NotApplicable(label(NOT_PREPARING)));
                    Self::emit_if_changed(&mut self.out, &mut self.keyed, &mut old, Vec::new(), false);
                }
            }

            let ended = raw.phase == PHASE_ENDED;
            let status_cell = Cell::Text(raid_status(raw.phase, raw.outcome));
            let prep_cell = if matches!(raw.phase, PHASE_PREPARING | PHASE_PREPARED) {
                match raw.preparation_hours {
                    Some(h) if h >= 0 => Cell::Value(Value::known(Fixed::integer(i128::from(h)))),
                    _ => Cell::Value(Value::NotRecorded(reason("Preparation hours were not recorded"))),
                }
            } else {
                Cell::Value(Value::NotApplicable(label(NOT_PREPARING)))
            };
            let (raid_type_cell, (victim_cell, victim_slot), (place_cell, place_known), [raid_type_key, place_key]) = self.resolve_target(key, &raw, holding, &tokens, &targets, &provinces, &states, &province_names);

            if let Some(held) = self.open.get(&key) {
                let mut ep = held.clone();
                ep.phase = raw.phase;
                ep.went_blind = false;
                if ended && !ep.ended {
                    ep.ended = true;
                    ep.date = if raw.completion_recorded & RaidRow::END_HOUR_RECORDED != 0 {
                        raw.end_hour.unwrap_or(at.hour)
                    } else {
                        at.hour
                    };
                }
                let [kept_type, kept_place] = match ep.named.list() {
                    [kept_type, kept_place] => [kept_type.clone(), kept_place.clone()],
                    _ => [NameKey::Code(NONE), NameKey::List(vec![NameKey::Code(NONE)])],
                };
                let mut named_type = kept_type;
                let mut named_place = kept_place;
                if matches!(raid_type_key.spelled(), Some(Spelled::Spelling(_))) {
                    ep.raid_type = raid_type_cell;
                    named_type = raid_type_key;
                }
                let mut added_index = Vec::new();
                if victim_slot.is_some() || (ended && raw.completion_recorded & RaidRow::COMPLETION_COUNTRY_RECORDED != 0) {
                    ep.victim = victim_cell;
                    if let Some(vslot) = victim_slot
                        && let Some(gain) = IndexAdd::of(COUNTRY as u8, &ep.indexed, &[vslot])
                    {
                        ep.indexed.extend(&gain.added);
                        ep.indexed.sort_unstable();
                        ep.indexed.dedup();
                        added_index.push(gain);
                    }
                }
                if place_known && !ep.place_known {
                    ep.place = place_cell;
                    ep.place_known = true;
                    named_place = place_key;
                }
                let named = NameKey::List(vec![named_type, named_place]);
                let renamed = named != ep.named;
                ep.named = named;
                ep.preparation = prep_cell;
                ep.status = status_cell;
                Self::emit_if_changed(&mut self.out, &mut self.keyed, &mut ep, added_index, renamed);
                if self.open.get(&key) != Some(&ep) {
                    self.open.insert(key, ep);
                }
            } else {
                let date = if ended && raw.completion_recorded & RaidRow::END_HOUR_RECORDED != 0 {
                    raw.end_hour.unwrap_or(at.hour)
                } else {
                    at.hour
                };
                let log_id = self.next_id;
                self.next_id += 1;
                let mut indexed = vec![u64::from(raw.raider)];
                if let Some(vslot) = victim_slot {
                    indexed.push(vslot);
                }
                indexed.sort_unstable();
                indexed.dedup();
                let index: Vec<(u8, u64)> = indexed.iter().map(|&s| (COUNTRY as u8, s)).collect();
                let mut ep = RaidEpisode {
                    born: at.hour,
                    log_id,
                    raider: raw.raider,
                    phase: raw.phase,
                    ended,
                    went_blind: false,
                    date,
                    raid_type: raid_type_cell,
                    victim: victim_cell,
                    place: place_cell,
                    place_known,
                    preparation: prep_cell,
                    status: status_cell,
                    indexed,
                    last_cells: Vec::new(),
                    named: NameKey::List(vec![raid_type_key, place_key]),
                };
                let cells = ep.cells();
                ep.last_cells.clone_from(&cells);
                self.keyed.set(&RowKey::new(log_id.to_string()), ep.named.clone());
                self.out.born(Birth { id: log_id, index, cells, children: Vec::new() });
                self.open.insert(key, ep);
            }
        }

        let mut gone: Vec<u128> = self.open.keys().copied().filter(|key| !self.live_raids.contains_key(key)).collect();
        gone.sort_unstable();
        for key in gone {
            let Some(mut ep) = self.open.remove(&key) else { continue };
            self.out.close(ep.born, ep.log_id);
            if ep.ended {
                continue;
            }
            ep.date = at.hour;
            ep.preparation = Cell::Value(Value::NotApplicable(label(NOT_PREPARING)));
            ep.status = Cell::Text(TextValue::NotRecorded(reason(if ep.went_blind { BLIND_ENDED } else { OUTCOME_NOT_RECORDED })));
            Self::emit_if_changed(&mut self.out, &mut self.keyed, &mut ep, Vec::new(), false);
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour);
        self.reset();
        self.out.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.open.settle();
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out)
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.out.export(handover::LOG, out) && self.open.export(OPEN, out, put_episode)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, handover::LOG, OPEN])?;
        let bytes = handover::scalars(records, SCALARS, "the raid log's loose fields are not one record")?;
        self.next_id = handover::read("raid log's fields", bytes, |r| r.u64())?;
        self.told.import();
        self.out.import(handover::LOG, records)?;
        self.open.import(OPEN, records, episode_of)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let log = self.out.changed(handover::LOG, out);
        let open = self.open.changed(OPEN, out, put_episode);
        scalars && log && open
    }

    fn closed(&mut self, out: &mut dyn FnMut(i32, u64)) {
        self.out.closed(out)
    }
}
