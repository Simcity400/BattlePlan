use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dataset::chart_read::Source;
use dataset::fold::{self, HOLDER_TABLES, Holder, Holding, Hour, Input, Seed};
use dataset::log::{Amendment, Birth, Filter, LogOut, Occurrence};
use dataset::log_read::{self, Ask};
use dataset::rows::reason;
use dataset::stream::Dark;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Instance, Kind, Shape, Stream, StreamDataset};
use game_model::battle_link::{
    BATTLE_NOT_RECORDED_AT_HOUR, BattleKind, BattleLink, BattleSelection, HourSpan, LEAD_ATTACKER_NOT_RECORDED, LEAD_TAG_NOT_RECORDED,
    LandBattleKey, LinkResolution, OCCURRENCE_KEY_MISSING, OccurrenceId, PLACE_NOT_RECORDED, Scope, clamp_open_span, encode_spans,
    merge_spans, parse_spans,
};
use replay_data::rows::{LandBattleEndRow, TableId, TagHolderRow};
use widget_core::model::{Cell, RowKey};
use widget_core::{Text, TextValue};

pub const COL_KEY: usize = 0;
pub const COL_COMBAT: usize = 1;
pub const COL_START: usize = 2;
pub const COL_END: usize = 3;
pub const COL_END_SEEN: usize = 4;
pub const COL_PROVINCE: usize = 5;
pub const COL_LEAD_SLOT: usize = 6;
pub const COL_LEAD_TAG: usize = 7;
pub const COL_LIVE_SPANS: usize = 8;
pub const COL_OPEN_FROM: usize = 9;

const MULTIPLE_LEAD_TAGS: &str = "More than one tag held the attacker's slot at this hour";

pub static BATTLE_LINKS: Descriptor = Descriptor {
    name: "land.battle-links",
    version: 1,
    title: "Land battle links",
    shape: Shape::Log,
    key: "One occurrence per land battle incarnation (land:<combat>:<start> or land:<combat>:<start>:<written>) in each stretch, indexed by combat handle for O(log T) lookup at any as-of hour",
    columns: &[
        ColumnSpec::new("key", CellKind::Text, "Canonical land battle key matching land.battles-log's battle-key column"),
        ColumnSpec::new("combat", CellKind::Value, "Recorded land combat handle, indexed for direct lookup").indexed(),
        ColumnSpec::new("start", CellKind::Value, "Battle start hour from LandBattles or LandBattleEnds"),
        ColumnSpec::new("end", CellKind::Value, "Recorded battle end hour from LandBattleEnds when known; empty while ongoing or unknown"),
        ColumnSpec::new("end_seen", CellKind::Value, "1 when battle disappearance or end was witnessed, 0 while ongoing"),
        ColumnSpec::new("province", CellKind::Value, "Recorded province id from LandCombats or LandBattleEnds, or not recorded with its reason"),
        ColumnSpec::new("lead_slot", CellKind::Value, "Primary attacker's canonical holder slot from LandCombatSides and CountryLinks, or not recorded with its reason"),
        ColumnSpec::new("lead_tag", CellKind::Text, "Primary attacker's tag at the hour observed from TagHolders, or not recorded with its reason"),
        ColumnSpec::new("live_spans", CellKind::Text, "Comma-separated closed inclusive hour spans (first:last) where LandCombats held this battle"),
        ColumnSpec::new("open_from", CellKind::Value, "First hour of a currently open live span in LandCombats; empty when closed"),
    ],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "Hours where LandBattles or LandBattleEnds is incomplete, or recording gaps, are dark and bound open live spans; missing LandCombats, LandCombatSides, CountryLinks or TagHolders withhold only the affected live hours, province or observer fields by name",
};

const INPUTS: [Input; 7] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
    Input { table: TableId::LandBattles, columns: &["start_hour"], keyed: false },
    Input { table: TableId::LandBattleEnds, columns: &["kind", "end_hour", "province"], keyed: false },
    Input { table: TableId::LandCombats, columns: &["province"], keyed: true },
    Input { table: TableId::LandCombatSides, columns: &["attacker_primary"], keyed: true },
];

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &BATTLE_LINKS,
    inputs: &INPUTS,
    kind: Kind::Log,
    seed: Seed::RunStart,
    open,
};

fn open(_: &Instance, _: &Facts) -> Box<dyn Stream> {
    Box::new(LandBattleLinksFold::new())
}

