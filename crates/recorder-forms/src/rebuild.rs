use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

pub use dataset::Facts;
use dataset::{Identities, Names, Registration};
use recording_format::cell::OPTIONAL_NONE;
use recording_format::codec::Compression;
use recording_format::{
    Cell as FCell, Codec, ColumnKind, EpochCursor, EpochEntry, EpochSink, Field, FileSink, FileWriter, FormShard, Hour, Lexicon, LexiconWriter, LogBlockEntry, LogRows, RecordingFile, Refused,
    RunDir, RunId, ShardWriter, SharedShardSink, Sink, Standing, TableDir, TableId, Value as FValue, number_cell,
};
use recording_writer::{FormTables, HourIn, RunBegin};
use replay::campaign::refresh_lock::check_cancelled;
pub use replay::campaign::refresh_lock::is_cancelled;
use replay_columnar::manifest::Status;
use replay_columnar::state::{Cell as StoredCell, Kind as Stored};
use replay_columnar::store::{SharedTexts, Store, Value as SValue};
use replay_data::rows::{LOGS, TableId as RecordedTable};
use widget_data::format::grouped;

use crate::back;
use crate::cache::{StaleForms, stale_forms_with};
use crate::carry;
use crate::decl;
use crate::drive::{Driver, Folding};
use crate::engaged::EngagedForm;
use crate::logs;
use crate::{Recorded, RecordedForms, Writer, form_name, instances};

pub(crate) mod batch;

pub const DEFAULT_CHUNK_HOURS: usize = 720;

const PROCESS_BUDGET_MB: usize = 1_024;
const MAX_REBUILD_ALLOWANCE_MB: usize = 4_096;

fn occupied_mb() -> usize {
    let memory = platform::meter::memory();
    let bytes = if memory.private_working_set > 0 {
        memory.private_working_set
    } else {
        memory.private.max(memory.working_set)
    };
    bytes.div_ceil(1 << 20) as usize
}

fn rebuild_ceiling_mb(occupied: usize, available_phys_mb: Option<usize>) -> usize {
    match available_phys_mb {
        Some(avail) => occupied
            .saturating_add((avail / 3).min(MAX_REBUILD_ALLOWANCE_MB))
            .max(PROCESS_BUDGET_MB),
        None => PROCESS_BUDGET_MB,
    }
}

fn process_rebuild_budget() -> (usize, usize) {
    let occupied = occupied_mb();
    let available = platform::meter::available_physical_memory().map(|bytes| (bytes >> 20) as usize);
    let ceiling = rebuild_ceiling_mb(occupied, available);
    (ceiling, ceiling.saturating_sub(occupied))
}

const MAX_LIGHT_BUCKET_MEM: usize = 36;
const MAX_LIGHT_BUCKET_CPU: usize = 26;
const GROUP_BASE_MEM_MB: usize = 20;
const LEXICAL_BASE_MEM_MB: usize = 9;
const ENGAGED_MEM_MB: usize = 125;
const PROGRESS_STEP_HOURS: usize = 256;

const UNPLACED: u32 = u32::MAX;

fn rebuild_threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get()).saturating_sub(2).max(1)
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum FoldGroup {
    MonthlySpending,
    MilitarySpending,
    LandSpending,
    OtherSpending,
    PowerSpending,
}

impl FoldGroup {
    fn for_spec(spec: &FormSpec) -> Option<Self> {
        let params = &spec.instance.params;
        match spec.decl.name {
            "production.spending-month-totals" if params.get("scope") != Some("dockyards") => Some(Self::MonthlySpending),
            "production.spending" => Some(match params.get("scope") {
                Some("military") => Self::MilitarySpending,
                Some("land") => Self::LandSpending,
                _ => Self::OtherSpending,
            }),
            "politics.power-spending" => Some(Self::PowerSpending),
            _ => None,
        }
    }

    fn cost(&self, forms: &[FormSpec]) -> (usize, usize) {
        let extra = forms.len().saturating_sub(1);
        match self {
            Self::PowerSpending => (95 + 5 * extra, 18),
            Self::MonthlySpending => (55 + 25 * extra, 6),
            Self::OtherSpending => (45 + 4 * extra, 26),
            Self::MilitarySpending | Self::LandSpending => (45 + 4 * extra, 32),
        }
    }
}

fn dedicated_cost(spec: &FormSpec) -> Option<(usize, usize)> {
    Some(match spec.decl.name {
        "land.equipment-losses-months" if spec.instance.params.get("stack") == Some("army-group") => (70, 22),
        "land.equipment-losses-months" => (95, 34),
        "production.losses" if spec.instance.params.get("source") == Some("combat-log") => (55, 20),
        "production.losses" => (75, 32),
        "production.stockpile" => (55, 22),
        "world.weather-temperature" => (45, 22),
        "world.weather-modifiers" => (35, 16),
        "world.weather" => (30, 12),
        "production.produced-models" => (75, 21),
        "land.division-choices" => (65, 21),
        "production.lines" => (55, 19),
        "land.battle-details" => (80, 19),
        "economy.trade-totals" => (55, 18),
        "land.leader-career" => (105, 17),
        "politics.feed" => (90, 14),
        "land.losses-month-totals" => (65, 12),
        "production.spending-month-totals" => (60, 12),
        "production.repairs" => (45, 10),
        "wars.casualty-breakdown" => (45, 10),
        "air.aces" => (60, 6),
        "wars.occupation-reserve" => (60, 4),
        _ => return None,
    })
}

fn dataset_weight(name: &str) -> usize {
    match name {
        "politics.government-changes" => 16,
        "land.army" => 12,
        "air.force-parts" => 10,
        "world.tension" => 14,
        "air.wings" | "land.divisions" | "naval.ships" => 14,
        "wars.occupied-states" => 12,
        "production.produced" => 10,
        "economy.licence-totals" => 10,
        "naval.sunk-classes" => 6,
        "production.spending-months" | "economy.lend-lease-totals" | "research.tech" => 4,
        "wars.casualty-pairs" | "wars.casualty-totals" | "wars.contributions" => 4,
        _ => 1,
    }
}

fn memory_cost_mb(spec: &FormSpec, same_decl_as_prev: bool) -> usize {
    if same_decl_as_prev {
        return match spec.decl.name {
            "wars.faction-strength" => 0,
            "production.produced" => 4,
            _ => 1,
        };
    }
    match spec.decl.name {
        "land.service-record" => 28,
        "land.battles-log" => 16,
        "economy.trade-totals" | "economy.licence-totals" => 10,
        "production.produced" => 8,
        _ => 4,
    }
}

fn slice_reads_filter(forms: &[FormSpec]) -> Option<Vec<u32>> {
    let mut allowed: Vec<u32> = Vec::new();
    for spec in forms {
        if !spec.registration.inputs().iter().any(|input| input.table == RecordedTable::SliceReads) {
            continue;
        }
        let tables: &[u32] = match spec.decl.name {
            "diplomacy.relations" => &[RecordedTable::RelationOpinions.index() as u32],
            "land.equipment-losses-months" => &[RecordedTable::CombatLogEquipment.index() as u32],
            "politics.exiles" => &[RecordedTable::CountryStabilityInputs.index() as u32],
            "politics.feed" | "research.projects" | "research.project-history" => &[
                RecordedTable::Projects.index() as u32,
                RecordedTable::ProjectHistory.index() as u32,
            ],
            "research.history" => &[RecordedTable::ResearchInputs.index() as u32],
            "research.slots" => &[
                RecordedTable::ResearchInputs.index() as u32,
                RecordedTable::ResearchModifiers.index() as u32,
            ],
            "research.slot-details" => &[
                RecordedTable::ResearchInputs.index() as u32,
                RecordedTable::ResearchModifiers.index() as u32,
                RecordedTable::ResearchAppliedBonuses.index() as u32,
            ],
            _ => return None,
        };
        for &table in tables {
            if !allowed.contains(&table) {
                allowed.push(table);
            }
        }
    }
    (!allowed.is_empty()).then_some(allowed)
}

pub const UPDATING_RECORDING: &str = "Updating Recording";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RebuildProgress {
    pub forms_done: usize,
    pub forms_total: usize,
    pub hours_done: usize,
    pub hours_total: usize,
    pub elapsed: Duration,
    pub stale_names: Vec<String>,
}

fn format_eta(remaining: Duration) -> String {
    let secs = remaining.as_secs().max(1);
    if secs >= 60 {
        format!("about {} min left", secs.div_ceil(60))
    } else {
        format!("about {secs} s left")
    }
}

impl RebuildProgress {
    pub fn estimate_remaining(&self) -> Option<Duration> {
        if self.hours_done == 0 || self.hours_done >= self.hours_total {
            return None;
        }
        let elapsed_ms = self.elapsed.as_millis();
        if elapsed_ms < 250 {
            return None;
        }
        let remaining_hours = (self.hours_total - self.hours_done) as u128;
        let est_ms = elapsed_ms.saturating_mul(remaining_hours) / (self.hours_done as u128);
        u64::try_from(est_ms).ok().map(Duration::from_millis)
    }

    pub fn fraction(&self) -> Option<f32> {
        if self.hours_total > 0 {
            Some((self.hours_done.min(self.hours_total) as f32) / (self.hours_total as f32))
        } else if self.forms_total > 0 {
            Some((self.forms_done.min(self.forms_total) as f32) / (self.forms_total as f32))
        } else {
            None
        }
    }

    pub fn quantity(&self) -> String {
        let base = if self.hours_total > 0 {
            format!("{} Of {} Hours", grouped(self.hours_done.min(self.hours_total) as u128), grouped(self.hours_total as u128))
        } else {
            format!("{} Of {} Forms", grouped(self.forms_done.min(self.forms_total) as u128), grouped(self.forms_total as u128))
        };
        match self.estimate_remaining() {
            Some(rem) => format!("{base} · {}", format_eta(rem)),
            None => base,
        }
    }

    pub fn hover_stale_names(&self) -> Option<String> {
        if self.stale_names.is_empty() {
            return None;
        }
        if self.stale_names.len() <= 12 {
            Some(self.stale_names.join("\n"))
        } else {
            Some(format!("{}\n+ {} More", self.stale_names[..10].join("\n"), self.stale_names.len() - 10))
        }
    }
}

pub type ProgressSink = Arc<dyn Fn(RebuildProgress) + Send + Sync>;

#[derive(Default)]
struct WorkProgress {
    done: usize,
    reporting: bool,
}

struct ProgressTracker {
    forms_total: usize,
    hours_total: usize,
    work_total: usize,
    work: Mutex<WorkProgress>,
    started: Instant,
    stale_names: Vec<String>,
    sink: Option<ProgressSink>,
    cancel: Option<Arc<AtomicBool>>,
}

impl ProgressTracker {
    fn new(stale_names: Vec<String>, hours_total: usize, buckets: usize, options: &RebuildOptions) -> Self {
        Self {
            forms_total: stale_names.len(),
            hours_total,
            work_total: hours_total.saturating_mul(buckets.max(1)),
            work: Mutex::default(),
            started: Instant::now(),
            stale_names,
            sink: options.progress.clone(),
            cancel: options.cancel.clone(),
        }
    }

    fn emit(&self, forms_done: usize, hours_done: usize) {
        if let Some(sink) = &self.sink {
            sink(RebuildProgress {
                forms_done: forms_done.min(self.forms_total),
                forms_total: self.forms_total,
                hours_done: hours_done.min(self.hours_total),
                hours_total: self.hours_total,
                elapsed: self.started.elapsed(),
                stale_names: self.stale_names.clone(),
            });
        }
    }

    fn advance_work(&self, delta: usize) {
        if self.sink.is_none() {
            return;
        }
        let mut work = self.work.lock().unwrap_or_else(PoisonError::into_inner);
        work.done += delta;
        if work.reporting {
            return;
        }
        work.reporting = true;
        loop {
            let done = work.done;
            drop(work);
            let scaled = if self.work_total == 0 {
                self.hours_total
            } else {
                ((done as u128).saturating_mul(self.hours_total as u128) / (self.work_total as u128)) as usize
            };
            self.emit(0, scaled);
            work = self.work.lock().unwrap_or_else(PoisonError::into_inner);
            if work.done == done {
                work.reporting = false;
                return;
            }
        }
    }

    fn cancel_flag(&self) -> Option<&AtomicBool> {
        self.cancel.as_deref()
    }
}

#[derive(Clone)]
pub struct RebuildOptions {
    pub chunk_hours: usize,
    pub force_stale: BTreeSet<String>,
    pub codec: Option<Codec>,
    pub resume_caller: Option<Vec<u8>>,
    pub cancel: Option<Arc<AtomicBool>>,
    pub progress: Option<ProgressSink>,
}

impl fmt::Debug for RebuildOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RebuildOptions")
            .field("chunk_hours", &self.chunk_hours)
            .field("force_stale", &self.force_stale)
            .field("codec", &self.codec)
            .field("resume_caller", &self.resume_caller.as_ref().map(Vec::len))
            .field("cancel", &self.cancel.is_some())
            .field("progress", &self.progress.is_some())
            .finish()
    }
}

impl Default for RebuildOptions {
    fn default() -> Self {
        Self {
            chunk_hours: DEFAULT_CHUNK_HOURS,
            force_stale: BTreeSet::new(),
            codec: None,
            resume_caller: None,
            cancel: None,
            progress: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RebuildReport {
    pub rebuilt_groups: usize,
    pub fresh_groups: usize,
    pub dropped_orphans: usize,
    pub runs: usize,
    pub total_hours: usize,
}

struct ChildSeedPlan {
    parent: RunId,
    read: Hour,
    parent_through: Hour,
    load_hour_follows: bool,
    verified: crate::rewind::Readings,
}

#[derive(Clone)]
enum WriterSnapshot {
    None,
    Series(BTreeMap<u64, dataset::stream::Reading>, Option<dataset::stream::Dark>),
    History(HashMap<u64, (Hour, u64, i64, bool)>),
    Log(logs::KnownLogs),
}

struct CompressedBlob {
    codec: Codec,
    raw_len: usize,
    bytes: Vec<u8>,
}

impl CompressedBlob {
    fn compress(raw: Vec<u8>) -> Self {
        let raw_len = raw.len();
        let (codec, bytes) = Codec::Lz4.compress(raw);
        Self { codec, raw_len, bytes }
    }

    fn decompress(&self) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        self.codec.decompress_into(&self.bytes, self.raw_len, &mut out).map_err(io::Error::from)?;
        Ok(out)
    }
}

fn compress_records(feed: impl FnOnce(&mut dyn FnMut(u128, &[u8])) -> bool) -> Option<CompressedBlob> {
    let mut raw = Vec::new();
    raw.extend_from_slice(&0u64.to_le_bytes());
    let mut count = 0u64;
    let ok = feed(&mut |key, bytes| {
        count += 1;
        raw.extend_from_slice(&key.to_le_bytes());
        raw.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        raw.extend_from_slice(bytes);
    });
    if !ok {
        return None;
    }
    raw[..8].copy_from_slice(&count.to_le_bytes());
    Some(CompressedBlob::compress(raw))
}

fn decompress_records(blob: &CompressedBlob) -> io::Result<Vec<(u128, Vec<u8>)>> {
    let raw = blob.decompress()?;
    if raw.len() < 8 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "truncated compressed records"));
    }
    let count = u64::from_le_bytes(raw[..8].try_into().expect("eight bytes")) as usize;
    let mut out = Vec::with_capacity(count);
    let mut pos = 8usize;
    for _ in 0..count {
        if pos + 20 > raw.len() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "truncated compressed record header"));
        }
        let key = u128::from_le_bytes(raw[pos..pos + 16].try_into().expect("sixteen bytes"));
        let len = u32::from_le_bytes(raw[pos + 16..pos + 20].try_into().expect("four bytes")) as usize;
        pos += 20;
        if pos + len > raw.len() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "truncated compressed record body"));
        }
        out.push((key, raw[pos..pos + len].to_vec()));
        pos += len;
    }
    Ok(out)
}

