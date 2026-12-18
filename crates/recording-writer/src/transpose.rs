use std::collections::HashSet;
use std::io;

use recording_format::cell::OPTIONAL_NONE;
use recording_format::{
    Carry, Cell, ColumnKind, FileWriter, FormDecl, FormKind, FormRegistry, Hour, Key, LexiconWriter, Ordinal, RunId, RunWriter, Seed, Shape, Sink, Standing, TableId,
    TableSpec,
};
use replay_columnar::manifest::Status;
use replay_columnar::state::Kind as Held;
use replay_columnar::store::{Last, Listed, Store, Strings, TableView, Value};
use replay_columnar::store::Value as StoreValue;
use replay_data::rows::TableId as RecordedTable;

use crate::spec::Recorded;
use crate::texts::{REASON, Texts, text_key};

fn keep_oracle_tables() -> bool {
    #[cfg(test)]
    {
        true
    }
    #[cfg(not(test))]
    {
        static KEEP: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *KEEP.get_or_init(|| std::env::var_os("BATTLEPLAN_KEEP_ORACLE_TABLES").is_some())
    }
}

/// Returns `(period_hours, slot, flush_on_membership_change)` for state tables whose disk
/// persistence is paced after in-memory derivation. `None` means flush every hour.
fn table_sync_policy(table: RecordedTable) -> Option<(i32, i32, bool)> {
    use RecordedTable as T;
    match table {
        T::SupplyNodes
        | T::DivisionEquipment
        | T::DivisionEquipmentByTemplate
        | T::DivisionEquipmentByType
        | T::DivisionEquipmentByDesign
        | T::DivisionPanelStats
        | T::Stockpiles
        | T::DeploymentEquipment
        | T::CountryIntel
        | T::ProductionLines
        | T::ProductionLineOutput
        | T::AirNavalPatrolHistories
        | T::ResearchModifiers
        | T::TradeRoutes
        | T::Decisions
        | T::CountryFuel
        | T::StateResistance
        | T::DivisionEquipmentCounts
        | T::ProducedValues
        | T::ProductionTypeTotals
        | T::ProductionTotals
        | T::ProductionCountryTotals
        | T::EquipmentLossTotals
        | T::FuelDays => Some((168, 0, false)),
        T::ArmyOrderPlans
        | T::ArmyOrders
        | T::Fronts
        | T::OrdersGroupMembers
        | T::ArmyGroupTotals
        | T::AirRegionCombat => Some((72, 0, false)),
        T::ConvoyClients
        | T::AirBaseRegistrations
        | T::RailEdges
        | T::StateBuildingInputs
        | T::StateGarrisons
        | T::VariantDefinitions
        | T::VariantModules
        | T::VariantStats
        | T::VariantUpgrades
        | T::SubunitDesigns => Some((24, 0, false)),
        T::DivisionStatus | T::Ships | T::TaskForces => Some((6, 0, false)),
        T::LandCombatDetails | T::LandCombatDivisions => Some((6, 0, true)),
        T::DivisionMovement | T::TaskForceMapMotion => Some((3, 0, false)),
        _ => None,
    }
}

/// Returns `(period_hours, slot)` for individual columns paced more slowly than their parent table.
fn column_sync_policy(table: RecordedTable, col: u16) -> Option<(i32, i32)> {
    use RecordedTable as T;
    match (table, col) {
        (T::WeatherProvinces, 0 | 1 | 2 | 3 | 5 | 14) => Some((24, 0)),
        (T::DivisionStatus, 19) | (T::TaskForceCounterInputs, 11) => Some((24, 18)),
        _ => None,
    }
}

fn table_has_paced_columns(table: RecordedTable) -> bool {
    matches!(
        table,
        RecordedTable::WeatherProvinces
            | RecordedTable::DivisionStatus
            | RecordedTable::TaskForceCounterInputs
    )
}

fn round_toward_zero(v: i64, step: i64) -> i64 {
    (v / step) * step
}

fn wide_for_table<'a>(
    table: Option<RecordedTable>,
    field: u16,
    kind: Held,
    value: Value<'a>,
    strings: &'a Strings,
    scratch: &'a mut [u8; 8],
) -> io::Result<Cell<'a>> {
    if !keep_oracle_tables()
        && table == Some(RecordedTable::DivisionStatus)
        && let Value::Number(bits) = value
    {
        if field == 16 && kind == Held::I64 {
            return Ok(Cell::number(round_toward_zero(bits as i64, 1_200_000)));
        }
        if field == 2 && kind == Held::OptionalI64 {
            let rounded = round_toward_zero(bits as i64, 5_000) as u64;
            *scratch = rounded.to_le_bytes();
            return Ok(Cell::bytes(&scratch[..]));
        }
    }
    wide(kind, value, strings, scratch)
}

