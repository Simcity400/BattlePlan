use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{Duration, Instant};

use dataset::{Facts, Identities, Names, Registration};
use rayon::prelude::*;
use recording_format::cell::OPTIONAL_NONE;
use recording_format::epoch::EpochSink;
use recording_format::refused::Refused;
use recording_format::{
    Cell as FCell, Codec, ColumnKind, Epoch, EpochEntry, Field, FileSink, FileWriter, FormShard, Hour, Lexicon, LexiconWriter, LogBlockEntry, LogRows, Ordinal, ReadAt,
    RecordingFile, RunDir, RunId, ShardWriter, Sink, Standing, TableDir, TableId, Value as FValue,
};
use recording_writer::{FormTables, HourIn, RunBegin};
use replay_columnar::manifest::Status;
use replay_columnar::state::{Cell as StoredCell, Kind as Stored};
use replay_columnar::store::{Store, Value as SValue};
use replay_data::rows::{LOGS, TableId as RecordedTable};

use crate::back::{ReplayJob, Replayer};
use crate::cache::{StaleForms, stale_forms_with};
use crate::carry;
use crate::decl;
use crate::drive::{Driver, Folding};
use crate::engaged::EngagedForm;
use crate::{Recorded, RecordedForms, Writer, form_name, instances, registration};

pub const DEFAULT_CHUNK_HOURS: usize = 4320;

const CELL_VALUE: u8 = 0;
const CELL_MISSING: u8 = 1;
const CELL_UNRECORDED: u8 = 2;
const CELL_ABSENT: u8 = 3;

const UNPLACED: u32 = u32::MAX;

pub(crate) const HEAVY_FAMILIES: &[&str] = &[
    "land.equipment-losses-months",
    "land.losses-month-totals",
    "land.leader-career",
    "land.leader-commands",
    "land.leader-command-names",
    "land.service-record",
    "land.division-choices",
    "land.divisions",
    "land.combats",
    "wars.casualty-pairs",
    "wars.casualty-breakdown",
    "wars.casualty-totals",
    "wars.contributions",
    "wars.territory-transfers",
    "wars.faction-names",
    "production.spending-month-totals",
    "production.spending",
    "production.produced",
    "production.produced-models",
    "production.repairs",
    "production.losses",
    "production.lines",
    "politics.power-spending",
    "politics.idea-names",
    "politics.focus",
    "politics.active-ideas",
    "economy.trade-totals",
    "production.civilian-use",
    "economy.lend-lease-totals",
    "intelligence.raids",
    "intelligence.decryption",
    "air.aces",
    "air.wings",
    "naval.sunk-classes",
    "naval.ships",
    "world.countries",
    "world.states",
];

pub const UPDATING_RECORDING: &str = "Updating Recording";
pub const CANCELLED_MESSAGE: &str = "recording update cancelled";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RebuildProgress {
    pub forms_done: usize,
    pub forms_total: usize,
    pub hours_done: usize,
    pub hours_total: usize,
    pub elapsed: Duration,
    pub stale_names: Vec<String>,
}

fn grouped_count(mut n: usize) -> String {
    if n < 1_000 {
        return n.to_string();
    }
    let mut parts = Vec::new();
    while n >= 1_000 {
        parts.push(format!("{:03}", n % 1_000));
        n /= 1_000;
    }
    parts.push(n.to_string());
    parts.reverse();
    parts.join(",")
}

fn format_eta(remaining: Duration) -> String {
    let secs = remaining.as_secs().max(1);
    if secs < 60 {
        format!("~{secs}s")
    } else {
        let mins = secs / 60;
        let rem = secs % 60;
        if rem == 0 { format!("~{mins}m") } else { format!("~{mins}m {rem}s") }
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

    pub fn quantity(&self) -> String {
        let base = if self.hours_total > 0 {
            format!("{} / {} Hours", grouped_count(self.hours_done.min(self.hours_total)), grouped_count(self.hours_total))
        } else {
            format!("{} / {} Forms", grouped_count(self.forms_done.min(self.forms_total)), grouped_count(self.forms_total))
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

pub fn is_cancelled(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::Interrupted && error.to_string().contains(CANCELLED_MESSAGE)
}

fn check_cancelled(cancel: Option<&AtomicBool>) -> io::Result<()> {
    if cancel.is_some_and(|flag| flag.load(Ordering::Acquire)) {
        return Err(io::Error::new(io::ErrorKind::Interrupted, CANCELLED_MESSAGE));
    }
    Ok(())
}

struct ProgressTracker {
    forms_total: usize,
    hours_total: usize,
    hours_done: AtomicUsize,
    started: Instant,
    stale_names: Vec<String>,
    sink: Option<ProgressSink>,
    cancel: Option<Arc<AtomicBool>>,
}

impl ProgressTracker {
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

    fn advance_hours(&self, delta: usize) {
        let done = self.hours_done.fetch_add(delta, Ordering::AcqRel) + delta;
        self.emit(0, done);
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

#[derive(Clone, Default)]
struct SharedBuffer(Arc<RwLock<Vec<u8>>>);

impl Sink for SharedBuffer {
    fn len(&self) -> u64 {
        self.0.read().unwrap_or_else(PoisonError::into_inner).len() as u64
    }

    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0.write().unwrap_or_else(PoisonError::into_inner).extend_from_slice(bytes);
        Ok(())
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        <Self as ReadAt>::read_at(self, offset, buf)
    }

    fn write_at(&mut self, offset: u64, bytes: &[u8]) -> io::Result<()> {
        let mut data = self.0.write().unwrap_or_else(PoisonError::into_inner);
        let start = usize::try_from(offset).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "offset past memory"))?;
        let end = start.checked_add(bytes.len()).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "write past memory"))?;
        if end > data.len() {
            data.resize(end, 0);
        }
        data[start..end].copy_from_slice(bytes);
        Ok(())
    }

    fn set_len(&mut self, len: u64) -> io::Result<()> {
        let mut data = self.0.write().unwrap_or_else(PoisonError::into_inner);
        let len = usize::try_from(len).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "length past memory"))?;
        data.resize(len, 0);
        Ok(())
    }

    fn sync(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl ReadAt for SharedBuffer {
    fn len(&self) -> io::Result<u64> {
        Ok(self.0.read().unwrap_or_else(PoisonError::into_inner).len() as u64)
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        let data = self.0.read().unwrap_or_else(PoisonError::into_inner);
        let start = usize::try_from(offset).map_err(|_| io::Error::new(io::ErrorKind::UnexpectedEof, "offset past memory"))?;
        let end = start.checked_add(buf.len()).filter(|&end| end <= data.len()).ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "read past buffer"))?;
        buf.copy_from_slice(&data[start..end]);
        Ok(())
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
    let file = File::options().read(true).write(true).create(true).truncate(true).open(dst_path)?;
    let sink = DeferredSyncSink(FileSink::new(file)?);
    let mut writer = FileWriter::create(sink)?;
    if let Some(codec) = options.codec {
        writer = writer.with_codec(codec);
    }
    let path = dst_path.to_path_buf();
    let result = rebuild_into_writer(src, &mut writer, || RecordingFile::open(Arc::new(File::open(&path)?)).map_err(io::Error::from), facts, options);
    match result {
        Ok(report) => {
            if let Err(err) = check_cancelled(options.cancel.as_deref()) {
                drop(writer);
                let _ = std::fs::remove_file(dst_path);
                return Err(err);
            }
            writer.into_sink().0.sync()?;
            Ok(report)
        }
        Err(err) => {
            drop(writer);
            let _ = std::fs::remove_file(dst_path);
            Err(err)
        }
    }
}

pub fn rebuild_to_memory(src: &RecordingFile, facts: &Facts, options: &RebuildOptions) -> io::Result<(Vec<u8>, RebuildReport)> {
    let shared = SharedBuffer::default();
    let mut writer = FileWriter::create(shared.clone())?;
    if let Some(codec) = options.codec {
        writer = writer.with_codec(codec);
    }
    let reader = shared.clone();
    let report = rebuild_into_writer(src, &mut writer, || RecordingFile::open(Arc::new(reader.clone())).map_err(io::Error::from), facts, options)?;
    let bytes = shared.0.read().unwrap_or_else(PoisonError::into_inner).clone();
    Ok((bytes, report))
}