fn snapshot_store(store: &Store, tables: &[(RecordedTable, Vec<usize>, bool)]) -> CompressedBlob {
    let mut raw = Vec::new();
    raw.extend_from_slice(&(tables.len() as u32).to_le_bytes());
    for (table, cols, _) in tables {
        let tidx = table.index();
        raw.extend_from_slice(&(tidx as u16).to_le_bytes());
        let status = store.table_state(tidx).map_or(Status::NotRecorded, |state| state.status());
        match status {
            Status::Complete => raw.push(0),
            Status::NotRecorded => raw.push(1),
            Status::Truncated { missing } => {
                raw.push(2);
                raw.extend_from_slice(&missing.to_le_bytes());
            }
            Status::Unavailable { reason } => {
                raw.push(3);
                let text = store.strings().get(reason).unwrap_or_default();
                raw.extend_from_slice(&(text.len() as u32).to_le_bytes());
                raw.extend_from_slice(text);
            }
        }
        let Some(state) = store.table_state(tidx) else {
            raw.push(0);
            raw.extend_from_slice(&0u16.to_le_bytes());
            raw.extend_from_slice(&0u32.to_le_bytes());
            continue;
        };
        if matches!(status, Status::Truncated { .. })
            && let Some(read_rows) = state.view()
        {
            raw.push(1);
            raw.extend_from_slice(&(read_rows.len() as u32).to_le_bytes());
            for &slot in read_rows {
                raw.extend_from_slice(&slot.to_le_bytes());
            }
        } else {
            raw.push(0);
        }
        raw.extend_from_slice(&(cols.len() as u16).to_le_bytes());
        for &col in cols {
            raw.extend_from_slice(&(col as u16).to_le_bytes());
        }
        let live_count = state.live().count() as u32;
        raw.extend_from_slice(&live_count.to_le_bytes());
        let view = store.view(tidx);
        let strings = store.strings();
        for slot in state.live().ones() {
            raw.extend_from_slice(&slot.to_le_bytes());
            raw.extend_from_slice(&state.key(slot).unwrap_or(0).to_le_bytes());
            for &col in cols {
                match view.value(col, slot) {
                    SValue::Number(n) => {
                        raw.push(0);
                        raw.extend_from_slice(&n.to_le_bytes());
                    }
                    SValue::Text(id) => {
                        raw.push(1);
                        let bytes = strings.get(id).unwrap_or_default();
                        raw.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
                        raw.extend_from_slice(bytes);
                    }
                    SValue::List(bytes) => {
                        raw.push(2);
                        raw.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
                        raw.extend_from_slice(bytes);
                    }
                    SValue::Missing => raw.push(3),
                    SValue::Unrecorded => raw.push(4),
                }
            }
        }
    }
    CompressedBlob::compress(raw)
}

fn restore_store(blob: &CompressedBlob, hour: Hour, tables: &[(RecordedTable, Vec<usize>, bool)], shared: Option<&Arc<SharedTexts>>) -> io::Result<Store> {
    let raw = blob.decompress()?;
    let mut pos = 0usize;
    let take = |pos: &mut usize, len: usize| -> io::Result<&[u8]> {
        if *pos + len > raw.len() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "truncated store snapshot"));
        }
        let slice = &raw[*pos..*pos + len];
        *pos += len;
        Ok(slice)
    };
    let mut store = make_store(tables, hour, shared);
    store.begin_hour(hour, &[])?;
    let table_count = u32::from_le_bytes(take(&mut pos, 4)?.try_into().expect("four bytes")) as usize;
    for _ in 0..table_count {
        let tidx = usize::from(u16::from_le_bytes(take(&mut pos, 2)?.try_into().expect("two bytes")));
        let status = match take(&mut pos, 1)?[0] {
            0 => Status::Complete,
            1 => Status::NotRecorded,
            2 => Status::Truncated { missing: u32::from_le_bytes(take(&mut pos, 4)?.try_into().expect("four bytes")) },
            3 => {
                let len = u32::from_le_bytes(take(&mut pos, 4)?.try_into().expect("four bytes")) as usize;
                let text = take(&mut pos, len)?;
                Status::Unavailable { reason: store.intern(text)? }
            }
            tag => return Err(io::Error::new(io::ErrorKind::InvalidData, format!("unknown store snapshot status tag {tag}"))),
        };
        store.status(tidx, status, true, None, false)?;
        let has_read = take(&mut pos, 1)?[0] != 0;
        let read_rows = if has_read {
            let n = u32::from_le_bytes(take(&mut pos, 4)?.try_into().expect("four bytes")) as usize;
            let mut rows = Vec::with_capacity(n);
            for _ in 0..n {
                rows.push(u32::from_le_bytes(take(&mut pos, 4)?.try_into().expect("four bytes")));
            }
            Some(rows)
        } else {
            None
        };
        let col_count = usize::from(u16::from_le_bytes(take(&mut pos, 2)?.try_into().expect("two bytes")));
        let mut cols = Vec::with_capacity(col_count);
        for _ in 0..col_count {
            cols.push(usize::from(u16::from_le_bytes(take(&mut pos, 2)?.try_into().expect("two bytes"))));
        }
        let live_count = u32::from_le_bytes(take(&mut pos, 4)?.try_into().expect("four bytes")) as usize;
        for _ in 0..live_count {
            let slot = u32::from_le_bytes(take(&mut pos, 4)?.try_into().expect("four bytes"));
            let key = u128::from_le_bytes(take(&mut pos, 16)?.try_into().expect("sixteen bytes"));
            store.table(tidx)?.insert_given_at(slot, key)?;
            for &col in &cols {
                let val = match take(&mut pos, 1)?[0] {
                    0 => SValue::Number(u64::from_le_bytes(take(&mut pos, 8)?.try_into().expect("eight bytes"))),
                    1 => {
                        let len = u32::from_le_bytes(take(&mut pos, 4)?.try_into().expect("four bytes")) as usize;
                        let bytes = take(&mut pos, len)?;
                        SValue::Text(store.intern(bytes)?)
                    }
                    2 => {
                        let len = u32::from_le_bytes(take(&mut pos, 4)?.try_into().expect("four bytes")) as usize;
                        SValue::List(take(&mut pos, len)?)
                    }
                    3 => SValue::Missing,
                    4 => SValue::Unrecorded,
                    tag => return Err(io::Error::new(io::ErrorKind::InvalidData, format!("unknown store snapshot value tag {tag}"))),
                };
                store.table(tidx)?.put_value(slot, col, val)?;
            }
        }
        if let Some(read_rows) = read_rows {
            store.table(tidx)?.read_rows(&read_rows)?;
        }
    }
    store.settle();
    Ok(store)
}

enum FoldSnapshot {
    None,
    Whole(CompressedBlob),
    Kept(CompressedBlob),
    Ready(Vec<Folding>),
}

struct DatasetCheckpoint {
    fold: FoldSnapshot,
    writer: WriterSnapshot,
}

struct RunHandoff {
    parent_first: Hour,
    seeded_ok: HashMap<String, bool>,
    checkpoints: HashMap<Hour, HashMap<String, DatasetCheckpoint>>,
    hour_stores: HashMap<Hour, CompressedBlob>,
}

#[derive(Clone, Copy, Default)]
struct CaptureNeed {
    regular_uses: usize,
    load_uses: usize,
    writer: bool,
    load_writer: bool,
    immediate: bool,
}

struct HandoffPlan {
    capture_hours: HashMap<RunId, BTreeMap<Hour, CaptureNeed>>,
    child_plans: HashMap<RunId, ChildSeedPlan>,
    remaining_children: HashMap<RunId, usize>,
}

fn plan_handoffs(src: &RecordingFile, ordered_runs: &[RunDir], buckets: &[BucketTask]) -> HandoffPlan {
    let mut requested = crate::rewind::Readings::default();
    for spec in buckets.iter().flat_map(|task| &task.forms) {
        requested.request(spec.registration.descriptor().name);
    }
    let dirs_by_id: HashMap<RunId, &RunDir> = ordered_runs.iter().map(|dir| (dir.run, dir)).collect();
    let mut capture_hours: HashMap<RunId, BTreeMap<Hour, CaptureNeed>> = HashMap::new();
    let mut child_plans: HashMap<RunId, ChildSeedPlan> = HashMap::new();
    let mut remaining_children: HashMap<RunId, usize> = HashMap::new();
    for dir in ordered_runs {
        let Some(join) = dir.start.join.filter(|join| join.carried) else { continue };
        let Some(&parent_dir) = dirs_by_id.get(&join.parent) else { continue };
        let read = (join.hour - 1).min(parent_dir.through);
        let load_hour_follows = recording::links::rereads(src, parent_dir, dir, join.hour);
        let verified = requested.verified(src, parent_dir, dir, join.hour).unwrap_or_default();
        if read >= parent_dir.start.first {
            let need = capture_hours.entry(join.parent).or_default().entry(read).or_default();
            need.regular_uses += 1;
            if !load_hour_follows {
                need.load_uses += 1;
            }
            need.writer = true;
        }
        if load_hour_follows || verified.any() {
            let need = capture_hours.entry(join.parent).or_default().entry(dir.start.first).or_default();
            need.load_uses += 1;
            need.load_writer = true;
        }
        child_plans.insert(dir.run, ChildSeedPlan { parent: join.parent, read, parent_through: parent_dir.through, load_hour_follows, verified });
        *remaining_children.entry(join.parent).or_default() += 1;
    }
    for pair in ordered_runs.windows(2) {
        let parent = &pair[0];
        if remaining_children.get(&parent.run) == Some(&1)
            && child_plans.get(&pair[1].run).is_some_and(|plan| plan.parent == parent.run)
            && let Some(need) = capture_hours.get_mut(&parent.run).and_then(|hours| hours.get_mut(&parent.through))
        {
            need.immediate = true;
        }
    }
    HandoffPlan { capture_hours, child_plans, remaining_children }
}

fn snapshot_writer(dataset: &Recorded, run_id: RunId) -> WriterSnapshot {
    match &dataset.writer {
        Writer::Series(series) | Writer::Chain { series: Some(series), .. } | Writer::Charted(series) => {
            let (lines, dark) = series.snapshot_lines();
            WriterSnapshot::Series(lines, dark)
        }
        Writer::History(history) => WriterSnapshot::History(history.snapshot_spans()),
        Writer::Log(log) => WriterSnapshot::Log(log.snapshot_open(run_id)),
        Writer::Chain { series: None, .. } | Writer::Counts(_) | Writer::Frozen { .. } | Writer::Withheld => WriterSnapshot::None,
    }
}

struct DeferredSyncSink(FileSink);

