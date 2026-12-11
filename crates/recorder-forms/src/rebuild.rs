use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::fmt;
use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use dataset::{Facts, Identities, Names, Registration};
use rayon::prelude::*;
use recording_format::cell::OPTIONAL_NONE;
use recording_format::{
    Cell as FCell, Codec, Epoch, EpochEntry, Field, FileSink, FileWriter, FormShard, Hour, Lexicon, LexiconWriter, LogBlockEntry, LogRows, RecordingFile, RunDir,
    RunId, ShardWriter, SharedShardSink, Sink, Standing, TableDir, TableId, Value as FValue,
};
use recording_writer::{FormTables, HourIn, RunBegin};
use replay_columnar::manifest::Status;
use replay_columnar::state::{Cell as StoredCell, Kind as Stored};
use replay_columnar::store::{Store, Value as SValue};
use replay_data::rows::{LOGS, TableId as RecordedTable};

use crate::back;
use crate::cache::{StaleForms, stale_forms_with};
use crate::carry;
use crate::decl;
use crate::drive::{Driver, Folding, PreparedHour};
use crate::engaged::EngagedForm;
use crate::logs;
use crate::{Recorded, RecordedForms, Writer, form_name, instances, registration};

pub const DEFAULT_CHUNK_HOURS: usize = 720;

const MAX_WAVE_MEM_WEIGHT: usize = 220;
const MAX_LIGHT_BUCKET_MEM: usize = 24;
const MAX_LIGHT_BUCKET_CPU: usize = 28;
const PROGRESS_STEP_HOURS: usize = 256;

const UNPLACED: u32 = u32::MAX;

fn rebuild_threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get()).saturating_sub(2).clamp(2, 10)
}

fn is_dedicated_instance(decl: &decl::Decl, instance: &dataset::Instance) -> bool {
    match decl.name {
        "production.losses"
        | "land.equipment-losses-months"
        | "land.losses-month-totals"
        | "production.produced-models"
        | "land.battle-details"
        | "production.lines"
        | "production.spending-month-totals"
        | "land.leader-career"
        | "wars.casualty-breakdown" => true,
        "production.spending" => matches!(instance.params.get("scope"), None | Some("military" | "land")),
        "politics.power-spending" => instance.params.get("currency") != Some("command"),
        _ => false,
    }
}

fn dedicated_priority(name: &str) -> usize {
    match name {
        "production.losses" => 100,
        "land.equipment-losses-months" => 95,
        "production.produced-models" => 90,
        "land.battle-details" => 88,
        "production.lines" => 86,
        "production.spending" => 84,
        "wars.casualty-breakdown" => 82,
        "production.spending-month-totals" => 80,
        "politics.power-spending" => 78,
        "land.leader-career" => 76,
        "land.losses-month-totals" => 74,
        _ => 60,
    }
}

fn dataset_weight(name: &str) -> usize {
    match name {
        "economy.trade-totals" | "economy.licence-totals" => 8,
        "production.spending" | "production.produced" => 5,
        "production.spending-months" | "economy.lend-lease-totals" | "research.tech" => 4,
        "wars.casualty-pairs" | "wars.casualty-totals" | "wars.contributions" => 2,
        _ => 1,
    }
}

fn memory_weight(name: &str) -> usize {
    match name {
        "land.equipment-losses-months" | "production.losses" => 22,
        "land.losses-month-totals" => 20,
        "production.spending-month-totals" => 18,
        "land.battle-details" | "land.leader-career" | "politics.power-spending" | "production.spending" => 16,
        "production.produced-models" | "production.lines" => 14,
        "wars.casualty-breakdown" => 10,
        "production.produced" => 8,
        _ => 2,
    }
}