fn decode_end_key(key: u128) -> (u64, bool, i32) {
    ((key >> 33) as u64, ((key >> 32) & 1) == 1, key as u32 as i32)
}

struct Fields {
    link_slot: usize,
    battle_start: usize,
    end_kind: usize,
    end_hour: usize,
    end_province: usize,
    combat_province: usize,
    sides_attacker_primary: usize,
}

impl Fields {
    fn new() -> Self {
        Self {
            link_slot: fold::column(TableId::CountryLinks, "canonical_slot"),
            battle_start: fold::column(TableId::LandBattles, "start_hour"),
            end_kind: fold::column(TableId::LandBattleEnds, "kind"),
            end_hour: fold::column(TableId::LandBattleEnds, "end_hour"),
            end_province: fold::column(TableId::LandBattleEnds, "province"),
            combat_province: fold::column(TableId::LandCombats, "province"),
            sides_attacker_primary: fold::column(TableId::LandCombatSides, "attacker_primary"),
        }
    }
}

struct TrackedLink {
    key: LandBattleKey,
    born: i32,
    id: u64,
    province: Option<u32>,
    lead_slot: Option<u32>,
    lead_tag: Option<String>,
    lead_missing: Option<String>,
    closed_spans: Vec<HourSpan>,
    open_from: Option<i32>,
    end_hour: Option<i32>,
    end_seen: bool,
    last_cells: Option<Vec<Cell>>,
}

impl TrackedLink {
    fn close_open(&mut self, last_hour: Option<i32>) {
        if let Some(first) = self.open_from.take()
            && let Some(last) = last_hour
            && first <= last
        {
            self.closed_spans.push(HourSpan { first, last });
            self.closed_spans = merge_spans(std::mem::take(&mut self.closed_spans));
        }
    }

    fn cells(&self) -> Vec<Cell> {
        let province = match self.province {
            Some(p) => Cell::Int(i64::from(p)),
            None => Cell::Text(TextValue::NotRecorded(reason(PLACE_NOT_RECORDED))),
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
        let spans = if self.closed_spans.is_empty() {
            Cell::Empty
        } else {
            Cell::Text(TextValue::Known(Text::new(encode_spans(&self.closed_spans)).expect("spans non-empty")))
        };
        vec![
            Cell::Key(RowKey::new(self.key.encode())),
            Cell::Empty,
            Cell::Int(i64::from(self.key.start_hour)),
            self.end_hour.map_or(Cell::Empty, |h| Cell::Int(i64::from(h))),
            Cell::Int(i64::from(u8::from(self.end_seen))),
            province,
            lead_slot,
            lead_tag,
            spans,
            self.open_from.map_or(Cell::Empty, |h| Cell::Int(i64::from(h))),
        ]
    }
}

struct LandBattleLinksFold {
    out: LogOut,
    holding: Holding,
    fields: Fields,
    next_id: u64,
    tracked: HashMap<LandBattleKey, TrackedLink>,
    live_keys: BTreeSet<(u64, i32)>,
    seen_ends: HashSet<(u64, i32)>,
    active_result_only: HashSet<(u64, i32)>,
    last_lit_hour: Option<i32>,
}

impl LandBattleLinksFold {
    fn new() -> Self {
        Self {
            out: LogOut::new(&BATTLE_LINKS),
            holding: Holding::default(),
            fields: Fields::new(),
            next_id: 0,
            tracked: HashMap::new(),
            live_keys: BTreeSet::new(),
            seen_ends: HashSet::new(),
            active_result_only: HashSet::new(),
            last_lit_hour: None,
        }
    }

    fn reset(&mut self) {
        self.holding = Holding::default();
        self.next_id = 0;
        self.tracked.clear();
        self.live_keys.clear();
        self.seen_ends.clear();
        self.active_result_only.clear();
        self.last_lit_hour = None;
    }

