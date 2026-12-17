use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, HOLDER_TABLES, Holder, Holding, Hour, In, Input, Seed};
use dataset::handover::{self, Kept};
use dataset::log::{Amendment, Birth, Filter, IndexAdd, LogOut, Occurrence};
use dataset::log_read::{Ask, Page};
use dataset::rows::{label, reason};
use dataset::stream::Dark;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Instance, Kind, Shape, Stream, StreamDataset};
use game_model::battle_link::{
    BATTLE_NOT_RECORDED_AT_HOUR, BattleKind, BattleLink, HourSpan, LEAD_ATTACKER_NOT_RECORDED, LEAD_TAG_NOT_RECORDED,
    LinkResolution, LiveIncarnation, NavalBattleKey, OccurrenceId, PLACE_NOT_RECORDED, ResultRef, ResultSourceLink,
    Scope, SinkingMatch, SourceSpan, clamp_open_span, encode_source_spans, encode_spans, gate_sinking_at_hour, merge_spans,
    parse_source_spans, parse_spans, proven_deletion_hour, resolve_sinking,
};
use replay_data::rows::{NavalResultObservationRow, TableId, TagHolderRow};
use widget_data::model::{Cell, Codec, CodecError, Reader, RowKey, Writer};
use widget_data::{Text, TextValue};

pub const COL_KEY: usize = 0;
pub const COL_COMBAT: usize = 1;
pub const COL_RESULT: usize = 2;
pub const COL_START: usize = 3;
pub const COL_END: usize = 4;
pub const COL_END_SEEN: usize = 5;
pub const COL_PROVINCE: usize = 6;
pub const COL_LEAD_SLOT: usize = 7;
pub const COL_LEAD_TAG: usize = 8;
pub const COL_LIVE_SPANS: usize = 9;
pub const COL_OPEN_LIVE: usize = 10;
pub const COL_BATTLE_LAST: usize = 11;
pub const COL_BATTLE_OPEN: usize = 12;
pub const COL_DELETION_HOUR: usize = 13;
pub const COL_RESULT_REF: usize = 14;
pub const COL_SOURCE_SPANS: usize = 15;

const MULTIPLE_LEAD_TAGS: &str = "More than one country held the attacker's place at this hour, so which one attacked is not known";

pub static BATTLE_LINKS: Descriptor = Descriptor {
    name: "naval.battle-links",
    version: 4,
    title: "Naval battle links",
    shape: Shape::Log,
    key: "One occurrence per live naval combat incarnation (combat:<combat>:<first_hour>) or standalone naval result (result:<id>) per stretch, indexed by combat handle and result id",
    columns: &[
        ColumnSpec::new("key", CellKind::Text, "Canonical naval battle key matching naval.battles-log's battle_key column"),
        ColumnSpec::new("combat", CellKind::Value, "Naval combat handles belonging to this battle or its result sources, indexed for lookup").indexed(),
        ColumnSpec::new("result", CellKind::Value, "Naval result id linked to this battle, indexed for lookup").indexed(),
        ColumnSpec::new("start", CellKind::Value, "Battle first hour from NavalBattles, or result_hour for a standalone result"),
        ColumnSpec::new("end", CellKind::Value, "Battle result hour when known; empty while ongoing or unknown"),
        ColumnSpec::new("end_seen", CellKind::Value, "1 when battle disappearance or result was witnessed, 0 while ongoing"),
        ColumnSpec::new("province", CellKind::Value, "Recorded sea province id from NavalCombats or NavalResults, or not recorded with its reason"),
        ColumnSpec::new("lead_slot", CellKind::Value, "Lead attacker's canonical holder slot from NavalCombatParticipants or NavalResultCountries, or not recorded with its reason"),
        ColumnSpec::new("lead_tag", CellKind::Text, "Lead attacker's tag at the hour observed from TagHolders, or not recorded with its reason"),
        ColumnSpec::new("live_spans", CellKind::Text, "Closed inclusive hour spans (first:last) where NavalCombats held this battle"),
        ColumnSpec::new("open_live", CellKind::Value, "First hour of a currently open live span in NavalCombats; empty when closed"),
        ColumnSpec::new("battle_last", CellKind::Value, "Last closed hour NavalBattles held this live incarnation"),
        ColumnSpec::new("battle_open", CellKind::Value, "First hour of a currently open presence in NavalBattles; empty when closed"),
        ColumnSpec::new("deletion_hour", CellKind::Value, "Proven deletion hour (last_hour + 1) when NavalCombats was complete on both hours and no new incarnation started"),
        ColumnSpec::new("result_ref", CellKind::Text, "Linked naval result reference encoded as <id>:<from_hour>:<result_hour>"),
        ColumnSpec::new("source_spans", CellKind::Text, "Combat source intervals (<combat>:<start>:<end>) proving which sinkings belong to the linked result"),
    ],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "Hours where NavalBattles or NavalResults is incomplete, or recording gaps, are dark and bound open spans; incomplete NavalCombats suppresses playable hours and proven deletion hours; missing participants, links, holders or result sources withhold only the affected fields",
};

const HOLDERS_AT: usize = 0;
const TAG_NAMES_AT: usize = 1;
const LINKS_AT: usize = 2;
const BATTLES_AT: usize = 3;
const COMBATS_AT: usize = 4;
const PARTICIPANTS_AT: usize = 5;
const RESULTS_AT: usize = 6;
const OBSERVATIONS_AT: usize = 7;
const RESULT_COUNTRIES_AT: usize = 8;
const RESULT_SOURCES_AT: usize = 9;

const INPUTS: [Input; 10] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
    Input { table: TableId::NavalBattles, columns: &["first_hour"], keyed: false },
    Input { table: TableId::NavalCombats, columns: &["province"], keyed: true },
    Input { table: TableId::NavalCombatParticipants, columns: &["owner"], keyed: false },
    Input { table: TableId::NavalResults, columns: &["province", "result_hour"], keyed: false },
    Input { table: TableId::NavalResultObservations, columns: &["refusal", "combat", "first_hour"], keyed: true },
    Input { table: TableId::NavalResultCountries, columns: &["ordinal"], keyed: false },
    Input { table: TableId::NavalResultSources, columns: &["game_hour", "result", "combat", "combat_created_hour"], keyed: false },
];

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &BATTLE_LINKS,
    inputs: &INPUTS,
    kind: Kind::Log,
    seed: Seed::RunStart,
    open,
};

fn open(_: &Instance, _: &Facts) -> Box<dyn Stream> {
    Box::new(NavalBattleLinksFold::new())
}

struct Fields {
    link_slot: usize,
    battle_first_hour: usize,
    combat_province: usize,
    part_owner: usize,
    res_province: usize,
    res_hour: usize,
    obs_refusal: usize,
    obs_combat: usize,
    obs_first_hour: usize,
    rc_ordinal: usize,
    src_game_hour: usize,
    src_result: usize,
    src_combat: usize,
    src_created_hour: usize,
}