impl Sink for DeferredSyncSink {
    fn len(&self) -> u64 {
        self.0.len()
    }

    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0.append(bytes)
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        self.0.read_at(offset, buf)
    }

    fn write_at(&mut self, offset: u64, bytes: &[u8]) -> io::Result<()> {
        self.0.write_at(offset, bytes)
    }

    fn set_len(&mut self, len: u64) -> io::Result<()> {
        self.0.set_len(len)
    }

    fn sync(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

pub fn rebuild_to_path(src: &RecordingFile, dst_path: &Path, facts: &Facts, options: &RebuildOptions) -> io::Result<RebuildReport> {
    check_cancelled(options.cancel.as_deref())?;
    let file = File::options().read(true).write(true).create_new(true).open(dst_path)?;
    let result = rebuild_file(src, file, facts, options);
    if result.is_err() {
        let _ = std::fs::remove_file(dst_path);
    }
    result
}

fn rebuild_file(src: &RecordingFile, file: File, facts: &Facts, options: &RebuildOptions) -> io::Result<RebuildReport> {
    let sink = DeferredSyncSink(FileSink::new(file)?);
    let mut writer = FileWriter::create(sink)?;
    if let Some(codec) = options.codec {
        writer = writer.with_codec(codec);
    }
    let report = rebuild_into_writer(src, &mut writer, facts, options)?;
    check_cancelled(options.cancel.as_deref())?;
    writer.into_sink().0.sync()?;
    Ok(report)
}

pub type ShardReadySink = Arc<dyn Fn(PathBuf, Vec<String>) + Send + Sync>;

#[derive(Clone, Default)]
pub struct CacheBuildOptions {
    pub wanted_groups: BTreeSet<String>,
    pub priority_groups: BTreeSet<String>,
    pub codec: Option<Codec>,
    pub cancel: Option<Arc<AtomicBool>>,
    pub progress: Option<ProgressSink>,
    pub on_shard_ready: Option<ShardReadySink>,
    pub cache_root: Option<PathBuf>,
    pub already_cached: Option<BTreeSet<String>>,
    pub lacking: Option<crate::local_cache::Lacking>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CacheBuildReport {
    pub built_groups: usize,
    pub cached_groups: usize,
    pub shard_paths: Vec<PathBuf>,
    pub runs: usize,
    pub total_hours: usize,
    pub unsettled: Option<crate::local_cache::Lacking>,
}

fn bucket_group_names(task: &BucketTask) -> Vec<String> {
    let mut names = Vec::with_capacity(usize::from(task.engaged) + task.forms.len());
    if task.engaged {
        names.push(engagement_fold::form::NAME.to_owned());
    }
    for spec in &task.forms {
        names.push(spec.name.clone());
    }
    names
}

fn stale_for_groups(groups: BTreeSet<String>) -> StaleForms {
    let expected = crate::cache::expected_groups();
    let total_groups = expected.len();
    let mut any_branch_carried = false;
    let mut valid = BTreeSet::new();
    for group in expected {
        if groups.contains(&group.name) {
            any_branch_carried |= group.branch_carried;
            valid.insert(group.name.clone());
        }
    }
    StaleForms {
        groups: valid,
        orphans: BTreeSet::new(),
        fresh_forms: BTreeSet::new(),
        any_branch_carried,
        total_groups,
    }
}

pub fn build_groups_to_cache(
    src: &RecordingFile,
    facts: &Facts,
    options: &CacheBuildOptions,
) -> io::Result<CacheBuildReport> {
    if !src.root().open.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "cannot build cached forms while runs are still open"));
    }
    check_cancelled(options.cancel.as_deref())?;
    let total_hours: usize = src.runs().iter().map(|run| (run.through - run.first + 1).max(0) as usize).sum();
    if src.runs().is_empty() || options.wanted_groups.is_empty() {
        return Ok(CacheBuildReport { runs: src.runs().len(), total_hours, ..CacheBuildReport::default() });
    }

    let root = options.cache_root.clone().unwrap_or_else(crate::local_cache::cache_root);
    let already = match &options.already_cached {
        Some(already) => already.clone(),
        None => crate::local_cache::cached_groups_on_disk_in(&root, src, options.lacking.as_slice()),
    };
    let remaining: BTreeSet<String> = options.wanted_groups.difference(&already).cloned().collect();
    let cached_groups = options.wanted_groups.len().saturating_sub(remaining.len());
    if remaining.is_empty() {
        return Ok(CacheBuildReport {
            built_groups: 0,
            cached_groups,
            shard_paths: Vec::new(),
            runs: src.runs().len(),
            total_hours,
            unsettled: None,
        });
    }

    let cache_dir = crate::local_cache::recording_dir_in(&root, src, options.lacking.as_ref());
    let _active_guard = crate::local_cache::mark_and_lock_dir(&cache_dir)?;
    crate::local_cache::touch_used(&cache_dir);

    let stale = stale_for_groups(remaining.clone());
    let any_branch_carried = stale.any_branch_carried;
    let mut buckets = plan_buckets(&stale);
    if !options.priority_groups.is_empty() {
        let (mut heavy, mut prio, mut rest): (Vec<BucketTask>, Vec<BucketTask>, Vec<BucketTask>) = (Vec::new(), Vec::new(), Vec::new());
        for task in buckets {
            let has_priority = (task.engaged && options.priority_groups.contains(engagement_fold::form::NAME))
                || task.forms.iter().any(|spec| options.priority_groups.contains(&spec.name));
            if has_priority {
                prio.push(task);
            } else if task.cpu >= 18 {
                heavy.push(task);
            } else {
                rest.push(task);
            }
        }
        let mut merged = Vec::with_capacity(heavy.len() + prio.len() + rest.len());
        let (mut hi, mut pi) = (heavy.into_iter(), prio.into_iter());
        loop {
            let mut pushed = false;
            if let Some(t) = pi.next() {
                merged.push(t);
                pushed = true;
            }
            if let Some(t) = hi.next() {
                merged.push(t);
                pushed = true;
            }
            if !pushed {
                break;
            }
        }
        merged.extend(rest);
        buckets = merged;
    }
    for (id, task) in buckets.iter_mut().enumerate() {
        task.id = id;
    }

    let built_groups: usize = buckets.iter().map(|b| usize::from(b.engaged) + b.forms.len()).sum();
    let stale_names: Vec<String> = remaining.iter().cloned().collect();
    let tracker_opts = RebuildOptions {
        cancel: options.cancel.clone(),
        progress: options.progress.clone(),
        ..RebuildOptions::default()
    };
    let tracker = ProgressTracker::new(stale_names, total_hours, buckets.len(), &tracker_opts);
    tracker.emit(0, 0);

    let ordered_runs = order_runs(src)?;
    if ordered_runs.is_empty() || buckets.is_empty() {
        return Ok(CacheBuildReport {
            built_groups: 0,
            cached_groups,
            shard_paths: Vec::new(),
            runs: ordered_runs.len(),
            total_hours,
            unsettled: None,
        });
    }

    let codec = options.codec;
    let facts = Facts { names: Arc::new(Names::default()), identities: Arc::new(Identities::default()), ..facts.clone() };
    let shared = if buckets.iter().flat_map(|task| &task.forms).any(reads_lexical) {
        Some(Arc::new(shared_token_texts(src, &ordered_runs)?))
    } else {
        None
    };
    let handoff_template = if any_branch_carried {
        plan_handoffs(src, &ordered_runs, &buckets)
    } else {
        HandoffPlan { capture_hours: HashMap::new(), child_plans: HashMap::new(), remaining_children: HashMap::new() }
    };
    let source_lexicons: Vec<Lexicon> = ordered_runs
        .iter()
        .map(|dir| src.lexicon(dir).map_err(io::Error::from))
        .collect::<io::Result<Vec<_>>>()?;

    let threads = rebuild_threads();
    let n_threads = threads.min(buckets.len()).max(1);
    let queue = BudgetQueue::for_process(buckets);
    let key_cache: Mutex<HashMap<(RunId, RecordedTable), Arc<recording_format::KeyMap>>> = Mutex::default();
    let cfg = RunRebuildConfig {
        facts: &facts,
        codec,
        tracker: &tracker,
        shared: shared.as_ref(),
        queue: &queue,
        key_cache: &key_cache,
        skip_carry_rows: true,
    };
    let cancel = tracker.cancel_flag();
    let ready_paths: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    let on_shard_ready = options.on_shard_ready.as_ref();

    let unsettled: std::sync::OnceLock<crate::local_cache::ActiveCacheGuard> = std::sync::OnceLock::new();
    let once: std::sync::OnceLock<crate::local_cache::Lacking> = std::sync::OnceLock::new();
    let unsettled_path = |names: &[String]| -> io::Result<PathBuf> {
        let dir = crate::local_cache::recording_dir_in(&root, src, Some(once.get_or_init(|| crate::local_cache::once(src))));
        if unsettled.get().is_none() {
            let _ = unsettled.set(crate::local_cache::mark_and_lock_dir(&dir)?);
        }
        Ok(dir.join(crate::local_cache::bucket_file_name(names)))
    };

    let run_one = |task: &BucketTask| -> io::Result<()> {
        let failed_before = recording_facts::failed_reads();
        let names = bucket_group_names(task);
        let final_path = cache_dir.join(crate::local_cache::bucket_file_name(&names));
        if final_path.exists() {
            if crate::local_cache::open_valid_overlay_for_groups(src, &final_path, &names).is_some() {
                ready_paths.lock().unwrap_or_else(PoisonError::into_inner).push(final_path.clone());
                if let Some(cb) = on_shard_ready {
                    cb(final_path, names);
                }
                return Ok(());
            }
            let _ = std::fs::remove_file(&final_path);
        }
        let tmp_path = crate::local_cache::temp_path_for(&final_path);
        let write_result = (|| -> io::Result<()> {
            let file = std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(&tmp_path)?;
            let mut writer = FileWriter::create(FileSink::new(file)?)?;
            if let Some(c) = codec {
                writer = writer.with_codec(c);
            }
            writer.named(crate::local_cache::PRIMARY_SECTION, &src.identity().root)?;
            let run_lexicons: Vec<(Lexicon, Arc<Mutex<LexiconWriter>>)> = source_lexicons
                .iter()
                .map(|src_lex| (src_lex.clone(), Arc::new(Mutex::new(LexiconWriter::new()))))
                .collect();
            let run_shards: Vec<Mutex<Vec<Option<FormShard>>>> = ordered_runs.iter().map(|_| Mutex::new(vec![None])).collect();
            writer.with_shared_sink(|shared_sink| {
                run_bucket_all_runs(src, &ordered_runs, &run_lexicons, task, 0, &handoff_template, &cfg, shared_sink, &run_shards)
            })?;
            check_cancelled(cancel)?;
            for ((dir, shards_lock), (_, shared_lex)) in ordered_runs.iter().zip(run_shards).zip(run_lexicons) {
                check_cancelled(cancel)?;
                let shards: Vec<FormShard> = shards_lock.into_inner().unwrap_or_else(PoisonError::into_inner).into_iter().flatten().collect();
                let extra_lexicon = shared_lex.lock().unwrap_or_else(PoisonError::into_inner).take_block();
                writer.append_form_shard_run(dir, shards, extra_lexicon)?;
            }
            check_cancelled(cancel)?;
            writer.finish_rebuilt()?;
            let _ = writer.into_sink().into_inner()?;
            Ok(())
        })();
        if let Err(err) = write_result {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(err);
        }
        let settled = facts.definitions.lacking() == options.lacking
            && !facts.definitions.read_failed()
            && (options.lacking.is_some() || recording_facts::failed_reads() == failed_before);
        let final_path = if settled { final_path } else { unsettled_path(&names)? };
        crate::local_cache::publish_shard(&tmp_path, &final_path, src, &names)?;
        ready_paths.lock().unwrap_or_else(PoisonError::into_inner).push(final_path.clone());
        if let Some(cb) = on_shard_ready {
            cb(final_path, names);
        }
        Ok(())
    };

    if n_threads == 1 {
        drain(&queue, cancel, run_one);
    } else {
        std::thread::scope(|scope| {
            for idx in 0..n_threads {
                let queue = &queue;
                let run_one = &run_one;
                let spawned = std::thread::Builder::new()
                    .name(format!("bp-cache-{idx}"))
                    .spawn_scoped(scope, move || drain(queue, cancel, run_one));
                if spawned.is_err() {
                    drain(queue, cancel, run_one);
                }
            }
        });
    }
    recording_format::codec::release_thread_scratch();
    queue.take_error()?;
    check_cancelled(cancel)?;
    tracker.emit(built_groups, total_hours);

    let shown = [None, options.lacking.as_ref(), once.get()];
    let keep = shown.map(|lacking| crate::local_cache::recording_fingerprint(src, lacking));
    crate::local_cache::evict_lru(&root, &keep, crate::local_cache::max_cache_bytes());

    let shard_paths = ready_paths.into_inner().unwrap_or_else(PoisonError::into_inner);
    Ok(CacheBuildReport {
        built_groups,
        cached_groups,
        shard_paths,
        runs: ordered_runs.len(),
        total_hours,
        unsettled: once.get().copied(),
    })
}

pub fn rebuild_to_memory(src: &RecordingFile, facts: &Facts, options: &RebuildOptions) -> io::Result<(Vec<u8>, RebuildReport)> {
    let mut writer = FileWriter::create(Vec::new())?;
    if let Some(codec) = options.codec {
        writer = writer.with_codec(codec);
    }
    let report = rebuild_into_writer(src, &mut writer, facts, options)?;
    Ok((writer.into_sink(), report))
}

fn rebuild_into_writer<S: Sink + Send>(
    src: &RecordingFile,
    writer: &mut FileWriter<S>,
    facts: &Facts,
    options: &RebuildOptions,
) -> io::Result<RebuildReport> {
    if !src.root().open.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "cannot rebuild derived forms while runs are still open"));
    }
    check_cancelled(options.cancel.as_deref())?;
    let stale = stale_forms_with(src, &options.force_stale);
    let total_hours: usize = src.runs().iter().map(|run| (run.through - run.first + 1).max(0) as usize).sum();
    let report = RebuildReport {
        rebuilt_groups: stale.groups.len(),
        fresh_groups: stale.total_groups.saturating_sub(stale.groups.len()),
        dropped_orphans: stale.orphans.len(),
        runs: src.runs().len(),
        total_hours,
    };
    let threads = rebuild_threads();
    let buckets = plan_buckets(&stale);
    let tracker = ProgressTracker::new(stale.groups.iter().cloned().collect(), total_hours, buckets.len(), options);
    tracker.emit(0, 0);

    recording_writer::copy_all_but_runs(src, writer, options.resume_caller.as_deref())?;
    check_cancelled(tracker.cancel_flag())?;

    let ordered_runs = order_runs(src)?;
    if ordered_runs.is_empty() {
        writer.commit()?;
        return Ok(report);
    }
    if buckets.is_empty() {
        for dir in ordered_runs {
            check_cancelled(tracker.cancel_flag())?;
            let run_hours = (dir.through - dir.start.first + 1).max(0) as usize;
            tracker.advance_work(run_hours);
            writer.append_rebuilt_run(src, &dir, |decl| stale.keep_form(decl), Vec::new(), None)?;
        }
        check_cancelled(tracker.cancel_flag())?;
        writer.finish_rebuilt()?;
        tracker.emit(stale.groups.len(), total_hours);
        return Ok(report);
    }

    let codec = options.codec;
    let facts = Facts { names: Arc::new(Names::default()), identities: Arc::new(Identities::default()), ..facts.clone() };
    let shared = if buckets.iter().flat_map(|task| &task.forms).any(reads_lexical) {
        Some(Arc::new(shared_token_texts(src, &ordered_runs)?))
    } else {
        None
    };
    let handoff_template = if stale.any_branch_carried {
        plan_handoffs(src, &ordered_runs, &buckets)
    } else {
        HandoffPlan { capture_hours: HashMap::new(), child_plans: HashMap::new(), remaining_children: HashMap::new() }
    };
    let bucket_count = buckets.len();
    let run_lexicons: Vec<(Lexicon, Arc<Mutex<LexiconWriter>>)> = ordered_runs
        .iter()
        .map(|dir| -> io::Result<_> {
            let source_lexicon = src.lexicon(dir).map_err(io::Error::from)?;
            let shared = Arc::new(Mutex::new(LexiconWriter::resumed(&source_lexicon)));
            Ok((source_lexicon, shared))
        })
        .collect::<io::Result<Vec<_>>>()?;
    let run_shards: Vec<Mutex<Vec<Option<FormShard>>>> = ordered_runs.iter().map(|_| Mutex::new((0..bucket_count).map(|_| None).collect())).collect();
    let queue = BudgetQueue::for_process(buckets);
    let key_cache: Mutex<HashMap<(RunId, RecordedTable), Arc<recording_format::KeyMap>>> = Mutex::default();
    let cfg = RunRebuildConfig {
        facts: &facts,
        codec,
        tracker: &tracker,
        shared: shared.as_ref(),
        queue: &queue,
        key_cache: &key_cache,
        skip_carry_rows: true,
    };
    let cancel = tracker.cancel_flag();
    let n_threads = threads.min(bucket_count).max(1);

    writer.with_shared_sink(|shared_sink| -> io::Result<()> {
        let run = |task: &BucketTask| run_bucket_all_runs(src, &ordered_runs, &run_lexicons, task, task.id, &handoff_template, &cfg, shared_sink, &run_shards);
        if n_threads == 1 {
            drain(&queue, cancel, run);
        } else {
            std::thread::scope(|scope| {
                for idx in 0..n_threads {
                    let queue = &queue;
                    let run = &run;
                    let spawned = std::thread::Builder::new().name(format!("bp-rebuild-{idx}")).spawn_scoped(scope, move || drain(queue, cancel, run));
                    if spawned.is_err() {
                        drain(queue, cancel, run);
                    }
                }
            });
        }
        queue.take_error()?;
        check_cancelled(cancel)?;
        Ok(())
    })?;
    recording_format::codec::release_thread_scratch();

    for ((dir, shards_lock), (_, shared_lex)) in ordered_runs.into_iter().zip(run_shards).zip(run_lexicons) {
        check_cancelled(cancel)?;
        let shards: Vec<FormShard> = shards_lock.into_inner().unwrap_or_else(PoisonError::into_inner).into_iter().flatten().collect();
        let extra_lexicon = shared_lex.lock().unwrap_or_else(PoisonError::into_inner).take_block();
        writer.append_rebuilt_run(src, &dir, |decl| stale.keep_form(decl), shards, extra_lexicon)?;
    }
    check_cancelled(cancel)?;
    writer.finish_rebuilt()?;
    tracker.emit(stale.groups.len(), total_hours);

    Ok(report)
}