fn heavy_family_group(name: &str) -> u8 {
    match name {
        "land.equipment-losses-months" | "land.losses-month-totals" => 0,
        "production.losses" | "production.spending-month-totals" | "production.spending" | "production.produced-models" | "production.lines" => 1,
        _ => 2,
    }
}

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

    pub fn quantity(&self) -> String {
        let base = if self.hours_total > 0 {
            format!("{} Of {} Hours", grouped_count(self.hours_done.min(self.hours_total)), grouped_count(self.hours_total))
        } else {
            format!("{} Of {} Forms", grouped_count(self.forms_done.min(self.forms_total)), grouped_count(self.forms_total))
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
    work_total: usize,
    work_done: AtomicUsize,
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

    fn advance_work(&self, delta: usize) {
        let done = self.work_done.fetch_add(delta, Ordering::AcqRel) + delta;
        let scaled = if self.work_total == 0 {
            self.hours_total
        } else {
            ((done as u128).saturating_mul(self.hours_total as u128) / (self.work_total as u128)) as usize
        };
        self.emit(0, scaled.min(self.hours_total));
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
}

enum WriterSnapshot {
    None,
    Series(BTreeMap<u64, dataset::stream::Reading>, Option<dataset::stream::Dark>),
    History(HashMap<u64, (Hour, u64, i64, bool)>),
    Log(logs::KnownLogs),
}

enum FoldSnapshot {
    None,
    Whole(Vec<(u128, Vec<u8>)>),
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
}

#[derive(Clone, Copy, Default)]
struct CaptureNeed {
    regular_uses: usize,
    load_uses: usize,
    writer: bool,
}

struct HandoffPlan {
    capture_hours: HashMap<RunId, BTreeMap<Hour, CaptureNeed>>,
    child_plans: HashMap<RunId, ChildSeedPlan>,
    remaining_children: HashMap<RunId, usize>,
}

fn plan_handoffs(src: &RecordingFile, ordered_runs: &[RunDir]) -> HandoffPlan {
    let dirs_by_id: HashMap<RunId, &RunDir> = ordered_runs.iter().map(|dir| (dir.run, dir)).collect();
    let mut capture_hours: HashMap<RunId, BTreeMap<Hour, CaptureNeed>> = HashMap::new();
    let mut child_plans: HashMap<RunId, ChildSeedPlan> = HashMap::new();
    let mut remaining_children: HashMap<RunId, usize> = HashMap::new();
    for dir in ordered_runs {
        let Some(join) = dir.start.join.filter(|join| join.carried) else { continue };
        let Some(&parent_dir) = dirs_by_id.get(&join.parent) else { continue };
        let read = (join.hour - 1).min(parent_dir.through);
        let mut load_hour_follows = false;
        if parent_dir.through == dir.start.first && read != dir.start.first {
            let parent_counters = branch_links::run_counters(src, parent_dir, dir.start.first);
            let child_counters = branch_links::run_counters(src, dir, dir.start.first);
            if parent_counters.zip(child_counters).is_some_and(|(p, c)| branch_links::follows(&p, &c)) {
                load_hour_follows = true;
            }
        }
        if read >= parent_dir.start.first {
            let need = capture_hours.entry(join.parent).or_default().entry(read).or_default();
            need.regular_uses += 1;
            if !load_hour_follows {
                need.load_uses += 1;
            }
            need.writer = true;
        }
        if load_hour_follows {
            let need = capture_hours.entry(join.parent).or_default().entry(dir.start.first).or_default();
            need.load_uses += 1;
        }
        child_plans.insert(dir.run, ChildSeedPlan { parent: join.parent, read, parent_through: parent_dir.through, load_hour_follows });
        *remaining_children.entry(join.parent).or_default() += 1;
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
        Writer::Chain { series: None, .. } | Writer::Counts(_) | Writer::Withheld => WriterSnapshot::None,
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
    let result = rebuild_into_writer(src, &mut writer, facts, options);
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
    let waves = plan_waves(&stale, threads);
    let work_total = total_hours.saturating_mul(waves.len().max(1));
    let tracker = ProgressTracker {
        forms_total: stale.groups.len(),
        hours_total: total_hours,
        work_total,
        work_done: AtomicUsize::new(0),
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
    if waves.is_empty() {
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
    let cfg = RunRebuildConfig { facts: &facts, codec, tracker: &tracker };
    let handoff_template = if stale.any_branch_carried {
        plan_handoffs(src, &ordered_runs)
    } else {
        HandoffPlan { capture_hours: HashMap::new(), child_plans: HashMap::new(), remaining_children: HashMap::new() }
    };
    let empty_capture = BTreeMap::new();
    let mut run_shards: Vec<Vec<FormShard>> = (0..ordered_runs.len()).map(|_| Vec::new()).collect();
    let mut run_lex_base: Vec<u32> = vec![0; ordered_runs.len()];
    let mut run_lex_extra: Vec<Vec<Box<str>>> = (0..ordered_runs.len()).map(|_| Vec::new()).collect();
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .thread_name(|i| format!("bp-rebuild-{i}"))
        .build()
        .map_err(io::Error::other)?;

    writer.with_shared_sink(|shared_sink| -> io::Result<()> {
        for wave in &waves {
            let mut remaining_children = if wave.engaged { HashMap::new() } else { handoff_template.remaining_children.clone() };
            let mut handoffs: HashMap<RunId, RunHandoff> = HashMap::new();
            for (run_idx, dir) in ordered_runs.iter().enumerate() {
                check_cancelled(tracker.cancel_flag())?;
                let child_plan = if wave.engaged { None } else { handoff_template.child_plans.get(&dir.run) };
                let drop_parent_after_seed = child_plan.is_some_and(|cp| remaining_children.get(&cp.parent).copied().unwrap_or(0) <= 1);
                let parent_seed = child_plan.and_then(|cp| handoffs.get_mut(&cp.parent).map(|h| (cp, h)));
                let capture_at = if wave.engaged {
                    &empty_capture
                } else {
                    handoff_template.capture_hours.get(&dir.run).unwrap_or(&empty_capture)
                };
                let (shards, base_len, added_strings, handoff) = pool.install(|| {
                    rebuild_run_wave(
                        src,
                        dir,
                        wave,
                        &run_lex_extra[run_idx],
                        parent_seed,
                        drop_parent_after_seed,
                        capture_at,
                        &cfg,
                        shared_sink,
                    )
                })?;
                run_lex_base[run_idx] = base_len;
                run_lex_extra[run_idx].extend(added_strings);
                run_shards[run_idx].extend(shards);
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
                pool.broadcast(|_| recording_format::codec::release_thread_scratch());
                recording_format::codec::release_thread_scratch();
            }
            drop(handoffs);
        }
        Ok(())
    })?;
    drop(pool);
    recording_format::codec::release_thread_scratch();

    for ((dir, shards), (base_len, extra)) in ordered_runs.into_iter().zip(run_shards).zip(run_lex_base.into_iter().zip(run_lex_extra)) {
        check_cancelled(tracker.cancel_flag())?;
        let extra_lexicon = LexiconWriter::encode_block(base_len, &extra);
        writer.append_rebuilt_run(src, &dir, |decl| stale.keep_form(decl), shards, extra_lexicon)?;
    }
    check_cancelled(tracker.cancel_flag())?;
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

struct ColStream {
    entries: Vec<EpochEntry>,
    next_entry: usize,
    epoch: Option<Epoch>,
    pos: usize,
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
        Ok(Self { entries, next_entry: 0, epoch: None, pos: 0, prev_last: None, pending_snap: false })
    }

    fn needs_load(&self, hour: Hour) -> bool {
        if self.epoch.as_ref().is_some_and(|ep| hour <= ep.last) {
            return false;
        }
        let mut idx = self.next_entry;
        while idx < self.entries.len() && self.entries[idx].last < hour {
            idx += 1;
        }
        idx < self.entries.len() && self.entries[idx].first <= hour
    }

    fn prepare(&mut self, file: &RecordingFile, hour: Hour) -> io::Result<()> {
        if let Some(ep) = &self.epoch
            && hour > ep.last
        {
            self.prev_last = Some(ep.last);
            self.epoch = None;
            self.pending_snap = false;
        }
        if self.epoch.is_none() {
            while self.next_entry < self.entries.len() && self.entries[self.next_entry].last < hour {
                self.next_entry += 1;
            }
            if self.next_entry < self.entries.len() && self.entries[self.next_entry].first <= hour {
                let entry = &self.entries[self.next_entry];
                let ep = file.epoch(entry, entry.chunks()).map_err(io::Error::from)?;
                self.pending_snap = self.prev_last.is_some_and(|prev| prev < ep.first && ep.first == hour);
                self.pos = ep.through(hour - 1);
                self.epoch = Some(ep);
                self.next_entry += 1;
            }
        }
        Ok(())
    }

    fn finish_first(&mut self, hour: Hour) {
        if self.epoch.as_ref().is_some_and(|ep| ep.last == hour)
            && let Some(ep) = self.epoch.take()
        {
            self.prev_last = Some(ep.last);
        }
    }

    fn drain_hour(&mut self, hour: Hour, mut f: impl FnMut(u32, FCell<'_>) -> io::Result<()>) -> io::Result<()> {
        let drop_after = if let Some(ep) = &self.epoch {
            if self.pending_snap {
                self.pending_snap = false;
                for ord in 0..ep.keys() as u32 {
                    f(ord, ep.snapshot_cell(ord))?;
                }
            }
            while self.pos < ep.changes.len() && ep.changes.hours[self.pos] < hour {
                self.pos += 1;
            }
            while self.pos < ep.changes.len() && ep.changes.hours[self.pos] == hour {
                let (_, ord, cell) = ep.change(self.pos);
                self.pos += 1;
                f(ord, cell)?;
            }
            ep.last == hour
        } else {
            false
        };
        if drop_after && let Some(ep) = self.epoch.take() {
            self.prev_last = Some(ep.last);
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
    keys: Vec<u128>,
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
    born_scratch: Vec<u32>,
    slot_scratch: Vec<(u32, u32)>,
}

struct LogTableStream {
    table: RecordedTable,
    tdir_idx: usize,
    cols: Vec<usize>,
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
            } else if matches!(kind, Stored::OptionalI32 | Stored::OptionalU32) {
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

impl TableStream {
    fn needs_load(&self, hour: Hour) -> bool {
        match self {
            TableStream::Missing(_) => false,
            TableStream::State(st) => {
                st.alive.needs_load(hour)
                    || st.slot_col.as_ref().is_some_and(|c| c.needs_load(hour))
                    || st.read_col.as_ref().is_some_and(|c| c.needs_load(hour))
                    || st.val_cols.iter().any(|(_, c)| c.needs_load(hour))
            }
            TableStream::Log(lt) => lt.log.needs_load(hour),
        }
    }

    fn prepare(&mut self, file: &RecordingFile, hour: Hour) -> io::Result<()> {
        match self {
            TableStream::Missing(_) => Ok(()),
            TableStream::State(st) => {
                st.alive.prepare(file, hour)?;
                if let Some(sc) = st.slot_col.as_mut() {
                    sc.prepare(file, hour)?;
                }
                if let Some(rc) = st.read_col.as_mut() {
                    rc.prepare(file, hour)?;
                }
                for (_, cs) in &mut st.val_cols {
                    cs.prepare(file, hour)?;
                }
                Ok(())
            }
            TableStream::Log(lt) => lt.log.prepare(file, hour),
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
                let tidx = st.table.index();
                let tdir = &dir.tables[st.tdir_idx];
                apply_standing(store, lex, tdir, tidx, is_first, hour, &mut st.standing_pos, &mut st.last_standing, &mut st.current_status)?;
                if is_first {
                    st.born_scratch.clear();
                    if let Some(ep) = &st.alive.epoch {
                        let slot_ep = st.slot_col.as_ref().and_then(|sc| sc.epoch.as_ref());
                        let read_ep = st.read_col.as_ref().and_then(|rc| rc.epoch.as_ref());
                        for ord in 0..ep.keys() as u32 {
                            if matches!(ep.snapshot_cell(ord), FCell::Value(FValue::Number(_))) {
                                let target = slot_ep.and_then(|sep| match sep.snapshot_cell(ord) {
                                    FCell::Value(FValue::Number(v)) => u32::try_from(v).ok(),
                                    _ => None,
                                });
                                birth_state_row(store, tidx, &mut st.ord_to_slot, &st.missing_cols, ord, st.keys[ord as usize], target)?;
                                if let Some(rep) = read_ep
                                    && matches!(rep.snapshot_cell(ord), FCell::Value(FValue::Number(1)))
                                {
                                    st.read_flags[ord as usize] = true;
                                }
                                st.born_scratch.push(ord);
                            }
                        }
                    }
                    for (col, cs) in &mut st.val_cols {
                        if let Some(ep) = &cs.epoch {
                            let kind = store.kinds(tidx)[*col];
                            for &ord in &st.born_scratch {
                                let slot = st.ord_to_slot[ord as usize];
                                if slot != UNPLACED
                                    && let Some(val) = fcell_to_store(store, kind, ep.snapshot_cell(ord))?
                                {
                                    store.table(tidx)?.put_value(slot, *col, val)?;
                                }
                            }
                        }
                        cs.finish_first(hour);
                    }
                    st.alive.finish_first(hour);
                    if let Some(sc) = st.slot_col.as_mut() {
                        sc.finish_first(hour);
                    }
                    if let Some(rc) = st.read_col.as_mut() {
                        rc.finish_first(hour);
                    }
                    if st.read_col.is_some() && matches!(st.current_status, Status::Truncated { .. }) {
                        let mut read_slots: Vec<u32> = st
                            .ord_to_slot
                            .iter()
                            .zip(&st.read_flags)
                            .filter_map(|(&slot, &flag)| (flag && slot != UNPLACED).then_some(slot))
                            .collect();
                        read_slots.sort_unstable();
                        store.table(tidx)?.read_rows(&read_slots)?;
                    }
                    return Ok(());
                }

                st.born_scratch.clear();
                let has_read = st.read_col.is_some();
                let ord_to_slot = &mut st.ord_to_slot;
                let read_flags = &mut st.read_flags;
                let born = &mut st.born_scratch;
                st.alive.drain_hour(hour, |ord, cell| {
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
                    sc.drain_hour(hour, |ord, cell| {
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
                        birth_state_row(store, tidx, &mut st.ord_to_slot, &st.missing_cols, ord, st.keys[ord as usize], target)?;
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
                            let key = st.keys[ord as usize];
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
                    rc.drain_hour(hour, |ord, cell| {
                        read_flags[ord as usize] = matches!(cell, FCell::Value(FValue::Number(1)));
                        read_dirty = true;
                        Ok(())
                    })?;
                }

                for (col, cs) in &mut st.val_cols {
                    let col = *col;
                    let kind = store.kinds(tidx)[col];
                    let ord_to_slot = &st.ord_to_slot;
                    cs.drain_hour(hour, |ord, cell| {
                        let slot = ord_to_slot[ord as usize];
                        if slot != UNPLACED
                            && let Some(val) = fcell_to_store(store, kind, cell)?
                        {
                            store.table(tidx)?.put_value(slot, col, val)?;
                        }
                        Ok(())
                    })?;
                }

                if has_read && matches!(st.current_status, Status::Truncated { .. }) && read_dirty {
                    let mut read_slots: Vec<u32> = st
                        .ord_to_slot
                        .iter()
                        .zip(&st.read_flags)
                        .filter_map(|(&slot, &flag)| (flag && slot != UNPLACED).then_some(slot))
                        .collect();
                    read_slots.sort_unstable();
                    store.table(tidx)?.read_rows(&read_slots)?;
                }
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
                let kinds = store.kinds(tidx).to_vec();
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
    Datasets { datasets: Vec<Recorded>, base_idx: usize },
    Engaged(Box<EngagedForm>),
}

struct ShardWorker<'a> {
    kind: WorkerKind,
    run_id: RunId,
    branch: u64,
    writer: ShardWriter<'a>,
    capture_at: BTreeMap<Hour, CaptureNeed>,
    captured: HashMap<Hour, HashMap<String, DatasetCheckpoint>>,
    seeded_ok: HashMap<String, bool>,
}

impl<'a> ShardWorker<'a> {
    fn capture_hour(&mut self, store: &Store, hour: Hour, need: CaptureNeed, facts: &Facts, drop_live: bool) -> io::Result<()> {
        let WorkerKind::Datasets { datasets, .. } = &mut self.kind else { return Ok(()) };
        let entry = self.captured.entry(hour).or_default();
        let mut replay_names: Vec<String> = Vec::new();
        let mut replay_regs: Vec<Registration> = Vec::new();
        let mut replay_folds: Vec<Folding> = Vec::new();
        let mut replay_counts: Vec<usize> = Vec::new();
        for dataset in datasets.iter_mut() {
            if dataset.carry.is_none() {
                if drop_live {
                    dataset.fold = Folding::Off;
                    dataset.writer = Writer::Withheld;
                }
                continue;
            }
            let fold_uses = if dataset.fold.takes_up_load_hour() { need.load_uses } else { need.regular_uses };
            if fold_uses == 0 && !need.writer {
                if drop_live {
                    dataset.fold = Folding::Off;
                    dataset.writer = Writer::Withheld;
                }
                continue;
            }
            let writer = if need.writer { snapshot_writer(dataset, self.run_id) } else { WriterSnapshot::None };
            if fold_uses == 0 || dataset.withheld.is_some() || matches!(dataset.fold, Folding::Off) {
                if drop_live {
                    dataset.fold = Folding::Off;
                    dataset.writer = Writer::Withheld;
                }
                entry.insert(dataset.name.clone(), DatasetCheckpoint { fold: FoldSnapshot::None, writer });
                continue;
            }
            if dataset.fold.reach() == Some(1) {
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
                        replay_regs.push(dataset.registration);
                        replay_folds.push(fold);
                    }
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
            } else {
                let records = dataset.fold.records();
                if drop_live {
                    dataset.fold = Folding::Off;
                    dataset.writer = Writer::Withheld;
                }
                let fold = match records {
                    Some(records) => FoldSnapshot::Whole(records),
                    None => FoldSnapshot::None,
                };
                entry.insert(dataset.name.clone(), DatasetCheckpoint { fold, writer });
            }
        }
        if !replay_folds.is_empty() {
            let mut replay_driver = Driver::new_serial(&replay_regs, facts);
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

    fn step_hour(
        &mut self,
        store: &Store,
        driver: Option<(&Driver, PreparedHour)>,
        hour: Hour,
        is_first: bool,
        run_through: Hour,
        facts: &Facts,
    ) -> io::Result<()> {
        let (reg, rw) = self.writer.run_with_forms();
        let mut ft = FormTables::new(reg, rw);
        match &mut self.kind {
            WorkerKind::Datasets { datasets, base_idx } => {
                let (driver, prepared) = driver.expect("dataset worker has shared driver");
                for (offset, dataset) in datasets.iter_mut().enumerate() {
                    driver.step_dataset(prepared, *base_idx + offset, store, &mut dataset.fold);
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
                let hour_in = HourIn { run: self.run_id, branch: self.branch, hour, first: is_first, store };
                let rows = engaged.compute(&hour_in);
                engaged.apply(is_first, rows, &mut ft);
            }
        }
        self.writer.end_hour(hour)?;
        if hour < run_through
            && let Some(&uses) = self.capture_at.get(&hour)
        {
            self.capture_hour(store, hour, uses, facts, false)?;
        }
        Ok(())
    }

    fn finish(mut self, store: &Store, through: Hour, facts: &Facts) -> io::Result<(FormShard, HashMap<String, bool>, HashMap<Hour, HashMap<String, DatasetCheckpoint>>)> {
        if let WorkerKind::Datasets { datasets, .. } = &mut self.kind {
            let (reg, rw) = self.writer.run_with_forms();
            let mut ft = FormTables::new(reg, rw);
            for dataset in datasets.iter_mut() {
                RecordedForms::end(dataset, &mut ft, through)?;
                if dataset.carry.as_ref().is_some_and(|carry| carry.is_blind()) || dataset.withheld.is_some() {
                    self.seeded_ok.insert(dataset.name.clone(), false);
                }
            }
        }
        if let Some(&uses) = self.capture_at.get(&through) {
            self.capture_hour(store, through, uses, facts, true)?;
        }
        let shard = self.writer.finish(through)?;
        Ok((shard, self.seeded_ok, self.captured))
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
        }
    }
}

struct Wave {
    buckets: Vec<Vec<FormSpec>>,
    engaged: bool,
}

fn affinity_key(spec: &FormSpec) -> (usize, usize, &'static str, &str) {
    let specific = spec
        .registration
        .inputs()
        .iter()
        .map(|i| i.table)
        .find(|t| !matches!(t, RecordedTable::TagHolders | RecordedTable::TagNames | RecordedTable::CountryLinks | RecordedTable::Countries));
    let primary = specific
        .or_else(|| spec.registration.inputs().iter().map(|i| i.table).find(|t| !matches!(t, RecordedTable::TagHolders | RecordedTable::TagNames)))
        .map_or(usize::MAX, RecordedTable::index);
    (primary, spec.registration.inputs().len(), spec.decl.name, spec.name.as_str())
}

fn plan_waves(stale: &StaleForms, max_workers: usize) -> Vec<Wave> {
    let max_workers = max_workers.max(1);
    let mut heavy: Vec<(usize, usize, Vec<FormSpec>)> = Vec::new();
    let mut rest: Vec<FormSpec> = Vec::new();
    for decl in decl::written() {
        let Some(reg) = registration(decl.name) else { continue };
        for instance in instances(reg.descriptor()) {
            let name = form_name(&instance);
            if !stale.groups.contains(&name) {
                continue;
            }
            let spec = FormSpec { decl, registration: reg, name, instance };
            if is_dedicated_instance(spec.decl, &spec.instance) {
                let mem = memory_weight(spec.decl.name);
                let prio = dedicated_priority(spec.decl.name);
                heavy.push((mem, prio, vec![spec]));
            } else {
                rest.push(spec);
            }
        }
    }
    heavy.sort_by(|a, b| {
        heavy_family_group(a.2[0].decl.name)
            .cmp(&heavy_family_group(b.2[0].decl.name))
            .then_with(|| b.0.cmp(&a.0))
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.2[0].name.cmp(&b.2[0].name))
    });
    rest.sort_by(|a, b| affinity_key(a).cmp(&affinity_key(b)));

    let mut light: VecDeque<(usize, Vec<FormSpec>)> = VecDeque::new();
    let mut cur: Vec<FormSpec> = Vec::new();
    let mut cur_mem = 0usize;
    let mut cur_cpu = 0usize;
    for spec in rest {
        let mem = memory_weight(spec.decl.name);
        let cpu = dataset_weight(spec.decl.name);
        if !cur.is_empty() && (cur_mem + mem > MAX_LIGHT_BUCKET_MEM || cur_cpu + cpu > MAX_LIGHT_BUCKET_CPU) {
            light.push_back((cur_mem, std::mem::take(&mut cur)));
            cur_mem = 0;
            cur_cpu = 0;
        }
        cur.push(spec);
        cur_mem += mem;
        cur_cpu += cpu;
    }
    if !cur.is_empty() {
        light.push_back((cur_mem, cur));
    }

    let mut waves: Vec<Wave> = Vec::new();
    if stale.groups.contains(engagement_fold::form::NAME) {
        waves.push(Wave { buckets: Vec::new(), engaged: true });
    }
    let mut heavy: VecDeque<(usize, usize, Vec<FormSpec>)> = heavy.into();
    while !heavy.is_empty() || !light.is_empty() {
        let mut buckets: Vec<Vec<FormSpec>> = Vec::new();
        let mut wave_mem = 0usize;
        while buckets.len() < max_workers {
            let Some(&(mem, _, _)) = heavy.front() else { break };
            if !buckets.is_empty() && wave_mem + mem > MAX_WAVE_MEM_WEIGHT {
                break;
            }
            let (mem, _, bucket) = heavy.pop_front().expect("checked front");
            wave_mem += mem;
            buckets.push(bucket);
        }
        let mut idx = 0;
        while buckets.len() < max_workers && idx < light.len() {
            let mem = light[idx].0;
            if buckets.is_empty() || wave_mem + mem <= MAX_WAVE_MEM_WEIGHT {
                let (mem, bucket) = light.remove(idx).expect("checked index");
                wave_mem += mem;
                buckets.push(bucket);
            } else {
                idx += 1;
            }
        }
        if buckets.is_empty()
            && let Some((_, bucket)) = light.pop_front()
        {
            buckets.push(bucket);
        }
        waves.push(Wave { buckets, engaged: false });
    }
    waves
}

struct RunRebuildConfig<'a> {
    facts: &'a Facts,
    codec: Option<Codec>,
    tracker: &'a ProgressTracker,
}

#[expect(clippy::too_many_arguments, clippy::type_complexity, reason = "rebuilding one wave of a run takes the source, run dir, wave plan, prior lexicon extras, handoff inputs, config, and shared sink")]
fn rebuild_run_wave<'a>(
    src: &RecordingFile,
    dir: &RunDir,
    wave: &Wave,
    prev_extra_lexicon: &[Box<str>],
    parent_seed: Option<(&ChildSeedPlan, &mut RunHandoff)>,
    drop_parent_after_seed: bool,
    capture_at: &BTreeMap<Hour, CaptureNeed>,
    cfg: &RunRebuildConfig<'_>,
    shared_sink: &'a (dyn SharedShardSink + 'a),
) -> io::Result<(Vec<FormShard>, u32, Vec<Box<str>>, Option<RunHandoff>)> {
    let RunRebuildConfig { facts, codec, tracker } = *cfg;
    let source_lexicon = src.lexicon(dir).map_err(io::Error::from)?;
    let base_lex_len = source_lexicon.len() as u32;
    let shared_lexicon = Arc::new(Mutex::new(LexiconWriter::resumed_with_extra(&source_lexicon, prev_extra_lexicon)));
    let branch = dir.start.branch.unwrap_or(u64::from(dir.run.0));
    let first = dir.start.first;
    let through = dir.through;

    let mut buckets: Vec<Vec<Recorded>> = wave.buckets.iter().map(|group| group.iter().map(FormSpec::open).collect()).collect();
    let rebuild_engaged = wave.engaged;
    let make_shard_writer = || -> ShardWriter<'a> {
        let sw = ShardWriter::streaming(dir.run, dir.start.clone(), Arc::clone(&shared_lexicon), shared_sink);
        match codec {
            Some(c) => sw.with_codec(c),
            None => sw,
        }
    };
    let mut shard_writers: Vec<ShardWriter<'a>> = (0..buckets.len()).map(|_| make_shard_writer()).collect();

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

    let mut bucket_seeded_ok: Vec<HashMap<String, bool>> = vec![HashMap::new(); buckets.len()];
    match (&dir.start.join, parent_seed) {
        (None, _) => {
            for &(b_idx, d_idx) in &carried_locs {
                let (reg, rw) = shard_writers[b_idx].run_with_forms();
                let mut ft = FormTables::new(reg, rw);
                if let Some(carry_writer) = &buckets[b_idx][d_idx].carry {
                    carry_writer.seeded(&mut ft, Ok(()));
                }
                bucket_seeded_ok[b_idx].insert(buckets[b_idx][d_idx].name.clone(), true);
            }
        }
        (Some(join), Some((plan, parent))) if join.carried && !carried_locs.is_empty() => {
            let read = plan.read;
            for &(b, d) in &carried_locs {
                let dataset = &mut buckets[b][d];
                let name = dataset.name.clone();
                let outcome: Result<(), String> = if !parent.seeded_ok.get(&name).copied().unwrap_or(false) {
                    Err(format!("the earlier session's {name} was not the branch's own at the join, so it cannot be carried on"))
                } else if read < parent.parent_first {
                    Err(format!("the earlier session began after hour {read}"))
                } else if parent.checkpoints.get(&read).and_then(|map| map.get(&name)).is_some() {
                    let loaded_at_first = if plan.load_hour_follows && dataset.fold.takes_up_load_hour() {
                        match parent.checkpoints.get_mut(&first).and_then(|map| map.get_mut(&name)).map(|c| &mut c.fold) {
                            Some(FoldSnapshot::Ready(folds)) => {
                                if let Some(mut at_fold) = folds.pop() {
                                    at_fold.joined(dataset::fold::Seam { last: plan.parent_through, first, handed: first });
                                    dataset.fold = at_fold;
                                    true
                                } else {
                                    false
                                }
                            }
                            Some(FoldSnapshot::Whole(load_records)) => {
                                let mut at_fold = Folding::open(dataset.registration, &dataset.instance, facts);
                                if at_fold.import(load_records).is_ok() {
                                    at_fold.joined(dataset::fold::Seam { last: plan.parent_through, first, handed: first });
                                    dataset.fold = at_fold;
                                    true
                                } else {
                                    false
                                }
                            }
                            _ => false,
                        }
                    } else {
                        false
                    };
                    let cp = parent.checkpoints.get_mut(&read).and_then(|map| map.get_mut(&name)).expect("checked present");
                    let imported = if loaded_at_first {
                        if let FoldSnapshot::Ready(folds) = &mut cp.fold {
                            let _ = folds.pop();
                        }
                        Ok(())
                    } else {
                        match &mut cp.fold {
                            FoldSnapshot::Ready(folds) => match folds.pop() {
                                Some(mut ready) => {
                                    ready.joined(dataset::fold::Seam { last: plan.parent_through, first, handed: read });
                                    for hour in carry::gaps(read, first) {
                                        ready.gap(hour);
                                    }
                                    dataset.fold = ready;
                                    Ok(())
                                }
                                None => Err(format!("the earlier session holds no carried state of {name}")),
                            },
                            FoldSnapshot::Whole(records) => dataset.fold.import(records).map(|()| {
                                dataset.fold.joined(dataset::fold::Seam { last: plan.parent_through, first, handed: read });
                                for hour in carry::gaps(read, first) {
                                    dataset.fold.gap(hour);
                                }
                            }),
                            FoldSnapshot::None => Err(format!("the earlier session holds no carried state of {name}")),
                        }
                    };
                    if imported.is_ok() {
                        let (reg, rw) = shard_writers[b].run_with_forms();
                        let mut ft = FormTables::new(reg, rw);
                        match &cp.writer {
                            WriterSnapshot::Series(lines, dark) => {
                                if let Some(series_name) = RecordedForms::series_name(dataset) {
                                    RecordedForms::inherit_series(dataset, &mut ft, &series_name, read, first, (lines.clone(), dark.clone()));
                                }
                            }
                            WriterSnapshot::History(spans) => {
                                RecordedForms::inherit_history_in_memory(dataset, read, first, spans.clone());
                            }
                            WriterSnapshot::Log(known) => {
                                RecordedForms::inherit_log_in_memory(dataset, &mut ft, join.parent, read, known.clone());
                            }
                            WriterSnapshot::None => {}
                        }
                    }
                    imported
                } else {
                    Err(format!("the earlier session holds no carried state of {name}"))
                };
                let ok = outcome.is_ok();
                if !ok {
                    dataset.fold = Folding::open(dataset.registration, &dataset.instance, facts);
                    dataset.at_load = None;
                }
                let (reg, rw) = shard_writers[b].run_with_forms();
                let mut ft = FormTables::new(reg, rw);
                if let Some(carry_writer) = &dataset.carry {
                    carry_writer.seeded(&mut ft, outcome);
                }
                bucket_seeded_ok[b].insert(name, ok);
            }
            if drop_parent_after_seed {
                parent.checkpoints.clear();
                parent.seeded_ok.clear();
            }
        }
        (Some(_), _) => {
            for &(b_idx, d_idx) in &carried_locs {
                let (reg, rw) = shard_writers[b_idx].run_with_forms();
                let mut ft = FormTables::new(reg, rw);
                if let Some(carry_writer) = &buckets[b_idx][d_idx].carry {
                    carry_writer.seeded(&mut ft, Err(carry::NOT_CARRIED.to_owned()));
                }
                bucket_seeded_ok[b_idx].insert(buckets[b_idx][d_idx].name.clone(), false);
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

    let mut wave_driver = if !buckets.is_empty() {
        let regs: Vec<Registration> = buckets.iter().flat_map(|group| group.iter().map(|d| d.registration)).collect();
        let driver = Driver::new_serial(&regs, facts);
        for (t, cols, keyed) in driver.tables() {
            merge_table(*t, cols, *keyed);
        }
        Some(driver)
    } else {
        None
    };

    if rebuild_engaged {
        for (t, cols, keyed) in engaged_raw_tables() {
            merge_table(t, &cols, keyed);
        }
    }

    for (_, cols, _) in &mut union_tables {
        cols.sort_unstable();
        cols.dedup();
    }

    let mut store = make_store(&union_tables, first);
    let mut workers: Vec<ShardWorker<'a>> = Vec::with_capacity(buckets.len() + usize::from(rebuild_engaged));
    let mut base_idx = 0usize;
    for ((group, sw), seeded_ok) in buckets.into_iter().zip(shard_writers).zip(bucket_seeded_ok) {
        let len = group.len();
        workers.push(ShardWorker {
            kind: WorkerKind::Datasets { datasets: group, base_idx },
            run_id: dir.run,
            branch,
            writer: sw,
            capture_at: capture_at.clone(),
            captured: HashMap::new(),
            seeded_ok,
        });
        base_idx += len;
    }
    if rebuild_engaged {
        let mut sw = make_shard_writer();
        let mut engaged = EngagedForm::default();
        {
            let (reg, rw) = sw.run_with_forms();
            let mut ft = FormTables::new(reg, rw);
            let begin = RunBegin { run: dir.run, branch, start: &dir.start, committed: None };
            engaged.begin_run(&begin, &mut ft);
        }
        workers.insert(
            0,
            ShardWorker {
                kind: WorkerKind::Engaged(Box::new(engaged)),
                run_id: dir.run,
                branch,
                writer: sw,
                capture_at: BTreeMap::new(),
                captured: HashMap::new(),
                seeded_ok: HashMap::new(),
            },
        );
    }

    let mut streams: Vec<TableStream> = union_tables
        .par_iter()
        .map(|(table, cols, _)| -> io::Result<TableStream> {
            let tid = TableId::from(*table);
            let Some(tdir_idx) = dir.tables.iter().position(|t| t.spec.table == tid) else {
                return Ok(TableStream::Missing(*table));
            };
            let tdir = &dir.tables[tdir_idx];
            if LOGS.contains(table) {
                Ok(TableStream::Log(Box::new(LogTableStream {
                    table: *table,
                    tdir_idx,
                    cols: cols.clone(),
                    log: LogStream::new(tdir),
                    standing_pos: 0,
                    last_standing: None,
                    current_status: Status::NotRecorded,
                    log_forgotten: 0,
                    log_appended: 0,
                })))
            } else {
                let keys = src.keys(tdir).map_err(io::Error::from)?.keys().to_vec();
                let key_len = keys.len();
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
                    keys,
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
        }
        let is_first = hour == first;
        if streams.iter().any(|s| s.needs_load(hour)) {
            streams.par_iter_mut().try_for_each(|stream| {
                check_cancelled(cancel)?;
                stream.prepare(src, hour)
            })?;
        }
        store.begin_hour(hour, &[])?;
        for stream in &mut streams {
            stream.apply_hour(src, dir, &source_lexicon, &mut store, is_first, hour)?;
        }
        store.settle();
        let prepared = match wave_driver.as_mut() {
            Some(driver) => Some(driver.prepare_hour(hour, is_first, &store)?),
            None => None,
        };
        let driver_ctx = wave_driver.as_ref().zip(prepared);
        if workers.len() <= 1 {
            for worker in &mut workers {
                worker.step_hour(&store, driver_ctx, hour, is_first, through, facts)?;
            }
        } else {
            workers.par_iter_mut().try_for_each(|worker| worker.step_hour(&store, driver_ctx, hour, is_first, through, facts))?;
        }
        if let Some(driver) = wave_driver.as_mut() {
            driver.finish_hour(&store);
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
    drop(wave_driver);
    check_cancelled(cancel)?;
    let finished: Vec<(FormShard, HashMap<String, bool>, HashMap<Hour, HashMap<String, DatasetCheckpoint>>)> = workers
        .into_par_iter()
        .map(|worker| {
            check_cancelled(cancel)?;
            worker.finish(&store, through, facts)
        })
        .collect::<io::Result<Vec<_>>>()?;
    drop(store);
    let need_handoff = !capture_at.is_empty();
    let mut shards = Vec::with_capacity(finished.len());
    let mut all_seeded: HashMap<String, bool> = HashMap::new();
    let mut all_checkpoints: HashMap<Hour, HashMap<String, DatasetCheckpoint>> = HashMap::new();
    for (shard, seeded, captured) in finished {
        shards.push(shard);
        if need_handoff {
            all_seeded.extend(seeded);
            for (hour, map) in captured {
                all_checkpoints.entry(hour).or_default().extend(map);
            }
        }
    }
    let handoff = need_handoff.then_some(RunHandoff { parent_first: first, seeded_ok: all_seeded, checkpoints: all_checkpoints });
    let added_strings = shared_lexicon.lock().unwrap_or_else(PoisonError::into_inner).take_pending();
    Ok((shards, base_lex_len, added_strings, handoff))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_born_in_a_rebuild_reads_a_column_the_file_does_not_hold_as_not_recorded() {
        let table = RecordedTable::CountryFactories;
        let columns: Vec<usize> = (0..recording_writer::spec::store_kinds()[table.index()].len()).collect();
        let (&trailing, held) = columns.split_last().expect("the table has value columns");
        let mut store = make_store(&[(table, columns.clone(), false)], 0);
        store.begin_hour(0, &[]).expect("hour begins");
        let mut ord_to_slot = vec![UNPLACED];
        let slot = birth_state_row(&mut store, table.index(), &mut ord_to_slot, &[trailing], 0, 7, Some(3)).expect("row born");
        store.settle();
        let view = store.view(table.index());
        assert_eq!(slot, 3);
        assert_eq!(view.value(trailing, slot), SValue::Unrecorded, "a column the file does not hold reads as not recorded");
        assert!(held.iter().all(|&col| view.value(col, slot) != SValue::Unrecorded), "a column the file holds reads as it holds it");
    }

    #[test]
    fn plan_waves_covers_every_stale_form_once_and_bounds_workers_and_weight() {
        let all: BTreeSet<String> = crate::cache::expected_groups().into_iter().map(|group| group.name).collect();
        let stale = StaleForms {
            total_groups: all.len(),
            groups: all.clone(),
            orphans: BTreeSet::new(),
            fresh_forms: BTreeSet::new(),
            any_branch_carried: true,
        };
        let waves = plan_waves(&stale, 8);
        assert!(waves.len() > 1, "full rebuild splits into bounded waves");
        let mut seen = BTreeSet::new();
        for wave in &waves {
            if wave.engaged {
                assert!(wave.buckets.is_empty(), "engaged runs in its own wave");
                assert!(seen.insert(engagement_fold::form::NAME.to_owned()));
            } else {
                assert!(!wave.buckets.is_empty() && wave.buckets.len() <= 8);
                let wave_mem: usize = wave.buckets.iter().flatten().map(|spec| memory_weight(spec.decl.name)).sum();
                if wave.buckets.len() > 1 {
                    assert!(wave_mem <= MAX_WAVE_MEM_WEIGHT, "wave memory weight {wave_mem} exceeded {MAX_WAVE_MEM_WEIGHT}");
                }
                for spec in wave.buckets.iter().flatten() {
                    assert!(seen.insert(spec.name.clone()), "duplicate form {}", spec.name);
                }
            }
        }
        assert_eq!(seen, all, "every expected stale form appears in exactly one wave");
    }
}