impl Fields {
    fn new() -> Self {
        Self {
            link_slot: fold::column(TableId::CountryLinks, "canonical_slot"),
            battle_first_hour: fold::column(TableId::NavalBattles, "first_hour"),
            combat_province: fold::column(TableId::NavalCombats, "province"),
            part_owner: fold::column(TableId::NavalCombatParticipants, "owner"),
            res_province: fold::column(TableId::NavalResults, "province"),
            res_hour: fold::column(TableId::NavalResults, "result_hour"),
            obs_refusal: fold::column(TableId::NavalResultObservations, "refusal"),
            obs_combat: fold::column(TableId::NavalResultObservations, "combat"),
            obs_first_hour: fold::column(TableId::NavalResultObservations, "first_hour"),
            rc_ordinal: fold::column(TableId::NavalResultCountries, "ordinal"),
            src_game_hour: fold::column(TableId::NavalResultSources, "game_hour"),
            src_result: fold::column(TableId::NavalResultSources, "result"),
            src_combat: fold::column(TableId::NavalResultSources, "combat"),
            src_created_hour: fold::column(TableId::NavalResultSources, "combat_created_hour"),
        }
    }
}

#[derive(Clone, PartialEq)]
struct TrackedNavalLink {
    key: NavalBattleKey,
    born: i32,
    id: u64,
    start_hour: i32,
    end_hour: Option<i32>,
    end_seen: bool,
    province: Option<u32>,
    lead_slot: Option<u32>,
    lead_tag: Option<String>,
    lead_missing: Option<String>,
    closed_live_spans: Vec<HourSpan>,
    open_live_from: Option<i32>,
    battle_last: Option<i32>,
    battle_open_from: Option<i32>,
    deletion_hour: Option<i32>,
    result_ref: Option<ResultRef>,
    source_spans: BTreeSet<SourceSpan>,
    desired_combats: BTreeSet<u64>,
    desired_results: BTreeSet<u64>,
    indexed_combats: Vec<u64>,
    indexed_results: Vec<u64>,
    last_cells: Option<Vec<Cell>>,
}

impl TrackedNavalLink {
    fn close_live(&mut self, last_hour: Option<i32>) {
        if let Some(first) = self.open_live_from.take()
            && let Some(last) = last_hour
            && first <= last
        {
            self.closed_live_spans.push(HourSpan { first, last });
            self.closed_live_spans = merge_spans(std::mem::take(&mut self.closed_live_spans));
        }
    }

    fn close_battle(&mut self, last_hour: Option<i32>) {
        if let Some(first) = self.battle_open_from.take()
            && let Some(last) = last_hour
            && first <= last
        {
            self.battle_last = Some(self.battle_last.map_or(last, |prev| prev.max(last)));
        }
    }

    fn cells(&self) -> Vec<Cell> {
        let province = match self.province {
            Some(p) => Cell::Int(i64::from(p)),
            None => Cell::Text(TextValue::NotRecorded(label(PLACE_NOT_RECORDED))),
        };
        let lead_slot = match self.lead_slot {
            Some(slot) => Cell::Int(i64::from(slot)),
            None => Cell::Text(TextValue::NotRecorded(reason(self.lead_missing.as_deref().unwrap_or(LEAD_ATTACKER_NOT_RECORDED)))),
        };
        let lead_tag = match self.lead_tag.as_deref() {
            Some(tag) => match Text::new(tag) {
                Ok(t) => Cell::Text(TextValue::Known(t)),
                Err(_) => Cell::Text(TextValue::NotRecorded(reason(LEAD_TAG_NOT_RECORDED))),
            },
            None => Cell::Text(TextValue::NotRecorded(reason(self.lead_missing.as_deref().unwrap_or(if self.lead_slot.is_some() {
                LEAD_TAG_NOT_RECORDED
            } else {
                LEAD_ATTACKER_NOT_RECORDED
            })))),
        };
        let live_spans = if self.closed_live_spans.is_empty() {
            Cell::Empty
        } else {
            Cell::Text(TextValue::Known(Text::new(encode_spans(&self.closed_live_spans)).expect("spans non-empty")))
        };
        let result_ref = match self.result_ref {
            Some(res) => Cell::Text(TextValue::Known(Text::new(res.encode()).expect("result ref non-empty"))),
            None => Cell::Empty,
        };
        let source_spans = if self.source_spans.is_empty() {
            Cell::Empty
        } else {
            let list: Vec<SourceSpan> = self.source_spans.iter().copied().collect();
            Cell::Text(TextValue::Known(Text::new(encode_source_spans(&list)).expect("source spans non-empty")))
        };

        vec![
            Cell::Key(RowKey::new(self.key.encode())),
            Cell::Empty,
            Cell::Empty,
            Cell::Int(i64::from(self.start_hour)),
            self.end_hour.map_or(Cell::Empty, |h| Cell::Int(i64::from(h))),
            Cell::Int(i64::from(u8::from(self.end_seen))),
            province,
            lead_slot,
            lead_tag,
            live_spans,
            self.open_live_from.map_or(Cell::Empty, |h| Cell::Int(i64::from(h))),
            self.battle_last.map_or(Cell::Empty, |h| Cell::Int(i64::from(h))),
            self.battle_open_from.map_or(Cell::Empty, |h| Cell::Int(i64::from(h))),
            self.deletion_hour.map_or(Cell::Empty, |h| Cell::Int(i64::from(h))),
            result_ref,
            source_spans,
        ]
    }
}

const SCALARS: u8 = handover::OWN;
const LIVE_IDS: u8 = handover::OWN + 1;
const RESULT_IDS: u8 = handover::OWN + 2;
const TRACKED: u8 = handover::OWN + 3;
const ACTIVE_LIVE: u8 = handover::OWN + 4;
const SEEN_SOURCES: u8 = handover::OWN + 5;
const SOURCES_BY_RESULT: u8 = handover::OWN + 6;

fn put_i32(w: &mut Writer, value: &i32) {
    w.i64(i64::from(*value));
}

fn i32_read(r: &mut Reader<'_>) -> Result<i32, CodecError> {
    i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)
}

fn put_u32(w: &mut Writer, value: &u32) {
    w.u64(u64::from(*value));
}

fn u32_read(r: &mut Reader<'_>) -> Result<u32, CodecError> {
    u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)
}

fn put_u64(w: &mut Writer, value: &u64) {
    w.u64(*value);
}

fn string_read(r: &mut Reader<'_>) -> Result<String, CodecError> {
    Ok(r.str()?.to_string())
}

fn put_id(id: &u64, w: &mut Writer) {
    w.u64(*id);
}

fn id_of(r: &mut Reader<'_>) -> Result<u64, CodecError> {
    r.u64()
}

fn put_unit(_: &(), _: &mut Writer) {}