fn keep_feed_event(event: &replay_data::event_feed_rows::EventFeedEvent) -> bool {
    use replay_data::event_feed_rows::{
        EventFeedScriptChange, EventFeedSource, decisions::Operation,
    };
    match event.source {
        EventFeedSource::DecisionSelected
        | EventFeedSource::DecisionRemoved
        | EventFeedSource::DecisionCancelled
        | EventFeedSource::DecisionTimedOut
        | EventFeedSource::DecisionActivated
        | EventFeedSource::DecisionCompleted
        | EventFeedSource::DecisionReenabled
        | EventFeedSource::DecisionDurationChanged
        | EventFeedSource::EventOption => true,
        EventFeedSource::ScriptState => match event.script.and_then(|s| s.change) {
            Some(EventFeedScriptChange::Decision(c)) => {
                matches!(c.operation, Operation::Refused | Operation::Invalidate)
            }
            Some(
                EventFeedScriptChange::PendingBaseline
                | EventFeedScriptChange::PendingStored { .. }
                | EventFeedScriptChange::PendingReady
                | EventFeedScriptChange::PendingRemoved,
            ) => true,
            _ => false,
        },
        _ => false,
    }
}

struct PrunedEventFeed {
    counts: Vec<u8>,
    failure: Vec<u8>,
    events: Vec<u8>,
    tokens: Vec<u8>,
    scopes: Vec<u8>,
    windows: Vec<u8>,
}

fn prune_event_feed_slot(
    view: &TableView<'_>,
    strings: &Strings,
    slot: u32,
) -> Option<PrunedEventFeed> {
    use replay_data::codec::Decoder;
    use replay_data::value::{EncodeValue, Value as CodecValue};
    use replay_data::event_feed_rows::{
        EventFeedCounts, EventFeedCoverage, EventFeedHistoryRow, EventFeedScope,
        EventFeedScriptChange, EventWindows, columns as history_columns,
    };
    use replay_data::rows::Recorded as RowRecorded;

    let generation = match view.value(0, slot) {
        Value::Number(bits) => bits,
        _ => return None,
    };
    let read_hour = match view.value(1, slot) {
        Value::Number(bits) => bits as u32 as i32,
        _ => return None,
    };
    let coverage_bytes = match view.value(2, slot) {
        Value::List(b) => b,
        _ => return None,
    };
    let mut cdec = Decoder::new(coverage_bytes);
    let coverage = EventFeedCoverage::decode(&mut cdec).ok()?;
    cdec.finish().ok()?;

    let events_bytes = match view.value(6, slot) {
        Value::List(b) => b,
        _ => return None,
    };
    let orig_tokens = match view.value(7, slot) {
        Value::Text(id) => strings.get(id)?,
        Value::List(b) => b,
        _ => &[],
    };
    let stub = EventFeedHistoryRow {
        generation,
        read_hour,
        ..EventFeedHistoryRow::default()
    };
    let mut edec = Decoder::new(events_bytes);
    let mut events = history_columns::decode(&stub, &mut edec).ok()?;
    edec.finish().ok()?;

    events.retain(keep_feed_event);
    let mut compacted_tokens = Vec::new();
    for ev in &mut events {
        if let Some(script) = ev.script.as_mut() {
            script.scope_start = 0;
            script.scope_len = 0;
            if matches!(script.change, Some(EventFeedScriptChange::PendingStored { .. })) {
                script.scope_unrecorded = true;
            }
            if script.token_len > 0 {
                let start = script.token_start as usize;
                let end = start.checked_add(script.token_len as usize)?;
                let slice = orig_tokens.get(start..end)?;
                let new_start = u32::try_from(compacted_tokens.len()).ok()?;
                compacted_tokens.extend_from_slice(slice);
                script.token_start = new_start;
            } else {
                script.token_start = 0;
            }
        }
    }
    let n = events.len() as u64;
    let counts: Option<EventFeedCounts> = (coverage == EventFeedCoverage::Complete).then_some(
        EventFeedCounts {
            acquired: n,
            settled: n,
            failed: 0,
            rejected: 0,
        },
    );
    let failure_bytes = if coverage == EventFeedCoverage::Unavailable {
        match view.value(5, slot) {
            Value::List(b) => b.to_vec(),
            _ => return None,
        }
    } else {
        let mut out = Vec::new();
        None::<Vec<u8>>.encode(&mut out).ok()?;
        out
    };
    let pruned_row = EventFeedHistoryRow {
        generation,
        read_hour,
        coverage,
        counts,
        outstanding: 0,
        failure: None,
        script_refusals: 0,
        events,
        script_tokens: Vec::new(),
        script_scopes: Vec::new(),
        windows: RowRecorded::Value(EventWindows::default()),
    };
    let mut counts_out = Vec::new();
    pruned_row.counts.encode(&mut counts_out).ok()?;
    let mut events_out = Vec::new();
    history_columns::Batch(&pruned_row).encode_value(&mut events_out).ok()?;
    let mut scopes_out = Vec::new();
    Vec::<EventFeedScope>::new().encode(&mut scopes_out).ok()?;
    let mut windows_out = Vec::new();
    EventWindows::default().encode(&mut windows_out).ok()?;
    Some(PrunedEventFeed {
        counts: counts_out,
        failure: failure_bytes,
        events: events_out,
        tokens: compacted_tokens,
        scopes: scopes_out,
        windows: windows_out,
    })
}

pub const NOT_READ: &str = "the collector did not read this table this hour";

pub const STRINGS: &str = "recorder.strings";

pub const NOT_CONTINUED: &str = "This recording was made by a BattlePlan that records its tables differently, so this one cannot continue it";

const NONE: Ordinal = Ordinal::MAX;

fn invalid(what: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.into())
}