fn order_runs(src: &RecordingFile) -> io::Result<Vec<RunDir>> {
    let mut dirs: Vec<RunDir> = Vec::with_capacity(src.runs().len());
    for listed in src.runs() {
        dirs.push(src.run_dir(listed.run).map_err(io::Error::from)?);
    }
    let mut placed: Vec<RunDir> = Vec::with_capacity(dirs.len());
    let mut done: BTreeSet<RunId> = BTreeSet::new();
    let mut remaining = dirs;
    while !remaining.is_empty() {
        let before = remaining.len();
        let mut next = Vec::new();
        for dir in remaining {
            let ready = dir.start.join.is_none_or(|join| done.contains(&join.parent));
            if ready {
                done.insert(dir.run);
                placed.push(dir);
            } else {
                next.push(dir);
            }
        }
        if next.len() == before {
            placed.extend(next);
            break;
        }
        remaining = next;
    }
    Ok(placed)
}

struct NoopEpochSink;

impl EpochSink for NoopEpochSink {
    fn begin(&mut self, _: ColumnKind, _: Hour, _: Hour, _: usize, _: usize) -> Result<(), Refused> {
        Ok(())
    }

    fn snapshot(&mut self, _: u32, _: FCell<'_>) -> Result<(), Refused> {
        Ok(())
    }

    fn snapshot_absent(&mut self, _: u32, _: usize) -> Result<(), Refused> {
        Ok(())
    }

    fn snapshot_numbers(&mut self, _: &[u8], _: &[i64]) -> Result<(), Refused> {
        Ok(())
    }

    fn part(&mut self, _: Hour, _: Hour, _: usize) -> Result<(), Refused> {
        Ok(())
    }

    fn change(&mut self, _: Hour, _: u32, _: FCell<'_>) -> Result<(), Refused> {
        Ok(())
    }

    fn numbers(&mut self, _: Hour, _: &[u32], _: &[u8], _: &[i64]) -> Result<(), Refused> {
        Ok(())
    }

    fn number_run(&mut self, _: &[(Hour, usize)], _: &[u32], _: &[u8], _: &[i64]) -> Result<(), Refused> {
        Ok(())
    }

    fn end(&mut self, _: Hour) -> Result<(), Refused> {
        Ok(())
    }
}

struct HourEpochSink<'a, F> {
    target: Hour,
    keep_ord: Option<&'a [bool]>,
    f: &'a mut F,
    io_err: Option<io::Error>,
}

impl<F: FnMut(u32, FCell<'_>) -> io::Result<()>> EpochSink for HourEpochSink<'_, F> {
    fn begin(&mut self, _: ColumnKind, _: Hour, _: Hour, _: usize, _: usize) -> Result<(), Refused> {
        Ok(())
    }

    fn snapshot(&mut self, _: u32, _: FCell<'_>) -> Result<(), Refused> {
        Ok(())
    }

    fn part(&mut self, _: Hour, _: Hour, _: usize) -> Result<(), Refused> {
        Ok(())
    }

    fn change(&mut self, hour: Hour, ordinal: u32, cell: FCell<'_>) -> Result<(), Refused> {
        if hour == self.target
            && self.io_err.is_none()
            && self.keep_ord.is_none_or(|keep| keep.get(ordinal as usize).copied().unwrap_or(false))
            && let Err(err) = (self.f)(ordinal, cell)
        {
            self.io_err = Some(err);
        }
        Ok(())
    }

    fn numbers(&mut self, hour: Hour, ordinals: &[u32], states: &[u8], values: &[i64]) -> Result<(), Refused> {
        if hour != self.target || self.io_err.is_some() {
            return Ok(());
        }
        if let Some(keep) = self.keep_ord {
            for ((&ord, &state), &value) in ordinals.iter().zip(states).zip(values) {
                if !keep.get(ord as usize).copied().unwrap_or(false) {
                    continue;
                }
                if let Err(err) = (self.f)(ord, number_cell(state, value)) {
                    self.io_err = Some(err);
                    break;
                }
            }
        } else {
            for ((&ord, &state), &value) in ordinals.iter().zip(states).zip(values) {
                if let Err(err) = (self.f)(ord, number_cell(state, value)) {
                    self.io_err = Some(err);
                    break;
                }
            }
        }
        Ok(())
    }

    fn end(&mut self, _: Hour) -> Result<(), Refused> {
        Ok(())
    }
}

struct ColStream {
    entries: Vec<EpochEntry>,
    next_entry: usize,
    cursor: Option<EpochCursor<Vec<u8>>>,
    cursor_last: Hour,
    prev_last: Option<Hour>,
    pending_snap: bool,
}

impl ColStream {
    fn open(file: &RecordingFile, tdir: &TableDir, col_idx: usize) -> io::Result<Self> {
        let col = &tdir.columns[col_idx];
        let mut entries = Vec::new();
        for yr in col.years.iter().flatten() {
            entries.extend(file.year_page(yr).map_err(io::Error::from)?.epochs);
        }
        entries.extend(col.recent.iter().cloned());
        entries.sort_by_key(|e| e.first);
        entries.dedup_by_key(|e| e.first);
        Ok(Self { entries, next_entry: 0, cursor: None, cursor_last: 0, prev_last: None, pending_snap: false })
    }

    fn due(&self) -> Hour {
        if let Some(cursor) = &self.cursor {
            return cursor.next_change().unwrap_or(self.cursor_last).min(self.cursor_last);
        }
        self.entries.get(self.next_entry).map_or(Hour::MAX, |entry| entry.first)
    }

    fn prepare(&mut self, file: &RecordingFile, hour: Hour) -> io::Result<()> {
        if self.cursor.is_some() && hour > self.cursor_last {
            self.prev_last = Some(self.cursor_last);
            self.cursor = None;
            self.pending_snap = false;
        }
        if self.cursor.is_none() {
            while self.next_entry < self.entries.len() && self.entries[self.next_entry].last < hour {
                self.next_entry += 1;
            }
            if self.next_entry < self.entries.len() && self.entries[self.next_entry].first <= hour {
                let entry = &self.entries[self.next_entry];
                let mut noop = NoopEpochSink;
                let mut cur = EpochCursor::default();
                file.reopen_streaming(entry, &mut cur, &mut noop)?;
                self.pending_snap = self.prev_last.is_some_and(|prev| prev < entry.first && entry.first == hour);
                if hour > entry.first {
                    file.advance_streaming(entry, &mut cur, hour - 1, &mut noop)?;
                }
                self.cursor_last = entry.last;
                self.cursor = Some(cur);
                self.next_entry += 1;
            }
        }
        Ok(())
    }

    fn finish_first(&mut self, hour: Hour) {
        if self.cursor.as_ref().is_some_and(|cur| self.cursor_last == hour || cur.done()) {
            self.cursor = None;
            self.prev_last = Some(self.cursor_last);
        }
    }

    fn drain_hour(&mut self, file: &RecordingFile, hour: Hour, keep_ord: Option<&[bool]>, mut f: impl FnMut(u32, FCell<'_>) -> io::Result<()>) -> io::Result<()> {
        if self.due() > hour {
            return Ok(());
        }
        self.prepare(file, hour)?;
        let drop_after = if let Some(cur) = self.cursor.as_mut() {
            if self.pending_snap {
                self.pending_snap = false;
                for ord in 0..cur.keys() as u32 {
                    if keep_ord.is_some_and(|keep| !keep.get(ord as usize).copied().unwrap_or(false)) {
                        continue;
                    }
                    f(ord, cur.current_cell(ord))?;
                }
            }
            let mut sink = HourEpochSink { target: hour, keep_ord, f: &mut f, io_err: None };
            file.advance_streaming(&self.entries[self.next_entry - 1], cur, hour, &mut sink)?;
            if let Some(err) = sink.io_err {
                return Err(err);
            }
            self.cursor_last == hour || cur.done()
        } else {
            false
        };
        if drop_after {
            self.cursor = None;
            self.prev_last = Some(self.cursor_last);
        }
        Ok(())
    }
}

struct LogStream {
    blocks: Vec<LogBlockEntry>,
    next_block: usize,
    cur: Option<LogRows>,
    pos: usize,
}

impl LogStream {
    fn new(tdir: &TableDir) -> Self {
        Self { blocks: tdir.log_blocks.clone(), next_block: 0, cur: None, pos: 0 }
    }

    fn needs_load(&self, hour: Hour) -> bool {
        if self.cur.is_some() {
            return false;
        }
        let mut idx = self.next_block;
        while idx < self.blocks.len() && self.blocks[idx].last < hour {
            idx += 1;
        }
        idx < self.blocks.len() && self.blocks[idx].first <= hour
    }

    fn prepare(&mut self, file: &RecordingFile, hour: Hour) -> io::Result<()> {
        if self.cur.is_some() {
            return Ok(());
        }
        while self.next_block < self.blocks.len() && self.blocks[self.next_block].last < hour {
            self.next_block += 1;
        }
        if self.next_block < self.blocks.len() && self.blocks[self.next_block].first <= hour {
            let rows = file.log_rows(&self.blocks[self.next_block]).map_err(io::Error::from)?;
            self.pos = rows.born.partition_point(|&b| b < hour);
            self.cur = Some(rows);
            self.next_block += 1;
        }
        Ok(())
    }
}

struct StateStream {
    table: RecordedTable,
    tdir_idx: usize,
    key_map: Arc<recording_format::KeyMap>,
    keep_ord: Option<Vec<bool>>,
    needed_cols: Vec<usize>,
    missing_cols: Vec<usize>,
    alive: ColStream,
    slot_col: Option<ColStream>,
    read_col: Option<ColStream>,
    val_cols: Vec<(usize, ColStream)>,
    ord_to_slot: Vec<u32>,
    read_flags: Vec<bool>,
    standing_pos: usize,
    last_standing: Option<Standing>,
    current_status: Status,
    next_hour: Hour,
    born_scratch: Vec<u32>,
    slot_scratch: Vec<(u32, u32)>,
}

struct LogTableStream {
    table: RecordedTable,
    tdir_idx: usize,
    cols: Vec<usize>,
    kinds: Vec<Stored>,
    log: LogStream,
    standing_pos: usize,
    last_standing: Option<Standing>,
    current_status: Status,
    log_forgotten: u64,
    log_appended: u64,
}

enum TableStream {
    State(Box<StateStream>),
    Log(Box<LogTableStream>),
    Missing(RecordedTable),
}

fn standing_to_status(store: &mut Store, lexicon: &Lexicon, st: Standing) -> io::Result<Status> {
    Ok(match st {
        Standing::Complete => Status::Complete,
        Standing::Truncated { missing } => Status::Truncated { missing },
        Standing::NotRecorded(_) | Standing::Withheld(_) => Status::NotRecorded,
        Standing::Unavailable(id) => Status::Unavailable { reason: store.intern(lexicon.get(id).unwrap_or_default().as_bytes())? },
    })
}

fn fcell_to_store<'a>(store: &mut Store, kind: Stored, cell: FCell<'a>) -> io::Result<Option<SValue<'a>>> {
    let is_opt = matches!(kind, Stored::OptionalI32 | Stored::OptionalU32 | Stored::OptionalI64 | Stored::OptionalU64);
    Ok(match cell {
        FCell::Absent => None,
        FCell::Unrecorded => Some(SValue::Unrecorded),
        FCell::Missing(_) => Some(if is_opt { SValue::Missing } else { SValue::Unrecorded }),
        FCell::Value(FValue::Number(num)) => {
            if matches!(kind, Stored::OptionalI32 | Stored::OptionalU32) && num == OPTIONAL_NONE {
                Some(SValue::Missing)
            } else if kind == Stored::OptionalI32 {
                Some(SValue::Number(num as i32 as i64 as u64))
            } else if kind == Stored::OptionalU32 {
                Some(SValue::Number(u64::from(num as u32)))
            } else if matches!(kind, Stored::Bytes | Stored::U32List | Stored::U64List | Stored::Opaque) {
                Some(SValue::Unrecorded)
            } else {
                Some(SValue::Number(num as u64))
            }
        }
        FCell::Value(FValue::Bytes(bytes)) => match kind {
            Stored::Bytes => Some(SValue::Text(store.intern(bytes)?)),
            Stored::U32List | Stored::U64List | Stored::Opaque => Some(SValue::List(bytes)),
            Stored::OptionalI64 | Stored::OptionalU64 => match bytes.len() {
                0 => Some(SValue::Missing),
                8 => Some(SValue::Number(u64::from_le_bytes(bytes.try_into().expect("eight bytes")))),
                _ => Some(SValue::Unrecorded),
            },
            _ => Some(SValue::Unrecorded),
        },
    })
}

fn apply_standing(
    store: &mut Store,
    lex: &Lexicon,
    tdir: &TableDir,
    tidx: usize,
    is_first: bool,
    hour: Hour,
    standing_pos: &mut usize,
    last_standing: &mut Option<Standing>,
    current_status: &mut Status,
) -> io::Result<()> {
    let runs = tdir.standings.runs();
    if is_first {
        let st = tdir.standings.at(hour).unwrap_or(Standing::NotRecorded(recording_format::StringId(0)));
        let status = standing_to_status(store, lex, st)?;
        store.status(tidx, status, true, None, false)?;
        *last_standing = Some(st);
        *current_status = status;
        *standing_pos = runs.partition_point(|&(h, _)| h <= hour);
        return Ok(());
    }
    while *standing_pos < runs.len() && runs[*standing_pos].0 < hour {
        *standing_pos += 1;
    }
    while *standing_pos < runs.len() && runs[*standing_pos].0 == hour {
        let st = runs[*standing_pos].1;
        *standing_pos += 1;
        if *last_standing != Some(st) {
            let status = standing_to_status(store, lex, st)?;
            store.status(tidx, status, true, None, false)?;
            *last_standing = Some(st);
            *current_status = status;
        }
    }
    Ok(())
}

fn apply_partial_read(store: &mut Store, tidx: usize, status: Status, slots: &[u32], flags: &[bool], first: bool) -> io::Result<()> {
    if store.read_this_hour(tidx).is_none() {
        store.status(tidx, status, true, None, false)?;
    }
    let mut read: Vec<u32> = slots.iter().zip(flags).filter_map(|(&slot, &flag)| (flag && slot != UNPLACED).then_some(slot)).collect();
    read.sort_unstable();
    let mut table = store.table(tidx)?;
    table.read_rows(&read)?;
    if !first {
        table.read_done();
    }
    Ok(())
}

fn birth_state_row(store: &mut Store, tidx: usize, ord_to_slot: &mut [u32], missing_cols: &[usize], ord: u32, key: u128, target: Option<u32>) -> io::Result<u32> {
    let placed = match target {
        Some(s) => {
            store.table(tidx)?.insert_given_at(s, key)?;
            s
        }
        None => store.table(tidx)?.insert(key)?,
    };
    ord_to_slot[ord as usize] = placed;
    for &c in missing_cols {
        store.table(tidx)?.put_value(placed, c, SValue::Unrecorded)?;
    }
    Ok(placed)
}

impl StateStream {
    fn schedule(&mut self, table: &TableDir) {
        let next_standing = table.standings.runs().get(self.standing_pos).map_or(Hour::MAX, |&(hour, _)| hour);
        self.next_hour = self
            .slot_col
            .iter()
            .chain(&self.read_col)
            .chain(self.val_cols.iter().map(|(_, column)| column))
            .fold(self.alive.due().min(next_standing), |next, column| next.min(column.due()));
    }
}