fn unit_of(_: &mut Reader<'_>) -> Result<(), CodecError> {
    Ok(())
}

fn put_sources(sources: &BTreeSet<(u64, i32, i32)>, w: &mut Writer) {
    w.usize(sources.len());
    for (combat, created, game_hour) in sources {
        w.u64(*combat);
        put_i32(w, created);
        put_i32(w, game_hour);
    }
}

fn sources_of(r: &mut Reader<'_>) -> Result<BTreeSet<(u64, i32, i32)>, CodecError> {
    Ok(r.list(|r| Ok((r.u64()?, i32_read(r)?, i32_read(r)?)))?.into_iter().collect())
}

fn put_link(link: &TrackedNavalLink, w: &mut Writer) {
    match link.key {
        NavalBattleKey::Live { combat, first_hour } => {
            w.u8(0);
            w.u64(combat);
            put_i32(w, &first_hour);
        }
        NavalBattleKey::Result { id } => {
            w.u8(1);
            w.u64(id);
        }
    }
    put_i32(w, &link.born);
    w.u64(link.id);
    put_i32(w, &link.start_hour);
    w.opt(&link.end_hour, put_i32);
    w.bool(link.end_seen);
    w.opt(&link.province, put_u32);
    w.opt(&link.lead_slot, put_u32);
    w.opt(&link.lead_tag, |w, tag| w.str(tag));
    w.opt(&link.lead_missing, |w, why| w.str(why));
    w.list(&link.closed_live_spans, |w, span| {
        put_i32(w, &span.first);
        put_i32(w, &span.last);
    });
    w.opt(&link.open_live_from, put_i32);
    w.opt(&link.battle_last, put_i32);
    w.opt(&link.battle_open_from, put_i32);
    w.opt(&link.deletion_hour, put_i32);
    w.opt(&link.result_ref, |w, res| {
        w.u64(res.id);
        put_i32(w, &res.from_hour);
        put_i32(w, &res.result_hour);
    });
    w.usize(link.source_spans.len());
    for span in &link.source_spans {
        w.u64(span.combat);
        put_i32(w, &span.start_hour);
        put_i32(w, &span.end_hour);
    }
    w.usize(link.desired_combats.len());
    link.desired_combats.iter().for_each(|combat| put_u64(w, combat));
    w.usize(link.desired_results.len());
    link.desired_results.iter().for_each(|result| put_u64(w, result));
    w.list(&link.indexed_combats, put_u64);
    w.list(&link.indexed_results, put_u64);
    w.opt(&link.last_cells, |w, cells| w.list(cells, |w, cell| cell.encode(w)));
}

fn link_of(r: &mut Reader<'_>) -> Result<TrackedNavalLink, CodecError> {
    let key = match r.u8()? {
        0 => NavalBattleKey::Live { combat: r.u64()?, first_hour: i32_read(r)? },
        1 => NavalBattleKey::Result { id: r.u64()? },
        tag => return Err(CodecError::BadTag(tag)),
    };
    Ok(TrackedNavalLink {
        key,
        born: i32_read(r)?,
        id: r.u64()?,
        start_hour: i32_read(r)?,
        end_hour: r.opt(i32_read)?,
        end_seen: r.bool()?,
        province: r.opt(u32_read)?,
        lead_slot: r.opt(u32_read)?,
        lead_tag: r.opt(string_read)?,
        lead_missing: r.opt(string_read)?,
        closed_live_spans: r.list(|r| Ok(HourSpan { first: i32_read(r)?, last: i32_read(r)? }))?,
        open_live_from: r.opt(i32_read)?,
        battle_last: r.opt(i32_read)?,
        battle_open_from: r.opt(i32_read)?,
        deletion_hour: r.opt(i32_read)?,
        result_ref: r.opt(|r| Ok(ResultRef { id: r.u64()?, from_hour: i32_read(r)?, result_hour: i32_read(r)? }))?,
        source_spans: r.list(|r| Ok(SourceSpan { combat: r.u64()?, start_hour: i32_read(r)?, end_hour: i32_read(r)? }))?.into_iter().collect(),
        desired_combats: r.list(|r| r.u64())?.into_iter().collect(),
        desired_results: r.list(|r| r.u64())?.into_iter().collect(),
        indexed_combats: r.list(|r| r.u64())?,
        indexed_results: r.list(|r| r.u64())?,
        last_cells: r.opt(|r| r.list(Cell::decode))?,
    })
}

struct NavalBattleLinksFold {
    out: LogOut,
    holding: Holding,
    fields: Fields,
    next_id: u64,
    live_ids: Kept<(u64, i32), u64>,
    result_ids: Kept<u64, u64>,
    tracked: Kept<u64, TrackedNavalLink>,
    active_live: Kept<(u64, i32), ()>,
    seen_sources: Kept<u64, ()>,
    sources_by_result: Kept<u64, BTreeSet<(u64, i32, i32)>>,
    last_lit_hour: Option<i32>,
    prev_combats_complete: bool,
    told: handover::Scalars,
}

impl NavalBattleLinksFold {
    fn new() -> Self {
        Self {
            out: LogOut::new(&BATTLE_LINKS),
            holding: Holding::default(),
            fields: Fields::new(),
            next_id: 0,
            live_ids: Kept::new(),
            result_ids: Kept::new(),
            tracked: Kept::new(),
            active_live: Kept::new(),
            seen_sources: Kept::new(),
            sources_by_result: Kept::new(),
            last_lit_hour: None,
            prev_combats_complete: false,
            told: handover::Scalars::default(),
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| {
            w.u64(self.next_id);
            w.opt(&self.last_lit_hour, put_i32);
            w.bool(self.prev_combats_complete);
        })
    }

    fn settle_kept(&mut self) {
        self.live_ids.settle();
        self.result_ids.settle();
        self.tracked.settle();
        self.active_live.settle();
        self.seen_sources.settle();
        self.sources_by_result.settle();
    }

    fn reset(&mut self) {
        self.holding = Holding::default();
        self.next_id = 0;
        self.live_ids.clear();
        self.result_ids.clear();
        self.tracked.clear();
        self.active_live.clear();
        self.seen_sources.clear();
        self.sources_by_result.clear();
        self.last_lit_hour = None;
        self.prev_combats_complete = false;
    }