fn rebuild_into_writer<S: Sink>(
    src: &RecordingFile,
    writer: &mut FileWriter<S>,
    open_committed: impl Fn() -> io::Result<RecordingFile>,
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
    let tracker = ProgressTracker {
        forms_total: stale.groups.len(),
        hours_total: total_hours,
        hours_done: AtomicUsize::new(0),
        started: Instant::now(),
        stale_names: stale.groups.iter().cloned().collect(),
        sink: options.progress.clone(),
        cancel: options.cancel.clone(),
    };
    tracker.emit(0, 0);

    writer.copy_facts(src)?;
    check_cancelled(tracker.cancel_flag())?;
    for chunk in recording_writer::records::read(src).map_err(io::Error::from)? {
        recording_writer::records::append(writer, &chunk)?;
    }
    if let Some(caller) = &options.resume_caller {
        writer.named(recording_writer::RESUME, &recording_writer::encode_closed_resume(caller))?;
    }
    for (name, extent) in &src.root().named {
        if name == recording_writer::records::RECORDS {
            continue;
        }
        if name == recording_writer::RESUME {
            if options.resume_caller.is_none() {
                writer.copy_named_raw(src, name, extent)?;
            }
            continue;
        }
        writer.copy_named_raw(src, name, extent)?;
    }

    let ordered_runs = order_runs(src)?;
    if ordered_runs.is_empty() {
        writer.commit()?;
        return Ok(report);
    }
    let chunk_hours = options.chunk_hours.max(1);
    let codec = options.codec;
    let facts = Facts { names: Arc::new(Names::default()), identities: Arc::new(Identities::default()), ..facts.clone() };

    let parallel_runs = !stale.any_branch_carried && !stale.groups.is_empty() && ordered_runs.len() > 1 && stale.groups.len() <= 8;
    if parallel_runs {
        let built: Vec<(RunDir, Vec<FormShard>, Option<Vec<u8>>)> = ordered_runs
            .into_par_iter()
            .map(|dir| {
                check_cancelled(tracker.cancel_flag())?;
                let (shards, extra_lexicon) = rebuild_run(src, &dir, None, &facts, &stale, chunk_hours, codec, &tracker)?;
                Ok((dir, shards, extra_lexicon))
            })
            .collect::<io::Result<Vec<_>>>()?;
        for (dir, shards, extra_lexicon) in built {
            check_cancelled(tracker.cancel_flag())?;
            writer.append_rebuilt_run(src, &dir, |decl| stale.keep_form(decl), shards, extra_lexicon)?;
        }
        check_cancelled(tracker.cancel_flag())?;
        writer.finish_rebuilt()?;
    } else {
        let mut committed: Option<RecordingFile> = None;
        let run_count = ordered_runs.len();
        for (idx, dir) in ordered_runs.into_iter().enumerate() {
            check_cancelled(tracker.cancel_flag())?;
            let (shards, extra_lexicon) = if stale.groups.is_empty() {
                let run_hours = (dir.through - dir.start.first + 1).max(0) as usize;
                tracker.advance_hours(run_hours);
                (Vec::new(), None)
            } else {
                rebuild_run(src, &dir, committed.as_ref(), &facts, &stale, chunk_hours, codec, &tracker)?
            };
            check_cancelled(tracker.cancel_flag())?;
            writer.append_rebuilt_run(src, &dir, |decl| stale.keep_form(decl), shards, extra_lexicon)?;
            let is_last = idx + 1 == run_count;
            let need_publish = is_last || stale.any_branch_carried;
            if need_publish {
                check_cancelled(tracker.cancel_flag())?;
                writer.finish_rebuilt()?;
            }
            if !is_last && stale.any_branch_carried {
                committed = Some(open_committed()?);
            }
        }
    }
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

struct ColStream {
    kind: ColumnKind,
    entries: Vec<EpochEntry>,
    next_entry: usize,
    epoch: Option<Epoch>,
    pos: usize,
    prev_last: Option<Hour>,
}

impl ColStream {
    fn open(file: &RecordingFile, tdir: &TableDir, col_idx: usize) -> io::Result<Self> {
        let col = &tdir.columns[col_idx];
        let kind = tdir.spec.columns[col_idx].kind;
        let mut entries = Vec::new();
        for yr in col.years.iter().flatten() {
            entries.extend(file.year_page(yr).map_err(io::Error::from)?.epochs);
        }
        entries.extend(col.recent.iter().cloned());
        entries.sort_by_key(|e| e.first);
        entries.dedup_by_key(|e| e.first);
        Ok(Self { kind, entries, next_entry: 0, epoch: None, pos: 0, prev_last: None })
    }

    fn open_from(file: &RecordingFile, dir: &RunDir, tdir: &TableDir, col_idx: usize, min_hour: Hour) -> io::Result<Self> {
        let col = &tdir.columns[col_idx];
        let kind = tdir.spec.columns[col_idx].kind;
        let mut entries = Vec::new();
        let need_years = col.recent.first().is_none_or(|e| e.first > min_hour);
        if need_years && !col.years.is_empty() {
            let start_yr = dir.year(min_hour).saturating_sub(1) as usize;
            let lo = start_yr.min(col.years.len());
            for yr in col.years[lo..].iter().flatten() {
                let page = file.year_page(yr).map_err(io::Error::from)?;
                entries.extend(page.epochs.into_iter().filter(|e| e.last >= min_hour));
            }
            if entries.is_empty() && lo > 0 {
                for yr in col.years[..lo].iter().rev().flatten() {
                    let page = file.year_page(yr).map_err(io::Error::from)?;
                    let matched: Vec<EpochEntry> = page.epochs.into_iter().filter(|e| e.last >= min_hour).collect();
                    if !matched.is_empty() {
                        entries.extend(matched);
                        break;
                    }
                }
            }
        }
        entries.extend(col.recent.iter().filter(|e| e.last >= min_hour).cloned());
        entries.sort_by_key(|e| e.first);
        entries.dedup_by_key(|e| e.first);
        Ok(Self { kind, entries, next_entry: 0, epoch: None, pos: 0, prev_last: None })
    }

    fn ensure_epoch(&mut self, file: &RecordingFile, hour: Hour) -> io::Result<(bool, bool)> {
        let need_new = match &self.epoch {
            None => true,
            Some(ep) => hour > ep.last,
        };
        let mut non_overlapping_snap = false;
        if need_new {
            if let Some(ep) = self.epoch.take() {
                self.prev_last = Some(ep.last);
            }
            while self.next_entry < self.entries.len() && self.entries[self.next_entry].last < hour {
                self.next_entry += 1;
            }
            if self.next_entry < self.entries.len() && self.entries[self.next_entry].first <= hour {
                let entry = &self.entries[self.next_entry];
                let ep = file.epoch(entry, entry.chunks()).map_err(io::Error::from)?;
                if let Some(prev) = self.prev_last
                    && prev < ep.first
                    && ep.first == hour
                {
                    non_overlapping_snap = true;
                }
                self.pos = ep.through(hour - 1);
                self.epoch = Some(ep);
                self.next_entry += 1;
            }
        }
        Ok((self.epoch.is_some(), non_overlapping_snap))
    }

    fn drain_range(&mut self, file: &RecordingFile, chunk_first: Hour, range_first: Hour, chunk_last: Hour, mut f: impl FnMut(u16, u32, FCell<'_>)) -> io::Result<()> {
        if range_first > chunk_last {
            return Ok(());
        }
        let mut cursor = range_first;
        while cursor <= chunk_last {
            if let Some(ep) = &self.epoch
                && cursor > ep.last
            {
                self.prev_last = Some(ep.last);
                self.epoch = None;
            }
            if self.epoch.is_none() {
                while self.next_entry < self.entries.len() && self.entries[self.next_entry].last < cursor {
                    self.next_entry += 1;
                }
                if self.next_entry >= self.entries.len() || self.entries[self.next_entry].first > chunk_last {
                    break;
                }
                let entry = &self.entries[self.next_entry];
                let ep = file.epoch(entry, entry.chunks()).map_err(io::Error::from)?;
                if let Some(prev) = self.prev_last
                    && prev < ep.first
                    && ep.first >= cursor
                    && ep.first <= chunk_last
                {
                    let off = (ep.first - chunk_first) as u16;
                    for ord in 0..ep.keys() as u32 {
                        f(off, ord, ep.snapshot_cell(ord));
                    }
                }
                self.pos = ep.through(cursor - 1);
                self.epoch = Some(ep);
                self.next_entry += 1;
            }
            let ep = self.epoch.as_ref().expect("epoch present");
            while self.pos < ep.changes.len() && ep.changes.hours[self.pos] < cursor {
                self.pos += 1;
            }
            while self.pos < ep.changes.len() {
                let h = ep.changes.hours[self.pos];
                if h > chunk_last {
                    break;
                }
                let (_, ord, cell) = ep.change(self.pos);
                self.pos += 1;
                f((h - chunk_first) as u16, ord, cell);
            }
            if ep.last >= chunk_last {
                break;
            }
            cursor = ep.last + 1;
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
}

#[derive(Clone)]
enum KeyLookup {
    Dense(Arc<Vec<u128>>),
    Sparse {
        total_len: usize,
        blocks: Arc<Vec<(u32, Arc<Vec<u128>>)>>,
    },
}

impl KeyLookup {
    fn len(&self) -> usize {
        match self {
            KeyLookup::Dense(keys) => keys.len(),
            KeyLookup::Sparse { total_len, .. } => *total_len,
        }
    }

    #[inline]
    fn get(&self, ord: u32) -> u128 {
        match self {
            KeyLookup::Dense(keys) => keys[ord as usize],
            KeyLookup::Sparse { blocks, .. } => {
                let idx = blocks.partition_point(|(first, _)| *first <= ord) - 1;
                let (first, slice) = &blocks[idx];
                slice[(ord - *first) as usize]
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct SparseKeyCache {
    blocks: std::sync::Mutex<HashMap<(RecordedTable, u32), Arc<Vec<u128>>>>,
}

impl SparseKeyCache {
    pub(crate) fn remove_table(&self, target: RecordedTable) {
        self.blocks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|&(table, _), _| table != target);
    }

    fn resolve(
        &self,
        src: &RecordingFile,
        tdir: &TableDir,
        table: RecordedTable,
        ords: &[u32],
    ) -> io::Result<KeyLookup> {
        let total_len = tdir.keys as usize;
        if ords.is_empty() || tdir.key_blocks.is_empty() {
            return Ok(KeyLookup::Sparse { total_len, blocks: Arc::new(Vec::new()) });
        }
        let mut needed: Vec<usize> = Vec::new();
        for &ord in ords {
            let idx = tdir.key_blocks.partition_point(|b| b.first <= ord).saturating_sub(1);
            if needed.last() != Some(&idx) {
                needed.push(idx);
            }
        }
        needed.sort_unstable();
        needed.dedup();
        let mut resolved = Vec::with_capacity(needed.len());
        for idx in needed {
            let block = &tdir.key_blocks[idx];
            let cached = self
                .blocks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&(table, block.first))
                .cloned();
            let entry = match cached {
                Some(cached) => cached,
                None => {
                    let raw = src.section(&block.extent).map_err(io::Error::from)?;
                    let (first, keys) = recording_format::keys::decode_keys(&raw).map_err(io::Error::from)?;
                    if first != block.first {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            format!("key block starts at ordinal {first}, expected {}", block.first),
                        ));
                    }
                    let arc = Arc::new(keys);
                    let mut guard = self
                        .blocks
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    Arc::clone(guard.entry((table, block.first)).or_insert(arc))
                }
            };
            resolved.push((block.first, entry));
        }
        Ok(KeyLookup::Sparse { total_len, blocks: Arc::new(resolved) })
    }
}

struct StateStream {
    tdir_idx: usize,
    keys: Option<Arc<Vec<u128>>>,
    alive: ColStream,
    slot_col: Option<ColStream>,
    read_col: Option<ColStream>,
    val_cols: Vec<(usize, ColStream)>,
    last_standing: Option<Standing>,
}

enum TableStream {
    State(Box<StateStream>),
    Log { tdir_idx: usize, cols: Vec<usize>, kinds: Vec<ColumnKind>, log: Box<LogStream>, last_standing: Option<Standing> },
    Missing,
}

enum ValChunkData {
    Numbers(Vec<(u16, u32, u8, i64)>),
    Bytes { entries: Vec<(u16, u32, u8, u32, u32)>, arena: Vec<u8> },
}

struct ValColChunk {
    col: usize,
    data: ValChunkData,
}

pub(crate) struct StateChunk {
    keys: KeyLookup,
    ord_range: Option<(u32, u32)>,
    standings: Vec<(u16, Standing)>,
    alive_events: Vec<(u16, u32, bool)>,
    slot_events: Vec<(u16, u32, u32)>,
    read_events: Vec<(u16, u32, bool)>,
    has_slot: bool,
    has_read: bool,
    val_cols: Vec<ValColChunk>,
}

enum LogColData {
    Numbers(Vec<(u8, i64)>),
    Bytes { entries: Vec<(u8, u32, u32)>, arena: Vec<u8> },
}

pub(crate) struct LogChunk {
    standings: Vec<(u16, Standing)>,
    cols: Vec<usize>,
    rows_per_hour: Vec<u32>,
    keys: Vec<u128>,
    cells: Vec<LogColData>,
}

pub(crate) enum TableChunk {
    State(StateChunk),
    Log(LogChunk),
    Missing,
}

fn push_val_cell(data: &mut ValChunkData, offset: u16, ord: u32, cell: FCell<'_>) {
    match data {
        ValChunkData::Numbers(entries) => match cell {
            FCell::Value(FValue::Number(v)) => entries.push((offset, ord, CELL_VALUE, v)),
            FCell::Missing(id) => entries.push((offset, ord, CELL_MISSING, i64::from(id.0))),
            FCell::Unrecorded => entries.push((offset, ord, CELL_UNRECORDED, 0)),
            FCell::Absent => entries.push((offset, ord, CELL_ABSENT, 0)),
            FCell::Value(FValue::Bytes(_)) => entries.push((offset, ord, CELL_UNRECORDED, 0)),
        },
        ValChunkData::Bytes { entries, arena } => match cell {
            FCell::Value(FValue::Bytes(b)) => {
                let start = arena.len() as u32;
                arena.extend_from_slice(b);
                entries.push((offset, ord, CELL_VALUE, start, b.len() as u32));
            }
            FCell::Missing(id) => entries.push((offset, ord, CELL_MISSING, id.0, 0)),
            FCell::Unrecorded => entries.push((offset, ord, CELL_UNRECORDED, 0, 0)),
            FCell::Absent => entries.push((offset, ord, CELL_ABSENT, 0, 0)),
            FCell::Value(FValue::Number(_)) => entries.push((offset, ord, CELL_UNRECORDED, 0, 0)),
        },
    }
}

fn push_log_cell(data: &mut LogColData, cell: FCell<'_>) {
    match data {
        LogColData::Numbers(entries) => match cell {
            FCell::Value(FValue::Number(v)) => entries.push((CELL_VALUE, v)),
            FCell::Missing(id) => entries.push((CELL_MISSING, i64::from(id.0))),
            FCell::Unrecorded => entries.push((CELL_UNRECORDED, 0)),
            FCell::Absent => entries.push((CELL_ABSENT, 0)),
            FCell::Value(FValue::Bytes(_)) => entries.push((CELL_UNRECORDED, 0)),
        },
        LogColData::Bytes { entries, arena } => match cell {
            FCell::Value(FValue::Bytes(b)) => {
                let start = arena.len() as u32;
                arena.extend_from_slice(b);
                entries.push((CELL_VALUE, start, b.len() as u32));
            }
            FCell::Missing(id) => entries.push((CELL_MISSING, id.0, 0)),
            FCell::Unrecorded => entries.push((CELL_UNRECORDED, 0, 0)),
            FCell::Absent => entries.push((CELL_ABSENT, 0, 0)),
            FCell::Value(FValue::Number(_)) => entries.push((CELL_UNRECORDED, 0, 0)),
        },
    }
}

fn extract_standings(tdir: &TableDir, last_standing: &mut Option<Standing>, run_first: Hour, chunk_first: Hour, chunk_last: Hour) -> Vec<(u16, Standing)> {
    let mut standings = Vec::new();
    let range_first = if chunk_first == run_first {
        let st = tdir.standings.at(run_first).unwrap_or(Standing::NotRecorded(recording_format::StringId(0)));
        standings.push((0, st));
        *last_standing = Some(st);
        chunk_first + 1
    } else {
        chunk_first
    };
    if range_first <= chunk_last {
        let runs = tdir.standings.runs();
        let mut idx = runs.partition_point(|&(h, _)| h < range_first);
        while idx < runs.len() {
            let (h, st) = runs[idx];
            if h > chunk_last {
                break;
            }
            if *last_standing != Some(st) {
                standings.push(((h - chunk_first) as u16, st));
                *last_standing = Some(st);
            }
            idx += 1;
        }
    }
    standings
}

#[derive(Clone, Copy)]
enum SnapMode {
    Prev,
    RunFirst,
    NonOverlapping(u16),
    Skip,
}

fn snap_mode_for(
    entry: &EpochEntry,
    need_prev: bool,
    prev_covered: &mut bool,
    prev_last: Option<Hour>,
    run_first: Hour,
    from: Hour,
    range_first: Hour,
    through: Hour,
) -> SnapMode {
    let prev = from - 1;
    if need_prev && !*prev_covered && entry.first <= prev && entry.last >= prev {
        *prev_covered = true;
        SnapMode::Prev
    } else if !need_prev && from == run_first && prev_last.is_none() && entry.first <= run_first {
        SnapMode::RunFirst
    } else {
        let pl = prev_last.or_else(|| (need_prev && !*prev_covered).then_some(prev));
        if pl.is_some_and(|p| p < entry.first) && entry.first >= range_first && entry.first <= through {
            SnapMode::NonOverlapping((entry.first - from) as u16)
        } else {
            SnapMode::Skip
        }
    }
}

struct AliveStreamSink<'a> {
    from: Hour,
    range_first: Hour,
    through: Hour,
    prev: Hour,
    mode: SnapMode,
    prev_bits: &'a mut Vec<bool>,
    born_ords: &'a mut Vec<u32>,
    chunk_alive: &'a mut Vec<(u16, u32, bool)>,
}

impl EpochSink for AliveStreamSink<'_> {
    fn begin(&mut self, _kind: ColumnKind, _first: Hour, _through: Hour, keys: usize, _changes: usize) -> Result<(), Refused> {
        if matches!(self.mode, SnapMode::Prev) && self.prev_bits.len() < keys {
            self.prev_bits.resize(keys, false);
        }
        Ok(())
    }

    fn snapshot(&mut self, ordinal: Ordinal, cell: FCell<'_>) -> Result<(), Refused> {
        let alive = matches!(cell, FCell::Value(FValue::Number(_)));
        match self.mode {
            SnapMode::Prev => {
                if alive {
                    let idx = ordinal as usize;
                    if self.prev_bits.len() <= idx {
                        self.prev_bits.resize(idx + 1, false);
                    }
                    self.prev_bits[idx] = true;
                }
            }
            SnapMode::RunFirst => {
                if alive {
                    self.chunk_alive.push((0, ordinal, true));
                    self.born_ords.push(ordinal);
                }
            }
            SnapMode::NonOverlapping(off) => {
                self.chunk_alive.push((off, ordinal, alive));
            }
            SnapMode::Skip => {}
        }
        Ok(())
    }

    fn snapshot_absent(&mut self, from_ord: Ordinal, count: usize) -> Result<(), Refused> {
        if let SnapMode::NonOverlapping(off) = self.mode {
            self.chunk_alive.reserve(count);
            for ord in from_ord..from_ord + count as u32 {
                self.chunk_alive.push((off, ord, false));
            }
        }
        Ok(())
    }

    fn part(&mut self, _after: Hour, _through: Hour, _changes: usize) -> Result<(), Refused> {
        Ok(())
    }

    fn change(&mut self, hour: Hour, ordinal: Ordinal, cell: FCell<'_>) -> Result<(), Refused> {
        let alive = matches!(cell, FCell::Value(FValue::Number(_)));
        if matches!(self.mode, SnapMode::Prev) && hour <= self.prev {
            let idx = ordinal as usize;
            if alive || idx < self.prev_bits.len() {
                if self.prev_bits.len() <= idx {
                    self.prev_bits.resize(idx + 1, false);
                }
                self.prev_bits[idx] = alive;
            }
        } else if hour >= self.range_first && hour <= self.through {
            self.chunk_alive.push(((hour - self.from) as u16, ordinal, alive));
        }
        Ok(())
    }

    fn end(&mut self, _last: Hour) -> Result<(), Refused> {
        Ok(())
    }
}

struct SlotStreamSink<'a> {
    from: Hour,
    range_first: Hour,
    through: Hour,
    prev: Hour,
    mode: SnapMode,
    born_ords: &'a [u32],
    born_pos: usize,
    prev_slots: &'a mut [Option<u32>],
    chunk_slot: &'a mut Vec<(u16, u32, u32)>,
}

impl SlotStreamSink<'_> {
    #[inline]
    fn match_born(&mut self, ord: u32) -> Option<usize> {
        while self.born_pos < self.born_ords.len() && self.born_ords[self.born_pos] < ord {
            self.born_pos += 1;
        }
        if self.born_pos < self.born_ords.len() && self.born_ords[self.born_pos] == ord {
            let idx = self.born_pos;
            self.born_pos += 1;
            Some(idx)
        } else {
            None
        }
    }
}