impl TableStream {
    fn next_hour(&self, dir: &RunDir) -> Hour {
        match self {
            TableStream::Missing(_) => Hour::MAX,
            TableStream::State(st) => st.next_hour,
            TableStream::Log(lt) => {
                if lt.log_appended > lt.log_forgotten && matches!(lt.current_status, Status::Complete | Status::Truncated { .. }) {
                    return Hour::MIN;
                }
                let tdir = &dir.tables[lt.tdir_idx];
                let next_standing = tdir.standings.runs().get(lt.standing_pos).map_or(Hour::MAX, |&(hour, _)| hour);
                let next_row = if let Some(rows) = &lt.log.cur {
                    rows.born.get(lt.log.pos).copied().unwrap_or(Hour::MAX)
                } else {
                    lt.log.blocks.get(lt.log.next_block).map_or(Hour::MAX, |blk| blk.first)
                };
                next_standing.min(next_row)
            }
        }
    }

    fn apply_hour(&mut self, file: &RecordingFile, dir: &RunDir, lex: &Lexicon, store: &mut Store, is_first: bool, hour: Hour) -> io::Result<()> {
        match self {
            TableStream::Missing(table) => {
                if is_first {
                    store.status(table.index(), Status::NotRecorded, true, None, false)?;
                }
                Ok(())
            }
            TableStream::State(st) => {
                if hour < st.next_hour {
                    return Ok(());
                }
                let tidx = st.table.index();
                let tdir = &dir.tables[st.tdir_idx];
                apply_standing(store, lex, tdir, tidx, is_first, hour, &mut st.standing_pos, &mut st.last_standing, &mut st.current_status)?;
                if is_first {
                    st.alive.prepare(file, hour)?;
                    for column in st.slot_col.iter_mut().chain(&mut st.read_col) {
                        column.prepare(file, hour)?;
                    }
                    st.born_scratch.clear();
                    if let Some(ep) = &st.alive.cursor {
                        let slot_ep = st.slot_col.as_ref().and_then(|sc| sc.cursor.as_ref());
                        let read_ep = st.read_col.as_ref().and_then(|rc| rc.cursor.as_ref());
                        let keep_ord = st.keep_ord.as_deref();
                        for ord in 0..ep.keys() as u32 {
                            if keep_ord.is_some_and(|keep| !keep.get(ord as usize).copied().unwrap_or(false)) {
                                continue;
                            }
                            if matches!(ep.current_cell(ord), FCell::Value(FValue::Number(_))) {
                                let target = slot_ep.and_then(|sep| match sep.current_cell(ord) {
                                    FCell::Value(FValue::Number(v)) => u32::try_from(v).ok(),
                                    _ => None,
                                });
                                birth_state_row(store, tidx, &mut st.ord_to_slot, &st.missing_cols, ord, st.key_map.keys()[ord as usize], target)?;
                                if let Some(rep) = read_ep
                                    && matches!(rep.current_cell(ord), FCell::Value(FValue::Number(1)))
                                {
                                    st.read_flags[ord as usize] = true;
                                }
                                st.born_scratch.push(ord);
                            }
                        }
                    }
                    for (col, cs) in &mut st.val_cols {
                        cs.prepare(file, hour)?;
                        if let Some(ep) = &cs.cursor {
                            let kind = store.kinds(tidx)[*col];
                            for &ord in &st.born_scratch {
                                let slot = st.ord_to_slot[ord as usize];
                                if slot != UNPLACED
                                    && let Some(val) = fcell_to_store(store, kind, ep.current_cell(ord))?
                                {
                                    store.table(tidx)?.put_value(slot, *col, val)?;
                                }
                            }
                        }
                        cs.finish_first(hour);
                    }
                    st.born_scratch = Vec::new();
                    st.alive.finish_first(hour);
                    if let Some(sc) = st.slot_col.as_mut() {
                        sc.finish_first(hour);
                    }
                    if let Some(rc) = st.read_col.as_mut() {
                        rc.finish_first(hour);
                    }
                    if st.read_col.is_some() && matches!(st.current_status, Status::Truncated { .. }) {
                        apply_partial_read(store, tidx, st.current_status, &st.ord_to_slot, &st.read_flags, true)?;
                    }
                    st.schedule(tdir);
                    return Ok(());
                }

                st.born_scratch.clear();
                let has_read = st.read_col.is_some();
                let keep_ord = st.keep_ord.as_deref();
                let ord_to_slot = &mut st.ord_to_slot;
                let read_flags = &mut st.read_flags;
                let born = &mut st.born_scratch;
                st.alive.drain_hour(file, hour, keep_ord, |ord, cell| {
                    let is_alive = matches!(cell, FCell::Value(FValue::Number(_)));
                    let prev = ord_to_slot[ord as usize];
                    if prev != UNPLACED && !is_alive {
                        store.table(tidx)?.delete(prev)?;
                        ord_to_slot[ord as usize] = UNPLACED;
                        if has_read {
                            read_flags[ord as usize] = false;
                        }
                    } else if prev == UNPLACED && is_alive {
                        born.push(ord);
                    }
                    Ok(())
                })?;

                st.slot_scratch.clear();
                if let Some(sc) = st.slot_col.as_mut() {
                    let slot_updates = &mut st.slot_scratch;
                    sc.drain_hour(file, hour, keep_ord, |ord, cell| {
                        if let FCell::Value(FValue::Number(v)) = cell
                            && let Ok(slot) = u32::try_from(v)
                        {
                            slot_updates.push((ord, slot));
                        }
                        Ok(())
                    })?;
                }

                if !st.born_scratch.is_empty() {
                    let slot_map: Option<HashMap<u32, u32>> = (st.slot_scratch.len() > 16).then(|| {
                        let mut map = HashMap::with_capacity(st.slot_scratch.len());
                        for &(o, s) in &st.slot_scratch {
                            map.insert(o, s);
                        }
                        map
                    });
                    for &ord in &st.born_scratch {
                        let target = match &slot_map {
                            Some(map) => map.get(&ord).copied(),
                            None => st.slot_scratch.iter().rev().find(|&&(o, _)| o == ord).map(|&(_, s)| s),
                        };
                        birth_state_row(store, tidx, &mut st.ord_to_slot, &st.missing_cols, ord, st.key_map.keys()[ord as usize], target)?;
                    }
                }

                if st.slot_col.is_some() && !st.slot_scratch.is_empty() {
                    for &(ord, new_slot) in &st.slot_scratch {
                        let cur_slot = st.ord_to_slot[ord as usize];
                        if cur_slot != UNPLACED && cur_slot != new_slot {
                            let saved: Vec<(usize, SavedVal)> = {
                                let view = store.view(tidx);
                                st.needed_cols.iter().map(|&c| (c, SavedVal::from_store(view.value(c, cur_slot)))).collect()
                            };
                            let key = st.key_map.keys()[ord as usize];
                            let mut table = store.table(tidx)?;
                            table.delete(cur_slot)?;
                            table.insert_given_at(new_slot, key)?;
                            for (c, val) in &saved {
                                table.put_value(new_slot, *c, val.as_store())?;
                            }
                            st.ord_to_slot[ord as usize] = new_slot;
                        }
                    }
                }

                let mut read_dirty = false;
                if let Some(rc) = st.read_col.as_mut() {
                    let read_flags = &mut st.read_flags;
                    rc.drain_hour(file, hour, keep_ord, |ord, cell| {
                        read_flags[ord as usize] = matches!(cell, FCell::Value(FValue::Number(1)));
                        read_dirty = true;
                        Ok(())
                    })?;
                }

                for (col, cs) in &mut st.val_cols {
                    let col = *col;
                    let kind = store.kinds(tidx)[col];
                    let ord_to_slot = &st.ord_to_slot;
                    cs.drain_hour(file, hour, keep_ord, |ord, cell| {
                        let slot = ord_to_slot[ord as usize];
                        if slot != UNPLACED
                            && let Some(val) = fcell_to_store(store, kind, cell)?
                        {
                            store.table(tidx)?.put_value(slot, col, val)?;
                        }
                        Ok(())
                    })?;
                }

                if has_read && matches!(st.current_status, Status::Truncated { .. }) && (read_dirty || store.log().tables[tidx].present) {
                    apply_partial_read(store, tidx, st.current_status, &st.ord_to_slot, &st.read_flags, false)?;
                }
                st.schedule(tdir);
                Ok(())
            }
            TableStream::Log(lt) => {
                let tidx = lt.table.index();
                let tdir = &dir.tables[lt.tdir_idx];
                apply_standing(store, lex, tdir, tidx, is_first, hour, &mut lt.standing_pos, &mut lt.last_standing, &mut lt.current_status)?;
                if matches!(lt.current_status, Status::Complete | Status::Truncated { .. }) && lt.log_appended > lt.log_forgotten {
                    let count = lt.log_appended - lt.log_forgotten;
                    store.table(tidx)?.forget_run(lt.log_forgotten, count)?;
                    lt.log_forgotten = lt.log_appended;
                }
                if lt.log.cur.is_none() && !lt.log.needs_load(hour) {
                    return Ok(());
                }
                let kinds = &lt.kinds;
                loop {
                    if lt.log.cur.is_none() {
                        lt.log.prepare(file, hour)?;
                        if lt.log.cur.is_none() {
                            break;
                        }
                    }
                    let exhausted = {
                        let rows = lt.log.cur.as_ref().expect("log block loaded");
                        let mut u32s: Vec<Option<Vec<u32>>> = Vec::new();
                        let mut u64s: Vec<Option<Vec<u64>>> = Vec::new();
                        let mut simple: Vec<Option<StoredCell<'_>>> = Vec::new();
                        while lt.log.pos < rows.rows() && rows.born[lt.log.pos] == hour {
                            if simple.is_empty() {
                                u32s.resize_with(kinds.len(), || None);
                                u64s.resize_with(kinds.len(), || None);
                                simple.resize(kinds.len(), None);
                            } else {
                                for slot in &mut u32s {
                                    *slot = None;
                                }
                                for slot in &mut u64s {
                                    *slot = None;
                                }
                                for slot in &mut simple {
                                    *slot = None;
                                }
                            }
                            let row_idx = lt.log.pos;
                            lt.log.pos += 1;
                            for &c in &lt.cols {
                                let kind = kinds[c];
                                let cell = if c < rows.fields.len() { rows.cell(row_idx, c) } else { FCell::Unrecorded };
                                match cell {
                                    FCell::Missing(_) => {
                                        simple[c] = match kind {
                                            Stored::OptionalI32 => Some(StoredCell::OptionalI32(None)),
                                            Stored::OptionalU32 => Some(StoredCell::OptionalU32(None)),
                                            Stored::OptionalI64 => Some(StoredCell::OptionalI64(None)),
                                            Stored::OptionalU64 => Some(StoredCell::OptionalU64(None)),
                                            _ => None,
                                        };
                                    }
                                    FCell::Value(FValue::Number(v)) => {
                                        simple[c] = match kind {
                                            Stored::U8 => Some(StoredCell::U8(v as u8)),
                                            Stored::I8 => Some(StoredCell::I8(v as i8)),
                                            Stored::U16 => Some(StoredCell::U16(v as u16)),
                                            Stored::I16 => Some(StoredCell::I16(v as i16)),
                                            Stored::U32 => Some(StoredCell::U32(v as u32)),
                                            Stored::I32 => Some(StoredCell::I32(v as i32)),
                                            Stored::U64 => Some(StoredCell::U64(v as u64)),
                                            Stored::I64 => Some(StoredCell::I64(v)),
                                            Stored::Bool => Some(StoredCell::Bool(v != 0)),
                                            Stored::OptionalI32 => Some(StoredCell::OptionalI32((v != OPTIONAL_NONE).then_some(v as i32))),
                                            Stored::OptionalU32 => Some(StoredCell::OptionalU32((v != OPTIONAL_NONE).then_some(v as u32))),
                                            Stored::OptionalI64 => Some(StoredCell::OptionalI64(Some(v))),
                                            Stored::OptionalU64 => Some(StoredCell::OptionalU64(Some(v as u64))),
                                            _ => None,
                                        };
                                    }
                                    FCell::Value(FValue::Bytes(b)) => match kind {
                                        Stored::Bytes => simple[c] = Some(StoredCell::Bytes(store.intern(b)?)),
                                        Stored::Opaque => simple[c] = Some(StoredCell::Opaque(b)),
                                        Stored::U32List => {
                                            u32s[c] = Some(b.chunks_exact(4).map(|w| u32::from_le_bytes(w.try_into().expect("four bytes"))).collect());
                                        }
                                        Stored::U64List => {
                                            u64s[c] = Some(b.chunks_exact(8).map(|w| u64::from_le_bytes(w.try_into().expect("eight bytes"))).collect());
                                        }
                                        Stored::OptionalI64 => {
                                            simple[c] = Some(StoredCell::OptionalI64(if b.len() == 8 { Some(i64::from_le_bytes(b.try_into().expect("eight bytes"))) } else { None }));
                                        }
                                        Stored::OptionalU64 => {
                                            simple[c] = Some(StoredCell::OptionalU64(if b.len() == 8 { Some(u64::from_le_bytes(b.try_into().expect("eight bytes"))) } else { None }));
                                        }
                                        _ => {}
                                    },
                                    FCell::Unrecorded | FCell::Absent => {}
                                }
                            }
                            let cells: Vec<Option<StoredCell<'_>>> = (0..kinds.len())
                                .map(|c| {
                                    if let Some(ref v) = u32s[c] {
                                        Some(StoredCell::U32List(v))
                                    } else if let Some(ref v) = u64s[c] {
                                        Some(StoredCell::U64List(v))
                                    } else {
                                        simple[c]
                                    }
                                })
                                .collect();
                            store.table(tidx)?.append(rows.keys[row_idx], &cells)?;
                            lt.log_appended += 1;
                        }
                        lt.log.pos >= rows.rows()
                    };
                    if exhausted {
                        lt.log.cur = None;
                    } else {
                        break;
                    }
                }
                Ok(())
            }
        }
    }
}

enum SavedVal {
    Number(u64),
    Text(u32),
    List(Vec<u8>),
    Missing,
    Unrecorded,
}

impl SavedVal {
    fn from_store(val: SValue<'_>) -> Self {
        match val {
            SValue::Number(n) => Self::Number(n),
            SValue::Text(id) => Self::Text(id),
            SValue::List(b) => Self::List(b.to_vec()),
            SValue::Missing => Self::Missing,
            SValue::Unrecorded => Self::Unrecorded,
        }
    }

    fn as_store(&self) -> SValue<'_> {
        match self {
            Self::Number(n) => SValue::Number(*n),
            Self::Text(id) => SValue::Text(*id),
            Self::List(b) => SValue::List(b),
            Self::Missing => SValue::Missing,
            Self::Unrecorded => SValue::Unrecorded,
        }
    }
}

enum WorkerKind {
    Datasets { datasets: Vec<Recorded>, driver: Box<Driver>, idle: Vec<bool>, skipped: Vec<bool>, inputs_quiet: Vec<bool> },
    Engaged(Box<EngagedForm>),
}

struct ShardWorker<'a> {
    kind: WorkerKind,
    run_id: RunId,
    branch: u64,
    writer: ShardWriter<'a>,
    capture_at: BTreeMap<Hour, CaptureNeed>,
    captured: HashMap<Hour, HashMap<String, DatasetCheckpoint>>,
    hour_stores: HashMap<Hour, CompressedBlob>,
    seeded_ok: HashMap<String, bool>,
    skip_carry_rows: bool,
}