    fn publish(&mut self, id: u64) {
        let Some(state) = self.tracked.get_mut(&id) else { return };
        let cells = state.cells();
        if state.last_cells.is_none() {
            let mut index = Vec::new();
            let combats: Vec<u64> = state.desired_combats.iter().copied().collect();
            let results: Vec<u64> = state.desired_results.iter().copied().collect();
            for &c in &combats {
                index.push((COL_COMBAT as u8, c));
            }
            for &r in &results {
                index.push((COL_RESULT as u8, r));
            }
            state.indexed_combats = combats;
            state.indexed_results = results;
            state.last_cells = Some(cells.clone());
            self.out.born(Birth { id: state.id, index, cells, children: Vec::new() });
            return;
        }

        let desired_combats: Vec<u64> = state.desired_combats.iter().copied().collect();
        let desired_results: Vec<u64> = state.desired_results.iter().copied().collect();
        let mut index_adds = Vec::new();
        if let Some(add) = IndexAdd::of(COL_COMBAT as u8, &state.indexed_combats, &desired_combats) {
            state.indexed_combats.extend(add.added.iter().copied());
            state.indexed_combats.sort_unstable();
            state.indexed_combats.dedup();
            index_adds.push(add);
        }
        if let Some(add) = IndexAdd::of(COL_RESULT as u8, &state.indexed_results, &desired_results) {
            state.indexed_results.extend(add.added.iter().copied());
            state.indexed_results.sort_unstable();
            state.indexed_results.dedup();
            index_adds.push(add);
        }

        if state.last_cells.as_ref() == Some(&cells) && index_adds.is_empty() {
            return;
        }
        state.last_cells = Some(cells.clone());
        self.out.amend(Amendment {
            index: index_adds,
            born: state.born,
            id: state.id,
            cells,
            children: Vec::new(),
        });
    }
}

fn resolve_slot(link_slot_col: usize, links: &In<'_>, raw: u32) -> Result<u32, String> {
    if !links.complete() {
        return Err(links.refusal().to_string());
    }
    let Some(slot) = links.find(u128::from(raw)) else {
        return Err("This owner's country is not known".to_owned());
    };
    links
        .number(link_slot_col, slot)
        .and_then(|v| u32::try_from(v).ok())
        .filter(|&s| s != TagHolderRow::NONE)
        .ok_or_else(|| "This owner's country is not known".to_owned())
}

fn apply_lead_tag(holding: &Holding, state: &mut TrackedNavalLink) {
    let Some(slot) = state.lead_slot else { return };
    if let Some(why) = holding.refused() {
        state.lead_missing = Some(why.to_owned().to_string());
        return;
    }
    match holding.holder(slot) {
        Some(Holder::One { tag, .. }) if !tag.is_empty() => {
            state.lead_tag = Some(tag.to_owned());
            state.lead_missing = None;
        }
        Some(Holder::Many(_)) => {
            state.lead_missing = Some(MULTIPLE_LEAD_TAGS.to_owned());
        }
        _ => {
            state.lead_missing = Some(LEAD_TAG_NOT_RECORDED.to_owned());
        }
    }
}

fn u32_of(table: &In<'_>, col: usize, slot: u32) -> Option<u32> {
    table.number(col, slot).and_then(|v| u32::try_from(v).ok())
}

impl Stream for NavalBattleLinksFold {
    fn joined(&mut self, seam: dataset::fold::Seam) {
        self.out.joined(seam);
    }

    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        if at.fresh {
            self.reset();
        }
        let _ = self.holding.update(&at.input(HOLDERS_AT), &at.input(TAG_NAMES_AT));
        let links_in = at.input(LINKS_AT);
        let battles_in = at.input(BATTLES_AT);
        let combats_in = at.input(COMBATS_AT);
        let participants_in = at.input(PARTICIPANTS_AT);
        let results_in = at.input(RESULTS_AT);
        let observations_in = at.input(OBSERVATIONS_AT);
        let res_countries_in = at.input(RESULT_COUNTRIES_AT);
        let res_sources_in = at.input(RESULT_SOURCES_AT);

        if !battles_in.complete() || !results_in.complete() {
            let prev = self.last_lit_hour.take();
            self.prev_combats_complete = false;
            let open: Vec<u64> = self
                .tracked
                .iter()
                .filter(|(_, state)| state.open_live_from.is_some() || state.battle_open_from.is_some())
                .map(|(&id, _)| id)
                .collect();
            for id in open {
                if let Some(state) = self.tracked.get_mut(&id) {
                    state.close_live(prev);
                    state.close_battle(prev);
                }
            }
            let why = if !battles_in.complete() {
                battles_in.refused("Naval battles are")
            } else {
                results_in.refused("Naval results are")
            };
            self.out.dark(Dark::Blind(Arc::from(why)));
            return;
        }
        self.out.lit();

        let prev_lit = self.last_lit_hour;
        let mut touched_ids = BTreeSet::new();

        if res_sources_in.complete() {
            let candidates = if res_sources_in.whole { res_sources_in.rows() } else { res_sources_in.touched() };
            for (slot, key) in candidates {
                let row_id = key as u64;
                if self.seen_sources.contains_key(&row_id) {
                    continue;
                }
                self.seen_sources.insert(row_id, ());
                let Some(game_hour) = res_sources_in.number(self.fields.src_game_hour, slot).and_then(|v| i32::try_from(v).ok()) else {
                    continue;
                };
                let Some(result_id) = res_sources_in.number(self.fields.src_result, slot).and_then(|v| u64::try_from(v).ok()) else {
                    continue;
                };
                let Some(combat) = res_sources_in.number(self.fields.src_combat, slot).and_then(|v| u64::try_from(v).ok()) else {
                    continue;
                };
                let Some(created_hour) = res_sources_in.number(self.fields.src_created_hour, slot).and_then(|v| i32::try_from(v).ok()) else {
                    continue;
                };
                if combat != 0 && game_hour <= at.hour {
                    if !self.sources_by_result.get(&result_id).is_some_and(|sources| sources.contains(&(combat, created_hour, game_hour))) {
                        self.sources_by_result.get_or_insert_with(result_id, BTreeSet::new).insert((combat, created_hour, game_hour));
                    }
                    if let Some(&existing_id) = self.result_ids.get(&result_id)
                        && let Some(state) = self.tracked.get_mut(&existing_id)
                        && let Some(res) = state.result_ref
                    {
                        state.desired_combats.insert(combat);
                        state.source_spans.insert(SourceSpan {
                            combat,
                            start_hour: created_hour,
                            end_hour: game_hour.min(res.result_hour),
                        });
                        touched_ids.insert(existing_id);
                    }
                }
            }
        }

        let mut attacker_by_combat: HashMap<u64, u32> = HashMap::new();
        if participants_in.complete() {
            let mut rows = participants_in.rows();
            rows.sort_unstable_by_key(|&(_, key)| key);
            for (row_slot, key) in rows {
                let side = ((key >> 32) & 1) as usize;
                if side != 0 {
                    continue;
                }
                let combat = (key >> 33) as u64;
                if !attacker_by_combat.contains_key(&combat)
                    && let Some(owner) = u32_of(&participants_in, self.fields.part_owner, row_slot)
                {
                    attacker_by_combat.insert(combat, owner);
                }
            }
        }