impl EpochSink for SlotStreamSink<'_> {
    fn begin(&mut self, _kind: ColumnKind, _first: Hour, _through: Hour, _keys: usize, _changes: usize) -> Result<(), Refused> {
        self.born_pos = 0;
        Ok(())
    }

    fn snapshot(&mut self, ordinal: Ordinal, cell: FCell<'_>) -> Result<(), Refused> {
        let slot = match cell {
            FCell::Value(FValue::Number(v)) => u32::try_from(v).ok(),
            _ => None,
        };
        match self.mode {
            SnapMode::Prev => {
                if let Some(bi) = self.match_born(ordinal) {
                    self.prev_slots[bi] = slot;
                }
            }
            SnapMode::RunFirst => {
                if let Some(s) = slot
                    && self.match_born(ordinal).is_some()
                {
                    self.chunk_slot.push((0, ordinal, s));
                }
            }
            SnapMode::NonOverlapping(off) => {
                if let Some(s) = slot {
                    self.chunk_slot.push((off, ordinal, s));
                }
            }
            SnapMode::Skip => {}
        }
        Ok(())
    }

    fn snapshot_absent(&mut self, _from: Ordinal, _count: usize) -> Result<(), Refused> {
        Ok(())
    }

    fn part(&mut self, _after: Hour, _through: Hour, _changes: usize) -> Result<(), Refused> {
        Ok(())
    }

    fn change(&mut self, hour: Hour, ordinal: Ordinal, cell: FCell<'_>) -> Result<(), Refused> {
        let slot = match cell {
            FCell::Value(FValue::Number(v)) => u32::try_from(v).ok(),
            _ => None,
        };
        if matches!(self.mode, SnapMode::Prev) && hour <= self.prev {
            if let Ok(bi) = self.born_ords.binary_search(&ordinal) {
                self.prev_slots[bi] = slot;
            }
        } else if hour >= self.range_first
            && hour <= self.through
            && let Some(s) = slot
        {
            self.chunk_slot.push(((hour - self.from) as u16, ordinal, s));
        }
        Ok(())
    }

    fn end(&mut self, _last: Hour) -> Result<(), Refused> {
        Ok(())
    }
}

struct ReadStreamSink<'a> {
    from: Hour,
    range_first: Hour,
    through: Hour,
    prev: Hour,
    mode: SnapMode,
    born_ords: &'a [u32],
    born_pos: usize,
    prev_reads: &'a mut [bool],
    chunk_read: &'a mut Vec<(u16, u32, bool)>,
}

impl ReadStreamSink<'_> {
    #[inline]
    fn match_born(&mut self, ord: u32) -> Option<usize> {
        while self.born_pos < self.born_ords.len() && self.born_ords[self.born_pos] < ord {
            self.born_pos += 1;
        }
        if self.born_pos < self.born_ords.len() && self.born_ords[self.born_pos] == ord {
            let idx = self.born_pos;
            self.born_pos += 1;
            Some(idx)
        } else {
            None
        }
    }
}

impl EpochSink for ReadStreamSink<'_> {
    fn begin(&mut self, _kind: ColumnKind, _first: Hour, _through: Hour, _keys: usize, _changes: usize) -> Result<(), Refused> {
        self.born_pos = 0;
        Ok(())
    }

    fn snapshot(&mut self, ordinal: Ordinal, cell: FCell<'_>) -> Result<(), Refused> {
        let flag = matches!(cell, FCell::Value(FValue::Number(1)));
        match self.mode {
            SnapMode::Prev => {
                if let Some(bi) = self.match_born(ordinal) {
                    self.prev_reads[bi] = flag;
                }
            }
            SnapMode::RunFirst => {
                if flag && self.match_born(ordinal).is_some() {
                    self.chunk_read.push((0, ordinal, true));
                }
            }
            SnapMode::NonOverlapping(off) => {
                self.chunk_read.push((off, ordinal, flag));
            }
            SnapMode::Skip => {}
        }
        Ok(())
    }

    fn snapshot_absent(&mut self, from_ord: Ordinal, count: usize) -> Result<(), Refused> {
        if let SnapMode::NonOverlapping(off) = self.mode {
            self.chunk_read.reserve(count);
            for ord in from_ord..from_ord + count as u32 {
                self.chunk_read.push((off, ord, false));
            }
        }
        Ok(())
    }

    fn part(&mut self, _after: Hour, _through: Hour, _changes: usize) -> Result<(), Refused> {
        Ok(())
    }

    fn change(&mut self, hour: Hour, ordinal: Ordinal, cell: FCell<'_>) -> Result<(), Refused> {
        let flag = matches!(cell, FCell::Value(FValue::Number(1)));
        if matches!(self.mode, SnapMode::Prev) && hour <= self.prev {
            if let Ok(bi) = self.born_ords.binary_search(&ordinal) {
                self.prev_reads[bi] = flag;
            }
        } else if hour >= self.range_first && hour <= self.through {
            self.chunk_read.push(((hour - self.from) as u16, ordinal, flag));
        }
        Ok(())
    }

    fn end(&mut self, _last: Hour) -> Result<(), Refused> {
        Ok(())
    }
}

enum PrevValStore {
    Numbers(Vec<(u8, i64)>),
    Bytes(Vec<(u8, Vec<u8>, u32)>),
}

impl PrevValStore {
    fn new(kind: ColumnKind, len: usize) -> Self {
        match kind {
            ColumnKind::Number => Self::Numbers(vec![(CELL_ABSENT, 0); len]),
            ColumnKind::Bytes => Self::Bytes(vec![(CELL_ABSENT, Vec::new(), 0); len]),
        }
    }

    #[inline]
    fn set(&mut self, idx: usize, cell: FCell<'_>) {
        match self {
            Self::Numbers(slots) => {
                slots[idx] = match cell {
                    FCell::Value(FValue::Number(v)) => (CELL_VALUE, v),
                    FCell::Missing(id) => (CELL_MISSING, i64::from(id.0)),
                    FCell::Unrecorded => (CELL_UNRECORDED, 0),
                    FCell::Absent => (CELL_ABSENT, 0),
                    FCell::Value(FValue::Bytes(_)) => (CELL_UNRECORDED, 0),
                };
            }
            Self::Bytes(slots) => {
                let slot = &mut slots[idx];
                match cell {
                    FCell::Value(FValue::Bytes(b)) => {
                        slot.0 = CELL_VALUE;
                        slot.1.clear();
                        slot.1.extend_from_slice(b);
                        slot.2 = 0;
                    }
                    FCell::Missing(id) => {
                        slot.0 = CELL_MISSING;
                        slot.1.clear();
                        slot.2 = id.0;
                    }
                    FCell::Unrecorded => {
                        slot.0 = CELL_UNRECORDED;
                        slot.1.clear();
                        slot.2 = 0;
                    }
                    FCell::Absent => {
                        slot.0 = CELL_ABSENT;
                        slot.1.clear();
                        slot.2 = 0;
                    }
                    FCell::Value(FValue::Number(_)) => {
                        slot.0 = CELL_UNRECORDED;
                        slot.1.clear();
                        slot.2 = 0;
                    }
                }
            }
        }
    }

    fn emit_into(self, born_ords: &[u32], out: &mut ValChunkData) {
        match (self, out) {
            (Self::Numbers(slots), ValChunkData::Numbers(entries)) => {
                entries.reserve(born_ords.len());
                for (&ord, (state, val)) in born_ords.iter().zip(slots) {
                    entries.push((0, ord, state, val));
                }
            }
            (Self::Bytes(slots), ValChunkData::Bytes { entries, arena }) => {
                entries.reserve(born_ords.len());
                for (&ord, (state, bytes, missing_id)) in born_ords.iter().zip(slots) {
                    if state == CELL_VALUE {
                        let start = arena.len() as u32;
                        let len = bytes.len() as u32;
                        arena.extend_from_slice(&bytes);
                        entries.push((0, ord, CELL_VALUE, start, len));
                    } else if state == CELL_MISSING {
                        entries.push((0, ord, CELL_MISSING, missing_id, 0));
                    } else {
                        entries.push((0, ord, state, 0, 0));
                    }
                }
            }
            _ => {}
        }
    }
}

struct ValStreamSink<'a> {
    from: Hour,
    range_first: Hour,
    through: Hour,
    prev: Hour,
    mode: SnapMode,
    born_ords: &'a [u32],
    born_pos: usize,
    prev_vals: Option<&'a mut PrevValStore>,
    chunk_data: &'a mut ValChunkData,
}

impl ValStreamSink<'_> {
    #[inline]
    fn match_born(&mut self, ord: u32) -> Option<usize> {
        while self.born_pos < self.born_ords.len() && self.born_ords[self.born_pos] < ord {
            self.born_pos += 1;
        }
        if self.born_pos < self.born_ords.len() && self.born_ords[self.born_pos] == ord {
            let idx = self.born_pos;
            self.born_pos += 1;
            Some(idx)
        } else {
            None
        }
    }
}

impl EpochSink for ValStreamSink<'_> {
    fn begin(&mut self, _kind: ColumnKind, _first: Hour, _through: Hour, _keys: usize, _changes: usize) -> Result<(), Refused> {
        self.born_pos = 0;
        Ok(())
    }

    fn snapshot(&mut self, ordinal: Ordinal, cell: FCell<'_>) -> Result<(), Refused> {
        match self.mode {
            SnapMode::Prev => {
                if let Some(bi) = self.match_born(ordinal)
                    && let Some(store) = self.prev_vals.as_deref_mut()
                {
                    store.set(bi, cell);
                }
            }
            SnapMode::RunFirst => {
                if self.match_born(ordinal).is_some() {
                    push_val_cell(self.chunk_data, 0, ordinal, cell);
                }
            }
            SnapMode::NonOverlapping(off) => {
                push_val_cell(self.chunk_data, off, ordinal, cell);
            }
            SnapMode::Skip => {}
        }
        Ok(())
    }

    fn snapshot_absent(&mut self, from_ord: Ordinal, count: usize) -> Result<(), Refused> {
        if let SnapMode::NonOverlapping(off) = self.mode {
            for ord in from_ord..from_ord + count as u32 {
                push_val_cell(self.chunk_data, off, ord, FCell::Absent);
            }
        }
        Ok(())
    }

    fn part(&mut self, _after: Hour, _through: Hour, _changes: usize) -> Result<(), Refused> {
        Ok(())
    }

    fn change(&mut self, hour: Hour, ordinal: Ordinal, cell: FCell<'_>) -> Result<(), Refused> {
        if matches!(self.mode, SnapMode::Prev) && hour <= self.prev {
            if let Ok(bi) = self.born_ords.binary_search(&ordinal)
                && let Some(store) = self.prev_vals.as_deref_mut()
            {
                store.set(bi, cell);
            }
        } else if hour >= self.range_first && hour <= self.through {
            push_val_cell(self.chunk_data, (hour - self.from) as u16, ordinal, cell);
        }
        Ok(())
    }

    fn end(&mut self, _last: Hour) -> Result<(), Refused> {
        Ok(())
    }
}