pub fn cell<'a>(kind: Held, value: Value<'a>, strings: &'a Strings) -> io::Result<Cell<'a>> {
    Ok(match value {
        Value::Unrecorded => Cell::Unrecorded,
        Value::Missing => match kind {
            Held::OptionalI64 | Held::OptionalU64 | Held::OptionalI32 | Held::OptionalU32 => {
                Cell::Missing(recording_format::cell::NONE)
            }
            _ => Cell::number(OPTIONAL_NONE),
        },
        Value::Number(bits) => match kind {
            Held::U8 => Cell::number(i64::from(bits as u8)),
            Held::I8 => Cell::number(i64::from(bits as u8 as i8)),
            Held::U16 => Cell::number(i64::from(bits as u16)),
            Held::I16 => Cell::number(i64::from(bits as u16 as i16)),
            Held::U32 | Held::OptionalU32 => Cell::number(i64::from(bits as u32)),
            Held::I32 | Held::OptionalI32 => Cell::number(i64::from(bits as u32 as i32)),
            Held::Bool => Cell::number(i64::from(bits != 0)),
            Held::U64 | Held::I64 => Cell::number(bits as i64),
            Held::OptionalI64 | Held::OptionalU64 => return Err(invalid("an optional 64-bit cell is written as bytes")),
            Held::Bytes | Held::U32List | Held::U64List | Held::Opaque => return Err(invalid(format!("a number held in a {kind:?} column"))),
        },
        Value::Text(id) => Cell::bytes(strings.get(id).ok_or_else(|| invalid(format!("string {id} is not held by the recorder")))?),
        Value::List(bytes) => Cell::bytes(bytes),
    })
}

fn wide<'a>(kind: Held, value: Value<'a>, strings: &'a Strings, scratch: &'a mut [u8; 8]) -> io::Result<Cell<'a>> {
    match (kind, value) {
        (Held::OptionalI64 | Held::OptionalU64, Value::Number(bits)) => {
            *scratch = bits.to_le_bytes();
            Ok(Cell::bytes(&scratch[..]))
        }
        _ => cell(kind, value, strings),
    }
}

pub fn standing(status: Status, strings: &Strings, lexicon: &mut LexiconWriter) -> Standing {
    match status {
        Status::Complete => Standing::Complete,
        Status::Truncated { missing } => Standing::Truncated { missing },
        Status::Unavailable { reason } => Standing::Unavailable(lexicon.id(&String::from_utf8_lossy(strings.get(reason).unwrap_or_default()))),
        Status::NotRecorded => Standing::NotRecorded(lexicon.id(NOT_READ)),
    }
}

#[derive(Debug)]
struct Place {
    store: usize,
    index: u32,
    table: Option<RecordedTable>,
    shape: Shape,
    ordinals: Vec<Ordinal>,
    read: Vec<Ordinal>,
    appended_before: u64,
    deferred: bool,
    deferred_cols: bool,
}

impl Place {
    fn put(&mut self, slot: u32, ordinal: Ordinal) {
        let at = slot as usize;
        if self.ordinals.len() <= at {
            self.ordinals.resize(at + 1, NONE);
        }
        self.ordinals[at] = ordinal;
    }

    fn get(&self, slot: u32) -> Option<Ordinal> {
        self.ordinals.get(slot as usize).copied().filter(|&ordinal| ordinal != NONE)
    }

    fn take(&mut self, slot: u32) -> Option<Ordinal> {
        let held = self.ordinals.get_mut(slot as usize)?;
        let prev = *held;
        *held = NONE;
        (prev != NONE).then_some(prev)
    }
}

#[derive(Debug)]
pub struct Transposer {
    places: Vec<Place>,
    store_to_place: Vec<Option<usize>>,
    strings: u32,
    strings_next: u32,
    apart: Vec<(usize, Hour)>,
    texts: Texts,
    begun: bool,
    scratch: Vec<[u8; 8]>,
    text_changes: Vec<(Key, Option<u32>)>,
}

#[derive(Debug)]
pub enum NotContinued {
    Table(TableId),
    Forms(String),
}

impl std::fmt::Display for NotContinued {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NotContinued::Table(table) => write!(out, "{NOT_CONTINUED}: it records {table:?} with other columns than this build does"),
            NotContinued::Forms(why) => write!(out, "{NOT_CONTINUED}: its history datasets were saved in a state this build does not take up: {why}"),
        }
    }
}

impl std::error::Error for NotContinued {}

pub fn not_continued(error: &io::Error) -> bool {
    error.get_ref().is_some_and(|inner| inner.is::<NotContinued>())
}

fn hidden(forms: &mut FormRegistry<'_>) -> TableSpec {
    let strings = forms.form(FormDecl::fact(STRINGS.to_owned(), FormKind::Log, Carry::None, Seed::Run, true));
    TableSpec::log(TableId::Carry(strings), &[ColumnKind::Bytes])
}

fn row<'v>(view: &TableView<'v>, kinds: &[Held], strings: &'v Strings, slot: u32, scratch: &'v mut [[u8; 8]]) -> io::Result<Vec<Cell<'v>>> {
    let mut cells = Vec::with_capacity(kinds.len());
    for ((column, &kind), scratch) in kinds.iter().enumerate().zip(scratch) {
        cells.push(wide(kind, view.value(column, slot), strings, scratch)?);
    }
    Ok(cells)
}