        let mut current_live = BTreeSet::new();
        let mut live_rows = battles_in.rows();
        live_rows.sort_unstable_by_key(|&(_, key)| key);
        for (row_slot, key) in live_rows {
            let combat = key as u64;
            let Some(first_hour) = battles_in.number(self.fields.battle_first_hour, row_slot).and_then(|v| i32::try_from(v).ok()) else {
                continue;
            };
            let live_key = (combat, first_hour);
            current_live.insert(live_key);

            let id = match self.live_ids.get(&live_key).copied() {
                Some(id) => id,
                None => {
                    let id = self.next_id;
                    self.next_id += 1;
                    self.live_ids.insert(live_key, id);
                    let mut desired_combats = BTreeSet::new();
                    desired_combats.insert(combat);
                    self.tracked.insert(
                        id,
                        TrackedNavalLink {
                            key: NavalBattleKey::Live { combat, first_hour },
                            born: at.hour,
                            id,
                            start_hour: first_hour,
                            end_hour: None,
                            end_seen: false,
                            province: None,
                            lead_slot: None,
                            lead_tag: None,
                            lead_missing: None,
                            closed_live_spans: Vec::new(),
                            open_live_from: None,
                            battle_last: None,
                            battle_open_from: Some(at.hour),
                            deletion_hour: None,
                            result_ref: None,
                            source_spans: BTreeSet::new(),
                            desired_combats,
                            desired_results: BTreeSet::new(),
                            indexed_combats: Vec::new(),
                            indexed_results: Vec::new(),
                            last_cells: None,
                        },
                    );
                    id
                }
            };

            let Some(state) = self.tracked.get_mut(&id) else { continue };
            if state.battle_open_from.is_none() {
                state.battle_open_from = Some(at.hour);
            }
            let combat_slot = combats_in.complete().then(|| combats_in.find(u128::from(combat))).flatten();
            if let Some(c_slot) = combat_slot {
                if state.open_live_from.is_none() {
                    state.open_live_from = Some(at.hour);
                }
                if state.province.is_none() {
                    state.province = u32_of(&combats_in, self.fields.combat_province, c_slot).filter(|&p| p != 0);
                }
            } else {
                state.close_live(prev_lit);
            }

            if state.lead_tag.is_none() {
                if state.lead_slot.is_none() {
                    if !participants_in.complete() {
                        state.lead_missing = Some(participants_in.refusal().to_string());
                    } else if let Some(&raw_owner) = attacker_by_combat.get(&combat) {
                        match resolve_slot(self.fields.link_slot, &links_in, raw_owner) {
                            Ok(slot) => {
                                state.lead_slot = Some(slot);
                                state.lead_missing = None;
                            }
                            Err(why) => {
                                state.lead_missing = Some(why);
                            }
                        }
                    } else {
                        state.lead_missing = Some(LEAD_ATTACKER_NOT_RECORDED.to_owned());
                    }
                }
                apply_lead_tag(&self.holding, state);
            }
            touched_ids.insert(id);
        }

        let ended_live: Vec<(u64, i32)> = self.active_live.keys().filter(|live_key| !current_live.contains(*live_key)).copied().collect();
        let consecutive = prev_lit == Some(at.hour - 1);
        for live_key @ (combat, _) in ended_live {
            if let Some(&id) = self.live_ids.get(&live_key)
                && let Some(state) = self.tracked.get_mut(&id)
            {
                state.close_live(prev_lit);
                state.close_battle(prev_lit);
                state.end_seen = true;
                if let Some(last) = prev_lit {
                    let restarted = current_live.contains(&(combat, at.hour));
                    if let Some(del) = proven_deletion_hour(
                        consecutive,
                        last,
                        at.hour,
                        self.prev_combats_complete,
                        combats_in.complete(),
                        restarted,
                    ) {
                        state.deletion_hour = Some(del);
                    }
                }
                touched_ids.insert(id);
            }
        }
        let gone: Vec<(u64, i32)> = self.active_live.keys().filter(|live_key| !current_live.contains(*live_key)).copied().collect();
        for live_key in gone {
            self.active_live.remove(&live_key);
        }
        for &live_key in &current_live {
            if !self.active_live.contains_key(&live_key) {
                self.active_live.insert(live_key, ());
            }
        }

        let mut rc_attacker_by_result: HashMap<u64, Vec<(u32, u32)>> = HashMap::new();
        if res_countries_in.complete() {
            for (r_slot, key) in res_countries_in.rows() {
                let list = (key >> 32) as u8;
                if list != 0 {
                    continue;
                }
                let result = (key >> 40) as u64;
                let country = key as u32;
                let ordinal = u32_of(&res_countries_in, self.fields.rc_ordinal, r_slot).unwrap_or(u32::MAX);
                rc_attacker_by_result.entry(result).or_default().push((ordinal, country));
            }
            for list in rc_attacker_by_result.values_mut() {
                list.sort_unstable();
            }
        }