impl<'a> ShardWorker<'a> {
    #[expect(clippy::too_many_arguments, reason = "capturing a checkpoint takes the worker kind, run id, captured map, hour stores, live store, hour, need, facts, and drop flag")]
    fn capture_hour(
        kind: &mut WorkerKind,
        run_id: RunId,
        captured: &mut HashMap<Hour, HashMap<String, DatasetCheckpoint>>,
        hour_stores: &mut HashMap<Hour, CompressedBlob>,
        store: &Store,
        hour: Hour,
        need: CaptureNeed,
        facts: &Facts,
        drop_live: bool,
    ) -> io::Result<()> {
        let WorkerKind::Datasets { datasets, driver, .. } = kind else { return Ok(()) };
        let has_log_input = driver.tables().iter().any(|(table, ..)| LOGS.contains(table));
        let entry = captured.entry(hour).or_default();
        let mut replay_names: Vec<String> = Vec::new();
        let mut replay_regs = Vec::new();
        let mut replay_folds: Vec<Folding> = Vec::new();
        let mut replay_counts: Vec<usize> = Vec::new();
        let mut need_store_snapshot = false;
        for dataset in datasets.iter_mut() {
            if dataset.carry.is_none() {
                if drop_live {
                    dataset.fold = Folding::Off;
                    dataset.writer = Writer::Withheld;
                }
                continue;
            }
            let fold_uses = if dataset.fold.takes_up_load_hour() { need.load_uses } else { need.regular_uses };
            let wants_writer = need.writer || (need.load_writer && dataset.fold.takes_up_load_hour() && matches!(dataset.writer, Writer::Log(_)));
            if fold_uses == 0 && !wants_writer {
                if drop_live {
                    dataset.fold = Folding::Off;
                    dataset.writer = Writer::Withheld;
                }
                continue;
            }
            let writer = if wants_writer { snapshot_writer(dataset, run_id) } else { WriterSnapshot::None };
            if fold_uses == 0 || dataset.withheld.is_some() || matches!(dataset.fold, Folding::Off) {
                if drop_live {
                    dataset.fold = Folding::Off;
                    dataset.writer = Writer::Withheld;
                }
                entry.insert(dataset.name.clone(), DatasetCheckpoint { fold: FoldSnapshot::None, writer });
                continue;
            }
            if dataset.fold.reach() == Some(1) {
                if !has_log_input && !need.immediate {
                    let blob = compress_records(|put| dataset.fold.export_kept_records(put));
                    if drop_live {
                        dataset.fold = Folding::Off;
                        dataset.writer = Writer::Withheld;
                    }
                    let fold = match blob {
                        Some(blob) => {
                            need_store_snapshot = true;
                            FoldSnapshot::Kept(blob)
                        }
                        None => FoldSnapshot::None,
                    };
                    entry.insert(dataset.name.clone(), DatasetCheckpoint { fold, writer });
                } else {
                    let kept = dataset.fold.kept();
                    if drop_live {
                        dataset.fold = Folding::Off;
                        dataset.writer = Writer::Withheld;
                    }
                    if let Some(kept) = kept {
                        let mut ok = true;
                        let start = replay_folds.len();
                        for _ in 0..fold_uses {
                            let mut fold = Folding::open(dataset.registration, &dataset.instance, facts);
                            if fold.import_kept(&kept).is_err() {
                                ok = false;
                                break;
                            }
                            replay_regs.push((dataset.registration, &dataset.instance));
                            replay_folds.push(fold);
                        }
                        drop(kept);
                        if ok {
                            replay_names.push(dataset.name.clone());
                            replay_counts.push(fold_uses);
                            entry.insert(dataset.name.clone(), DatasetCheckpoint { fold: FoldSnapshot::None, writer });
                        } else {
                            replay_regs.truncate(start);
                            replay_folds.truncate(start);
                            entry.insert(dataset.name.clone(), DatasetCheckpoint { fold: FoldSnapshot::None, writer });
                        }
                    } else {
                        entry.insert(dataset.name.clone(), DatasetCheckpoint { fold: FoldSnapshot::None, writer });
                    }
                }
            } else {
                let blob = compress_records(|put| dataset.fold.export_records(put));
                if drop_live {
                    dataset.fold = Folding::Off;
                    dataset.writer = Writer::Withheld;
                }
                let fold = match blob {
                    Some(blob) => FoldSnapshot::Whole(blob),
                    None => FoldSnapshot::None,
                };
                entry.insert(dataset.name.clone(), DatasetCheckpoint { fold, writer });
            }
        }
        if need_store_snapshot && !hour_stores.contains_key(&hour) {
            hour_stores.insert(hour, snapshot_store(store, driver.tables()));
        }
        if !replay_folds.is_empty() {
            let mut replay_driver = Driver::new_serial_for(&replay_regs, facts);
            let mut refs: Vec<&mut Folding> = replay_folds.iter_mut().collect();
            replay_driver.hour(hour, false, store, &mut refs)?;
            let mut scratch = Vec::new();
            for fold in &mut replay_folds {
                back::settle_replayed(fold, &mut scratch);
            }
            let mut iter = replay_folds.into_iter();
            for (name, count) in replay_names.into_iter().zip(replay_counts) {
                let copies: Vec<Folding> = iter.by_ref().take(count).collect();
                if let Some(cp) = entry.get_mut(&name) {
                    cp.fold = FoldSnapshot::Ready(copies);
                }
            }
        }
        Ok(())
    }

    fn can_skip_quiet_hour(&self, hour: Hour, run_through: Hour) -> bool {
        if hour >= run_through || self.capture_at.contains_key(&hour) {
            return false;
        }
        match &self.kind {
            WorkerKind::Engaged(engaged) => engaged.is_steady(),
            WorkerKind::Datasets { datasets, idle, .. } => {
                let day_end = hour.rem_euclid(24) == 23;
                let seg_start = dataset::stream::segment_starts(hour);
                datasets.iter().zip(idle.iter()).all(|(ds, &is_idle)| {
                    if ds.withheld.is_some() || matches!(ds.fold, Folding::Off) {
                        return true;
                    }
                    is_idle
                        && !ds.reseed
                        && !ds.has_history_began_last()
                        && !(ds.needs_segment_checkpoint() && seg_start)
                        && !(matches!(ds.fold, Folding::Chain(_)) && day_end)
                        && ds.fold.next_wake().is_none_or(|w| hour < w)
                })
            }
        }
    }

    fn skip_quiet_hour(&mut self, hour: Hour) -> io::Result<()> {
        if let WorkerKind::Engaged(engaged) = &mut self.kind {
            engaged.advance_steady(hour);
        }
        self.writer.end_hour(hour)
    }

    fn step_hour(
        &mut self,
        store: &Store,
        hour: Hour,
        is_first: bool,
        run_through: Hour,
        facts: &Facts,
    ) -> io::Result<()> {
        let (reg, rw) = self.writer.run_with_forms();
        let mut ft = FormTables::new(reg, rw);
        match &mut self.kind {
            WorkerKind::Datasets { datasets, driver, idle, skipped, inputs_quiet } => {
                let day_end = hour.rem_euclid(24) == 23;
                let seg_start = dataset::stream::segment_starts(hour);
                let allow_skip = !is_first && hour < run_through && !self.capture_at.contains_key(&hour);
                driver.drive_serial(
                    hour,
                    is_first,
                    store,
                    |idx, at| {
                        let ds = &mut datasets[idx];
                        if ds.withheld.is_some() || matches!(ds.fold, Folding::Off) {
                            skipped[idx] = true;
                            inputs_quiet[idx] = true;
                            return Ok(());
                        }
                        let quiet = at.all_inputs_quiet();
                        inputs_quiet[idx] = quiet;
                        if allow_skip
                            && idle[idx]
                            && quiet
                            && !ds.reseed
                            && !ds.has_history_began_last()
                            && !(ds.needs_segment_checkpoint() && seg_start)
                            && !(matches!(ds.fold, Folding::Chain(_)) && day_end)
                            && ds.fold.next_wake().is_none_or(|w| hour < w)
                        {
                            skipped[idx] = true;
                            return Ok(());
                        }
                        skipped[idx] = false;
                        ds.fold.hour(at);
                        Ok(())
                    },
                    || (),
                )?;
                for (idx, dataset) in datasets.iter_mut().enumerate() {
                    if skipped[idx] {
                        continue;
                    }
                    let write_quiet = RecordedForms::write(dataset, &mut ft, hour, is_first)?;
                    if !self.skip_carry_rows
                        && let Some(carry) = &mut dataset.carry
                        && !matches!(dataset.fold, Folding::Off)
                    {
                        carry.write(&mut ft, &mut dataset.fold, is_first);
                    }
                    if hour == run_through {
                        RecordedForms::end(dataset, &mut ft, hour)?;
                        if dataset.carry.as_ref().is_some_and(|carry| carry.is_blind()) || dataset.withheld.is_some() {
                            self.seeded_ok.insert(dataset.name.clone(), false);
                        }
                    }
                    idle[idx] = inputs_quiet[idx]
                        && write_quiet
                        && !dataset.reseed
                        && !dataset.has_history_began_last()
                        && !(dataset.needs_segment_checkpoint() && seg_start)
                        && (self.skip_carry_rows || dataset.carry.is_none())
                        && dataset.fold.next_wake() != Some(i32::MIN);
                }
            }
            WorkerKind::Engaged(engaged) => {
                let hour_in = HourIn { run: self.run_id, branch: self.branch, hour, first: is_first, store };
                let rows = engaged.compute(&hour_in);
                engaged.apply(is_first, rows, &mut ft);
            }
        }
        self.writer.end_hour(hour)?;
        if hour < run_through
            && let Some(&uses) = self.capture_at.get(&hour)
        {
            Self::capture_hour(&mut self.kind, self.run_id, &mut self.captured, &mut self.hour_stores, store, hour, uses, facts, false)?;
        }
        Ok(())
    }

    fn finish(
        mut self,
        store: Store,
        through: Hour,
        facts: &Facts,
    ) -> io::Result<(FormShard, HashMap<String, bool>, HashMap<Hour, HashMap<String, DatasetCheckpoint>>, HashMap<Hour, CompressedBlob>)> {
        let shard = if let Some(&uses) = self.capture_at.get(&through) {
            let shard = self.writer.finish(through)?;
            Self::capture_hour(&mut self.kind, self.run_id, &mut self.captured, &mut self.hour_stores, &store, through, uses, facts, true)?;
            shard
        } else {
            drop(self.kind);
            drop(store);
            self.writer.finish(through)?
        };
        Ok((shard, self.seeded_ok, self.captured, self.hour_stores))
    }
}

fn shared_token_texts(src: &RecordingFile, runs: &[RunDir]) -> io::Result<SharedTexts> {
    for dir in runs {
        let Some(table) = dir.tables.iter().position(|t| t.spec.table == TableId::from(RecordedTable::LexicalTokens)) else { continue };
        let Some(column) = dir.tables[table].spec.column(Field::Value(0)) else { continue };
        let Some(entry) = src.epoch_entry(dir, table, column, dir.start.first).map_err(io::Error::from)? else { continue };
        let mut cursor = EpochCursor::default();
        src.reopen_streaming(&entry, &mut cursor, &mut NoopEpochSink)?;
        if cursor.keys() > 0 {
            return SharedTexts::from_bytes((0..cursor.keys() as u32).filter_map(|ord| match cursor.current_cell(ord) {
                FCell::Value(FValue::Bytes(bytes)) => Some(bytes),
                _ => None,
            }));
        }
    }
    Ok(SharedTexts::default())
}

fn make_store(tables: &[(RecordedTable, Vec<usize>, bool)], first_hour: Hour, shared: Option<&Arc<SharedTexts>>) -> Store {
    let mut kinds = recording_writer::spec::store_kinds();
    let count = kinds.len();
    let mut used = vec![false; count];
    for (table, _, _) in tables {
        used[table.index()] = true;
    }
    for (columns, used) in kinds.iter_mut().zip(used) {
        if !used {
            *columns = Vec::new();
        }
    }
    let mut store = Store::new(kinds, vec![false; count]);
    store.declare_logs(&replay_data::rows::logs()).expect("declare logs");
    if let Some(shared) = shared
        && tables.iter().any(|(table, _, _)| *table == RecordedTable::LexicalTokens)
    {
        store.begin_run_with_shared_texts(first_hour, shared.clone());
    } else {
        store.begin_run(first_hour);
    }
    for (table, _, keyed) in tables {
        if *keyed {
            store.index(table.index());
        }
    }
    store
}

fn engaged_raw_tables() -> Vec<(RecordedTable, Vec<usize>, bool)> {
    let all_kinds = recording_writer::spec::store_kinds();
    engagement_fold::fold::tables()
        .into_iter()
        .filter(|table| !matches!(table, RecordedTable::Countries | RecordedTable::Campaign))
        .map(|table| (table, (0..all_kinds[table.index()].len()).collect(), false))
        .collect()
}

struct FormSpec {
    decl: &'static decl::Decl,
    registration: Registration,
    name: String,
    instance: dataset::Instance,
}

impl FormSpec {
    fn open(&self) -> Recorded {
        Recorded {
            decl: self.decl,
            registration: self.registration,
            name: self.name.clone(),
            instance: self.instance.clone(),
            fold: Folding::Off,
            writer: Writer::Withheld,
            tables: Vec::new(),
            withheld: self.decl.not_live.map(str::to_owned),
            bytes: Vec::new(),
            carry: None,
            reseed: false,
            at_load: None,
            idle_hours: 0,
            slept_hours: 0,
            freeze_after: 2,
            freeze_mode: crate::FreezeMode::Probe,
            batches_since_probe: 0,
            prepared: crate::Prepared::default(),
        }
    }
}

struct BucketTask {
    id: usize,
    mem_mb: usize,
    cpu: usize,
    engaged: bool,
    forms: Vec<FormSpec>,
}

struct BudgetState {
    pending: Vec<BucketTask>,
    used: usize,
    active: usize,
    paused: usize,
    last_occupied: (Instant, usize),
    error: Option<io::Error>,
}

struct BudgetQueue {
    ceiling_mb: usize,
    limit: usize,
    reserve: usize,
    state: Mutex<BudgetState>,
    cv: Condvar,
    aborted: AtomicBool,
}

impl BudgetQueue {
    fn for_process(pending: Vec<BucketTask>) -> Self {
        let (ceiling_mb, headroom) = process_rebuild_budget();
        Self::with_ceiling(pending, ceiling_mb, headroom)
    }

    fn with_ceiling(pending: Vec<BucketTask>, ceiling_mb: usize, headroom: usize) -> Self {
        Self {
            ceiling_mb,
            limit: headroom * 4 / 5,
            reserve: headroom / 10,
            state: Mutex::new(BudgetState {
                pending,
                used: 0,
                active: 0,
                paused: 0,
                last_occupied: (Instant::now(), occupied_mb()),
                error: None,
            }),
            cv: Condvar::new(),
            aborted: AtomicBool::new(false),
        }
    }