impl Transposer {
    pub(super) fn inline_tables(&self) -> [u32; 2] {
        [self.strings, self.texts.table]
    }

    pub fn declare(forms: &mut FormRegistry<'_>, run: &mut RunWriter, tables: &[Recorded]) -> io::Result<Transposer> {
        let strings = hidden(forms);
        let texts = Texts::spec(forms);
        for spec in tables.iter().map(|table| &table.spec).chain([&strings, &texts]) {
            if run.declared(spec.table).is_some_and(|held| held != spec) {
                return Err(io::Error::new(io::ErrorKind::InvalidData, NotContinued::Table(spec.table)));
            }
        }
        let places: Vec<Place> = tables
            .iter()
            .map(|table| Place {
                store: table.store,
                index: run.declare(table.spec.clone()),
                table: table.spec.table.recorded(),
                shape: table.spec.shape,
                ordinals: Vec::new(),
                read: Vec::new(),
                appended_before: 0,
                deferred: false,
                deferred_cols: false,
            })
            .collect();
        let max_store = places.iter().map(|p| p.store).max().map_or(0, |m| m + 1);
        let mut store_to_place = vec![None; max_store];
        for (idx, place) in places.iter().enumerate() {
            store_to_place[place.store] = Some(idx);
        }
        let strings = run.declare(strings);
        let texts = Texts::declared(run.declare(texts));
        Ok(Transposer { places, store_to_place, strings, strings_next: 0, apart: Vec::new(), texts, begun: false, scratch: Vec::new(), text_changes: Vec::new() })
    }

    pub fn resumed(forms: &mut FormRegistry<'_>, run: &mut RunWriter, tables: &[Recorded], store: &Store, apart: Vec<(usize, Hour)>) -> io::Result<Transposer> {
        let mut transposer = Transposer::declare(forms, run, tables)?;
        transposer.begun = true;
        transposer.strings_next = store.strings().next();
        transposer.apart = apart;
        transposer.texts.learn(store)?;
        transposer.texts.seed_known(run)?;
        let held = run.log(transposer.strings).ok_or_else(|| invalid("the recorder's strings are held as state"))?.rows();
        if held != u64::from(transposer.strings_next) {
            return Err(invalid(format!("the recorder holds {} strings and the recording {held}", transposer.strings_next)));
        }
        for place in &mut transposer.places {
            if place.shape == Shape::Log {
                let rows = run.log(place.index).ok_or_else(|| invalid("a log table is held as state"))?.rows();
                let count = store.table_state(place.store).and_then(|table| table.count()).unwrap_or(0);
                place.appended_before = count.checked_sub(rows).ok_or_else(|| invalid(format!("table {} holds {count} log rows in the recorder and {rows} in the recording", place.store)))?;
                continue;
            }
            let view = store.view(place.store);
            let table = run.state(place.index).ok_or_else(|| invalid("a state table is held as a log"))?;
            for slot in view.rows() {
                let key = view.key(slot).ok_or_else(|| invalid(format!("table {} has a live slot {slot} with no key", place.store)))?;
                let ordinal = table
                    .ordinal(key)
                    .filter(|&ordinal| table.is_alive(ordinal))
                    .ok_or_else(|| invalid(format!("table {} holds a row the recording does not hold alive", place.store)))?;
                place.put(slot, ordinal);
            }
            if matches!(view.status(), Status::Truncated { .. }) {
                let mut read: Vec<Ordinal> = view.view().unwrap_or_default().iter().filter_map(|&slot| place.get(slot)).collect();
                read.sort_unstable();
                read.dedup();
                place.read = read;
            }
        }
        Ok(transposer)
    }

    pub fn extras(&self, store: &Store) -> Vec<u8> {
        let mut out = Vec::new();
        let mut count = 0u32;
        out.extend_from_slice(&count.to_le_bytes());
        for place in &self.places {
            let Some(state) = store.table_state(place.store) else { continue };
            let sampled = state.sampled_at();
            let (read, apart) = match state.last() {
                None => (None, None),
                Some(Last::Held(read)) => (Some(*read), None),
                Some(Last::Apart(kept, read)) => {
                    let hour = self.apart.iter().find(|(table, _)| *table == place.store).map(|&(_, hour)| hour);
                    (Some(*read), Some((hour, kept.sampled_at())))
                }
            };
            if sampled.is_none() && read.is_none() {
                continue;
            }
            count += 1;
            let optional = |out: &mut Vec<u8>, value: Option<i32>| {
                out.push(u8::from(value.is_some()));
                out.extend_from_slice(&value.unwrap_or(0).to_le_bytes());
            };
            out.extend_from_slice(&(place.store as u32).to_le_bytes());
            optional(&mut out, sampled);
            match (read, apart) {
                (None, _) => out.push(0),
                (Some(read), None) => {
                    out.push(1);
                    optional(&mut out, read);
                }
                (Some(read), Some((hour, kept))) => {
                    out.push(2);
                    optional(&mut out, read);
                    optional(&mut out, hour);
                    optional(&mut out, kept);
                }
            }
        }
        out[..4].copy_from_slice(&count.to_le_bytes());
        let logs: Vec<(usize, &Listed)> = self.places.iter().filter_map(|place| Some((place.store, store.table_state(place.store)?.listed()?))).collect();
        out.extend_from_slice(&(logs.len() as u32).to_le_bytes());
        for (table, listed) in logs {
            let mut runs: Vec<(u64, u64)> = Vec::new();
            for row in listed.ones() {
                match runs.last_mut() {
                    Some((_, end)) if *end == row => *end += 1,
                    _ => runs.push((row, row + 1)),
                }
            }
            out.extend_from_slice(&(table as u32).to_le_bytes());
            out.extend_from_slice(&(runs.len() as u64).to_le_bytes());
            for (first, end) in runs {
                out.extend_from_slice(&first.to_le_bytes());
                out.extend_from_slice(&end.to_le_bytes());
            }
        }
        let bases: Vec<&Place> = self.places.iter().filter(|place| place.shape == Shape::Log && place.appended_before > 0).collect();
        if !bases.is_empty() {
            out.extend_from_slice(&(bases.len() as u32).to_le_bytes());
            for place in bases {
                out.extend_from_slice(&(place.store as u32).to_le_bytes());
                out.extend_from_slice(&place.appended_before.to_le_bytes());
            }
        }
        out
    }