    fn publish(&mut self, key: LandBattleKey) {
        let Some(state) = self.tracked.get_mut(&key) else { return };
        let cells = state.cells();
        if state.last_cells.as_ref() == Some(&cells) {
            return;
        }
        let is_new = state.last_cells.is_none();
        state.last_cells = Some(cells.clone());
        if is_new {
            let index = vec![(COL_COMBAT as u8, key.combat)];
            self.out.born(Birth { id: state.id, index, cells, children: Vec::new() });
        } else {
            self.out.amend(Amendment { index: Vec::new(), born: state.born, id: state.id, cells, children: Vec::new() });
        }
    }
}

impl Stream for LandBattleLinksFold {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        if at.fresh {
            self.reset();
        }
        let _ = self.holding.update(&at.input(0), &at.input(1));
        let links = at.input(2);
        let battles = at.input(3);
        let ends = at.input(4);
        let combats = at.input(5);
        let sides = at.input(6);

        if !battles.complete() || !ends.complete() {
            let prev = self.last_lit_hour.take();
            for state in self.tracked.values_mut() {
                state.close_open(prev);
            }
            let why = if !battles.complete() {
                battles.refusal(TableId::LandBattles)
            } else {
                ends.refusal(TableId::LandBattleEnds)
            };
            self.out.dark(Dark::Blind(Arc::from(why)));
            return;
        }
        self.out.lit();

        let prev_lit = self.last_lit_hour;
        let mut current_live: BTreeMap<(u64, i32), ()> = BTreeMap::new();
        for (row, key) in battles.rows() {
            let combat = key as u64;
            let start = battles.number(self.fields.battle_start, row).and_then(|v| i32::try_from(v).ok()).unwrap_or(at.hour);
            current_live.insert((combat, start), ());
        }

        let mut new_ends: BTreeMap<(u64, bool, i32), u32> = BTreeMap::new();
        let mut current_result_only: HashSet<(u64, i32)> = HashSet::new();
        for (row, key) in ends.rows() {
            let (combat, result_only, start) = decode_end_key(key);
            if result_only {
                current_result_only.insert((combat, start));
                if !self.active_result_only.contains(&(combat, start)) {
                    new_ends.insert((combat, true, start), row);
                }
            } else if !self.seen_ends.contains(&(combat, start)) {
                new_ends.insert((combat, false, start), row);
            }
        }
        self.active_result_only = current_result_only;

        let ended_live_this_hour: HashSet<(u64, i32)> = new_ends
            .keys()
            .filter(|&&(_, result_only, _)| !result_only)
            .map(|&(combat, _, start)| (combat, start))
            .collect();

        let mut touched: BTreeSet<LandBattleKey> = BTreeSet::new();