    fn available(&self, state: &mut BudgetState) -> usize {
        if state.active == state.paused {
            usize::MAX
        } else {
            let now = Instant::now();
            if now.duration_since(state.last_occupied.0) >= Duration::from_millis(200) {
                state.last_occupied = (now, occupied_mb());
            }
            self.ceiling_mb.saturating_sub(state.last_occupied.1).saturating_sub(self.reserve)
        }
    }

    fn resume_run(&self, cost: usize, cancel: Option<&AtomicBool>) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.paused += 1;
        while cost > self.available(&mut state) && !self.aborted.load(Ordering::Acquire) && cancel.is_none_or(|flag| !flag.load(Ordering::Acquire)) {
            let (next, _) = self.cv.wait_timeout(state, Duration::from_millis(50)).unwrap_or_else(PoisonError::into_inner);
            state = next;
        }
        state.paused -= 1;
    }

    fn take_next(&self, cancel: Option<&AtomicBool>) -> Option<BucketTask> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if self.aborted.load(Ordering::Acquire) || cancel.is_some_and(|flag| flag.load(Ordering::Acquire)) {
                return None;
            }
            if state.pending.is_empty() {
                return None;
            }
            let available = if state.active == 0 {
                usize::MAX
            } else {
                let avail = self.available(&mut state);
                self.limit.saturating_sub(state.used).min(avail)
            };
            let idx = state.pending.iter().position(|task| task.mem_mb <= available);
            if let Some(idx) = idx {
                let task = state.pending.remove(idx);
                state.used += task.mem_mb;
                state.active += 1;
                return Some(task);
            }
            let (next, _) = self.cv.wait_timeout(state, Duration::from_millis(50)).unwrap_or_else(PoisonError::into_inner);
            state = next;
        }
    }

    fn release(&self, mem_mb: usize, error: Option<io::Error>) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.used = state.used.saturating_sub(mem_mb);
        state.active = state.active.saturating_sub(1);
        if let Some(err) = error {
            if state.error.is_none() {
                state.error = Some(err);
            }
            self.aborted.store(true, Ordering::Release);
        }
        self.cv.notify_all();
    }

    fn check_aborted(&self) -> io::Result<()> {
        if self.aborted.load(Ordering::Acquire) {
            return Err(io::Error::other("another rebuild worker failed"));
        }
        Ok(())
    }

    fn take_error(&self) -> io::Result<()> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(err) = state.error.take() {
            return Err(err);
        }
        Ok(())
    }
}

fn drain(queue: &BudgetQueue, cancel: Option<&AtomicBool>, run: impl Fn(&BucketTask) -> io::Result<()>) {
    while let Some(task) = queue.take_next(cancel) {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&task))).unwrap_or_else(|payload| Err(stopped(&task, payload.as_ref())));
        queue.release(task.mem_mb, result.err());
    }
    recording_format::codec::release_thread_scratch();
}

fn stopped(task: &BucketTask, payload: &(dyn std::any::Any + Send)) -> io::Error {
    let why = payload.downcast_ref::<&str>().copied().or_else(|| payload.downcast_ref::<String>().map(String::as_str)).unwrap_or("it gave no reason");
    let forms: Vec<&str> = task.engaged.then_some(engagement_fold::form::NAME).into_iter().chain(task.forms.iter().map(|spec| spec.name.as_str())).collect();
    io::Error::other(format!("Rebuilding {} stopped: {why}", forms.join(", ")))
}

fn reads_lexical(spec: &FormSpec) -> bool {
    spec.registration.inputs().iter().any(|i| i.table == RecordedTable::LexicalTokens)
}

fn affinity_key(spec: &FormSpec) -> (u8, usize, bool, usize, &'static str, &str) {
    let inputs = spec.registration.inputs();
    let has_slices = inputs.iter().any(|i| i.table == RecordedTable::SliceReads);
    let has_lexical = inputs.iter().any(|i| i.table == RecordedTable::LexicalTokens);
    let tier = if has_slices {
        0
    } else if has_lexical {
        1
    } else {
        2
    };
    let specific = inputs
        .iter()
        .map(|i| i.table)
        .find(|t| !matches!(t, RecordedTable::TagHolders | RecordedTable::TagNames | RecordedTable::CountryLinks | RecordedTable::Countries | RecordedTable::LexicalTokens | RecordedTable::SliceReads));
    let primary = specific
        .or_else(|| inputs.iter().map(|i| i.table).find(|t| !matches!(t, RecordedTable::TagHolders | RecordedTable::TagNames)))
        .map_or(usize::MAX, RecordedTable::index);
    (tier, primary, has_lexical, inputs.len(), spec.decl.name, spec.name.as_str())
}

fn plan_buckets(stale: &StaleForms) -> Vec<BucketTask> {
    let mut tasks: Vec<BucketTask> = Vec::new();
    let mut paired: BTreeMap<FoldGroup, Vec<FormSpec>> = BTreeMap::new();
    let mut rest: Vec<FormSpec> = Vec::new();
    if stale.groups.contains(engagement_fold::form::NAME) {
        tasks.push(BucketTask { id: 0, mem_mb: ENGAGED_MEM_MB, cpu: 24, engaged: true, forms: Vec::new() });
    }
    for (decl, reg) in decl::written() {
        for instance in instances(reg.descriptor()) {
            let name = form_name(&instance);
            if !stale.groups.contains(&name) {
                continue;
            }
            let spec = FormSpec { decl, registration: reg, name, instance };
            if let Some(key) = FoldGroup::for_spec(&spec) {
                paired.entry(key).or_default().push(spec);
            } else if let Some((mem_mb, cpu)) = dedicated_cost(&spec) {
                tasks.push(BucketTask { id: 0, mem_mb, cpu, engaged: false, forms: vec![spec] });
            } else {
                rest.push(spec);
            }
        }
    }
    for (key, forms) in paired {
        let (mem_mb, cpu) = key.cost(&forms);
        tasks.push(BucketTask { id: 0, mem_mb, cpu, engaged: false, forms });
    }
    rest.sort_by(|a, b| affinity_key(a).cmp(&affinity_key(b)));

    let mut cur: Vec<FormSpec> = Vec::new();
    let mut cur_mem = 0usize;
    let mut cur_cpu = 0usize;
    let mut cur_lexical = false;
    for spec in rest {
        let same_decl = cur.last().is_some_and(|prev| prev.decl.name == spec.decl.name);
        let mem = memory_cost_mb(&spec, same_decl);
        let cpu = dataset_weight(spec.decl.name);
        let spec_lexical = reads_lexical(&spec);
        let lexical_add = if spec_lexical && !cur_lexical { LEXICAL_BASE_MEM_MB } else { 0 };
        if !cur.is_empty() && (cur_mem + mem + lexical_add > MAX_LIGHT_BUCKET_MEM || cur_cpu + cpu > MAX_LIGHT_BUCKET_CPU) {
            tasks.push(BucketTask { id: 0, mem_mb: cur_mem + GROUP_BASE_MEM_MB, cpu: cur_cpu, engaged: false, forms: std::mem::take(&mut cur) });
            let first_mem = memory_cost_mb(&spec, false);
            let first_lexical = if spec_lexical { LEXICAL_BASE_MEM_MB } else { 0 };
            let first_cpu = dataset_weight(spec.decl.name);
            cur.push(spec);
            cur_mem = first_mem + first_lexical;
            cur_cpu = first_cpu;
            cur_lexical = spec_lexical;
        } else {
            cur.push(spec);
            cur_mem += mem + lexical_add;
            cur_cpu += cpu;
            cur_lexical |= spec_lexical;
        }
    }
    if !cur.is_empty() {
        tasks.push(BucketTask { id: 0, mem_mb: cur_mem + GROUP_BASE_MEM_MB, cpu: cur_cpu, engaged: false, forms: cur });
    }

    tasks.sort_by(|a, b| {
        b.cpu
            .cmp(&a.cpu)
            .then_with(|| b.mem_mb.cmp(&a.mem_mb))
            .then_with(|| b.engaged.cmp(&a.engaged))
            .then_with(|| a.forms.first().map(|s| s.name.as_str()).cmp(&b.forms.first().map(|s| s.name.as_str())))
    });
    for (id, task) in tasks.iter_mut().enumerate() {
        task.id = id;
    }
    tasks
}

struct RunRebuildConfig<'a> {
    queue: &'a BudgetQueue,
    shared: Option<&'a Arc<SharedTexts>>,
    facts: &'a Facts,
    codec: Option<Codec>,
    tracker: &'a ProgressTracker,
    key_cache: &'a Mutex<HashMap<(RunId, RecordedTable), Arc<recording_format::KeyMap>>>,
    skip_carry_rows: bool,
}

fn cached_keys(
    src: &RecordingFile,
    run: RunId,
    table: RecordedTable,
    tdir: &TableDir,
    cache: &Mutex<HashMap<(RunId, RecordedTable), Arc<recording_format::KeyMap>>>,
) -> io::Result<Arc<recording_format::KeyMap>> {
    if let Some(hit) = cache.lock().unwrap_or_else(PoisonError::into_inner).get(&(run, table)).cloned() {
        return Ok(hit);
    }
    let decoded = Arc::new(src.keys(tdir).map_err(io::Error::from)?);
    let mut guard = cache.lock().unwrap_or_else(PoisonError::into_inner);
    Ok(Arc::clone(guard.entry((run, table)).or_insert(decoded)))
}

#[expect(clippy::too_many_arguments, reason = "running one bucket across all runs takes the source, run dirs, run lexicons, task, handoff template, config, shared sink, and shard slots")]
fn run_bucket_all_runs<'a>(
    src: &RecordingFile,
    ordered_runs: &[RunDir],
    run_lexicons: &[(Lexicon, Arc<Mutex<LexiconWriter>>)],
    task: &BucketTask,
    shard_slot: usize,
    handoff_template: &HandoffPlan,
    cfg: &RunRebuildConfig<'_>,
    shared_sink: &'a (dyn SharedShardSink + 'a),
    run_shards: &[Mutex<Vec<Option<FormShard>>>],
) -> io::Result<()> {
    let empty_capture = BTreeMap::new();
    let mut remaining_children = if task.engaged { HashMap::new() } else { handoff_template.remaining_children.clone() };
    let mut handoffs: HashMap<RunId, RunHandoff> = HashMap::new();
    for (run_idx, dir) in ordered_runs.iter().enumerate() {
        if run_idx > 0 {
            cfg.queue.resume_run(task.mem_mb, cfg.tracker.cancel_flag());
            if cfg.queue.aborted.load(Ordering::Acquire) {
                return Ok(());
            }
        }
        check_cancelled(cfg.tracker.cancel_flag())?;
        let child_plan = if task.engaged { None } else { handoff_template.child_plans.get(&dir.run) };
        let drop_parent_after_seed = child_plan.is_some_and(|cp| remaining_children.get(&cp.parent).copied().unwrap_or(0) <= 1);
        let parent_seed = child_plan.and_then(|cp| handoffs.get_mut(&cp.parent).map(|h| (cp, h)));
        let capture_at = if task.engaged {
            &empty_capture
        } else {
            handoff_template.capture_hours.get(&dir.run).unwrap_or(&empty_capture)
        };
        let (source_lexicon, shared_lexicon) = &run_lexicons[run_idx];
        let (shard, handoff) = rebuild_bucket_run(
            src,
            dir,
            source_lexicon,
            Arc::clone(shared_lexicon),
            task,
            parent_seed,
            drop_parent_after_seed,
            capture_at,
            cfg,
            shared_sink,
        )?;
        run_shards[run_idx].lock().unwrap_or_else(PoisonError::into_inner)[shard_slot] = Some(shard);
        if let Some(cp) = child_plan
            && let Some(left) = remaining_children.get_mut(&cp.parent)
        {
            *left = left.saturating_sub(1);
            if *left == 0 {
                handoffs.remove(&cp.parent);
            }
        }
        if let Some(handoff) = handoff {
            handoffs.insert(dir.run, handoff);
        }
    }
    Ok(())
}