        let mut result_rows = results_in.rows();
        result_rows.sort_unstable_by_key(|&(_, key)| key);
        for (r_slot, key) in result_rows {
            let result_id = key as u64;
            let Some(result_hour) = results_in.number(self.fields.res_hour, r_slot).and_then(|v| i32::try_from(v).ok()) else {
                continue;
            };
            let province = u32_of(&results_in, self.fields.res_province, r_slot).filter(|&p| p != 0);
            let obs_slot = if observations_in.complete() {
                observations_in.find(u128::from(result_id)).filter(|&s| {
                    observations_in.number(self.fields.obs_refusal, s) == Some(i64::from(NavalResultObservationRow::OBSERVED))
                })
            } else {
                None
            };
            let linked_live = obs_slot.and_then(|s| {
                let combat = observations_in.number(self.fields.obs_combat, s).and_then(|v| u64::try_from(v).ok())?;
                let first_hour = observations_in.number(self.fields.obs_first_hour, s).and_then(|v| i32::try_from(v).ok())?;
                (combat != 0 && first_hour <= result_hour).then_some((combat, first_hour))
            });

            let id = if let Some(&existing) = self.result_ids.get(&result_id) {
                existing
            } else if let Some(live_key) = linked_live
                && let Some(&existing) = self.live_ids.get(&live_key)
            {
                self.result_ids.insert(result_id, existing);
                existing
            } else {
                let id = self.next_id;
                self.next_id += 1;
                self.result_ids.insert(result_id, id);
                self.tracked.insert(
                    id,
                    TrackedNavalLink {
                        key: NavalBattleKey::Result { id: result_id },
                        born: at.hour,
                        id,
                        start_hour: result_hour,
                        end_hour: Some(result_hour),
                        end_seen: true,
                        province,
                        lead_slot: None,
                        lead_tag: None,
                        lead_missing: None,
                        closed_live_spans: Vec::new(),
                        open_live_from: None,
                        battle_last: None,
                        battle_open_from: None,
                        deletion_hour: None,
                        result_ref: None,
                        source_spans: BTreeSet::new(),
                        desired_combats: BTreeSet::new(),
                        desired_results: BTreeSet::new(),
                        indexed_combats: Vec::new(),
                        indexed_results: Vec::new(),
                        last_cells: None,
                    },
                );
                id
            };

            let lead_from_result = if res_countries_in.complete() {
                rc_attacker_by_result
                    .get(&result_id)
                    .and_then(|list| list.first())
                    .map(|&(_, raw)| resolve_slot(self.fields.link_slot, &links_in, raw))
            } else {
                Some(Err(res_countries_in.refusal().to_string()))
            };

            let sources_for_res: Vec<(u64, i32, i32)> = self
                .sources_by_result
                .get(&result_id)
                .into_iter()
                .flat_map(|set| set.iter().copied())
                .filter(|&(_, _, game_hour)| game_hour <= at.hour)
                .collect();

            if let Some(state) = self.tracked.get_mut(&id) {
                if state.province.is_none() {
                    state.province = province;
                }
                state.end_seen = true;
                state.end_hour = Some(result_hour);
                state.desired_results.insert(result_id);
                if state.result_ref.is_none() {
                    state.result_ref = Some(ResultRef {
                        id: result_id,
                        from_hour: at.hour.max(result_hour),
                        result_hour,
                    });
                }
                if let Some((combat, first_hour)) = linked_live {
                    state.desired_combats.insert(combat);
                    state.source_spans.insert(SourceSpan {
                        combat,
                        start_hour: first_hour,
                        end_hour: result_hour,
                    });
                }
                for (src_combat, created, game_hour) in sources_for_res {
                    state.desired_combats.insert(src_combat);
                    state.source_spans.insert(SourceSpan {
                        combat: src_combat,
                        start_hour: created,
                        end_hour: game_hour.min(result_hour),
                    });
                }
                if state.lead_tag.is_none() {
                    if state.lead_slot.is_none() {
                        match lead_from_result {
                            Some(Ok(slot)) => {
                                state.lead_slot = Some(slot);
                                state.lead_missing = None;
                            }
                            Some(Err(why)) => {
                                if state.lead_missing.is_none() {
                                    state.lead_missing = Some(why);
                                }
                            }
                            None => {
                                if state.lead_missing.is_none() {
                                    state.lead_missing = Some(LEAD_ATTACKER_NOT_RECORDED.to_owned());
                                }
                            }
                        }
                    }
                    apply_lead_tag(&self.holding, state);
                }
                touched_ids.insert(id);
            }
        }

        self.last_lit_hour = Some(at.hour);
        self.prev_combats_complete = combats_in.complete();
        for id in touched_ids {
            self.publish(id);
        }
    }

    fn gap(&mut self, hour: i32, why: &str) {
        self.out.begin(hour);
        self.reset();
        self.out.dark(Dark::Gap(Arc::from(why)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.settle_kept();
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out)
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.out.export(handover::LOG, out)
            && self.live_ids.export(LIVE_IDS, out, put_id)
            && self.result_ids.export(RESULT_IDS, out, put_id)
            && self.tracked.export(TRACKED, out, put_link)
            && self.active_live.export(ACTIVE_LIVE, out, put_unit)
            && self.seen_sources.export(SEEN_SOURCES, out, put_unit)
            && self.sources_by_result.export(SOURCES_BY_RESULT, out, put_sources)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, handover::LOG, LIVE_IDS, RESULT_IDS, TRACKED, ACTIVE_LIVE, SEEN_SOURCES, SOURCES_BY_RESULT])?;
        let mut scalars = handover::of(records, SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the naval battle links' loose fields are not one record".to_owned());
        };
        let (next_id, last_lit_hour, prev_combats_complete) = handover::read("naval battle links' fields", bytes, |r| Ok((r.u64()?, r.opt(i32_read)?, r.bool()?)))?;
        self.next_id = next_id;
        self.last_lit_hour = last_lit_hour;
        self.prev_combats_complete = prev_combats_complete;
        self.told.import();
        self.out.import(handover::LOG, records)?;
        self.live_ids.import(LIVE_IDS, records, id_of)?;
        self.result_ids.import(RESULT_IDS, records, id_of)?;
        self.tracked.import(TRACKED, records, link_of)?;
        self.active_live.import(ACTIVE_LIVE, records, unit_of)?;
        self.seen_sources.import(SEEN_SOURCES, records, unit_of)?;
        self.sources_by_result.import(SOURCES_BY_RESULT, records, sources_of)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let log = self.out.changed(handover::LOG, out);
        let live_ids = self.live_ids.changed(LIVE_IDS, out, put_id);
        let result_ids = self.result_ids.changed(RESULT_IDS, out, put_id);
        let tracked = self.tracked.changed(TRACKED, out, put_link);
        let active_live = self.active_live.changed(ACTIVE_LIVE, out, put_unit);
        let seen_sources = self.seen_sources.changed(SEEN_SOURCES, out, put_unit);
        let sources_by_result = self.sources_by_result.changed(SOURCES_BY_RESULT, out, put_sources);
        scalars && log && live_ids && result_ids && tracked && active_live && seen_sources && sources_by_result
    }

    fn closed(&mut self, out: &mut dyn FnMut(i32, u64)) {
        self.out.closed(out);
    }
}

fn int_cell(cells: &[Cell], index: usize) -> Option<i64> {
    match cells.get(index) {
        Some(Cell::Int(v)) => Some(*v),
        _ => None,
    }
}

fn missing_reason(cells: &[Cell], index: usize) -> Option<String> {
    match cells.get(index) {
        Some(Cell::Text(TextValue::NotRecorded(why))) => Some(why.as_str().to_owned()),
        _ => None,
    }
}

#[derive(Clone, Debug, Default)]
struct DecodedRow {
    province: Option<u32>,
    lead_slot: Option<u32>,
    lead_tag: Option<String>,
    lead_missing: Option<String>,
    live_spans: Vec<HourSpan>,
    battle_last: Option<i32>,
    deletion_hour: Option<i32>,
    result_ref: Option<ResultRef>,
    source_spans: Vec<SourceSpan>,
    end_hour: Option<i32>,
    end_seen: bool,
}