impl TableStream {
    fn open_one(
        src: &RecordingFile,
        dir: &RunDir,
        table: RecordedTable,
        cols: &[usize],
        min_hour: Option<Hour>,
        keys: Option<Arc<Vec<u128>>>,
    ) -> io::Result<TableStream> {
        let tid = TableId::from(table);
        let Some(tdir_idx) = dir.tables.iter().position(|t| t.spec.table == tid) else {
            return Ok(TableStream::Missing);
        };
        let tdir = &dir.tables[tdir_idx];
        if LOGS.contains(&table) {
            let kinds: Vec<ColumnKind> = cols
                .iter()
                .map(|&c| {
                    tdir.spec
                        .column(Field::Value(c as u16))
                        .map_or_else(|| ColumnKind::of(table.schema()[c]), |ci| tdir.spec.columns[ci].kind)
                })
                .collect();
            let mut log = LogStream::new(tdir);
            if let Some(mh) = min_hour {
                log.blocks.retain(|b| b.last >= mh);
            }
            Ok(TableStream::Log { tdir_idx, cols: cols.to_vec(), kinds, log: Box::new(log), last_standing: None })
        } else {
            let keys = match keys {
                Some(cached) => Some(cached),
                None => Some(Arc::new(src.keys(tdir).map_err(io::Error::from)?.keys().to_vec())),
            };
            let open_col = |ci: usize| match min_hour {
                Some(mh) => ColStream::open_from(src, dir, tdir, ci, mh),
                None => ColStream::open(src, tdir, ci),
            };
            let alive_idx = tdir.spec.column(Field::Alive).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, format!("{table:?} has no alive column")))?;
            let alive = open_col(alive_idx)?;
            let slot_col = tdir.spec.column(Field::Slot).map(open_col).transpose()?;
            let read_col = tdir.spec.column(Field::Read).map(open_col).transpose()?;
            let mut val_cols = Vec::with_capacity(cols.len());
            for &c in cols {
                if let Some(ci) = tdir.spec.column(Field::Value(c as u16)) {
                    val_cols.push((c, open_col(ci)?));
                }
            }
            Ok(TableStream::State(Box::new(StateStream {
                tdir_idx,
                keys,
                alive,
                slot_col,
                read_col,
                val_cols,
                last_standing: None,
            })))
        }
    }

    fn open_one_sparse(
        src: &RecordingFile,
        dir: &RunDir,
        table: RecordedTable,
        cols: &[usize],
        min_hour: Hour,
    ) -> io::Result<TableStream> {
        let tid = TableId::from(table);
        let Some(tdir_idx) = dir.tables.iter().position(|t| t.spec.table == tid) else {
            return Ok(TableStream::Missing);
        };
        let tdir = &dir.tables[tdir_idx];
        if LOGS.contains(&table) {
            return Self::open_one(src, dir, table, cols, Some(min_hour), None);
        }
        let open_col = |ci: usize| ColStream::open_from(src, dir, tdir, ci, min_hour);
        let alive_idx = tdir.spec.column(Field::Alive).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, format!("{table:?} has no alive column")))?;
        let alive = open_col(alive_idx)?;
        let slot_col = tdir.spec.column(Field::Slot).map(open_col).transpose()?;
        let read_col = tdir.spec.column(Field::Read).map(open_col).transpose()?;
        let mut val_cols = Vec::with_capacity(cols.len());
        for &c in cols {
            if let Some(ci) = tdir.spec.column(Field::Value(c as u16)) {
                val_cols.push((c, open_col(ci)?));
            }
        }
        Ok(TableStream::State(Box::new(StateStream {
            tdir_idx,
            keys: None,
            alive,
            slot_col,
            read_col,
            val_cols,
            last_standing: None,
        })))
    }

    fn extract_prev_and_chunk_sparse(
        &mut self,
        file: &RecordingFile,
        dir: &RunDir,
        table: RecordedTable,
        run_first: Hour,
        from: Hour,
        through: Hour,
        need_prev: bool,
        keys_cache: &SparseKeyCache,
    ) -> io::Result<(Option<TableChunk>, TableChunk)> {
        match self {
            TableStream::Missing => Ok((need_prev.then_some(TableChunk::Missing), TableChunk::Missing)),
            TableStream::Log { .. } => {
                let prev = if need_prev {
                    Some(self.extract_prev_state(file, dir, from - 1)?)
                } else {
                    None
                };
                let chunk = self.extract_chunk(file, dir, run_first, from, through)?;
                Ok((prev, chunk))
            }
            TableStream::State(st) => {
                let tdir = &dir.tables[st.tdir_idx];
                let prev = from - 1;
                let min_hour = if need_prev { prev } else { from };

                let prev_standing = if need_prev {
                    let s = tdir.standings.at(prev).unwrap_or(Standing::NotRecorded(recording_format::StringId(0)));
                    st.last_standing = Some(s);
                    Some(s)
                } else {
                    None
                };
                let chunk_standings = extract_standings(tdir, &mut st.last_standing, run_first, from, through);

                let mut prev_alive = Vec::new();
                let mut chunk_alive = Vec::new();
                let mut born_ords: Vec<u32> = Vec::new();
                let range_first = if !need_prev && from == run_first { from + 1 } else { from };

                {
                    let mut prev_bits: Vec<bool> = Vec::new();
                    let mut prev_covered = false;
                    let mut prev_last: Option<Hour> = None;
                    for entry in &st.alive.entries {
                        if entry.first > through {
                            break;
                        }
                        if entry.last < min_hour {
                            continue;
                        }
                        let mode = snap_mode_for(entry, need_prev, &mut prev_covered, prev_last, run_first, from, range_first, through);
                        let mut sink = AliveStreamSink {
                            from,
                            range_first,
                            through,
                            prev,
                            mode,
                            prev_bits: &mut prev_bits,
                            born_ords: &mut born_ords,
                            chunk_alive: &mut chunk_alive,
                        };
                        file.epoch_into_upto(entry, through, &mut sink).map_err(io::Error::from)?;
                        prev_last = Some(entry.last);
                    }
                    if need_prev && prev_covered {
                        for (ord, &alive) in prev_bits.iter().enumerate() {
                            if alive {
                                let ord = ord as u32;
                                prev_alive.push((0, ord, true));
                                born_ords.push(ord);
                            }
                        }
                    }
                }

                let mut prev_slot = Vec::new();
                let mut chunk_slot = Vec::new();
                if let Some(sc) = st.slot_col.as_mut() {
                    let mut prev_slots = if need_prev { vec![None; born_ords.len()] } else { Vec::new() };
                    let mut prev_covered = false;
                    let mut prev_last: Option<Hour> = None;
                    for entry in &sc.entries {
                        if entry.first > through {
                            break;
                        }
                        if entry.last < min_hour {
                            continue;
                        }
                        let mode = snap_mode_for(entry, need_prev, &mut prev_covered, prev_last, run_first, from, range_first, through);
                        let mut sink = SlotStreamSink {
                            from,
                            range_first,
                            through,
                            prev,
                            mode,
                            born_ords: &born_ords,
                            born_pos: 0,
                            prev_slots: &mut prev_slots,
                            chunk_slot: &mut chunk_slot,
                        };
                        file.epoch_into_upto(entry, through, &mut sink).map_err(io::Error::from)?;
                        prev_last = Some(entry.last);
                    }
                    if need_prev && prev_covered {
                        for (&ord, slot) in born_ords.iter().zip(prev_slots) {
                            if let Some(s) = slot {
                                prev_slot.push((0, ord, s));
                            }
                        }
                    }
                }

                let mut needed_ords: Vec<u32> = Vec::with_capacity(born_ords.len() + chunk_alive.len() + chunk_slot.len());
                let mut min_ord = u32::MAX;
                let mut max_ord = 0u32;
                let mut track = |ord: u32| {
                    needed_ords.push(ord);
                    if ord < min_ord {
                        min_ord = ord;
                    }
                    if ord > max_ord {
                        max_ord = ord;
                    }
                };
                for &(_, ord, alive) in &prev_alive {
                    if alive {
                        track(ord);
                    }
                }
                for &(_, ord, alive) in &chunk_alive {
                    if alive {
                        track(ord);
                    }
                }
                for &(_, ord, _) in &chunk_slot {
                    track(ord);
                }
                let ord_range = (min_ord <= max_ord).then_some((min_ord, max_ord));
                let keys = keys_cache.resolve(file, tdir, table, &needed_ords)?;
                drop(needed_ords);

                let mut prev_read = Vec::new();
                let mut chunk_read = Vec::new();
                if let Some(rc) = st.read_col.as_mut() {
                    let mut prev_reads = if need_prev { vec![false; born_ords.len()] } else { Vec::new() };
                    let mut prev_covered = false;
                    let mut prev_last: Option<Hour> = None;
                    for entry in &rc.entries {
                        if entry.first > through {
                            break;
                        }
                        if entry.last < min_hour {
                            continue;
                        }
                        let mode = snap_mode_for(entry, need_prev, &mut prev_covered, prev_last, run_first, from, range_first, through);
                        let mut sink = ReadStreamSink {
                            from,
                            range_first,
                            through,
                            prev,
                            mode,
                            born_ords: &born_ords,
                            born_pos: 0,
                            prev_reads: &mut prev_reads,
                            chunk_read: &mut chunk_read,
                        };
                        file.epoch_into_upto(entry, through, &mut sink).map_err(io::Error::from)?;
                        prev_last = Some(entry.last);
                    }
                    if need_prev && prev_covered {
                        for (&ord, flag) in born_ords.iter().zip(prev_reads) {
                            if flag {
                                prev_read.push((0, ord, true));
                            }
                        }
                    }
                }

                let mut prev_val_cols = Vec::with_capacity(if need_prev { st.val_cols.len() } else { 0 });
                let mut chunk_val_cols = Vec::with_capacity(st.val_cols.len());
                for (col, cs) in &mut st.val_cols {
                    let mut chunk_data = match cs.kind {
                        ColumnKind::Number => ValChunkData::Numbers(Vec::new()),
                        ColumnKind::Bytes => ValChunkData::Bytes { entries: Vec::new(), arena: Vec::new() },
                    };
                    let mut prev_store = need_prev.then(|| PrevValStore::new(cs.kind, born_ords.len()));
                    let mut prev_covered = false;
                    let mut prev_last: Option<Hour> = None;
                    for entry in &cs.entries {
                        if entry.first > through {
                            break;
                        }
                        if entry.last < min_hour {
                            continue;
                        }
                        let mode = snap_mode_for(entry, need_prev, &mut prev_covered, prev_last, run_first, from, range_first, through);
                        let mut sink = ValStreamSink {
                            from,
                            range_first,
                            through,
                            prev,
                            mode,
                            born_ords: &born_ords,
                            born_pos: 0,
                            prev_vals: prev_store.as_mut(),
                            chunk_data: &mut chunk_data,
                        };
                        file.epoch_into_upto(entry, through, &mut sink).map_err(io::Error::from)?;
                        prev_last = Some(entry.last);
                    }
                    if need_prev {
                        let mut prev_data = match cs.kind {
                            ColumnKind::Number => ValChunkData::Numbers(Vec::new()),
                            ColumnKind::Bytes => ValChunkData::Bytes { entries: Vec::new(), arena: Vec::new() },
                        };
                        if prev_covered
                            && let Some(store) = prev_store
                        {
                            store.emit_into(&born_ords, &mut prev_data);
                        }
                        prev_val_cols.push(ValColChunk { col: *col, data: prev_data });
                    }
                    chunk_val_cols.push(ValColChunk { col: *col, data: chunk_data });
                }

                let prev_chunk = need_prev.then(|| {
                    TableChunk::State(StateChunk {
                        keys: keys.clone(),
                        ord_range,
                        standings: vec![(0, prev_standing.expect("prev standing"))],
                        alive_events: prev_alive,
                        slot_events: prev_slot,
                        read_events: prev_read,
                        has_slot: st.slot_col.is_some(),
                        has_read: st.read_col.is_some(),
                        val_cols: prev_val_cols,
                    })
                });
                let chunk = TableChunk::State(StateChunk {
                    keys,
                    ord_range,
                    standings: chunk_standings,
                    alive_events: chunk_alive,
                    slot_events: chunk_slot,
                    read_events: chunk_read,
                    has_slot: st.slot_col.is_some(),
                    has_read: st.read_col.is_some(),
                    val_cols: chunk_val_cols,
                });
                Ok((prev_chunk, chunk))
            }
        }
    }

    fn extract_prev_state(&mut self, file: &RecordingFile, dir: &RunDir, prev: Hour) -> io::Result<TableChunk> {
        match self {
            TableStream::Missing => Ok(TableChunk::Missing),
            TableStream::State(st) => {
                let tdir = &dir.tables[st.tdir_idx];
                let prev_standing = tdir.standings.at(prev).unwrap_or(Standing::NotRecorded(recording_format::StringId(0)));
                st.last_standing = Some(prev_standing);
                let mut alive_events = Vec::new();
                let mut slot_events = Vec::new();
                let mut read_events = Vec::new();
                let mut val_cols: Vec<ValColChunk> = st
                    .val_cols
                    .iter()
                    .map(|(col, cs)| ValColChunk {
                        col: *col,
                        data: match cs.kind {
                            ColumnKind::Number => ValChunkData::Numbers(Vec::new()),
                            ColumnKind::Bytes => ValChunkData::Bytes { entries: Vec::new(), arena: Vec::new() },
                        },
                    })
                    .collect();

                let (has_alive, _) = st.alive.ensure_epoch(file, prev)?;
                if !has_alive {
                    st.alive.prev_last = Some(prev);
                }
                let has_slot = match st.slot_col.as_mut() {
                    Some(sc) => {
                        let ok = sc.ensure_epoch(file, prev)?.0;
                        if !ok {
                            sc.prev_last = Some(prev);
                        }
                        ok
                    }
                    None => false,
                };
                let has_read = match st.read_col.as_mut() {
                    Some(rc) => {
                        let ok = rc.ensure_epoch(file, prev)?.0;
                        if !ok {
                            rc.prev_last = Some(prev);
                        }
                        ok
                    }
                    None => false,
                };
                let mut born_ords = Vec::new();
                if has_alive {
                    let ep = st.alive.epoch.as_ref().expect("alive epoch");
                    let alive_col = ep.column_at(prev);
                    st.alive.pos = ep.through(prev);
                    let slot_col_vals = has_slot.then(|| {
                        let sc = st.slot_col.as_mut().expect("slot col");
                        let sep = sc.epoch.as_ref().expect("slot epoch");
                        let col = sep.column_at(prev);
                        sc.pos = sep.through(prev);
                        (sep, col)
                    });
                    let read_col_vals = has_read.then(|| {
                        let rc = st.read_col.as_mut().expect("read col");
                        let rep = rc.epoch.as_ref().expect("read epoch");
                        let col = rep.column_at(prev);
                        rc.pos = rep.through(prev);
                        (rep, col)
                    });
                    for ord in 0..alive_col.len() as u32 {
                        if matches!(alive_col.get(ord, ep), FCell::Value(FValue::Number(_))) {
                            alive_events.push((0, ord, true));
                            if let Some((sep, ref scol)) = slot_col_vals
                                && let FCell::Value(FValue::Number(v)) = scol.get(ord, sep)
                                && let Ok(slot) = u32::try_from(v)
                            {
                                slot_events.push((0, ord, slot));
                            }
                            if let Some((rep, ref rcol)) = read_col_vals
                                && matches!(rcol.get(ord, rep), FCell::Value(FValue::Number(1)))
                            {
                                read_events.push((0, ord, true));
                            }
                            born_ords.push(ord);
                        }
                    }
                }
                for ((_, cs), out) in st.val_cols.iter_mut().zip(&mut val_cols) {
                    if cs.ensure_epoch(file, prev)?.0 {
                        let ep = cs.epoch.as_ref().expect("val epoch");
                        let vcol = ep.column_at(prev);
                        cs.pos = ep.through(prev);
                        for &ord in &born_ords {
                            push_val_cell(&mut out.data, 0, ord, vcol.get(ord, ep));
                        }
                    } else {
                        cs.prev_last = Some(prev);
                    }
                }
                Ok(TableChunk::State(StateChunk {
                    keys: KeyLookup::Dense(Arc::clone(st.keys.as_ref().expect("dense keys"))),
                    ord_range: None,
                    standings: vec![(0, prev_standing)],
                    alive_events,
                    slot_events,
                    read_events,
                    has_slot: st.slot_col.is_some(),
                    has_read: st.read_col.is_some(),
                    val_cols,
                }))
            }
            TableStream::Log { tdir_idx, cols, kinds, log, last_standing } => {
                let tdir = &dir.tables[*tdir_idx];
                let prev_standing = tdir.standings.at(prev).unwrap_or(Standing::NotRecorded(recording_format::StringId(0)));
                *last_standing = Some(prev_standing);
                let mut rows_per_hour = Vec::with_capacity(2);
                let mut keys = Vec::new();
                let mut cells: Vec<LogColData> = kinds
                    .iter()
                    .map(|kind| match kind {
                        ColumnKind::Number => LogColData::Numbers(Vec::new()),
                        ColumnKind::Bytes => LogColData::Bytes { entries: Vec::new(), arena: Vec::new() },
                    })
                    .collect();
                rows_per_hour.push(0);
                loop {
                    if log.cur.is_none() {
                        while log.next_block < log.blocks.len() && log.blocks[log.next_block].last < prev {
                            log.next_block += 1;
                        }
                        if log.next_block < log.blocks.len() && log.blocks[log.next_block].first <= prev {
                            let rows = file.log_rows(&log.blocks[log.next_block]).map_err(io::Error::from)?;
                            log.pos = rows.born.partition_point(|&b| b < prev);
                            log.cur = Some(rows);
                            log.next_block += 1;
                        } else {
                            break;
                        }
                    }
                    let Some(rows) = log.cur.as_ref() else { break };
                    while log.pos < rows.rows() && rows.born[log.pos] == prev {
                        let row_idx = log.pos;
                        log.pos += 1;
                        keys.push(rows.keys[row_idx]);
                        for (&c, out) in cols.iter().zip(&mut cells) {
                            let cell = if c < rows.fields.len() { rows.cell(row_idx, c) } else { FCell::Unrecorded };
                            push_log_cell(out, cell);
                        }
                    }
                    if log.pos >= rows.rows() {
                        log.cur = None;
                    } else {
                        break;
                    }
                }
                rows_per_hour.push(keys.len() as u32);
                Ok(TableChunk::Log(LogChunk { standings: vec![(0, prev_standing)], cols: cols.clone(), rows_per_hour, keys, cells }))
            }
        }
    }

    fn extract_chunk(&mut self, file: &RecordingFile, dir: &RunDir, run_first: Hour, chunk_first: Hour, chunk_last: Hour) -> io::Result<TableChunk> {
        let len = (chunk_last - chunk_first + 1).max(0) as usize;
        match self {
            TableStream::Missing => Ok(TableChunk::Missing),
            TableStream::State(st) => {
                let tdir = &dir.tables[st.tdir_idx];
                let standings = extract_standings(tdir, &mut st.last_standing, run_first, chunk_first, chunk_last);
                let mut alive_events = Vec::new();
                let mut slot_events = Vec::new();
                let mut read_events = Vec::new();
                let mut val_cols: Vec<ValColChunk> = st
                    .val_cols
                    .iter()
                    .map(|(col, cs)| ValColChunk {
                        col: *col,
                        data: match cs.kind {
                            ColumnKind::Number => ValChunkData::Numbers(Vec::new()),
                            ColumnKind::Bytes => ValChunkData::Bytes { entries: Vec::new(), arena: Vec::new() },
                        },
                    })
                    .collect();

                let range_first = if chunk_first == run_first {
                    let hour = run_first;
                    let (has_alive, _) = st.alive.ensure_epoch(file, hour)?;
                    let has_slot = match st.slot_col.as_mut() {
                        Some(sc) => sc.ensure_epoch(file, hour)?.0,
                        None => false,
                    };
                    let has_read = match st.read_col.as_mut() {
                        Some(rc) => rc.ensure_epoch(file, hour)?.0,
                        None => false,
                    };
                    let mut born_ords = Vec::new();
                    if has_alive {
                        let ep = st.alive.epoch.as_ref().expect("alive epoch");
                        let slot_ep = has_slot.then(|| st.slot_col.as_ref().expect("slot col").epoch.as_ref().expect("slot epoch"));
                        let read_ep = has_read.then(|| st.read_col.as_ref().expect("read col").epoch.as_ref().expect("read epoch"));
                        for ord in 0..ep.keys() as u32 {
                            if matches!(ep.snapshot_cell(ord), FCell::Value(FValue::Number(_))) {
                                alive_events.push((0, ord, true));
                                if let Some(sep) = slot_ep
                                    && let FCell::Value(FValue::Number(v)) = sep.snapshot_cell(ord)
                                    && let Ok(slot) = u32::try_from(v)
                                {
                                    slot_events.push((0, ord, slot));
                                }
                                if let Some(rep) = read_ep
                                    && matches!(rep.snapshot_cell(ord), FCell::Value(FValue::Number(1)))
                                {
                                    read_events.push((0, ord, true));
                                }
                                born_ords.push(ord);
                            }
                        }
                    }
                    for ((_, cs), out) in st.val_cols.iter_mut().zip(&mut val_cols) {
                        if cs.ensure_epoch(file, hour)?.0 {
                            let ep = cs.epoch.as_ref().expect("val epoch");
                            for &ord in &born_ords {
                                push_val_cell(&mut out.data, 0, ord, ep.snapshot_cell(ord));
                            }
                        }
                    }
                    chunk_first + 1
                } else {
                    chunk_first
                };

                if range_first <= chunk_last {
                    st.alive.drain_range(file, chunk_first, range_first, chunk_last, |off, ord, cell| {
                        alive_events.push((off, ord, matches!(cell, FCell::Value(FValue::Number(_)))));
                    })?;
                    if let Some(sc) = st.slot_col.as_mut() {
                        sc.drain_range(file, chunk_first, range_first, chunk_last, |off, ord, cell| {
                            if let FCell::Value(FValue::Number(v)) = cell
                                && let Ok(slot) = u32::try_from(v)
                            {
                                slot_events.push((off, ord, slot));
                            }
                        })?;
                    }
                    if let Some(rc) = st.read_col.as_mut() {
                        rc.drain_range(file, chunk_first, range_first, chunk_last, |off, ord, cell| {
                            read_events.push((off, ord, matches!(cell, FCell::Value(FValue::Number(1)))));
                        })?;
                    }
                    for ((_, cs), out) in st.val_cols.iter_mut().zip(&mut val_cols) {
                        cs.drain_range(file, chunk_first, range_first, chunk_last, |off, ord, cell| {
                            push_val_cell(&mut out.data, off, ord, cell);
                        })?;
                    }
                }
                Ok(TableChunk::State(StateChunk {
                    keys: KeyLookup::Dense(Arc::clone(st.keys.as_ref().expect("dense keys"))),
                    ord_range: None,
                    standings,
                    alive_events,
                    slot_events,
                    read_events,
                    has_slot: st.slot_col.is_some(),
                    has_read: st.read_col.is_some(),
                    val_cols,
                }))
            }
            TableStream::Log { tdir_idx, cols, kinds, log, last_standing, .. } => {
                let tdir = &dir.tables[*tdir_idx];
                let standings = extract_standings(tdir, last_standing, run_first, chunk_first, chunk_last);
                let mut rows_per_hour = Vec::with_capacity(len + 1);
                let mut keys = Vec::new();
                let mut cells: Vec<LogColData> = kinds
                    .iter()
                    .map(|kind| match kind {
                        ColumnKind::Number => LogColData::Numbers(Vec::new()),
                        ColumnKind::Bytes => LogColData::Bytes { entries: Vec::new(), arena: Vec::new() },
                    })
                    .collect();
                rows_per_hour.push(0);

                for offset in 0..len {
                    let hour = chunk_first + offset as i32;
                    loop {
                        if log.cur.is_none() {
                            while log.next_block < log.blocks.len() && log.blocks[log.next_block].last < hour {
                                log.next_block += 1;
                            }
                            if log.next_block < log.blocks.len() && log.blocks[log.next_block].first <= hour {
                                let rows = file.log_rows(&log.blocks[log.next_block]).map_err(io::Error::from)?;
                                log.pos = rows.born.partition_point(|&b| b < hour);
                                log.cur = Some(rows);
                                log.next_block += 1;
                            } else {
                                break;
                            }
                        }
                        let Some(rows) = log.cur.as_ref() else { break };
                        while log.pos < rows.rows() && rows.born[log.pos] == hour {
                            let row_idx = log.pos;
                            log.pos += 1;
                            keys.push(rows.keys[row_idx]);
                            for (&c, out) in cols.iter().zip(&mut cells) {
                                let cell = if c < rows.fields.len() { rows.cell(row_idx, c) } else { FCell::Unrecorded };
                                push_log_cell(out, cell);
                            }
                        }
                        if log.pos >= rows.rows() {
                            log.cur = None;
                        } else {
                            break;
                        }
                    }
                    rows_per_hour.push(keys.len() as u32);
                }

                Ok(TableChunk::Log(LogChunk { standings, cols: cols.clone(), rows_per_hour, keys, cells }))
            }
        }
    }
}