#[expect(clippy::too_many_arguments, reason = "rebuilding one bucket for one run takes the source, run dir, lexicons, bucket task, handoff inputs, config, and shared sink")]
fn rebuild_bucket_run<'a>(
    src: &RecordingFile,
    dir: &RunDir,
    source_lexicon: &Lexicon,
    shared_lexicon: Arc<Mutex<LexiconWriter>>,
    task: &BucketTask,
    parent_seed: Option<(&ChildSeedPlan, &mut RunHandoff)>,
    drop_parent_after_seed: bool,
    capture_at: &BTreeMap<Hour, CaptureNeed>,
    cfg: &RunRebuildConfig<'_>,
    shared_sink: &'a (dyn SharedShardSink + 'a),
) -> io::Result<(FormShard, Option<RunHandoff>)> {
    let RunRebuildConfig { facts, codec, tracker, shared, .. } = *cfg;
    let branch = dir.start.branch.unwrap_or(u64::from(dir.run.0));
    let first = dir.start.first;
    let through = dir.through;

    let mut sw = ShardWriter::streaming(dir.run, dir.start.clone(), shared_lexicon, shared_sink);
    if let Some(c) = codec {
        sw = sw.with_codec(c);
    }
    if codec.unwrap_or(Codec::Zstd) == Codec::Zstd {
        sw = sw.with_packed(true);
    }

    let (mut worker, needed_tables) = if task.engaged {
        let mut engaged = EngagedForm::default();
        {
            let (reg, rw) = sw.run_with_forms();
            let mut ft = FormTables::new(reg, rw);
            let begin = RunBegin { run: dir.run, branch, start: &dir.start, committed: None };
            if cfg.skip_carry_rows {
                engaged.begin_run_uncarried(&begin, &mut ft);
            } else {
                engaged.begin_run(&begin, &mut ft);
            }
        }
        let tables = engaged_raw_tables();
        (
            ShardWorker {
                kind: WorkerKind::Engaged(Box::new(engaged)),
                run_id: dir.run,
                branch,
                writer: sw,
                capture_at: BTreeMap::new(),
                captured: HashMap::new(),
                hour_stores: HashMap::new(),
                seeded_ok: HashMap::new(),
                skip_carry_rows: cfg.skip_carry_rows,
            },
            tables,
        )
    } else {
        let mut group: Vec<Recorded> = task.forms.iter().map(FormSpec::open).collect();
        let mut carried_locs: Vec<usize> = Vec::new();
        {
            let (reg, rw) = sw.run_with_forms();
            let mut ft = FormTables::new(reg, rw);
            for (d_idx, dataset) in group.iter_mut().enumerate() {
                RecordedForms::declare(dataset, &mut ft);
                if let Some(why) = dataset.decl.not_live {
                    RecordedForms::withhold(dataset, &mut ft, why);
                    continue;
                }
                dataset.withheld = None;
                dataset.reseed = false;
                dataset.fold = Folding::open(dataset.registration, &dataset.instance, facts);
                if matches!(dataset.writer, Writer::Charted(_)) {
                    dataset.fold.set_series_only();
                }
                if let Some(carry_writer) = dataset.carry.as_mut() {
                    carry_writer.reaches(dataset.fold.reach());
                    carried_locs.push(d_idx);
                }
            }
        }

        let driver = {
            let items: Vec<(Registration, &dataset::Instance)> = group.iter().map(|d| (d.registration, &d.instance)).collect();
            Driver::new_serial_for(&items, facts)
        };
        let tables = driver.tables().to_vec();

        let mut seeded_ok: HashMap<String, bool> = HashMap::new();
        match (&dir.start.join, parent_seed) {
            (None, _) => {
                let (reg, rw) = sw.run_with_forms();
                let mut ft = FormTables::new(reg, rw);
                for &d_idx in &carried_locs {
                    if let Some(carry_writer) = &mut group[d_idx].carry {
                        carry_writer.seeded(&mut ft, Ok(()));
                    }
                    seeded_ok.insert(group[d_idx].name.clone(), true);
                }
            }
            (Some(join), Some((plan, parent))) if join.carried && !carried_locs.is_empty() => {
                let read = plan.read;
                let mut replay_first: Vec<usize> = Vec::new();
                let mut replay_read: Vec<usize> = Vec::new();
                let mut taken_up: HashSet<usize> = HashSet::new();
                let mut outcomes: HashMap<usize, Result<(), String>> = HashMap::new();

                for &d in &carried_locs {
                    let dataset = &mut group[d];
                    let name = dataset.name.clone();
                    if !parent.seeded_ok.get(&name).copied().unwrap_or(false) {
                        outcomes.insert(d, Err(format!("the earlier session's {name} was not the branch's own at the join, so it cannot be carried on")));
                    } else if read < parent.parent_first {
                        outcomes.insert(d, Err(format!("the earlier session began after hour {read}")));
                    } else if parent.checkpoints.get(&read).and_then(|map| map.get(&name)).is_none() {
                        outcomes.insert(d, Err(format!("the earlier session holds no carried state of {name}")));
                    } else if dataset.fold.takes_up_load_hour() && (plan.load_hour_follows || plan.verified.covers(dataset.registration.descriptor().name)) {
                        match parent.checkpoints.get_mut(&first).and_then(|map| map.get_mut(&name)).map(|c| &mut c.fold) {
                            Some(FoldSnapshot::Ready(folds)) => {
                                if let Some(mut at_fold) = folds.pop() {
                                    at_fold.joined(dataset::fold::Seam { last: first, first, handed: first });
                                    dataset.fold = at_fold;
                                    outcomes.insert(d, Ok(()));
                                    taken_up.insert(d);
                                }
                            }
                            Some(FoldSnapshot::Kept(blob)) if parent.hour_stores.contains_key(&first) => {
                                if let Ok(load_records) = decompress_records(blob) {
                                    let mut at_fold = Folding::open(dataset.registration, &dataset.instance, facts);
                                    if at_fold.import_kept(&load_records).is_ok() {
                                        dataset.fold = at_fold;
                                        replay_first.push(d);
                                    }
                                }
                            }
                            Some(FoldSnapshot::Whole(blob)) => {
                                if let Ok(load_records) = decompress_records(blob) {
                                    let mut at_fold = Folding::open(dataset.registration, &dataset.instance, facts);
                                    if at_fold.import(&load_records).is_ok() {
                                        at_fold.joined(dataset::fold::Seam { last: first, first, handed: first });
                                        dataset.fold = at_fold;
                                        outcomes.insert(d, Ok(()));
                                        taken_up.insert(d);
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }

                if !replay_first.is_empty()
                    && let Some(store_blob) = parent.hour_stores.get(&first)
                {
                    let replay_store = restore_store(store_blob, first, &tables, shared)?;
                    let mut replay_driver = {
                        let items: Vec<(Registration, &dataset::Instance)> = replay_first.iter().map(|&d| (group[d].registration, &group[d].instance)).collect();
                        Driver::new_serial_for(&items, facts)
                    };
                    let mut extracted: Vec<Folding> = replay_first.iter().map(|&d| std::mem::replace(&mut group[d].fold, Folding::Off)).collect();
                    {
                        let mut refs: Vec<&mut Folding> = extracted.iter_mut().collect();
                        replay_driver.hour(first, false, &replay_store, &mut refs)?;
                    }
                    let mut scratch = Vec::new();
                    for (d, mut fold) in replay_first.into_iter().zip(extracted) {
                        back::settle_replayed(&mut fold, &mut scratch);
                        fold.joined(dataset::fold::Seam { last: first, first, handed: first });
                        group[d].fold = fold;
                        outcomes.insert(d, Ok(()));
                        taken_up.insert(d);
                    }
                    drop(replay_store);
                }

                for &d in &carried_locs {
                    if outcomes.contains_key(&d) {
                        continue;
                    }
                    let dataset = &mut group[d];
                    let name = dataset.name.clone();
                    let cp = parent.checkpoints.get_mut(&read).and_then(|map| map.get_mut(&name)).expect("checked present");
                    match &mut cp.fold {
                        FoldSnapshot::Ready(folds) => match folds.pop() {
                            Some(mut ready) => {
                                ready.joined(dataset::fold::Seam { last: plan.parent_through, first, handed: read });
                                for hour in carry::gaps(read, first) {
                                    ready.gap(hour);
                                }
                                dataset.fold = ready;
                                outcomes.insert(d, Ok(()));
                            }
                            None => {
                                outcomes.insert(d, Err(format!("the earlier session holds no carried state of {name}")));
                            }
                        },
                        FoldSnapshot::Kept(blob) => {
                            if !parent.hour_stores.contains_key(&read) {
                                outcomes.insert(d, Err(format!("the earlier session holds no carried state of {name}")));
                            } else {
                                match decompress_records(blob) {
                                    Ok(records) => match dataset.fold.import_kept(&records) {
                                        Ok(()) => {
                                            replay_read.push(d);
                                        }
                                        Err(err) => {
                                            outcomes.insert(d, Err(err));
                                        }
                                    },
                                    Err(err) => {
                                        outcomes.insert(d, Err(err.to_string()));
                                    }
                                }
                            }
                        }
                        FoldSnapshot::Whole(blob) => {
                            let res = decompress_records(blob).map_err(|e| e.to_string()).and_then(|records| {
                                dataset.fold.import(&records).map(|()| {
                                    dataset.fold.joined(dataset::fold::Seam { last: plan.parent_through, first, handed: read });
                                    for hour in carry::gaps(read, first) {
                                        dataset.fold.gap(hour);
                                    }
                                })
                            });
                            outcomes.insert(d, res);
                        }
                        FoldSnapshot::None => {
                            outcomes.insert(d, Err(format!("the earlier session holds no carried state of {name}")));
                        }
                    }
                }

                if !replay_read.is_empty()
                    && let Some(store_blob) = parent.hour_stores.get(&read)
                {
                    let replay_store = restore_store(store_blob, read, &tables, shared)?;
                    let mut replay_driver = {
                        let items: Vec<(Registration, &dataset::Instance)> = replay_read.iter().map(|&d| (group[d].registration, &group[d].instance)).collect();
                        Driver::new_serial_for(&items, facts)
                    };
                    let mut extracted: Vec<Folding> = replay_read.iter().map(|&d| std::mem::replace(&mut group[d].fold, Folding::Off)).collect();
                    {
                        let mut refs: Vec<&mut Folding> = extracted.iter_mut().collect();
                        replay_driver.hour(read, false, &replay_store, &mut refs)?;
                    }
                    let mut scratch = Vec::new();
                    for (d, mut fold) in replay_read.into_iter().zip(extracted) {
                        back::settle_replayed(&mut fold, &mut scratch);
                        fold.joined(dataset::fold::Seam { last: plan.parent_through, first, handed: read });
                        for hour in carry::gaps(read, first) {
                            fold.gap(hour);
                        }
                        group[d].fold = fold;
                        outcomes.insert(d, Ok(()));
                    }
                    drop(replay_store);
                }

                for &d in &carried_locs {
                    let dataset = &mut group[d];
                    let name = dataset.name.clone();
                    let outcome = outcomes.remove(&d).unwrap_or_else(|| Err(format!("the earlier session holds no carried state of {name}")));
                    let ok = outcome.is_ok();
                    let handed = if taken_up.contains(&d) && matches!(dataset.writer, Writer::Log(_)) { first } else { read };
                    if ok
                        && let Some(cp) = parent.checkpoints.get_mut(&handed).and_then(|map| map.get_mut(&name))
                    {
                        let (reg, rw) = sw.run_with_forms();
                        let mut ft = FormTables::new(reg, rw);
                        let snapshot = if drop_parent_after_seed {
                            std::mem::replace(&mut cp.writer, WriterSnapshot::None)
                        } else {
                            cp.writer.clone()
                        };
                        match snapshot {
                            WriterSnapshot::Series(lines, dark) => {
                                if let Some(series_name) = RecordedForms::series_name(dataset) {
                                    RecordedForms::inherit_series(dataset, &mut ft, &series_name, read, first, (lines, dark));
                                }
                            }
                            WriterSnapshot::History(spans) => {
                                RecordedForms::inherit_history_in_memory(dataset, read, first, spans);
                            }
                            WriterSnapshot::Log(known) => {
                                RecordedForms::inherit_log_in_memory(dataset, &mut ft, join.parent, handed, known);
                            }
                            WriterSnapshot::None => {}
                        }
                    }
                    if !ok {
                        dataset.fold = Folding::open(dataset.registration, &dataset.instance, facts);
                        if matches!(dataset.writer, Writer::Charted(_)) {
                            dataset.fold.set_series_only();
                        }
                        dataset.at_load = None;
                    }
                    let (reg, rw) = sw.run_with_forms();
                    let mut ft = FormTables::new(reg, rw);
                    if let Some(carry_writer) = &mut dataset.carry {
                        carry_writer.seeded(&mut ft, outcome);
                    }
                    seeded_ok.insert(name, ok);
                }
                if drop_parent_after_seed {
                    parent.checkpoints.clear();
                    parent.hour_stores.clear();
                    parent.seeded_ok.clear();
                }
            }
            (Some(_), _) => {
                let (reg, rw) = sw.run_with_forms();
                let mut ft = FormTables::new(reg, rw);
                for &d_idx in &carried_locs {
                    if let Some(carry_writer) = &mut group[d_idx].carry {
                        carry_writer.seeded(&mut ft, Err(carry::NOT_CARRIED.to_owned()));
                    }
                    seeded_ok.insert(group[d_idx].name.clone(), false);
                }
            }
        }

        let count = group.len();
        (
            ShardWorker {
                kind: WorkerKind::Datasets {
                    datasets: group,
                    driver: Box::new(driver),
                    idle: vec![false; count],
                    skipped: vec![false; count],
                    inputs_quiet: vec![false; count],
                },
                run_id: dir.run,
                branch,
                writer: sw,
                capture_at: capture_at.clone(),
                captured: HashMap::new(),
                hour_stores: HashMap::new(),
                seeded_ok,
                skip_carry_rows: cfg.skip_carry_rows,
            },
            tables,
        )
    };

    let slice_filter = if task.engaged { None } else { slice_reads_filter(&task.forms) };
    let mut store = make_store(&needed_tables, first, shared);
    let mut streams: Vec<TableStream> = needed_tables
        .iter()
        .map(|(table, cols, _)| -> io::Result<TableStream> {
            let tid = TableId::from(*table);
            let Some(tdir_idx) = dir.tables.iter().position(|t| t.spec.table == tid) else {
                return Ok(TableStream::Missing(*table));
            };
            let tdir = &dir.tables[tdir_idx];
            if LOGS.contains(table) {
                let kinds = store.kinds(table.index()).to_vec();
                Ok(TableStream::Log(Box::new(LogTableStream {
                    table: *table,
                    tdir_idx,
                    cols: cols.clone(),
                    kinds,
                    log: LogStream::new(tdir),
                    standing_pos: 0,
                    last_standing: None,
                    current_status: Status::NotRecorded,
                    log_forgotten: 0,
                    log_appended: 0,
                })))
            } else {
                let keys = cached_keys(src, dir.run, *table, tdir, cfg.key_cache)?;
                let key_len = keys.len();
                let keep_ord = (*table == RecordedTable::SliceReads)
                    .then_some(slice_filter.as_deref())
                    .flatten()
                    .map(|allowed| keys.keys().iter().map(|&k| allowed.contains(&((k >> 32) as u32))).collect());
                let alive_idx = tdir.spec.column(Field::Alive).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, format!("{table:?} has no alive column")))?;
                let alive = ColStream::open(src, tdir, alive_idx)?;
                let slot_col = tdir.spec.column(Field::Slot).map(|ci| ColStream::open(src, tdir, ci)).transpose()?;
                let read_col = tdir.spec.column(Field::Read).map(|ci| ColStream::open(src, tdir, ci)).transpose()?;
                let mut val_cols = Vec::with_capacity(cols.len());
                let mut missing_cols = Vec::new();
                for &c in cols {
                    if let Some(ci) = tdir.spec.column(Field::Value(c as u16)) {
                        val_cols.push((c, ColStream::open(src, tdir, ci)?));
                    } else {
                        missing_cols.push(c);
                    }
                }
                let read_flags = if read_col.is_some() { vec![false; key_len] } else { Vec::new() };
                Ok(TableStream::State(Box::new(StateStream {
                    table: *table,
                    tdir_idx,
                    key_map: keys,
                    keep_ord,
                    needed_cols: cols.clone(),
                    missing_cols,
                    alive,
                    slot_col,
                    read_col,
                    val_cols,
                    ord_to_slot: vec![UNPLACED; key_len],
                    read_flags,
                    standing_pos: 0,
                    last_standing: None,
                    current_status: Status::NotRecorded,
                    next_hour: first,
                    born_scratch: Vec::new(),
                    slot_scratch: Vec::new(),
                })))
            }
        })
        .collect::<io::Result<Vec<_>>>()?;

    let cancel = tracker.cancel_flag();
    let mut progress_acc = 0usize;
    for hour in first..=through {
        if progress_acc == 0 {
            check_cancelled(cancel)?;
            cfg.queue.check_aborted()?;
        }
        let is_first = hour == first;
        if !is_first
            && streams.iter().all(|stream| stream.next_hour(dir) > hour)
            && worker.can_skip_quiet_hour(hour, through)
        {
            worker.skip_quiet_hour(hour)?;
            progress_acc += 1;
            if progress_acc >= PROGRESS_STEP_HOURS {
                tracker.advance_work(progress_acc);
                progress_acc = 0;
            }
            continue;
        }
        store.begin_hour(hour, &[])?;
        for stream in &mut streams {
            stream.apply_hour(src, dir, source_lexicon, &mut store, is_first, hour)?;
        }
        store.settle();
        worker.step_hour(&store, hour, is_first, through, facts)?;
        if is_first && hour < through {
            store.shed();
            streams.retain(|stream| match stream {
                TableStream::Missing(_) => false,
                TableStream::State(state) => state.next_hour <= through,
                TableStream::Log(_) => true,
            });
        }
        progress_acc += 1;
        if progress_acc >= PROGRESS_STEP_HOURS {
            tracker.advance_work(progress_acc);
            progress_acc = 0;
        }
    }
    if progress_acc > 0 {
        tracker.advance_work(progress_acc);
    }

    drop(streams);
    check_cancelled(cancel)?;
    let (shard, seeded, captured, hour_stores) = worker.finish(store, through, facts)?;
    let handoff = (!capture_at.is_empty()).then_some(RunHandoff { parent_first: first, seeded_ok: seeded, checkpoints: captured, hour_stores });
    Ok((shard, handoff))
}