fn decode_row(cells: &[Cell], as_of_hour: i32, dark_runs: &[HourSpan]) -> DecodedRow {
    let mut live_spans = Vec::new();
    if let Some(Cell::Text(TextValue::Known(text))) = cells.get(COL_LIVE_SPANS)
        && let Some(spans) = parse_spans(text.as_str())
    {
        live_spans.extend(spans);
    }
    if let Some(open_from) = int_cell(cells, COL_OPEN_LIVE).and_then(|v| i32::try_from(v).ok())
        && let Some(span) = clamp_open_span(open_from, as_of_hour, dark_runs)
    {
        live_spans.push(span);
    }
    let live_spans = merge_spans(live_spans);

    let mut battle_last = int_cell(cells, COL_BATTLE_LAST).and_then(|v| i32::try_from(v).ok());
    if let Some(open_from) = int_cell(cells, COL_BATTLE_OPEN).and_then(|v| i32::try_from(v).ok())
        && let Some(span) = clamp_open_span(open_from, as_of_hour, dark_runs)
    {
        battle_last = Some(battle_last.map_or(span.last, |prev| prev.max(span.last)));
    }

    let deletion_hour = int_cell(cells, COL_DELETION_HOUR)
        .and_then(|v| i32::try_from(v).ok())
        .filter(|&d| d <= as_of_hour);

    let province = int_cell(cells, COL_PROVINCE).and_then(|v| u32::try_from(v).ok()).filter(|&p| p != 0);
    let lead_slot = int_cell(cells, COL_LEAD_SLOT).and_then(|v| u32::try_from(v).ok());
    let lead_tag = match cells.get(COL_LEAD_TAG) {
        Some(Cell::Text(TextValue::Known(tag))) => Some(tag.as_str().to_owned()),
        _ => None,
    };
    let lead_missing = if lead_tag.is_some() {
        None
    } else if lead_slot.is_some() {
        missing_reason(cells, COL_LEAD_TAG)
    } else {
        missing_reason(cells, COL_LEAD_SLOT)
    };

    let result_ref = match cells.get(COL_RESULT_REF) {
        Some(Cell::Text(TextValue::Known(text))) => ResultRef::parse(text.as_str()).filter(|r| r.available_from() <= as_of_hour),
        _ => None,
    };
    let source_spans = match cells.get(COL_SOURCE_SPANS) {
        Some(Cell::Text(TextValue::Known(text))) => parse_source_spans(text.as_str()).unwrap_or_default(),
        _ => Vec::new(),
    };
    let end_hour = int_cell(cells, COL_END).and_then(|v| i32::try_from(v).ok());
    let end_seen = int_cell(cells, COL_END_SEEN) == Some(1);

    DecodedRow {
        province,
        lead_slot,
        lead_tag,
        lead_missing,
        live_spans,
        battle_last,
        deletion_hour,
        result_ref,
        source_spans,
        end_hour,
        end_seen,
    }
}

fn merge_decoded(target: &mut DecodedRow, incoming: DecodedRow) {
    target.live_spans.extend(incoming.live_spans);
    target.live_spans = merge_spans(std::mem::take(&mut target.live_spans));
    if let Some(last) = incoming.battle_last {
        if target.battle_last.is_none_or(|prev| last >= prev) {
            target.battle_last = Some(last);
            target.deletion_hour = incoming.deletion_hour;
        }
    } else if target.deletion_hour.is_none() {
        target.deletion_hour = incoming.deletion_hour;
    }
    if target.province.is_none() {
        target.province = incoming.province;
    }
    if target.lead_tag.is_none() {
        if let Some(slot) = incoming.lead_slot {
            if target.lead_slot.is_none() {
                target.lead_slot = Some(slot);
            }
            if target.lead_slot == Some(slot) {
                if incoming.lead_tag.is_some() {
                    target.lead_tag = incoming.lead_tag;
                    target.lead_missing = None;
                } else if target.lead_missing.is_none() {
                    target.lead_missing = incoming.lead_missing;
                }
            }
        } else if target.lead_slot.is_none() && target.lead_missing.is_none() {
            target.lead_missing = incoming.lead_missing;
        }
    }
    if let Some(res) = incoming.result_ref {
        match target.result_ref {
            None => target.result_ref = Some(res),
            Some(prev) if res.from_hour < prev.from_hour => target.result_ref = Some(res),
            _ => {}
        }
    }
    target.source_spans.extend(incoming.source_spans);
    if incoming.end_hour.is_some() {
        target.end_hour = incoming.end_hour;
    }
    target.end_seen |= incoming.end_seen;
}

fn dark_runs_of(page: &Page) -> Vec<HourSpan> {
    page.gaps.iter().filter_map(|run| HourSpan::new(run.first, run.last)).collect()
}

pub fn resolve_battle_key_with(
    read: &mut impl FnMut(i32, Ask) -> Result<Page, String>,
    scope: &Scope,
    occurrence: OccurrenceId,
    key: NavalBattleKey,
    as_of_hour: i32,
) -> Result<LinkResolution, String> {
    match key {
        NavalBattleKey::Live { combat, first_hour } => {
            let page = read(
                as_of_hour,
                Ask {
                    offset: 0,
                    limit: u32::MAX,
                    filter: Some(Filter::one(COL_COMBAT as u8, combat)),
                    sift: Default::default(),
                },
            )?;
            let dark_runs = dark_runs_of(&page);
            let mut merged = DecodedRow::default();
            let mut matched = false;
            let mut standalone_results: Vec<DecodedRow> = Vec::new();
            for row in page.rows.iter().rev() {
                let cells = &row.occurrence.cells;
                let Some(row_key) = cells.get(COL_KEY).and_then(Cell::key).and_then(|k| NavalBattleKey::parse(k.as_str())) else {
                    continue;
                };
                let decoded = decode_row(cells, as_of_hour, &dark_runs);
                match row_key {
                    NavalBattleKey::Live { combat: c, first_hour: fh } if c == combat && fh == first_hour => {
                        matched = true;
                        merge_decoded(&mut merged, decoded);
                    }
                    NavalBattleKey::Result { .. } => {
                        if decoded
                            .source_spans
                            .iter()
                            .any(|span| span.combat == combat && span.start_hour == first_hour)
                        {
                            standalone_results.push(decoded);
                        }
                    }
                    _ => {}
                }
            }
            if !matched {
                return Ok(LinkResolution::Unlinked {
                    scope: scope.clone(),
                    occurrence,
                    reason: BATTLE_NOT_RECORDED_AT_HOUR.to_owned(),
                });
            }
            if merged.result_ref.is_none() && standalone_results.len() == 1 {
                merge_decoded(&mut merged, standalone_results.remove(0));
            }
            Ok(LinkResolution::Linked(BattleLink {
                scope: scope.clone(),
                occurrence,
                kind: BattleKind::Naval,
                combat: Some(combat),
                live_spans: merged.live_spans,
                province: merged.province,
                lead_slot: merged.lead_slot,
                lead_tag: merged.lead_tag,
                lead_missing: merged.lead_missing,
                result: merged.result_ref,
                start_hour: first_hour,
                end_hour: merged.result_ref.map(|r| r.result_hour).or(merged.end_hour),
                end_seen: merged.end_seen || merged.result_ref.is_some(),
                within_hour: false,
            }))
        }
        NavalBattleKey::Result { id: result_id } => {
            let page = read(
                as_of_hour,
                Ask {
                    offset: 0,
                    limit: u32::MAX,
                    filter: Some(Filter::one(COL_RESULT as u8, result_id)),
                    sift: Default::default(),
                },
            )?;
            let dark_runs = dark_runs_of(&page);
            let mut merged = DecodedRow::default();
            let mut linked_combat: Option<(u64, i32)> = None;
            let mut matched = false;
            for row in page.rows.iter().rev() {
                let cells = &row.occurrence.cells;
                let Some(row_key) = cells.get(COL_KEY).and_then(Cell::key).and_then(|k| NavalBattleKey::parse(k.as_str())) else {
                    continue;
                };
                let decoded = decode_row(cells, as_of_hour, &dark_runs);
                if decoded.result_ref.is_some_and(|r| r.id == result_id) {
                    matched = true;
                    if let NavalBattleKey::Live { combat, first_hour } = row_key {
                        linked_combat = Some((combat, first_hour));
                    }
                    merge_decoded(&mut merged, decoded);
                }
            }
            if !matched {
                return Ok(LinkResolution::Unlinked {
                    scope: scope.clone(),
                    occurrence,
                    reason: BATTLE_NOT_RECORDED_AT_HOUR.to_owned(),
                });
            }
            let Some(res) = merged.result_ref else {
                return Ok(LinkResolution::Unlinked {
                    scope: scope.clone(),
                    occurrence,
                    reason: BATTLE_NOT_RECORDED_AT_HOUR.to_owned(),
                });
            };
            Ok(LinkResolution::Linked(BattleLink {
                scope: scope.clone(),
                occurrence,
                kind: BattleKind::Naval,
                combat: linked_combat.map(|(c, _)| c),
                live_spans: merged.live_spans,
                province: merged.province,
                lead_slot: merged.lead_slot,
                lead_tag: merged.lead_tag,
                lead_missing: merged.lead_missing,
                result: Some(res),
                start_hour: linked_combat.map_or(res.result_hour, |(_, fh)| fh),
                end_hour: Some(res.result_hour),
                end_seen: true,
                within_hour: false,
            }))
        }
    }
}