        for &(combat, start) in current_live.keys() {
            if ended_live_this_hour.contains(&(combat, start)) {
                continue;
            }
            let key = LandBattleKey { combat, start_hour: start, result_only_hour: None };
            let state = self.tracked.entry(key).or_insert_with(|| {
                let id = self.next_id;
                self.next_id += 1;
                TrackedLink {
                    key,
                    born: at.hour,
                    id,
                    province: None,
                    lead_slot: None,
                    lead_tag: None,
                    lead_missing: None,
                    closed_spans: Vec::new(),
                    open_from: None,
                    end_hour: None,
                    end_seen: false,
                    last_cells: None,
                }
            });

            let combat_row = combats.complete().then(|| combats.find(u128::from(combat))).flatten();
            if let Some(row) = combat_row {
                if state.open_from.is_none() {
                    state.open_from = Some(at.hour);
                }
                if state.province.is_none() {
                    state.province = combats
                        .number(self.fields.combat_province, row)
                        .and_then(|v| u32::try_from(v).ok())
                        .filter(|&p| p != 0);
                }
            } else {
                state.close_open(prev_lit);
            }

            if state.lead_tag.is_none() {
                if state.lead_slot.is_none() {
                    if !sides.complete() {
                        state.lead_missing = Some(sides.refusal(TableId::LandCombatSides));
                    } else if let Some(sr) = sides.find(u128::from(combat)) {
                        let primary = sides.u32s(self.fields.sides_attacker_primary, sr).and_then(Result::ok).unwrap_or_default();
                        if let Some(&raw_owner) = primary.first() {
                            if !links.complete() {
                                state.lead_missing = Some(links.refusal(TableId::CountryLinks));
                            } else if let Some(lr) = links.find(u128::from(raw_owner))
                                && let Some(slot) = links
                                    .number(self.fields.link_slot, lr)
                                    .and_then(|v| u32::try_from(v).ok())
                                    .filter(|&s| s != TagHolderRow::NONE)
                            {
                                state.lead_slot = Some(slot);
                                state.lead_missing = None;
                            } else {
                                state.lead_missing = Some(LEAD_ATTACKER_NOT_RECORDED.to_owned());
                            }
                        } else {
                            state.lead_missing = Some(LEAD_ATTACKER_NOT_RECORDED.to_owned());
                        }
                    } else {
                        state.lead_missing = Some(LEAD_ATTACKER_NOT_RECORDED.to_owned());
                    }
                }
                if let Some(slot) = state.lead_slot {
                    if let Some(why) = self.holding.refused() {
                        state.lead_missing = Some(why.to_owned());
                    } else {
                        match self.holding.holder(slot) {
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
                }
            }
            touched.insert(key);
        }

        for ((combat, result_only, start), row) in new_ends {
            if !result_only {
                self.seen_ends.insert((combat, start));
            }
            let key = LandBattleKey {
                combat,
                start_hour: start,
                result_only_hour: result_only.then_some(at.hour),
            };
            let state = self.tracked.entry(key).or_insert_with(|| {
                let id = self.next_id;
                self.next_id += 1;
                TrackedLink {
                    key,
                    born: at.hour,
                    id,
                    province: None,
                    lead_slot: None,
                    lead_tag: None,
                    lead_missing: None,
                    closed_spans: Vec::new(),
                    open_from: None,
                    end_hour: None,
                    end_seen: false,
                    last_cells: None,
                }
            });
            state.close_open(prev_lit);
            state.end_seen = true;
            let kind = ends.number(self.fields.end_kind, row).and_then(|v| u8::try_from(v).ok());
            if kind != Some(LandBattleEndRow::UNKNOWN) {
                state.end_hour = ends.number(self.fields.end_hour, row).and_then(|v| i32::try_from(v).ok());
            }
            if state.province.is_none() {
                state.province = ends
                    .number(self.fields.end_province, row)
                    .and_then(|v| u32::try_from(v).ok())
                    .filter(|&p| p != 0);
            }
            touched.insert(key);
        }

        let prev_live = std::mem::replace(&mut self.live_keys, current_live.keys().copied().collect());
        for (combat, start) in prev_live {
            if !self.live_keys.contains(&(combat, start)) && !ended_live_this_hour.contains(&(combat, start)) {
                let key = LandBattleKey { combat, start_hour: start, result_only_hour: None };
                if let Some(state) = self.tracked.get_mut(&key) {
                    state.close_open(prev_lit);
                    state.end_seen = true;
                    touched.insert(key);
                }
            }
        }

        self.last_lit_hour = Some(at.hour);
        for key in touched {
            self.publish(key);
        }
    }

    fn gap(&mut self, hour: i32, why: &str) {
        self.out.begin(hour);
        self.reset();
        self.out.dark(Dark::Gap(Arc::from(why)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out)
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

pub fn resolve_key_with(
    read: &mut impl FnMut(i32, Ask) -> Result<log_read::Page, String>,
    scope: &Scope,
    occurrence: OccurrenceId,
    key: LandBattleKey,
    as_of_hour: i32,
) -> Result<LinkResolution, String> {
    let page = read(
        as_of_hour,
        Ask {
            offset: 0,
            limit: u32::MAX,
            filter: Some(Filter::one(COL_COMBAT as u8, key.combat)),
        },
    )?;
    let dark_runs: Vec<HourSpan> = page
        .gaps
        .iter()
        .filter_map(|run| HourSpan::new(run.first, run.last))
        .collect();

    let mut matched = false;
    let mut raw_spans: Vec<HourSpan> = Vec::new();
    let mut province: Option<u32> = None;
    let mut lead_slot: Option<u32> = None;
    let mut lead_tag: Option<String> = None;
    let mut lead_missing: Option<String> = None;
    let mut end_hour: Option<i32> = None;
    let mut end_seen = false;

    for row in page.rows.iter().rev() {
        let cells = &row.occurrence.cells;
        let Some(row_key) = cells.get(COL_KEY).and_then(Cell::key).and_then(|k| LandBattleKey::parse(k.as_str())) else {
            continue;
        };
        if row_key != key {
            continue;
        }
        matched = true;

        if let Some(Cell::Text(TextValue::Known(text))) = cells.get(COL_LIVE_SPANS)
            && let Some(spans) = parse_spans(text.as_str())
        {
            raw_spans.extend(spans);
        }
        if let Some(open_from) = int_cell(cells, COL_OPEN_FROM).and_then(|v| i32::try_from(v).ok())
            && let Some(span) = clamp_open_span(open_from, as_of_hour, &dark_runs)
        {
            raw_spans.push(span);
        }
        if province.is_none() {
            province = int_cell(cells, COL_PROVINCE).and_then(|v| u32::try_from(v).ok()).filter(|&p| p != 0);
        }
        if lead_tag.is_none() {
            if let Some(slot) = int_cell(cells, COL_LEAD_SLOT).and_then(|v| u32::try_from(v).ok()) {
                if lead_slot.is_none() {
                    lead_slot = Some(slot);
                }
                if lead_slot == Some(slot) {
                    if let Some(Cell::Text(TextValue::Known(tag))) = cells.get(COL_LEAD_TAG) {
                        lead_tag = Some(tag.as_str().to_owned());
                        lead_missing = None;
                    } else if let Some(why) = missing_reason(cells, COL_LEAD_TAG) {
                        lead_missing = Some(why);
                    }
                }
            } else if lead_slot.is_none()
                && let Some(why) = missing_reason(cells, COL_LEAD_SLOT)
            {
                lead_missing = Some(why);
            }
        }
        if let Some(eh) = int_cell(cells, COL_END).and_then(|v| i32::try_from(v).ok()) {
            end_hour = Some(eh);
        }
        if int_cell(cells, COL_END_SEEN) == Some(1) {
            end_seen = true;
        }
    }

    if !matched {
        return Ok(LinkResolution::Unlinked {
            scope: scope.clone(),
            occurrence,
            reason: BATTLE_NOT_RECORDED_AT_HOUR.to_owned(),
        });
    }

    Ok(LinkResolution::Linked(BattleLink {
        scope: scope.clone(),
        occurrence,
        kind: BattleKind::Land,
        combat: Some(key.combat),
        live_spans: merge_spans(raw_spans),
        province,
        lead_slot,
        lead_tag,
        lead_missing,
        result: None,
        start_hour: key.start_hour,
        end_hour,
        end_seen,
    }))
}

pub fn resolve_key(
    source: &mut dyn Source,
    scope: &Scope,
    occurrence: OccurrenceId,
    key: LandBattleKey,
    as_of_hour: i32,
) -> Result<LinkResolution, String> {
    resolve_key_with(&mut |hour, ask| log_read::page(source, hour, ask), scope, occurrence, key, as_of_hour)
}

pub fn resolve_occurrence_with(
    read: &mut impl FnMut(i32, Ask) -> Result<log_read::Page, String>,
    scope: &Scope,
    occurrence: &Occurrence,
    as_of_hour: i32,
) -> Result<LinkResolution, String> {
    let id = OccurrenceId { born: occurrence.born, id: occurrence.id };
    let Some(key) = crate::battles_log::battle_key(occurrence) else {
        return Ok(LinkResolution::Unlinked {
            scope: scope.clone(),
            occurrence: id,
            reason: OCCURRENCE_KEY_MISSING.to_owned(),
        });
    };
    resolve_key_with(read, scope, id, key, as_of_hour)
}

pub fn resolve_occurrence(
    source: &mut dyn Source,
    scope: &Scope,
    occurrence: &Occurrence,
    as_of_hour: i32,
) -> Result<LinkResolution, String> {
    resolve_occurrence_with(&mut |hour, ask| log_read::page(source, hour, ask), scope, occurrence, as_of_hour)
}

pub fn select_occurrence_with(
    read: &mut impl FnMut(i32, Ask) -> Result<log_read::Page, String>,
    scope: &Scope,
    occurrence: &Occurrence,
    as_of_hour: i32,
    branch_span: HourSpan,
) -> Result<Result<BattleSelection, String>, String> {
    match resolve_occurrence_with(read, scope, occurrence, as_of_hour)? {
        LinkResolution::Linked(link) => Ok(link.at_hour(as_of_hour, branch_span, None)),
        LinkResolution::Unlinked { reason, .. } => Ok(Err(reason)),
    }
}

pub fn select_occurrence(
    source: &mut dyn Source,
    scope: &Scope,
    occurrence: &Occurrence,
    as_of_hour: i32,
    branch_span: HourSpan,
) -> Result<Result<BattleSelection, String>, String> {
    select_occurrence_with(&mut |hour, ask| log_read::page(source, hour, ask), scope, occurrence, as_of_hour, branch_span)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use dataset::Registration;
    use dataset::log_read::Ask;
    use dataset::testing::{Campaign, holder, recording, snapshot};
    use game_model::battle_link::{CombatSelection, Observer, SCOPE_MISMATCH};
    use replay_data::rows::{
        CountryLinkRow, LandBattleEndRow, LandBattleRow, LandCombatRow, LandCombatSideRow, ProvinceNameRow, ProvinceRow, Recorded, TableId, TagNameRow,
    };
    use timeline::Span;

    use super::*;
    use crate::battles_log;

    fn land_campaign() -> Campaign {
        let rec = recording(1, |s, h| {
            if h > 24 {
                return;
            }
            snapshot(
                s,
                TableId::TagNames,
                &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }],
            );
            snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, 100), holder("MNN", 1, 1, 101)]);
            snapshot(
                s,
                TableId::CountryLinks,
                &[CountryLinkRow { id: 100, canonical_slot: 0 }, CountryLinkRow { id: 101, canonical_slot: 1 }],
            );
            snapshot(
                s,
                TableId::Provinces,
                &[ProvinceRow { id: 10, state: 1, ..Default::default() }, ProvinceRow { id: 20, state: 2, ..Default::default() }],
            );
            snapshot(
                s,
                TableId::ProvinceNames,
                &[ProvinceNameRow { province: 10, name: b"Vorn Crossing".to_vec() }, ProvinceNameRow { province: 20, name: b"Brel Ridge".to_vec() }],
            );

            let mut battles = Vec::new();
            let mut combats = Vec::new();
            let mut sides = Vec::new();
            let mut ends = Vec::new();

            if (2..=5).contains(&h) {
                battles.push(LandBattleRow { combat: 1, start_hour: 2, ..Default::default() });
                if h != 4 {
                    combats.push(LandCombatRow { id: 1, province: 10, ..Default::default() });
                }
                sides.push(LandCombatSideRow { combat: 1, attacker_primary: vec![100], defender_primary: vec![101], ..Default::default() });
            }
            if (2..=3).contains(&h) {
                battles.push(LandBattleRow { combat: 2, start_hour: 2, ..Default::default() });
                combats.push(LandCombatRow { id: 2, province: 10, ..Default::default() });
                sides.push(LandCombatSideRow { combat: 2, attacker_primary: vec![101], defender_primary: vec![100], ..Default::default() });
            }
            if (10..=11).contains(&h) {
                battles.push(LandBattleRow { combat: 1, start_hour: 10, ..Default::default() });
                combats.push(LandCombatRow { id: 1, province: 0, ..Default::default() });
                sides.push(LandCombatSideRow { combat: 1, attacker_primary: vec![101], defender_primary: vec![100], ..Default::default() });
            }
            if (14..=15).contains(&h) || (20..=21).contains(&h) {
                battles.push(LandBattleRow { combat: 5, start_hour: 14, ..Default::default() });
                combats.push(LandCombatRow { id: 5, province: 20, ..Default::default() });
                sides.push(LandCombatSideRow { combat: 5, attacker_primary: vec![100], defender_primary: vec![101], ..Default::default() });
            }
            if h >= 6 && h <= 16 {
                ends.push(LandBattleEndRow {
                    combat: 1,
                    start_hour: 2,
                    result_only: false,
                    kind: LandBattleEndRow::FINALIZED,
                    end_hour: 6,
                    province: 10,
                    result_read: true,
                    winners: Recorded::Value(1),
                    ..Default::default()
                });
            }
            if h == 8 {
                ends.push(LandBattleEndRow {
                    combat: 7,
                    start_hour: 8,
                    result_only: true,
                    kind: LandBattleEndRow::RESULT_ONLY,
                    end_hour: 8,
                    province: 20,
                    result_read: true,
                    winners: Recorded::Value(2),
                    ..Default::default()
                });
            }
            if h == 12 {
                ends.push(LandBattleEndRow {
                    combat: 7,
                    start_hour: 8,
                    result_only: true,
                    kind: LandBattleEndRow::RESULT_ONLY,
                    end_hour: 12,
                    province: 20,
                    result_read: true,
                    winners: Recorded::Value(1),
                    ..Default::default()
                });
            }

            if h != 3 {
                snapshot(s, TableId::LandBattles, &battles);
                snapshot(s, TableId::LandBattleEnds, &ends);
            }
            snapshot(s, TableId::LandCombats, &combats);
            snapshot(s, TableId::LandCombatSides, &sides);
        });
        Campaign {
            facts: Facts::default(),
            recording: rec,
            stretches: vec![(0, 0, 16), (0, 20, 24)],
            span: Span::new(0, 24).unwrap(),
            witnessed: BTreeMap::new(),
        }
    }