fn standing_to_status(store: &mut Store, lexicon: &Lexicon, st: Standing) -> io::Result<Status> {
    Ok(match st {
        Standing::Complete => Status::Complete,
        Standing::Truncated { missing } => Status::Truncated { missing },
        Standing::NotRecorded(_) | Standing::Withheld(_) => Status::NotRecorded,
        Standing::Unavailable(id) => Status::Unavailable { reason: store.intern(lexicon.get(id).unwrap_or_default().as_bytes())? },
    })
}

fn num_to_store(kind: Stored, state: u8, num: i64) -> Option<SValue<'static>> {
    let is_opt = matches!(kind, Stored::OptionalI32 | Stored::OptionalU32 | Stored::OptionalI64 | Stored::OptionalU64);
    match state {
        CELL_ABSENT => None,
        CELL_UNRECORDED => Some(SValue::Unrecorded),
        CELL_MISSING => Some(if is_opt { SValue::Missing } else { SValue::Unrecorded }),
        CELL_VALUE => {
            if matches!(kind, Stored::OptionalI32 | Stored::OptionalU32) && num == OPTIONAL_NONE {
                Some(SValue::Missing)
            } else if matches!(kind, Stored::OptionalI32 | Stored::OptionalU32) {
                Some(SValue::Number(u64::from(num as u32)))
            } else {
                Some(SValue::Number(num as u64))
            }
        }
        _ => None,
    }
}

fn bytes_to_store<'a>(store: &mut Store, kind: Stored, state: u8, bytes: &'a [u8]) -> io::Result<Option<SValue<'a>>> {
    let is_opt = matches!(kind, Stored::OptionalI32 | Stored::OptionalU32 | Stored::OptionalI64 | Stored::OptionalU64);
    Ok(match state {
        CELL_ABSENT => None,
        CELL_UNRECORDED => Some(SValue::Unrecorded),
        CELL_MISSING => Some(if is_opt { SValue::Missing } else { SValue::Unrecorded }),
        CELL_VALUE => match kind {
            Stored::Bytes => Some(SValue::Text(store.intern(bytes)?)),
            Stored::U32List | Stored::U64List | Stored::Opaque => Some(SValue::List(bytes)),
            Stored::OptionalI64 | Stored::OptionalU64 => match bytes.len() {
                0 => Some(SValue::Missing),
                8 => Some(SValue::Number(u64::from_le_bytes(bytes.try_into().expect("eight bytes")))),
                _ => Some(SValue::Unrecorded),
            },
            _ => None,
        },
        _ => None,
    })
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

pub(crate) struct WorkerTable {
    stream_idx: usize,
    table: RecordedTable,
    needed_cols: Vec<usize>,
    ord_base: u32,
    ord_to_slot: Vec<u32>,
    read_flags: Vec<bool>,
    current_status: Status,
    log_forgotten: u64,
    log_appended: u64,
}

impl WorkerTable {
    fn ensure_range(&mut self, min_ord: u32, max_ord: u32, has_read: bool) {
        if min_ord > max_ord {
            return;
        }
        if self.ord_base == u32::MAX {
            self.ord_base = min_ord;
            let len = (max_ord - min_ord) as usize + 1;
            self.ord_to_slot.resize(len, UNPLACED);
            if has_read {
                self.read_flags.resize(len, false);
            }
            return;
        }
        if min_ord < self.ord_base {
            let shift = (self.ord_base - min_ord) as usize;
            let mut grown = vec![UNPLACED; shift + self.ord_to_slot.len()];
            grown[shift..].copy_from_slice(&self.ord_to_slot);
            self.ord_to_slot = grown;
            if has_read || !self.read_flags.is_empty() {
                let mut grown_r = vec![false; shift + self.read_flags.len()];
                grown_r[shift..].copy_from_slice(&self.read_flags);
                self.read_flags = grown_r;
            }
            self.ord_base = min_ord;
        }
        let needed = (max_ord - self.ord_base) as usize + 1;
        if self.ord_to_slot.len() < needed {
            self.ord_to_slot.resize(needed, UNPLACED);
        }
        if has_read && self.read_flags.len() < needed {
            self.read_flags.resize(needed, false);
        }
    }

    #[inline]
    fn slot_of(&self, ord: u32) -> u32 {
        if self.ord_base == u32::MAX || ord < self.ord_base {
            return UNPLACED;
        }
        self.ord_to_slot.get((ord - self.ord_base) as usize).copied().unwrap_or(UNPLACED)
    }

    #[inline]
    fn set_slot(&mut self, ord: u32, slot: u32) {
        self.ord_to_slot[(ord - self.ord_base) as usize] = slot;
    }

    #[inline]
    fn set_read_flag(&mut self, ord: u32, flag: bool) {
        if self.ord_base != u32::MAX && ord >= self.ord_base {
            let idx = (ord - self.ord_base) as usize;
            if idx < self.read_flags.len() {
                self.read_flags[idx] = flag;
            }
        }
    }
}