    pub fn hour(&mut self, store: &Store, run: &mut RunWriter, hour: Hour) -> io::Result<()> {
        let begins = !std::mem::replace(&mut self.begun, true);
        let whole = store.first_of_run() || begins;
        let strings = store.strings();
        self.text_changes.clear();
        self.texts.learn(store)?;
        for idx in 0..self.places.len() {
            let mut place = std::mem::replace(
                &mut self.places[idx],
                Place { store: 0, index: 0, table: None, shape: Shape::State, ordinals: Vec::new(), read: Vec::new(), appended_before: 0, deferred: false, deferred_cols: false },
            );
            let res = self.place_hour(store, run, hour, whole, strings, &mut place);
            self.places[idx] = place;
            res?;
        }
        self.finish_hour(run, strings)
    }

    pub fn hour_streaming<S: Sink>(&mut self, store: &Store, file: &mut FileWriter<S>, run_id: RunId, hour: Hour) -> io::Result<()> {
        let begins = !std::mem::replace(&mut self.begun, true);
        let whole = store.first_of_run() || begins;
        let strings = store.strings();
        self.text_changes.clear();
        self.texts.learn(store)?;
        if whole {
            for idx in 0..self.places.len() {
                let table_index = self.places[idx].index;
                let did_whole = {
                    let run = file.run(run_id).ok_or_else(|| invalid("the run under way is not open"))?;
                    let mut place = std::mem::replace(
                        &mut self.places[idx],
                        Place { store: 0, index: 0, table: None, shape: Shape::State, ordinals: Vec::new(), read: Vec::new(), appended_before: 0, deferred: false, deferred_cols: false },
                    );
                    let res = self.place_hour(store, run, hour, true, strings, &mut place);
                    self.places[idx] = place;
                    res?
                };
                if did_whole {
                    file.settle_whole_table(run_id, table_index, hour)?;
                }
            }
        } else {
            let run = file.run(run_id).ok_or_else(|| invalid("the run under way is not open"))?;
            for &store_idx in store.log().present() {
                let Some(idx) = self.store_to_place.get(store_idx).copied().flatten() else {
                    continue;
                };
                let mut place = std::mem::replace(
                    &mut self.places[idx],
                    Place { store: 0, index: 0, table: None, shape: Shape::State, ordinals: Vec::new(), read: Vec::new(), appended_before: 0, deferred: false, deferred_cols: false },
                );
                let res = self.place_hour(store, run, hour, false, strings, &mut place);
                self.places[idx] = place;
                res?;
            }
            if !keep_oracle_tables() {
                for idx in 0..self.places.len() {
                    if !self.places[idx].deferred && !self.places[idx].deferred_cols {
                        continue;
                    }
                    let due_table = self.places[idx].deferred
                        && self.places[idx]
                            .table
                            .and_then(table_sync_policy)
                            .is_some_and(|(period, slot, _)| hour.rem_euclid(period) == slot);
                    let due_cols = self.places[idx].deferred_cols
                        && self.places[idx].table.is_some_and(|t| {
                            (t == RecordedTable::WeatherProvinces && hour.rem_euclid(24) == 0)
                                || (matches!(
                                    t,
                                    RecordedTable::DivisionStatus
                                        | RecordedTable::TaskForceCounterInputs
                                ) && hour.rem_euclid(24) == 18)
                        });
                    if !due_table && !due_cols {
                        continue;
                    }
                    let mut place = std::mem::replace(
                        &mut self.places[idx],
                        Place { store: 0, index: 0, table: None, shape: Shape::State, ordinals: Vec::new(), read: Vec::new(), appended_before: 0, deferred: false, deferred_cols: false },
                    );
                    let res = self.place_hour(store, run, hour, false, strings, &mut place);
                    self.places[idx] = place;
                    res?;
                }
            }
        }
        let run = file.run(run_id).ok_or_else(|| invalid("the run under way is not open"))?;
        self.finish_hour(run, strings)
    }