    #[test]
    fn land_battle_links_resolve_reused_handles_same_hour_lookalikes_gaps_and_missing_places() {
        let campaign = land_campaign();
        let log_reg = Registration::Stream(&battles_log::DATASET);
        let log_inst = battles_log::BATTLES_LOG.instance(battles_log::BATTLES_LOG.defaults());
        let link_reg = Registration::Stream(&DATASET);
        let link_inst = BATTLE_LINKS.instance(BATTLE_LINKS.defaults());

        let mut baked_log = bake::testing::log(&campaign, log_reg, &log_inst);
        let mut baked_links = bake::testing::log(&campaign, link_reg, &link_inst);
        let scope = Scope::new("rev-land", 1);
        let branch_span = HourSpan { first: 0, last: 24 };

        let page_24 = baked_log.page(24, Ask { offset: 0, limit: 20, filter: None });
        let find_occ = |wanted: LandBattleKey| -> &Occurrence {
            page_24
                .rows
                .iter()
                .map(|r| &r.occurrence)
                .find(|o| battles_log::battle_key(o) == Some(wanted))
                .unwrap_or_else(|| panic!("missing occurrence for {wanted:?}"))
        };

        let occ_b1 = find_occ(LandBattleKey { combat: 1, start_hour: 2, result_only_hour: None });
        let occ_b2 = find_occ(LandBattleKey { combat: 2, start_hour: 2, result_only_hour: None });
        let occ_b1_reused = find_occ(LandBattleKey { combat: 1, start_hour: 10, result_only_hour: None });
        let occ_res_8 = find_occ(LandBattleKey { combat: 7, start_hour: 8, result_only_hour: Some(8) });
        let occ_res_12 = find_occ(LandBattleKey { combat: 7, start_hour: 8, result_only_hour: Some(12) });
        let occ_cross_gap = find_occ(LandBattleKey { combat: 5, start_hour: 14, result_only_hour: None });

        let LinkResolution::Linked(link_b1) = resolve_occurrence_with(&mut |h, a| Ok(baked_links.page(h, a)), &scope, occ_b1, 24).unwrap() else {
            panic!("b1 should link");
        };
        assert_eq!(link_b1.combat, Some(1));
        assert_eq!(link_b1.province, Some(10));
        assert_eq!(link_b1.observer(), Ok(Observer { slot: 0, tag: "KRR".to_owned() }));
        assert_eq!(link_b1.live_spans, vec![HourSpan { first: 2, last: 2 }, HourSpan { first: 5, last: 5 }]);
        assert_eq!(link_b1.end_hour, Some(6));
        assert_eq!(link_b1.for_scope(&Scope::new("rev-land", 2)), Err(SCOPE_MISMATCH));

        let sel_b1 = select_occurrence_with(&mut |h, a| Ok(baked_links.page(h, a)), &scope, occ_b1, 24, branch_span).unwrap().unwrap();
        assert_eq!(sel_b1.selection_at(2), Ok(CombatSelection::Land(1)));
        assert_eq!(sel_b1.selection_at(3), Err(BATTLE_NOT_RECORDED_AT_HOUR));
        assert_eq!(sel_b1.selection_at(4), Err(BATTLE_NOT_RECORDED_AT_HOUR));
        assert_eq!(sel_b1.selection_at(5), Ok(CombatSelection::Land(1)));
        assert_eq!(sel_b1.selection_at(6), Err(BATTLE_NOT_RECORDED_AT_HOUR));
        assert_eq!(sel_b1.map_tab_refusal(), None);
        assert_eq!(sel_b1.battle_tab_refusal(2), None);

        let LinkResolution::Linked(link_b2) = resolve_occurrence_with(&mut |h, a| Ok(baked_links.page(h, a)), &scope, occ_b2, 24).unwrap() else {
            panic!("b2 should link");
        };
        assert_eq!(link_b2.combat, Some(2));
        assert_eq!(link_b2.observer(), Ok(Observer { slot: 1, tag: "MNN".to_owned() }));
        assert_eq!(link_b2.live_spans, vec![HourSpan { first: 2, last: 2 }]);

        let sel_reused = select_occurrence_with(&mut |h, a| Ok(baked_links.page(h, a)), &scope, occ_b1_reused, 24, branch_span).unwrap().unwrap();
        assert_eq!(sel_reused.combat, Some(1));
        assert_eq!(sel_reused.start_hour, 10);
        assert_eq!(sel_reused.live_spans, vec![HourSpan { first: 10, last: 11 }]);
        assert_eq!(sel_reused.observer(), Ok(Observer { slot: 1, tag: "MNN".to_owned() }));
        assert_eq!(sel_reused.map_tab_refusal(), Some(PLACE_NOT_RECORDED));
        assert_eq!(sel_reused.battle_tab_refusal(10), None);

        let sel_res_8 = select_occurrence_with(&mut |h, a| Ok(baked_links.page(h, a)), &scope, occ_res_8, 24, branch_span).unwrap().unwrap();
        assert_eq!(sel_res_8.live_spans, Vec::new());
        assert_eq!(sel_res_8.province, Some(20));
        assert_eq!(sel_res_8.end_hour, Some(8));
        assert_eq!(sel_res_8.map_tab_refusal(), None);
        assert_eq!(sel_res_8.selection_at(8), Err(BATTLE_NOT_RECORDED_AT_HOUR));

        let sel_res_12 = select_occurrence_with(&mut |h, a| Ok(baked_links.page(h, a)), &scope, occ_res_12, 24, branch_span).unwrap().unwrap();
        assert_eq!(sel_res_12.end_hour, Some(12));

        let LinkResolution::Unlinked { reason, .. } = resolve_occurrence_with(&mut |h, a| Ok(baked_links.page(h, a)), &scope, occ_res_12, 10).unwrap() else {
            panic!("result-only written at 12 must not resolve at as_of_hour 10");
        };
        assert_eq!(reason, BATTLE_NOT_RECORDED_AT_HOUR);

        let LinkResolution::Linked(link_gap) = resolve_occurrence_with(&mut |h, a| Ok(baked_links.page(h, a)), &scope, occ_cross_gap, 24).unwrap() else {
            panic!("cross-gap battle should link across stretches");
        };
        assert_eq!(link_gap.live_spans, vec![HourSpan { first: 14, last: 15 }, HourSpan { first: 20, last: 21 }]);

        let empty_campaign = Campaign {
            facts: Facts::default(),
            recording: recording(1, |s, h| {
                if h > 5 {
                    return;
                }
                snapshot::<LandBattleRow>(s, TableId::LandBattles, &[]);
                snapshot::<LandBattleEndRow>(s, TableId::LandBattleEnds, &[]);
            }),
            stretches: vec![(0, 0, 5)],
            span: Span::new(0, 5).unwrap(),
            witnessed: BTreeMap::new(),
        };
        let mut branch_2 = bake::testing::log(&empty_campaign, link_reg, &link_inst);
        let LinkResolution::Unlinked { reason, .. } = resolve_occurrence_with(&mut |h, a| Ok(branch_2.page(h, a)), &Scope::new("rev-land", 2), occ_b1, 5).unwrap() else {
            panic!("branch 2 must never link branch 1 handles");
        };
        assert_eq!(reason, BATTLE_NOT_RECORDED_AT_HOUR);
    }

    #[test]
    fn land_battle_links_holds_bakes_property_carried_check_and_pin() {
        let campaign = land_campaign();
        let reg = Registration::Stream(&DATASET);
        let instance = BATTLE_LINKS.instance(BATTLE_LINKS.defaults());
        bake::testing::check_dataset(&campaign, reg, &instance, &[7, 16]).unwrap();
        bake::carried::check_dataset(&campaign, reg, &instance, &[7, 16]).unwrap();
        bake::shapes::property(&campaign, reg, &instance, 16).unwrap();
        bake::testing::check_dataset(&bake::testing::fixed_campaign(), reg, &instance, &[50, 120]).unwrap();
        bake::testing::assert_pin(&campaign, reg, &instance, &[7, 16], 1, "1476 bytes 3fd1f11ca6d8368515c445cece450feba13a1af476d6373155ebcd902e406a70");
    }
}