pub fn resolve_sinking_occurrence_with(
    read: &mut impl FnMut(i32, Ask) -> Result<Page, String>,
    scope: &Scope,
    occurrence: &Occurrence,
    as_of_hour: i32,
) -> Result<LinkResolution, String> {
    let id = OccurrenceId { born: occurrence.born, id: occurrence.id };
    let combat_ref = match crate::sinkings_log::combat_ref(occurrence) {
        Ok(c) => c,
        Err(why) => {
            return Ok(LinkResolution::Unlinked {
                scope: scope.clone(),
                occurrence: id,
                reason: why,
            });
        }
    };
    let Some(sink_hour) = crate::sinkings_log::sink_hour(occurrence) else {
        return Ok(LinkResolution::Unlinked {
            scope: scope.clone(),
            occurrence: id,
            reason: BATTLE_NOT_RECORDED_AT_HOUR.to_owned(),
        });
    };

    let page = read(
        as_of_hour,
        Ask {
            offset: 0,
            limit: u32::MAX,
            filter: Some(Filter::one(COL_COMBAT as u8, combat_ref.0)),
            sift: Default::default(),
        },
    )?;
    let dark_runs = dark_runs_of(&page);

    let mut live_by_first: BTreeMap<i32, DecodedRow> = BTreeMap::new();
    let mut results_by_id: BTreeMap<u64, DecodedRow> = BTreeMap::new();
    let mut result_links: Vec<ResultSourceLink> = Vec::new();

    for row in page.rows.iter().rev() {
        let cells = &row.occurrence.cells;
        let Some(row_key) = cells.get(COL_KEY).and_then(Cell::key).and_then(|k| NavalBattleKey::parse(k.as_str())) else {
            continue;
        };
        let decoded = decode_row(cells, as_of_hour, &dark_runs);
        if let Some(res) = decoded.result_ref {
            for span in &decoded.source_spans {
                if span.combat == combat_ref.0 {
                    result_links.push(ResultSourceLink {
                        result_id: res.id,
                        result_hour: res.result_hour,
                        from_hour: res.from_hour,
                        start_hour: span.start_hour,
                        end_hour: span.end_hour,
                    });
                }
            }
            let entry = results_by_id.entry(res.id).or_default();
            merge_decoded(entry, decoded.clone());
        }
        if let NavalBattleKey::Live { combat, first_hour } = row_key
            && combat == combat_ref.0
            && first_hour <= as_of_hour
        {
            let entry = live_by_first.entry(first_hour).or_default();
            merge_decoded(entry, decoded);
        }
    }

    let incarnations: Vec<LiveIncarnation> = live_by_first
        .iter()
        .filter_map(|(&first_hour, row)| {
            let last_hour = row.battle_last.or_else(|| row.live_spans.last().map(|s| s.last))?;
            Some(LiveIncarnation {
                first_hour,
                last_hour,
                deletion_hour: row.deletion_hour,
            })
        })
        .collect();

    let matched = resolve_sinking(combat_ref.0, sink_hour, &incarnations, &result_links);
    let (gated, _) = gate_sinking_at_hour(matched, as_of_hour);
    match gated {
        SinkingMatch::Unlinked(refusal) => Ok(LinkResolution::Unlinked {
            scope: scope.clone(),
            occurrence: id,
            reason: refusal.message().to_owned(),
        }),
        SinkingMatch::Linked { combat, live_first_hour, result } => {
            let mut combined = DecodedRow::default();
            if let Some(fh) = live_first_hour
                && let Some(live_row) = live_by_first.remove(&fh)
            {
                merge_decoded(&mut combined, live_row);
            }
            if let Some(res) = result
                && let Some(res_row) = results_by_id.remove(&res.id)
            {
                if live_first_hour.is_some() {
                    if combined.province.is_none() {
                        combined.province = res_row.province;
                    }
                    if combined.lead_tag.is_none() {
                        if let Some(slot) = res_row.lead_slot {
                            if combined.lead_slot.is_none() {
                                combined.lead_slot = Some(slot);
                            }
                            if combined.lead_slot == Some(slot) && res_row.lead_tag.is_some() {
                                combined.lead_tag = res_row.lead_tag;
                                combined.lead_missing = None;
                            }
                        }
                    }
                } else {
                    combined = res_row;
                    combined.live_spans.clear();
                }
            }

            let start_hour = live_first_hour.unwrap_or_else(|| result.map_or(sink_hour, |r| r.result_hour));
            let end_hour = result.map(|r| r.result_hour).or(combined.end_hour);
            let end_seen = result.is_some() || combined.end_seen;

            Ok(LinkResolution::Linked(BattleLink {
                scope: scope.clone(),
                occurrence: id,
                kind: BattleKind::Naval,
                combat: live_first_hour.map(|_| combat),
                live_spans: combined.live_spans,
                province: combined.province,
                lead_slot: combined.lead_slot,
                lead_tag: combined.lead_tag,
                lead_missing: combined.lead_missing,
                result,
                start_hour,
                end_hour,
                end_seen,
                within_hour: false,
            }))
        }
    }
}