    fn finish_hour(&mut self, run: &mut RunWriter, strings: &Strings) -> io::Result<()> {
        self.texts.apply(run, &self.text_changes)?;
        let next = strings.next();
        let held = run.log(self.strings).ok_or_else(|| invalid("the recorder's strings are held as state"))?;
        for id in self.strings_next..next {
            let text = strings.get(id).ok_or_else(|| invalid(format!("string {id} is not held by the recorder")))?;
            let at = held.born(Key::from(id), &[Cell::bytes(text)]);
            if at != u64::from(id) {
                return Err(invalid(format!("string {id} is row {at} of the recorder's strings")));
            }
        }
        self.strings_next = next;
        Ok(())
    }

    fn place_hour(
        &mut self,
        store: &Store,
        run: &mut RunWriter,
        hour: Hour,
        whole: bool,
        strings: &Strings,
        place: &mut Place,
    ) -> io::Result<bool> {
        let log = store.log();
        let held = log.tables.get(place.store).ok_or_else(|| invalid(format!("the recorder holds no table {}", place.store)))?;
        let keep_oracle = keep_oracle_tables();
        let due_deferred_table = !whole
            && !keep_oracle
            && place.deferred
            && place
                .table
                .and_then(table_sync_policy)
                .is_some_and(|(period, slot, flush_mem)| {
                    hour.rem_euclid(period) == slot
                        || (flush_mem && held.present && (!held.inserted.is_empty() || !held.deleted.is_empty()))
                });
        let due_deferred_cols = !whole
            && !keep_oracle
            && place.deferred_cols
            && place.table.is_some_and(|t| {
                (t == RecordedTable::WeatherProvinces && hour.rem_euclid(24) == 0)
                    || (matches!(
                        t,
                        RecordedTable::DivisionStatus | RecordedTable::TaskForceCounterInputs
                    ) && hour.rem_euclid(24) == 18)
            });
        if !whole && !held.present && !due_deferred_table && !due_deferred_cols {
            return Ok(false);
        }
        if !whole
            && !keep_oracle
            && place.shape == Shape::State
            && let Some((period, slot, flush_mem)) = place.table.and_then(table_sync_policy)
        {
            let membership = held.present && (!held.inserted.is_empty() || !held.deleted.is_empty());
            let due = hour.rem_euclid(period) == slot || (flush_mem && membership);
            if !due {
                if held.present {
                    place.deferred = true;
                }
                return Ok(false);
            }
        }
        let view = store.view(place.store);
        let kinds = store.kinds(place.store);
        let standing = (whole || held.status_changed || place.deferred)
            .then(|| standing(view.status(), strings, run.lexicon()));
        if standing.is_some() {
            let reason = match view.status() {
                Status::Unavailable { reason } => StoreValue::Text(reason),
                _ => StoreValue::Unrecorded,
            };
            self.texts.record_cell(store, text_key(place.store, REASON, 0), reason, &mut self.text_changes);
        }
        if place.shape == Shape::Log {
            if self.scratch.len() < kinds.len() {
                self.scratch.resize(kinds.len(), [0u8; 8]);
            }
            let scratch = &mut self.scratch[..kinds.len()];
            let table = run.log(place.index).ok_or_else(|| invalid("a log table is held as state"))?;
            if let Some(standing) = standing {
                table.standing(standing);
            }
            if whole {
                let count = store.table_state(place.store).and_then(|table| table.count()).unwrap_or(0);
                place.appended_before = view.appended_from().unwrap_or(count).saturating_sub(table.rows());
            }
            let first = view.appended_from().map_or(table.rows(), |from| from - place.appended_before);
            for slot in 0..held.appended {
                let key = view.key(slot).ok_or_else(|| invalid(format!("log table {} appended a row with no key", place.store)))?;
                let cells = row(&view, kinds, strings, slot, scratch)?;
                let at = table.born(key, &cells);
                if at != first + u64::from(slot) {
                    return Err(invalid(format!("log table {} appended row {} where the recording holds row {at}", place.store, first + u64::from(slot))));
                }
            }
            return Ok(true);
        }
        let table = run.state(place.index).ok_or_else(|| invalid("a state table is held as a log"))?;
        if let Some(standing) = standing {
            table.standing(standing);
        }
        let prune_feed = !keep_oracle && place.table == Some(RecordedTable::EventFeedHistory);
        let mut wide_scratch = [0u8; 8];
        if whole {
            place.deferred = false;
            place.deferred_cols = false;
            let mut born_rows: Vec<(u32, Ordinal)> = Vec::new();
            for slot in view.rows() {
                let key = view.key(slot).ok_or_else(|| invalid(format!("table {} has a live slot {slot} with no key", place.store)))?;
                let ordinal = table.born_for_fill(key);
                table.slot(ordinal, slot);
                place.put(slot, ordinal);
                born_rows.push((slot, ordinal));
            }
            if prune_feed {
                for &(slot, ordinal) in &born_rows {
                    self.write_event_feed_row(store, &view, kinds, strings, place.store, slot, ordinal, table, &mut wide_scratch)?;
                }
            } else {
                for (field, &kind) in kinds.iter().enumerate() {
                    let field_u16 = field as u16;
                    for &(slot, ordinal) in &born_rows {
                        let val = view.value(field, slot);
                        table.set(ordinal, field_u16, wide_for_table(place.table, field_u16, kind, val, strings, &mut wide_scratch)?);
                        if kind == Held::Bytes {
                            self.texts.record_cell(store, text_key(place.store, field_u16, ordinal), val, &mut self.text_changes);
                        }
                    }
                }
            }
        } else if place.deferred {
            place.deferred = false;
            let prev_live: Vec<Ordinal> = place.ordinals.iter().copied().filter(|&o| o != NONE).collect();
            place.ordinals.fill(NONE);
            let mut kept: HashSet<Ordinal> = HashSet::with_capacity(prev_live.len());
            let mut live_rows: Vec<(u32, Ordinal, bool)> = Vec::new();
            for slot in view.rows() {
                let key = view.key(slot).ok_or_else(|| invalid(format!("table {} has a live slot {slot} with no key", place.store)))?;
                let (ordinal, is_new) = match table.ordinal(key).filter(|&o| table.is_alive(o)) {
                    Some(ord) => (ord, false),
                    None => (table.born_for_fill(key), true),
                };
                table.slot(ordinal, slot);
                place.put(slot, ordinal);
                kept.insert(ordinal);
                live_rows.push((slot, ordinal, is_new));
            }
            for old_ord in prev_live {
                if !kept.contains(&old_ord) && table.is_alive(old_ord) {
                    table.died(old_ord);
                    for (field, _) in kinds.iter().enumerate().filter(|(_, kind)| **kind == Held::Bytes) {
                        self.texts.record_dead(text_key(place.store, field as u16, old_ord), &mut self.text_changes);
                    }
                }
            }
            let paced = !keep_oracle && place.table.is_some_and(table_has_paced_columns);
            for (field, &kind) in kinds.iter().enumerate() {
                let field_u16 = field as u16;
                let col_due = !paced
                    || place
                        .table
                        .and_then(|t| column_sync_policy(t, field_u16))
                        .is_none_or(|(period, slot)| hour.rem_euclid(period) == slot);
                if !col_due {
                    place.deferred_cols = true;
                }
                for &(slot, ordinal, is_new) in &live_rows {
                    if !col_due && !is_new {
                        continue;
                    }
                    let val = view.value(field, slot);
                    table.set(ordinal, field_u16, wide_for_table(place.table, field_u16, kind, val, strings, &mut wide_scratch)?);
                    if kind == Held::Bytes {
                        self.texts.record_cell(store, text_key(place.store, field_u16, ordinal), val, &mut self.text_changes);
                    }
                }
            }
            if due_deferred_cols {
                place.deferred_cols = false;
            }
        } else {
            if held.present {
                for &(slot, key) in &held.deleted {
                    let ordinal = place.take(slot).or_else(|| table.ordinal(key));
                    if let Some(ordinal) = ordinal.filter(|&ordinal| table.is_alive(ordinal)) {
                        table.died(ordinal);
                        for (field, _) in kinds.iter().enumerate().filter(|(_, kind)| **kind == Held::Bytes) {
                            self.texts.record_dead(text_key(place.store, field as u16, ordinal), &mut self.text_changes);
                        }
                    }
                }
                let has_inserted = !held.inserted.is_empty();
                if prune_feed {
                    let mut touched: Vec<u32> = Vec::new();
                    for (_, slots) in held.written_columns() {
                        for &slot in slots {
                            if (has_inserted && held.inserted.binary_search(&slot).is_ok()) || !view.live().get(slot) {
                                continue;
                            }
                            touched.push(slot);
                        }
                    }
                    touched.sort_unstable();
                    touched.dedup();
                    for slot in touched {
                        let ordinal = place.get(slot).ok_or_else(|| invalid(format!("table {} wrote slot {slot}, which the recording never saw born", place.store)))?;
                        self.write_event_feed_row(store, &view, kinds, strings, place.store, slot, ordinal, table, &mut wide_scratch)?;
                    }
                    if has_inserted {
                        for &slot in &held.inserted {
                            if !view.live().get(slot) {
                                continue;
                            }
                            let key = view.key(slot).ok_or_else(|| invalid(format!("table {} has a live slot {slot} with no key", place.store)))?;
                            let ordinal = table.born_for_fill(key);
                            table.slot(ordinal, slot);
                            place.put(slot, ordinal);
                            self.write_event_feed_row(store, &view, kinds, strings, place.store, slot, ordinal, table, &mut wide_scratch)?;
                        }
                    }
                } else {
                    let paced = !keep_oracle && place.table.is_some_and(table_has_paced_columns);
                    for (column, slots) in held.written_columns() {
                        let at = usize::from(column);
                        let kind = *kinds.get(at).ok_or_else(|| invalid(format!("table {} wrote column {column}, which it does not have", place.store)))?;
                        if paced
                            && let Some((period, slot)) = place.table.and_then(|t| column_sync_policy(t, column))
                            && hour.rem_euclid(period) != slot
                        {
                            place.deferred_cols = true;
                            continue;
                        }
                        for &slot in slots {
                            if (has_inserted && held.inserted.binary_search(&slot).is_ok()) || !view.live().get(slot) {
                                continue;
                            }
                            let ordinal = place.get(slot).ok_or_else(|| invalid(format!("table {} wrote slot {slot}, which the recording never saw born", place.store)))?;
                            let val = view.value(at, slot);
                            table.set(ordinal, column, wide_for_table(place.table, column, kind, val, strings, &mut wide_scratch)?);
                            if kind == Held::Bytes {
                                self.texts.record_cell(store, text_key(place.store, column, ordinal), val, &mut self.text_changes);
                            }
                        }
                    }
                    if has_inserted {
                        let mut born_rows: Vec<(u32, Ordinal)> = Vec::with_capacity(held.inserted.len());
                        for &slot in &held.inserted {
                            if !view.live().get(slot) {
                                continue;
                            }
                            let key = view.key(slot).ok_or_else(|| invalid(format!("table {} has a live slot {slot} with no key", place.store)))?;
                            let ordinal = table.born_for_fill(key);
                            table.slot(ordinal, slot);
                            place.put(slot, ordinal);
                            born_rows.push((slot, ordinal));
                        }
                        for (field, &kind) in kinds.iter().enumerate() {
                            let field_u16 = field as u16;
                            for &(slot, ordinal) in &born_rows {
                                let val = view.value(field, slot);
                                table.set(ordinal, field_u16, wide_for_table(place.table, field_u16, kind, val, strings, &mut wide_scratch)?);
                                if kind == Held::Bytes {
                                    self.texts.record_cell(store, text_key(place.store, field_u16, ordinal), val, &mut self.text_changes);
                                }
                            }
                        }
                    }
                }
            }
            if due_deferred_cols {
                place.deferred_cols = false;
                if let Some(recorded) = place.table {
                    for (field, &kind) in kinds.iter().enumerate() {
                        let field_u16 = field as u16;
                        if let Some((period, slot)) = column_sync_policy(recorded, field_u16)
                            && hour.rem_euclid(period) == slot
                        {
                            for row_slot in view.rows() {
                                let Some(ordinal) = place.get(row_slot) else {
                                    continue;
                                };
                                let val = view.value(field, row_slot);
                                table.set(ordinal, field_u16, wide_for_table(place.table, field_u16, kind, val, strings, &mut wide_scratch)?);
                                if kind == Held::Bytes {
                                    self.texts.record_cell(store, text_key(place.store, field_u16, ordinal), val, &mut self.text_changes);
                                }
                            }
                        }
                    }
                }
            }
        }
        let truncated = matches!(view.status(), Status::Truncated { .. });
        if truncated || !place.read.is_empty() {
            let mut read: Vec<Ordinal> = match view.view().filter(|_| truncated) {
                Some(slots) => slots.iter().filter_map(|&slot| place.get(slot)).collect(),
                None => Vec::new(),
            };
            read.sort_unstable();
            read.dedup();
            for &ordinal in &read {
                if table.is_alive(ordinal) {
                    table.read(ordinal, true);
                }
            }
            for &ordinal in &place.read {
                if read.binary_search(&ordinal).is_err() && table.is_alive(ordinal) {
                    table.read(ordinal, false);
                }
            }
            place.read = read;
        }
        let apart = matches!(view.state().last(), Some(Last::Apart(..)));
        match self.apart.iter().position(|(table, _)| *table == place.store) {
            None if apart => self.apart.push((place.store, hour - 1)),
            Some(at) if !apart => {
                self.apart.swap_remove(at);
            }
            _ => {}
        }
        Ok(true)
    }