pub(crate) struct ChunkCursors {
    standing_pos: usize,
    alive_pos: usize,
    slot_pos: usize,
    read_pos: usize,
    val_pos: Vec<usize>,
}

fn init_cursors<C: std::borrow::Borrow<TableChunk>>(tables: &[WorkerTable], chunks: &[C]) -> (Vec<ChunkCursors>, Vec<Vec<usize>>) {
    let cursors = tables
        .iter()
        .map(|wt| {
            let n_vals = match chunks[wt.stream_idx].borrow() {
                TableChunk::State(sc) => sc.val_cols.len(),
                _ => 0,
            };
            ChunkCursors { standing_pos: 0, alive_pos: 0, slot_pos: 0, read_pos: 0, val_pos: vec![0; n_vals] }
        })
        .collect();
    let needed_val_cols = tables
        .iter()
        .map(|wt| match chunks[wt.stream_idx].borrow() {
            TableChunk::State(sc) => sc
                .val_cols
                .iter()
                .enumerate()
                .filter_map(|(idx, vc)| wt.needed_cols.contains(&vc.col).then_some(idx))
                .collect(),
            _ => Vec::new(),
        })
        .collect();
    (cursors, needed_val_cols)
}

fn apply_table_hour(
    store: &mut Store,
    wt: &mut WorkerTable,
    chunk: &TableChunk,
    cur: &mut ChunkCursors,
    needed_vc: &[usize],
    lex: &Lexicon,
    off_u16: u16,
    is_first: bool,
) -> io::Result<()> {
    let tidx = wt.table.index();
    match chunk {
            TableChunk::Missing => {
                if is_first {
                    store.status(tidx, Status::NotRecorded, true, None, false)?;
                    wt.current_status = Status::NotRecorded;
                }
            }
            TableChunk::State(sc) => {
                if let Some((min_ord, max_ord)) = sc.ord_range {
                    wt.ensure_range(min_ord, max_ord, sc.has_read);
                } else if matches!(sc.keys, KeyLookup::Dense(_)) && sc.keys.len() > 0 {
                    wt.ensure_range(0, (sc.keys.len() - 1) as u32, sc.has_read);
                }
                let mut status_written = false;
                while cur.standing_pos < sc.standings.len() && sc.standings[cur.standing_pos].0 == off_u16 {
                    let st = sc.standings[cur.standing_pos].1;
                    cur.standing_pos += 1;
                    wt.current_status = standing_to_status(store, lex, st)?;
                    status_written = true;
                }
                let truncated = matches!(wt.current_status, Status::Truncated { .. });
                if status_written || truncated {
                    store.status(tidx, wt.current_status, true, None, false)?;
                }
                let mut born: Vec<u32> = Vec::new();
                while cur.alive_pos < sc.alive_events.len() && sc.alive_events[cur.alive_pos].0 == off_u16 {
                    let (_, ord, is_alive) = sc.alive_events[cur.alive_pos];
                    cur.alive_pos += 1;
                    let prev = wt.slot_of(ord);
                    if prev != UNPLACED && !is_alive {
                        store.table(tidx)?.delete(prev)?;
                        wt.set_slot(ord, UNPLACED);
                        if sc.has_read {
                            wt.set_read_flag(ord, false);
                        }
                    } else if prev == UNPLACED && is_alive {
                        born.push(ord);
                    }
                }
                let mut slot_updates: Vec<(u32, u32)> = Vec::new();
                while cur.slot_pos < sc.slot_events.len() && sc.slot_events[cur.slot_pos].0 == off_u16 {
                    let (_, ord, slot) = sc.slot_events[cur.slot_pos];
                    cur.slot_pos += 1;
                    slot_updates.push((ord, slot));
                }
                if !born.is_empty() {
                    let slot_map: Option<HashMap<u32, u32>> = (slot_updates.len() > 16).then(|| {
                        let mut map = HashMap::with_capacity(slot_updates.len());
                        for &(o, s) in &slot_updates {
                            map.insert(o, s);
                        }
                        map
                    });
                    for ord in born {
                        let key = sc.keys.get(ord);
                        let target = match &slot_map {
                            Some(map) => map.get(&ord).copied(),
                            None => slot_updates.iter().rev().find(|&&(o, _)| o == ord).map(|&(_, s)| s),
                        };
                        let placed = match target {
                            Some(s) => {
                                store.table(tidx)?.insert_given_at(s, key)?;
                                s
                            }
                            None => store.table(tidx)?.insert(key)?,
                        };
                        wt.ensure_range(ord, ord, sc.has_read);
                        wt.set_slot(ord, placed);
                        for &c in &wt.needed_cols {
                            if !sc.val_cols.iter().any(|vc| vc.col == c) {
                                store.table(tidx)?.put_value(placed, c, SValue::Unrecorded)?;
                            }
                        }
                    }
                }
                if sc.has_slot && !slot_updates.is_empty() {
                    for &(ord, new_slot) in &slot_updates {
                        let cur_slot = wt.slot_of(ord);
                        if cur_slot != UNPLACED && cur_slot != new_slot {
                            let saved: Vec<(usize, SavedVal)> = {
                                let view = store.view(tidx);
                                wt.needed_cols.iter().map(|&c| (c, SavedVal::from_store(view.value(c, cur_slot)))).collect()
                            };
                            let key = sc.keys.get(ord);
                            let mut table = store.table(tidx)?;
                            table.delete(cur_slot)?;
                            table.insert_given_at(new_slot, key)?;
                            for (c, val) in &saved {
                                table.put_value(new_slot, *c, val.as_store())?;
                            }
                            wt.set_slot(ord, new_slot);
                        }
                    }
                }
                while cur.read_pos < sc.read_events.len() && sc.read_events[cur.read_pos].0 == off_u16 {
                    let (_, ord, flag) = sc.read_events[cur.read_pos];
                    cur.read_pos += 1;
                    if sc.has_read {
                        wt.set_read_flag(ord, flag);
                    }
                }
                for &vc_idx in needed_vc {
                    let vc = &sc.val_cols[vc_idx];
                    let kind = store.kinds(tidx)[vc.col];
                    let pos = &mut cur.val_pos[vc_idx];
                    match &vc.data {
                        ValChunkData::Numbers(entries) => {
                            while *pos < entries.len() && entries[*pos].0 == off_u16 {
                                let (_, ord, state, num) = entries[*pos];
                                *pos += 1;
                                let slot = wt.slot_of(ord);
                                if slot != UNPLACED
                                    && let Some(val) = num_to_store(kind, state, num)
                                {
                                    store.table(tidx)?.put_value(slot, vc.col, val)?;
                                }
                            }
                        }
                        ValChunkData::Bytes { entries, arena } => {
                            while *pos < entries.len() && entries[*pos].0 == off_u16 {
                                let (_, ord, state, start, len) = entries[*pos];
                                *pos += 1;
                                let slot = wt.slot_of(ord);
                                if slot != UNPLACED {
                                    let slice = if state == CELL_VALUE {
                                        &arena[start as usize..(start + len) as usize]
                                    } else {
                                        &[]
                                    };
                                    if let Some(val) = bytes_to_store(store, kind, state, slice)? {
                                        store.table(tidx)?.put_value(slot, vc.col, val)?;
                                    }
                                }
                            }
                        }
                    }
                }
                if sc.has_read && truncated {
                    let mut read_slots: Vec<u32> = wt
                        .ord_to_slot
                        .iter()
                        .zip(&wt.read_flags)
                        .filter_map(|(&slot, &flag)| (flag && slot != UNPLACED).then_some(slot))
                        .collect();
                    read_slots.sort_unstable();
                    let mut changes = store.table(tidx)?;
                    changes.read_rows(&read_slots)?;
                    if !is_first {
                        changes.read_done();
                    }
                }
            }
            TableChunk::Log(lc) => {
                while cur.standing_pos < lc.standings.len() && lc.standings[cur.standing_pos].0 == off_u16 {
                    let st = lc.standings[cur.standing_pos].1;
                    cur.standing_pos += 1;
                    let status = standing_to_status(store, lex, st)?;
                    store.status(tidx, status, true, None, false)?;
                    wt.current_status = status;
                }
                if matches!(wt.current_status, Status::Complete | Status::Truncated { .. })
                    && wt.log_appended > wt.log_forgotten
                {
                    let count = wt.log_appended - wt.log_forgotten;
                    store.table(tidx)?.forget_run(wt.log_forgotten, count)?;
                    wt.log_forgotten = wt.log_appended;
                }
                let off = usize::from(off_u16);
                let start = lc.rows_per_hour[off] as usize;
                let end = lc.rows_per_hour[off + 1] as usize;
                if start < end {
                    let kinds = store.kinds(tidx).to_vec();
                    let mut u32s: Vec<Option<Vec<u32>>> = vec![None; kinds.len()];
                    let mut u64s: Vec<Option<Vec<u64>>> = vec![None; kinds.len()];
                    let mut simple: Vec<Option<StoredCell<'_>>> = vec![None; kinds.len()];
                    for row_idx in start..end {
                        for slot in &mut u32s {
                            *slot = None;
                        }
                        for slot in &mut u64s {
                            *slot = None;
                        }
                        for slot in &mut simple {
                            *slot = None;
                        }
                        for (&c, col_data) in lc.cols.iter().zip(&lc.cells) {
                            if !wt.needed_cols.contains(&c) {
                                continue;
                            }
                            let kind = kinds[c];
                            match col_data {
                                LogColData::Numbers(entries) => {
                                    let (state, v) = entries[row_idx];
                                    simple[c] = match state {
                                        CELL_MISSING => match kind {
                                            Stored::OptionalI32 => Some(StoredCell::OptionalI32(None)),
                                            Stored::OptionalU32 => Some(StoredCell::OptionalU32(None)),
                                            Stored::OptionalI64 => Some(StoredCell::OptionalI64(None)),
                                            Stored::OptionalU64 => Some(StoredCell::OptionalU64(None)),
                                            _ => None,
                                        },
                                        CELL_VALUE => match kind {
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
                                        },
                                        _ => None,
                                    };
                                }
                                LogColData::Bytes { entries, arena } => {
                                    let (state, s, l) = entries[row_idx];
                                    match state {
                                        CELL_MISSING => {
                                            simple[c] = match kind {
                                                Stored::OptionalI64 => Some(StoredCell::OptionalI64(None)),
                                                Stored::OptionalU64 => Some(StoredCell::OptionalU64(None)),
                                                _ => None,
                                            };
                                        }
                                        CELL_VALUE => {
                                            let b = &arena[s as usize..(s + l) as usize];
                                            match kind {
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
                                            }
                                        }
                                        _ => {}
                                    }
                                }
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
                        store.table(tidx)?.append(lc.keys[row_idx], &cells)?;
                        wt.log_appended += 1;
                    }
                }
            }
        }
    Ok(())
}

fn apply_hour_into_store<C: std::borrow::Borrow<TableChunk>>(
    store: &mut Store,
    tables: &mut [WorkerTable],
    chunks: &[C],
    cursors: &mut [ChunkCursors],
    needed_val_cols: &[Vec<usize>],
    lex: &Lexicon,
    hour: Hour,
    offset: usize,
    is_first: bool,
) -> io::Result<()> {
    let off_u16 = offset as u16;
    store.begin_hour(hour, &[])?;
    for ((wt, cur), needed_vc) in tables.iter_mut().zip(cursors.iter_mut()).zip(needed_val_cols) {
        apply_table_hour(store, wt, chunks[wt.stream_idx].borrow(), cur, needed_vc, lex, off_u16, is_first)?;
    }
    store.settle();
    Ok(())
}

pub(crate) struct BatchStore {
    pub(crate) store: Store,
    tables: Vec<WorkerTable>,
}

impl BatchStore {
    pub(crate) fn new(spec_tables: &[(RecordedTable, Vec<usize>, bool)], first_hour: Hour) -> Self {
        let store = make_store(spec_tables, first_hour);
        let tables = spec_tables
            .iter()
            .enumerate()
            .map(|(i, (t, cols, _))| WorkerTable {
                stream_idx: i,
                table: *t,
                needed_cols: cols.clone(),
                ord_base: u32::MAX,
                ord_to_slot: Vec::new(),
                read_flags: Vec::new(),
                current_status: Status::NotRecorded,
                log_forgotten: 0,
                log_appended: 0,
            })
            .collect();
        Self { store, tables }
    }

    pub(crate) fn apply_prev(&mut self, prev_chunks: &[TableChunk], lex: &Lexicon, prev: Hour) -> io::Result<()> {
        let (mut cursors, needed_vc) = init_cursors(&self.tables, prev_chunks);
        apply_hour_into_store(&mut self.store, &mut self.tables, prev_chunks, &mut cursors, &needed_vc, lex, prev, 0, true)
    }

    pub(crate) fn apply_prev_one(&mut self, table_idx: usize, chunk: &TableChunk, lex: &Lexicon) -> io::Result<()> {
        let wt = &mut self.tables[table_idx];
        let n_vals = match chunk {
            TableChunk::State(sc) => sc.val_cols.len(),
            _ => 0,
        };
        let mut cur = ChunkCursors { standing_pos: 0, alive_pos: 0, slot_pos: 0, read_pos: 0, val_pos: vec![0; n_vals] };
        let needed_vc: Vec<usize> = match chunk {
            TableChunk::State(sc) => sc
                .val_cols
                .iter()
                .enumerate()
                .filter_map(|(idx, vc)| wt.needed_cols.contains(&vc.col).then_some(idx))
                .collect(),
            _ => Vec::new(),
        };
        apply_table_hour(&mut self.store, wt, chunk, &mut cur, &needed_vc, lex, 0, true)
    }

    pub(crate) fn start_chunk(&self, chunks: &[BatchChunk]) -> (Vec<ChunkCursors>, Vec<Vec<usize>>) {
        init_cursors(&self.tables, chunks)
    }

    pub(crate) fn apply_hour(
        &mut self,
        chunks: &[BatchChunk],
        cursors: &mut [ChunkCursors],
        needed_vc: &[Vec<usize>],
        lex: &Lexicon,
        run_first: Hour,
        from: Hour,
        offset: usize,
    ) -> io::Result<()> {
        let hour = from + offset as i32;
        apply_hour_into_store(&mut self.store, &mut self.tables, chunks, cursors, needed_vc, lex, hour, offset, hour == run_first)
    }
}

pub(crate) enum BatchChunk {
    Owned(TableChunk),
    Shared(Arc<(Option<TableChunk>, TableChunk)>),
}

impl std::borrow::Borrow<TableChunk> for BatchChunk {
    fn borrow(&self) -> &TableChunk {
        match self {
            Self::Owned(chunk) => chunk,
            Self::Shared(pair) => &pair.1,
        }
    }
}

type SharedChunk = Arc<(Option<TableChunk>, TableChunk)>;

#[derive(Default)]
pub(crate) struct ChunkCache {
    shared_cols: HashMap<RecordedTable, Vec<usize>>,
    entries: Mutex<HashMap<(RecordedTable, Vec<usize>), SharedChunk>>,
    locks: Mutex<HashMap<RecordedTable, Arc<Mutex<()>>>>,
}

impl ChunkCache {
    pub(crate) fn with_shared_tables(tables: &[(RecordedTable, Vec<usize>, bool)], shared: &std::collections::HashSet<RecordedTable>) -> Self {
        let mut shared_cols = HashMap::new();
        for (table, cols, _) in tables {
            if shared.contains(table) {
                shared_cols.insert(*table, cols.clone());
            }
        }
        Self { shared_cols, entries: Mutex::new(HashMap::new()), locks: Mutex::new(HashMap::new()) }
    }

    pub(crate) fn is_shared(&self, table: RecordedTable) -> bool {
        self.shared_cols.contains_key(&table)
    }

    pub(crate) fn remove_table(&self, target: RecordedTable) {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner).retain(|(table, _), _| *table != target);
    }

    fn get(&self, table: RecordedTable, cols: &[usize]) -> Option<SharedChunk> {
        let map = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        map.iter()
            .find(|((t, cached_cols), _)| *t == table && cols.iter().all(|c| cached_cols.contains(c)))
            .map(|(_, entry)| Arc::clone(entry))
    }

    fn union_cols(&self, table: RecordedTable, cols: &[usize]) -> Vec<usize> {
        let mut merged = self.shared_cols.get(&table).cloned().unwrap_or_default();
        if merged.is_empty() {
            return cols.to_vec();
        }
        let mut extended = false;
        for &col in cols {
            if !merged.contains(&col) {
                merged.push(col);
                extended = true;
            }
        }
        if extended {
            merged.sort_unstable();
        }
        merged
    }

    fn get_or_extract(&self, table: RecordedTable, cols: &[usize], extract: impl FnOnce(&[usize]) -> io::Result<SharedChunk>) -> io::Result<SharedChunk> {
        if let Some(hit) = self.get(table, cols) {
            return Ok(hit);
        }
        let lock = {
            let mut locks = self.locks.lock().unwrap_or_else(PoisonError::into_inner);
            Arc::clone(locks.entry(table).or_insert_with(|| Arc::new(Mutex::new(()))))
        };
        let _guard = lock.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(hit) = self.get(table, cols) {
            return Ok(hit);
        }
        let extract_cols = self.union_cols(table, cols);
        let pair = extract(&extract_cols)?;
        let mut map = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        map.retain(|(t, _), _| *t != table);
        map.insert((table, extract_cols), Arc::clone(&pair));
        Ok(pair)
    }
}

pub(crate) fn extract_batch_with_prev(
    src: &RecordingFile,
    dir: &RunDir,
    tables: &[(RecordedTable, Vec<usize>, bool)],
    run_first: Hour,
    from: Hour,
    through: Hour,
    keys_cache: &SparseKeyCache,
    chunks_cache: &ChunkCache,
    lex: &Lexicon,
    bs: &mut BatchStore,
) -> io::Result<Vec<BatchChunk>> {
    let need_prev = from > run_first;
    let min_hour = if need_prev { from - 1 } else { from };
    if need_prev {
        bs.store.begin_hour(from - 1, &[])?;
    }
    let mut chunks = Vec::with_capacity(tables.len());
    for (i, (table, cols, _)) in tables.iter().enumerate() {
        if chunks_cache.is_shared(*table) {
            let pair = chunks_cache.get_or_extract(*table, cols, |extract_cols| {
                let mut stream = TableStream::open_one_sparse(src, dir, *table, extract_cols, min_hour)?;
                Ok(Arc::new(stream.extract_prev_and_chunk_sparse(
                    src,
                    dir,
                    *table,
                    run_first,
                    from,
                    through,
                    need_prev,
                    keys_cache,
                )?))
            })?;
            if let Some(prev_chunk) = &pair.0 {
                bs.apply_prev_one(i, prev_chunk, lex)?;
            }
            chunks.push(BatchChunk::Shared(pair));
            continue;
        }
        let mut stream = TableStream::open_one_sparse(src, dir, *table, cols, min_hour)?;
        let (prev_chunk, chunk) = stream.extract_prev_and_chunk_sparse(
            src,
            dir,
            *table,
            run_first,
            from,
            through,
            need_prev,
            keys_cache,
        )?;
        if let Some(prev_chunk) = prev_chunk {
            bs.apply_prev_one(i, &prev_chunk, lex)?;
        }
        chunks.push(BatchChunk::Owned(chunk));
    }
    if need_prev {
        bs.store.settle();
    }
    Ok(chunks)
}

pub(crate) fn build_driver_held(
    src: &RecordingFile,
    dir: &RunDir,
    driver_tables: &[(RecordedTable, Vec<usize>, bool)],
    through: Hour,
    lex: &Lexicon,
) -> io::Result<(dataset::source::Listings, Vec<Option<Status>>)> {
    let mut statuses = Vec::with_capacity(driver_tables.len());
    let mut log_tables = Vec::new();
    for (table, cols, keyed) in driver_tables {
        let tid = TableId::from(*table);
        let status = match dir.tables.iter().find(|t| t.spec.table == tid) {
            Some(tdir) => match tdir.standings.at(through) {
                Some(Standing::Complete) => Some(Status::Complete),
                Some(Standing::Truncated { missing }) => Some(Status::Truncated { missing }),
                Some(Standing::NotRecorded(_) | Standing::Withheld(_)) | None => Some(Status::NotRecorded),
                Some(Standing::Unavailable(_)) => Some(Status::Unavailable { reason: 0 }),
            },
            None => Some(Status::NotRecorded),
        };
        statuses.push(status);
        if LOGS.contains(table) {
            log_tables.push((*table, cols.clone(), *keyed));
        }
    }
    if log_tables.is_empty() {
        return Ok((dataset::source::Listings::default(), statuses));
    }
    let mut prev_chunks = Vec::with_capacity(log_tables.len());
    for (table, cols, _) in &log_tables {
        let mut stream = TableStream::open_one(src, dir, *table, cols, Some(through), None)?;
        prev_chunks.push(stream.extract_prev_state(src, dir, through)?);
    }
    let mut bs = BatchStore::new(&log_tables, through);
    bs.apply_prev(&prev_chunks, lex, through)?;
    let mut inputs = dataset::source::StoreInputs::new(&bs.store, &log_tables);
    inputs.hour(&bs.store, true)?;
    Ok((inputs.listings(), statuses))
}

enum WorkerKind {
    Datasets { datasets: Vec<Recorded>, driver: Box<Driver> },
    Engaged(Box<EngagedForm>),
}

struct ShardWorker {
    kind: WorkerKind,
    run_id: RunId,
    branch: u64,
    store: Store,
    tables: Vec<WorkerTable>,
    writer: ShardWriter,
}

impl ShardWorker {
    fn apply_chunk(&mut self, chunks: &[TableChunk], lex: &Lexicon, run_first: Hour, chunk_first: Hour, chunk_len: usize, cancel: Option<&AtomicBool>) -> io::Result<()> {
        let (mut cursors, needed_val_cols) = init_cursors(&self.tables, chunks);

        for offset in 0..chunk_len {
            if offset & 255 == 0 {
                check_cancelled(cancel)?;
            }
            let hour = chunk_first + offset as i32;
            let is_first = hour == run_first;
            apply_hour_into_store(&mut self.store, &mut self.tables, chunks, &mut cursors, &needed_val_cols, lex, hour, offset, is_first)?;
            let (reg, rw) = self.writer.run_with_forms();
            let mut ft = FormTables::new(reg, rw);
            match &mut self.kind {
                WorkerKind::Datasets { datasets, driver } => {
                    {
                        let mut folds: Vec<&mut Folding> = datasets.iter_mut().map(|dataset| &mut dataset.fold).collect();
                        driver.hour(hour, is_first, &self.store, &mut folds)?;
                    }
                    for dataset in datasets.iter_mut() {
                        RecordedForms::write(dataset, &mut ft, hour, is_first)?;
                        if let Some(carry) = &mut dataset.carry
                            && !matches!(dataset.fold, Folding::Off)
                        {
                            let kept = carry.kept();
                            let applied = !is_first && carry.apply_changed(&mut ft, |put| if kept { dataset.fold.changed_kept_with(put) } else { dataset.fold.changed_with(put) });
                            if !applied {
                                if is_first {
                                    let _ = if kept { dataset.fold.changed_kept_with(&mut |_, _| {}) } else { dataset.fold.changed_with(&mut |_, _| {}) };
                                }
                                carry.hour(&mut ft, if kept { dataset.fold.kept() } else { dataset.fold.records() });
                            }
                        }
                    }
                }
                WorkerKind::Engaged(engaged) => {
                    let hour_in = HourIn { run: self.run_id, branch: self.branch, hour, first: is_first, store: &self.store };
                    let rows = engaged.compute(&hour_in);
                    engaged.apply(is_first, rows, &mut ft);
                }
            }
            self.writer.end_hour(hour)?;
        }
        Ok(())
    }

    fn finish(self, through: Hour) -> io::Result<FormShard> {
        self.writer.finish(through)
    }
}

fn make_store(tables: &[(RecordedTable, Vec<usize>, bool)], first_hour: Hour) -> Store {
    let kinds = recording_writer::spec::store_kinds();
    let count = kinds.len();
    let mut store = Store::new(kinds, vec![false; count]);
    store.declare_logs(&replay_data::rows::logs()).expect("declare logs");
    store.begin_run(first_hour);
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

fn partition_datasets(datasets: Vec<Recorded>) -> Vec<Vec<Recorded>> {
    if datasets.len() <= 32 {
        return datasets.into_iter().map(|d| vec![d]).collect();
    }
    let mut heavy: Vec<Vec<Recorded>> = Vec::new();
    let mut light: Vec<Recorded> = Vec::new();
    for dataset in datasets {
        if HEAVY_FAMILIES.contains(&dataset.decl.name) {
            heavy.push(vec![dataset]);
        } else {
            light.push(dataset);
        }
    }
    if !light.is_empty() {
        fn light_key(d: &Recorded) -> (usize, usize, &str) {
            let primary = d
                .registration
                .inputs()
                .iter()
                .map(|i| i.table)
                .find(|t| !matches!(t, RecordedTable::TagHolders | RecordedTable::TagNames))
                .map_or(usize::MAX, RecordedTable::index);
            (primary, d.registration.inputs().len(), d.name.as_str())
        }
        light.sort_by(|a, b| light_key(a).cmp(&light_key(b)));
        let buckets = 32usize.min(light.len());
        let per = light.len().div_ceil(buckets);
        let mut iter = light.into_iter();
        while let Some(first) = iter.next() {
            let mut group = Vec::with_capacity(per);
            group.push(first);
            for _ in 1..per {
                let Some(next) = iter.next() else { break };
                group.push(next);
            }
            heavy.push(group);
        }
    }
    heavy
}

fn rebuild_run(
    src: &RecordingFile,
    dir: &RunDir,
    committed: Option<&RecordingFile>,
    facts: &Facts,
    stale: &StaleForms,
    chunk_hours: usize,
    codec: Option<Codec>,
    tracker: &ProgressTracker,
) -> io::Result<(Vec<FormShard>, Option<Vec<u8>>)> {
    let source_lexicon = src.lexicon(dir).map_err(io::Error::from)?;
    let shared_lexicon = Arc::new(Mutex::new(LexiconWriter::resumed(&source_lexicon)));
    let branch = dir.start.branch.unwrap_or(u64::from(dir.run.0));
    let first = dir.start.first;
    let through = dir.through;

    let mut stale_datasets: Vec<Recorded> = Vec::new();
    for decl in decl::written() {
        let Some(reg) = registration(decl.name) else { continue };
        for instance in instances(reg.descriptor()) {
            let name = form_name(&instance);
            if stale.groups.contains(&name) {
                stale_datasets.push(Recorded {
                    decl,
                    registration: reg,
                    name,
                    instance,
                    fold: Folding::Off,
                    writer: Writer::Withheld,
                    tables: Vec::new(),
                    withheld: decl.not_live.map(str::to_owned),
                    bytes: Vec::new(),
                    carry: None,
                    reseed: false,
                    idle_hours: 0,
                    slept_hours: 0,
                    freeze_after: 2,
                    freeze_mode: crate::FreezeMode::Probe,
                    batches_since_probe: 0,
                    prepared: crate::Prepared::default(),
                });
            }
        }
    }
    let rebuild_engaged = stale.groups.contains(engagement_fold::form::NAME);

    let mut buckets = partition_datasets(stale_datasets);
    let mut shard_writers: Vec<ShardWriter> = (0..buckets.len())
        .map(|_| {
            let sw = ShardWriter::new(dir.run, dir.start.clone(), Arc::clone(&shared_lexicon));
            match codec {
                Some(c) => sw.with_codec(c),
                None => sw,
            }
        })
        .collect();

    let mut carried_locs: Vec<(usize, usize)> = Vec::new();
    for (b_idx, (group, sw)) in buckets.iter_mut().zip(&mut shard_writers).enumerate() {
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
            if let Some(carry_writer) = dataset.carry.as_mut() {
                carry_writer.reaches(dataset.fold.reach());
                carried_locs.push((b_idx, d_idx));
            }
        }
    }

    match (&dir.start.join, committed) {
        (None, _) => {
            for &(b_idx, d_idx) in &carried_locs {
                let (reg, rw) = shard_writers[b_idx].run_with_forms();
                let mut ft = FormTables::new(reg, rw);
                if let Some(carry_writer) = &mut buckets[b_idx][d_idx].carry {
                    carry_writer.seeded(&mut ft, Ok(()));
                }
            }
        }
        (Some(join), Some(file)) if join.carried && !carried_locs.is_empty() => match Replayer::open(file, join.parent) {
            Err(why) => {
                for &(b_idx, d_idx) in &carried_locs {
                    let (reg, rw) = shard_writers[b_idx].run_with_forms();
                    let mut ft = FormTables::new(reg, rw);
                    if let Some(carry_writer) = &mut buckets[b_idx][d_idx].carry {
                        carry_writer.seeded(&mut ft, Err(why.clone()));
                    }
                }
            }
            Ok(parent) => {
                let asks: Vec<(usize, String, Option<u32>)> = carried_locs
                    .iter()
                    .enumerate()
                    .map(|(i, &(b, d))| (i, buckets[b][d].name.clone(), buckets[b][d].fold.reach()))
                    .collect();
                let read_results: Vec<(usize, Result<(carry::Handed, Hour), String>)> = parent
                    .reader()
                    .spread(asks, |(i, name, reach)| (i, carry::parent_records(file, parent.dir(), join, &name, reach)));
                let mut outcomes: Vec<Option<Result<Hour, String>>> = vec![None; carried_locs.len()];
                let mut kept_spans: Vec<(usize, Hour, Hour)> = Vec::new();
                for (i, result) in read_results {
                    let (b, d) = carried_locs[i];
                    match result {
                        Err(why) => outcomes[i] = Some(Err(why)),
                        Ok((carry::Handed::Whole(records), read)) => {
                            outcomes[i] = Some(buckets[b][d].fold.import(&records).map(|()| read));
                        }
                        Ok((carry::Handed::Kept(kept), read)) => match buckets[b][d].fold.import_kept(&kept.records) {
                            Ok(()) => {
                                outcomes[i] = Some(Ok(read));
                                kept_spans.push((i, kept.from, read));
                            }
                            Err(why) => outcomes[i] = Some(Err(why)),
                        },
                    }
                }
                if !kept_spans.is_empty() {
                    let span_map: HashMap<(usize, usize), (Hour, Hour)> = kept_spans.iter().map(|&(i, from, through)| (carried_locs[i], (from, through))).collect();
                    let span_ref = &span_map;
                    let replay_jobs: Vec<ReplayJob<'_>> = buckets
                        .iter_mut()
                        .enumerate()
                        .flat_map(|(b, group)| {
                            group.iter_mut().enumerate().filter_map(move |(d, dataset)| {
                                let &(from, through) = span_ref.get(&(b, d))?;
                                Some(ReplayJob { registration: dataset.registration, fold: &mut dataset.fold, from, through })
                            })
                        })
                        .collect();
                    if let Err(why) = parent.replay_batch(facts, replay_jobs) {
                        for (i, _, _) in kept_spans {
                            outcomes[i] = Some(Err(why.clone()));
                        }
                    }
                }
                let mut series_asks: Vec<(usize, String, Hour)> = Vec::new();
                for (i, &(b, d)) in carried_locs.iter().enumerate() {
                    if let Some(Ok(read)) = outcomes[i] {
                        let dataset = &mut buckets[b][d];
                        dataset.fold.joined(!carry::gaps(read, first).is_empty());
                        for hour in carry::gaps(read, first) {
                            dataset.fold.gap(hour);
                        }
                        if let Some(series_name) = RecordedForms::series_name(dataset) {
                            series_asks.push((i, series_name, read));
                        } else {
                            let (reg, rw) = shard_writers[b].run_with_forms();
                            let mut ft = FormTables::new(reg, rw);
                            if let Err(why) = RecordedForms::inherit_non_series(dataset, &mut ft, (file, &parent), join, read, first) {
                                outcomes[i] = Some(Err(why));
                            }
                        }
                    }
                }
                if !series_asks.is_empty() {
                    let pairs: Vec<(&str, Hour)> = series_asks.iter().map(|(_, name, read)| (name.as_str(), *read)).collect();
                    let opened = parent.opened();
                    let answers = carry::parent_lines_batch(&opened, join.parent, &pairs);
                    for ((i, series_name, read), answer) in series_asks.into_iter().zip(answers) {
                        let (b, d) = carried_locs[i];
                        match answer {
                            Ok(lines) => {
                                let (reg, rw) = shard_writers[b].run_with_forms();
                                let mut ft = FormTables::new(reg, rw);
                                RecordedForms::inherit_series(&mut buckets[b][d], &mut ft, &series_name, read, first, lines);
                            }
                            Err(why) => outcomes[i] = Some(Err(why)),
                        }
                    }
                }
                for (i, &(b, d)) in carried_locs.iter().enumerate() {
                    let outcome = match outcomes[i].take() {
                        Some(Ok(_)) => Ok(()),
                        Some(Err(why)) => {
                            let dataset = &mut buckets[b][d];
                            dataset.fold = Folding::open(dataset.registration, &dataset.instance, facts);
                            Err(why)
                        }
                        None => Ok(()),
                    };
                    let (reg, rw) = shard_writers[b].run_with_forms();
                    let mut ft = FormTables::new(reg, rw);
                    if let Some(carry_writer) = &mut buckets[b][d].carry {
                        carry_writer.seeded(&mut ft, outcome);
                    }
                }
            }
        },
        (Some(_), _) => {
            for &(b_idx, d_idx) in &carried_locs {
                let (reg, rw) = shard_writers[b_idx].run_with_forms();
                let mut ft = FormTables::new(reg, rw);
                if let Some(carry_writer) = &mut buckets[b_idx][d_idx].carry {
                    carry_writer.seeded(&mut ft, Err(carry::NOT_CARRIED.to_owned()));
                }
            }
        }
    }

    let mut union_tables: Vec<(RecordedTable, Vec<usize>, bool)> = Vec::new();
    let mut merge_table = |table: RecordedTable, cols: &[usize], keyed: bool| match union_tables.iter_mut().find(|(t, ..)| *t == table) {
        Some((_, held, k)) => {
            held.extend_from_slice(cols);
            *k |= keyed;
        }
        None => union_tables.push((table, cols.to_vec(), keyed)),
    };

    let mut drivers: Vec<Driver> = Vec::with_capacity(buckets.len());
    for group in &buckets {
        let regs: Vec<Registration> = group.iter().map(|d| d.registration).collect();
        let driver = Driver::new_serial(&regs, facts);
        for (t, cols, keyed) in driver.tables() {
            merge_table(*t, cols, *keyed);
        }
        drivers.push(driver);
    }

    let engaged_tables = if rebuild_engaged {
        let list = engaged_raw_tables();
        for (t, cols, keyed) in &list {
            merge_table(*t, cols, *keyed);
        }
        list
    } else {
        Vec::new()
    };

    for (_, cols, _) in &mut union_tables {
        cols.sort_unstable();
        cols.dedup();
    }
    let table_to_stream: HashMap<RecordedTable, usize> = union_tables.iter().enumerate().map(|(i, (t, ..))| (*t, i)).collect();

    let mut workers: Vec<ShardWorker> = Vec::with_capacity(buckets.len() + usize::from(rebuild_engaged));
    for ((group, driver), sw) in buckets.into_iter().zip(drivers).zip(shard_writers) {
        let store = make_store(driver.tables(), first);
        let tables = driver
            .tables()
            .iter()
            .map(|(t, cols, _)| WorkerTable {
                stream_idx: table_to_stream[t],
                table: *t,
                needed_cols: cols.clone(),
                ord_base: u32::MAX,
                ord_to_slot: Vec::new(),
                read_flags: Vec::new(),
                current_status: Status::NotRecorded,
                log_forgotten: 0,
                log_appended: 0,
            })
            .collect();
        workers.push(ShardWorker { kind: WorkerKind::Datasets { datasets: group, driver: Box::new(driver) }, run_id: dir.run, branch, store, tables, writer: sw });
    }
    if rebuild_engaged {
        let sw = ShardWriter::new(dir.run, dir.start.clone(), Arc::clone(&shared_lexicon));
        let mut sw = match codec {
            Some(c) => sw.with_codec(c),
            None => sw,
        };
        let mut engaged = EngagedForm::default();
        {
            let (reg, rw) = sw.run_with_forms();
            let mut ft = FormTables::new(reg, rw);
            let begin = RunBegin { run: dir.run, branch, start: &dir.start, committed };
            engaged.begin_run(&begin, &mut ft);
        }
        let store = make_store(&engaged_tables, first);
        let tables = engaged_tables
            .iter()
            .map(|(t, cols, _)| WorkerTable {
                stream_idx: table_to_stream[t],
                table: *t,
                needed_cols: cols.clone(),
                ord_base: u32::MAX,
                ord_to_slot: Vec::new(),
                read_flags: Vec::new(),
                current_status: Status::NotRecorded,
                log_forgotten: 0,
                log_appended: 0,
            })
            .collect();
        workers.push(ShardWorker { kind: WorkerKind::Engaged(Box::new(engaged)), run_id: dir.run, branch, store, tables, writer: sw });
    }

    let mut streams: Vec<TableStream> = union_tables
        .par_iter()
        .map(|(table, cols, _)| TableStream::open_one(src, dir, *table, cols, None, None))
        .collect::<io::Result<Vec<_>>>()?;

    let cancel = tracker.cancel_flag();
    let mut chunk_first = first;
    while chunk_first <= through {
        check_cancelled(cancel)?;
        let chunk_last = (chunk_first + chunk_hours as i32 - 1).min(through);
        let chunk_len = (chunk_last - chunk_first + 1) as usize;
        let chunks: Vec<TableChunk> = streams
            .par_iter_mut()
            .map(|stream| {
                check_cancelled(cancel)?;
                stream.extract_chunk(src, dir, first, chunk_first, chunk_last)
            })
            .collect::<io::Result<Vec<_>>>()?;
        check_cancelled(cancel)?;
        workers
            .par_iter_mut()
            .try_for_each(|worker| worker.apply_chunk(&chunks, &source_lexicon, first, chunk_first, chunk_len, cancel))?;
        tracker.advance_hours(chunk_len);
        chunk_first = chunk_last + 1;
    }

    check_cancelled(cancel)?;
    let shards: Vec<FormShard> = workers
        .into_par_iter()
        .map(|worker| {
            check_cancelled(cancel)?;
            worker.finish(through)
        })
        .collect::<io::Result<Vec<_>>>()?;
    let extra_lexicon = shared_lexicon.lock().unwrap_or_else(PoisonError::into_inner).take_block();
    Ok((shards, extra_lexicon))
}

#[cfg(test)]
mod tests {
    use super::*;
    use recording_format::{RunStart, StartReason};

    #[test]
    fn a_row_born_in_a_rebuild_reads_a_column_the_file_does_not_hold_as_not_recorded() {
        let table = RecordedTable::CountryFactories;
        let columns: Vec<usize> = (0..recording_writer::spec::store_kinds()[table.index()].len()).collect();
        let (&trailing, held) = columns.split_last().expect("the table has value columns");
        let start = RunStart { first: 0, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: Some(1), loaded: None };
        let mut worker = ShardWorker {
            kind: WorkerKind::Datasets { datasets: Vec::new(), driver: Box::new(Driver::new_serial(&[], &Facts::default())) },
            run_id: RunId(1),
            branch: 1,
            store: make_store(&[(table, columns.clone(), false)], 0),
            tables: vec![WorkerTable { stream_idx: 0, table, needed_cols: columns.clone(), ord_base: u32::MAX, ord_to_slot: Vec::new(), read_flags: Vec::new(), current_status: Status::NotRecorded, log_forgotten: 0, log_appended: 0 }],
            writer: ShardWriter::new(RunId(1), start, Arc::new(Mutex::new(LexiconWriter::new()))),
        };
        let chunk = TableChunk::State(StateChunk {
            keys: KeyLookup::Dense(Arc::new(vec![7])),
            ord_range: None,
            standings: Vec::new(),
            alive_events: vec![(0, 0, true)],
            slot_events: vec![(0, 0, 3)],
            read_events: Vec::new(),
            has_slot: true,
            has_read: false,
            val_cols: held.iter().map(|&col| ValColChunk { col, data: ValChunkData::Numbers(Vec::new()) }).collect(),
        });
        worker.apply_chunk(&[chunk], &Lexicon::default(), 0, 0, 1, None).expect("the chunk applies");
        let slot = worker.tables[0].ord_to_slot[0];
        let view = worker.store.view(table.index());
        assert_eq!(view.value(trailing, slot), SValue::Unrecorded, "a column the file does not hold reads as not recorded");
        assert!(held.iter().all(|&col| view.value(col, slot) != SValue::Unrecorded), "a column the file holds reads as it holds it");
    }

    #[test]
    fn consecutive_truncated_reads_report_which_rows_changed_witness() {
        let table = RecordedTable::CountryFactories;
        let mut store = make_store(&[(table, Vec::new(), false)], 0);
        let mut tables = [WorkerTable {
            stream_idx: 0, table, needed_cols: Vec::new(), ord_base: u32::MAX, ord_to_slot: Vec::new(),
            read_flags: Vec::new(), current_status: Status::NotRecorded, log_forgotten: 0, log_appended: 0,
        }];
        let chunks = [TableChunk::State(StateChunk {
            keys: KeyLookup::Dense(Arc::new(vec![7, 8])),
            ord_range: None,
            standings: vec![(0, Standing::Complete), (1, Standing::Truncated { missing: 1 })],
            alive_events: vec![(0, 0, true), (0, 1, true)],
            slot_events: vec![(0, 0, 3), (0, 1, 4)],
            read_events: vec![(1, 0, true), (2, 0, false), (2, 1, true)],
            has_slot: true,
            has_read: true,
            val_cols: Vec::new(),
        })];
        let (mut cursors, columns) = init_cursors(&tables, &chunks);
        for hour in 0..3 {
            apply_hour_into_store(&mut store, &mut tables, &chunks, &mut cursors, &columns, &Lexicon::default(), hour, hour as usize, hour == 0).unwrap();
        }
        assert_eq!(store.log().tables[table.index()].witnessed, [3, 4]);
    }
}