    #[expect(clippy::too_many_arguments)]
    fn write_event_feed_row(
        &mut self,
        store: &Store,
        view: &TableView<'_>,
        kinds: &[Held],
        strings: &Strings,
        store_idx: usize,
        slot: u32,
        ordinal: Ordinal,
        table: &mut recording_format::StateTable,
        wide_scratch: &mut [u8; 8],
    ) -> io::Result<()> {
        if let Some(pruned) = prune_event_feed_slot(view, strings, slot) {
            for (field, &kind) in kinds.iter().enumerate() {
                let field_u16 = field as u16;
                match field_u16 {
                    3 => table.set(ordinal, 3, Cell::bytes(&pruned.counts)),
                    4 => table.set(ordinal, 4, Cell::number(0)),
                    5 => table.set(ordinal, 5, Cell::bytes(&pruned.failure)),
                    6 => table.set(ordinal, 6, Cell::bytes(&pruned.events)),
                    7 => table.set(ordinal, 7, Cell::bytes(&pruned.tokens)),
                    8 => table.set(ordinal, 8, Cell::bytes(&pruned.scopes)),
                    10 => table.set(ordinal, 10, Cell::bytes(&pruned.windows)),
                    _ => {
                        let val = view.value(field, slot);
                        table.set(ordinal, field_u16, wide(kind, val, strings, wide_scratch)?);
                        if kind == Held::Bytes {
                            self.texts.record_cell(store, text_key(store_idx, field_u16, ordinal), val, &mut self.text_changes);
                        }
                    }
                }
            }
            return Ok(());
        }
        for (field, &kind) in kinds.iter().enumerate() {
            let field_u16 = field as u16;
            let val = view.value(field, slot);
            table.set(ordinal, field_u16, wide(kind, val, strings, wide_scratch)?);
            if kind == Held::Bytes {
                self.texts.record_cell(store, text_key(store_idx, field_u16, ordinal), val, &mut self.text_changes);
            }
        }
        Ok(())
    }
}
