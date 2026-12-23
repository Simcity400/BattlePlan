use std::collections::{HashMap, HashSet};
use std::io;
use std::ops::{Range, RangeInclusive};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError, RwLock};

use recording_format::cell::OPTIONAL_NONE;
use recording_format::ids::year_of;
use recording_format::{AmendEntry, Birth, ColumnKind, FormDecl, FormKind, LogBlockEntry, RecordingFile, RunDir, Shape, TableDir};

use crate::{FactPack, Pack};
use crate::source::{ABSENT, Changes, CompactEpoch, MISSING, Plane, UNRECORDED, Undo, VALUE, Width, Words, width};
use crate::source::{
    Amendment, Chunks, Cursor, Epoch, EpochEntry, Lexicon, LogRows, Mark, Marks, Parent, RunInfo, Segment, Source, TableInfo, YearPage, capture_of, kind_of,
};
use crate::{Carry, Cell, ColumnId, Evidence, Facts, Field, FormId, Hour, Key, Kind, LogRow, NONE_REASON, Refused, Revision, RunId, Standing, TableId};
use recording_format::marks::{READ, READS, WHOLE};

const LOG_BLOCK_CACHE_CAP: usize = 64;
const LOG_BLOCK_CACHE_BYTES: usize = 4 << 20;
const AMENDMENT_CACHE_CAP: usize = 64;
const AMENDMENT_CACHE_BYTES: usize = 2 << 20;
const COMPACT_EPOCH_CACHE_CAP: usize = 2048;
const COMPACT_EPOCH_CACHE_BYTES: usize = 48 << 20;
const COMPACT_EPOCH_MAX_ENTRY_BYTES: usize = 3 << 20;

type BlockKey = (RunId, TableId, u64);
type CompactKey = (RunId, TableId, Field, Hour);

struct CompactEntry {
    epoch: Arc<CompactEpoch>,
    bytes: usize,
    stamp: AtomicU64,
}

#[derive(Default)]
struct CompactCache {
    entries: HashMap<CompactKey, CompactEntry>,
    seen: HashSet<CompactKey>,
    aborted: HashSet<CompactKey>,
    bytes: usize,
    clock: AtomicU64,
}

impl CompactCache {
    fn get(&self, key: CompactKey) -> Option<Arc<CompactEpoch>> {
        let entry = self.entries.get(&key)?;
        let tick = self.clock.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        entry.stamp.store(tick, Ordering::Relaxed);
        Some(Arc::clone(&entry.epoch))
    }

    fn is_hot(&self, key: CompactKey) -> bool {
        self.seen.contains(&key) && !self.aborted.contains(&key)
    }

    fn note_seen(&mut self, key: CompactKey) {
        if !self.aborted.contains(&key) {
            self.seen.insert(key);
        }
    }

    fn note_aborted(&mut self, key: CompactKey) {
        self.seen.remove(&key);
        self.aborted.insert(key);
    }

    fn insert(&mut self, key: CompactKey, epoch: Arc<CompactEpoch>) {
        let size = epoch.bytes();
        if size > COMPACT_EPOCH_MAX_ENTRY_BYTES || size > COMPACT_EPOCH_CACHE_BYTES {
            self.aborted.insert(key);
            self.seen.remove(&key);
            return;
        }
        if let Some(prev) = self.entries.remove(&key) {
            self.bytes = self.bytes.saturating_sub(prev.bytes);
        }
        while !self.entries.is_empty()
            && (self.entries.len() >= COMPACT_EPOCH_CACHE_CAP || self.bytes.saturating_add(size) > COMPACT_EPOCH_CACHE_BYTES)
        {
            let Some(&victim) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.stamp.load(Ordering::Relaxed))
                .map(|(k, _)| k)
            else {
                break;
            };
            if let Some(removed) = self.entries.remove(&victim) {
                self.bytes = self.bytes.saturating_sub(removed.bytes);
                self.seen.remove(&victim);
            }
        }
        let tick = self.clock.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        self.bytes = self.bytes.saturating_add(size);
        self.entries.insert(key, CompactEntry { epoch, bytes: size, stamp: AtomicU64::new(tick) });
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.entries.shrink_to_fit();
        self.seen.clear();
        self.seen.shrink_to_fit();
        self.aborted.clear();
        self.aborted.shrink_to_fit();
        self.bytes = 0;
    }
}

fn compact_map(column: ColumnId, kind: Kind, run_first: Hour) -> Option<recording_format::CompactMap> {
    if column.field == Field::Alive {
        return Some(recording_format::CompactMap::Alive(run_first));
    }
    match kind {
        Kind::OptionalI32 | Kind::OptionalU32 => Some(recording_format::CompactMap::Optional32),
        Kind::OptionalI64 | Kind::OptionalU64 => None,
        _ => match width(kind) {
            Width::One => Some(recording_format::CompactMap::Plain(1)),
            Width::Two => Some(recording_format::CompactMap::Plain(2)),
            Width::Four => Some(recording_format::CompactMap::Plain(4)),
            Width::Eight => Some(recording_format::CompactMap::Plain(8)),
            Width::Var => None,
        },
    }
}

fn compact_vals_to_words(vals: recording_format::CompactVals) -> Words {
    match vals {
        recording_format::CompactVals::One(v) => Words::One(v),
        recording_format::CompactVals::Two(v) => Words::Two(v),
        recording_format::CompactVals::Four(v) => Words::Four(v),
        recording_format::CompactVals::Eight(v) => Words::Eight(v),
    }
}

fn raw_to_compact(kind: Kind, raw: recording_format::RawCompactEpoch) -> CompactEpoch {
    CompactEpoch::new(
        kind,
        raw.first,
        raw.last,
        raw.keys_count,
        compact_vals_to_words(raw.snap_vals),
        raw.snap_states,
        raw.hour_offsets,
        raw.keys,
        compact_vals_to_words(raw.xor_vals),
        raw.xor_states,
    )
}

fn log_rows_bytes(rows: &recording_format::LogRows) -> usize {
    let planes: usize = rows
        .fields
        .iter()
        .map(|p| p.numbers.capacity() * std::mem::size_of::<i64>() + p.states.as_ref().map_or(0, Vec::capacity))
        .sum();
    std::mem::size_of::<recording_format::LogRows>()
        + rows.born.capacity() * std::mem::size_of::<Hour>()
        + rows.keys.capacity() * std::mem::size_of::<Key>()
        + rows.kinds.capacity() * std::mem::size_of::<ColumnKind>()
        + rows.fields.capacity() * std::mem::size_of::<recording_format::log::Plane>()
        + planes
        + rows.heap.capacity()
        + rows.spans.capacity() * std::mem::size_of::<(u32, u32)>()
}

fn amendments_bytes(a: &recording_format::Amendments) -> usize {
    std::mem::size_of::<recording_format::Amendments>()
        + a.hours.capacity() * std::mem::size_of::<Hour>()
        + a.rows.capacity() * std::mem::size_of::<u64>()
        + a.fields.capacity() * std::mem::size_of::<u16>()
        + a.states.as_ref().map_or(0, Vec::capacity)
        + a.numbers.capacity() * std::mem::size_of::<i64>()
        + a.kinds.capacity() * std::mem::size_of::<ColumnKind>()
        + a.heap.capacity()
        + a.spans.capacity() * std::mem::size_of::<(u32, u32)>()
}

struct BlockLru<T> {
    entries: Vec<(BlockKey, Arc<T>, usize)>,
    bytes: usize,
}

impl<T> Default for BlockLru<T> {
    fn default() -> Self {
        Self { entries: Vec::new(), bytes: 0 }
    }
}

impl<T> BlockLru<T> {
    fn get(&mut self, key: BlockKey) -> Option<Arc<T>> {
        let pos = self.entries.iter().position(|(k, ..)| *k == key)?;
        let entry = self.entries.remove(pos);
        let value = Arc::clone(&entry.1);
        self.entries.push(entry);
        Some(value)
    }

    fn insert(&mut self, key: BlockKey, value: Arc<T>, size: usize, cap_entries: usize, cap_bytes: usize) {
        if let Some(pos) = self.entries.iter().position(|(k, ..)| *k == key) {
            let removed = self.entries.remove(pos);
            self.bytes = self.bytes.saturating_sub(removed.2);
        }
        if size > cap_bytes {
            return;
        }
        while !self.entries.is_empty() && (self.entries.len() >= cap_entries || self.bytes.saturating_add(size) > cap_bytes) {
            let removed = self.entries.remove(0);
            self.bytes = self.bytes.saturating_sub(removed.2);
        }
        self.bytes = self.bytes.saturating_add(size);
        self.entries.push((key, value, size));
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.entries.shrink_to_fit();
        self.bytes = 0;
    }
}

enum InFlightError {
    Refused(io::ErrorKind, recording_format::Refused),
    Io(io::ErrorKind, String),
}

impl InFlightError {
    fn from_io(err: &io::Error) -> Self {
        if let Some(refused) = err.get_ref().and_then(|inner| inner.downcast_ref::<recording_format::Refused>()) {
            Self::Refused(err.kind(), refused.clone())
        } else {
            Self::Io(err.kind(), err.to_string())
        }
    }

    fn to_io(&self) -> io::Error {
        match self {
            Self::Refused(kind, refused) => io::Error::new(*kind, refused.clone()),
            Self::Io(kind, msg) => io::Error::new(*kind, msg.clone()),
        }
    }
}

struct InFlight<T> {
    done: Mutex<Option<Result<Arc<T>, InFlightError>>>,
    signal: Condvar,
}

struct SingleFlight<T> {
    active: Mutex<HashMap<BlockKey, Arc<InFlight<T>>>>,
}

impl<T> Default for SingleFlight<T> {
    fn default() -> Self {
        Self { active: Mutex::new(HashMap::new()) }
    }
}

impl<T> SingleFlight<T> {
    fn run(&self, key: BlockKey, make: impl FnOnce() -> io::Result<Arc<T>>) -> io::Result<Arc<T>> {
        let (slot, leader) = {
            let mut active = self.active.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(existing) = active.get(&key) {
                (Arc::clone(existing), false)
            } else {
                let slot = Arc::new(InFlight { done: Mutex::new(None), signal: Condvar::new() });
                active.insert(key, Arc::clone(&slot));
                (slot, true)
            }
        };
        if !leader {
            let mut guard = slot.done.lock().unwrap_or_else(PoisonError::into_inner);
            while guard.is_none() {
                guard = slot.signal.wait(guard).unwrap_or_else(PoisonError::into_inner);
            }
            return match guard.as_ref().expect("in-flight result") {
                Ok(val) => Ok(Arc::clone(val)),
                Err(err) => Err(err.to_io()),
            };
        }
        struct Cleanup<'a, T>(&'a SingleFlight<T>, BlockKey, Arc<InFlight<T>>, bool);
        impl<T> Drop for Cleanup<'_, T> {
            fn drop(&mut self) {
                if !self.3 {
                    let mut done = self.2.done.lock().unwrap_or_else(PoisonError::into_inner);
                    if done.is_none() {
                        *done = Some(Err(InFlightError::Io(io::ErrorKind::Other, "in-flight block load cancelled".to_owned())));
                    }
                    self.2.signal.notify_all();
                    drop(done);
                    self.0.active.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.1);
                }
            }
        }
        let mut guard = Cleanup(self, key, Arc::clone(&slot), false);
        let result = make();
        let stored = match &result {
            Ok(val) => Ok(Arc::clone(val)),
            Err(err) => Err(InFlightError::from_io(err)),
        };
        {
            let mut done = slot.done.lock().unwrap_or_else(PoisonError::into_inner);
            *done = Some(stored);
            slot.signal.notify_all();
        }
        self.active.lock().unwrap_or_else(PoisonError::into_inner).remove(&key);
        guard.3 = true;
        result
    }
}

pub struct File {
    file: Arc<RecordingFile>,
    revision: Revision,
    runs: Vec<RunInfo>,
    dirs: Vec<RunDir>,
    lexicon_lens: Vec<u32>,
    facts: Facts,
    log_blocks: Mutex<BlockLru<recording_format::LogRows>>,
    log_blocks_flight: SingleFlight<recording_format::LogRows>,
    amendments: Mutex<BlockLru<recording_format::Amendments>>,
    amendments_flight: SingleFlight<recording_format::Amendments>,
    compact_epochs: RwLock<CompactCache>,
    release_gen: AtomicU64,
}

fn refused(error: recording_format::Refused) -> Refused {
    Refused::new(error.name(), error.to_string())
}

fn text(lexicon: &recording_format::Lexicon, id: recording_format::StringId) -> Arc<str> {
    Arc::from(lexicon.get(id).unwrap_or_default())
}

fn standing(held: recording_format::Standing, lexicon: &recording_format::Lexicon) -> Standing {
    match held {
        recording_format::Standing::Complete => Standing::Complete,
        recording_format::Standing::Truncated { missing } => Standing::Truncated { missing },
        recording_format::Standing::Unavailable(reason) => Standing::Unavailable(text(lexicon, reason)),
        recording_format::Standing::NotRecorded(reason) => Standing::NotRecorded(text(lexicon, reason)),
        recording_format::Standing::Withheld(reason) => Standing::Withheld(text(lexicon, reason)),
    }
}

fn evidence(held: recording_format::Evidence) -> Evidence {
    match held {
        recording_format::Evidence::Counters => Evidence::Counters,
        recording_format::Evidence::Only => Evidence::Only,
        recording_format::Evidence::Process => Evidence::Process,
        recording_format::Evidence::Unrecorded => Evidence::Unrecorded,
        recording_format::Evidence::Unconfirmed => Evidence::Unconfirmed,
    }
}

fn form(table: TableId, forms: &[FormDecl]) -> Option<&FormDecl> {
    match table {
        TableId::Form(id) | TableId::Carry(id) => forms.get(usize::from(id.0)),
        TableId::Recorded(_) => None,
    }
}

fn changed(table: &TableDir) -> Option<Refused> {
    let recorded = table.spec.table.recorded()?;
    let schema = recorded.schema();
    for column in &table.spec.columns {
        let Field::Value(index) = column.field else { continue };
        let Some(&expected) = schema.get(usize::from(index)) else { continue };
        let expected_kind = ColumnKind::of(expected);
        if column.kind != expected_kind {
            return Some(Refused::new(
                "changed table",
                format!("{recorded:?} column {index} was recorded as {:?}; this build's schema expects {expected_kind:?}", column.kind),
            ));
        }
    }
    None
}

fn kinds(table: &TableDir) -> Vec<Kind> {
    if let Some(recorded) = table.spec.table.recorded() {
        return recorded.schema().iter().map(|&kind| kind_of(kind)).collect();
    }
    table
        .spec
        .columns
        .iter()
        .filter(|column| matches!(column.field, Field::Value(_)))
        .map(|column| match column.kind {
            ColumnKind::Number => Kind::I64,
            ColumnKind::Bytes => Kind::Opaque,
        })
        .collect()
}

fn title(table: TableId, forms: &[FormDecl]) -> Arc<str> {
    match (table.recorded(), form(table, forms)) {
        (Some(recorded), _) => Arc::from(format!("{recorded:?}")),
        (None, Some(declared)) => Arc::from(declared.name.as_str()),
        (None, None) => Arc::from(format!("{table:?}")),
    }
}

fn run_info(dir: &RunDir, lexicon: &recording_format::Lexicon, forms: &[FormDecl]) -> RunInfo {
    let last_year = year_of(dir.start.first, dir.through.max(dir.start.first)) + 1;
    let mut tables: Vec<TableInfo> = dir
        .tables
        .iter()
        .map(|table| {
            let declared = form(table.spec.table, forms);
            let kinds = kinds(table);
            let added = match declared.map(|declared| declared.kind) {
                Some(FormKind::Totals) => (0..kinds.len() as u16).filter(|column| column % 2 == 0).collect(),
                _ => Vec::new(),
            };
            let mut fields: Vec<Field> = table
                .spec
                .columns
                .iter()
                .map(|column| column.field)
                .filter(|field| match field {
                    Field::Value(index) => usize::from(*index) < kinds.len(),
                    _ => true,
                })
                .collect();
            if table.spec.table.recorded().is_some() {
                let present = fields.iter().filter(|field| matches!(field, Field::Value(_))).count();
                fields.extend((present..kinds.len()).map(|index| Field::Value(index as u16)));
            }
            TableInfo {
                table: table.spec.table,
                title: title(table.spec.table, forms),
                kinds,
                fields,
                owner: table.spec.owner,
                log: table.spec.shape == Shape::Log,
                truncatable: table.spec.truncatable,
                capture: capture_of(table.spec.capture),
                carry: declared.map_or(Carry::Local, |declared| declared.carry),
                added,
                refresh: table.spec.refresh,
                standing: table.standings.runs().iter().map(|&(hour, held)| (hour, standing(held, lexicon))).collect(),
                years: table.columns.iter().map(|column| column.years.len() as u32).max().unwrap_or(0).max(last_year),
                refused: changed(table),
            }
        })
        .collect();
    tables.sort_by_key(|table| table.table);
    let parent = dir.start.join.map(|join| Parent { run: join.parent, hour: join.hour, evidence: evidence(join.evidence), carried: join.carried, rereads: false });
    let candidates = dir.start.candidates.iter().map(|candidate| Parent { run: candidate.parent, hour: candidate.hour, evidence: evidence(candidate.evidence), carried: false, rereads: false }).collect();
    RunInfo {
        id: dir.run,
        first: dir.start.first,
        last: dir.through,
        live: !dir.finished,
        loaded: dir.start.loaded,
        segments: vec![Segment { first: dir.start.first, last: dir.through, gap_after: None }],
        parent,
        candidates,
        spool_branch: dir.start.branch,
        tables,
    }
}

fn mark_rereads(file: &RecordingFile, runs: &mut [RunInfo], dirs: &[RunDir], at: usize) {
    let child = &dirs[at];
    let rereads = |parent: &Parent| {
        let found = runs.binary_search_by_key(&parent.run, |held| held.id).ok();
        found.is_some_and(|parent_at| crate::links::rereads(file, &dirs[parent_at], child, parent.hour))
    };
    let parent = runs[at].parent.as_ref().map(rereads);
    let candidates: Vec<bool> = runs[at].candidates.iter().map(rereads).collect();
    let run = &mut runs[at];
    if let (Some(held), Some(rereads)) = (run.parent.as_mut(), parent) {
        held.rereads = rereads;
    }
    for (held, rereads) in run.candidates.iter_mut().zip(candidates) {
        held.rereads = rereads;
    }
}

struct SpilledFact {
    length: u64,
    load: crate::FactLoader,
    file: std::sync::OnceLock<Result<std::fs::File, String>>,
}

impl SpilledFact {
    fn open_temp() -> io::Result<std::fs::File> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let pid = std::process::id();
        let dir = std::env::temp_dir();
        for _ in 0..32 {
            let seq = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = dir.join(format!("bp-fact-{pid}-{seq}.tmp"));
            let mut opts = std::fs::OpenOptions::new();
            opts.read(true).write(true).create_new(true);
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                const FILE_ATTRIBUTE_TEMPORARY: u32 = 0x0000_0100;
                const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
                opts.attributes(FILE_ATTRIBUTE_TEMPORARY).custom_flags(FILE_FLAG_DELETE_ON_CLOSE);
            }
            match opts.open(&path) {
                Ok(file) => {
                    #[cfg(unix)]
                    let _ = std::fs::remove_file(&path);
                    return Ok(file);
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(io::ErrorKind::AlreadyExists, "could not create temporary fact file"))
    }

    fn backed(&self) -> io::Result<&std::fs::File> {
        let res = self.file.get_or_init(|| {
            use std::io::Write;
            let bytes = (self.load)().map_err(|e| e.to_string())?;
            let mut file = Self::open_temp().map_err(|e| e.to_string())?;
            file.write_all(&bytes).map_err(|e| e.to_string())?;
            Ok(file)
        });
        res.as_ref().map_err(|e| io::Error::other(e.clone()))
    }
}

impl crate::ReadAt for SpilledFact {
    fn len(&self) -> io::Result<u64> {
        Ok(self.length)
    }

    fn read_at(&self, offset: u64, out: &mut [u8]) -> io::Result<()> {
        let file = self.backed()?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::FileExt;
            let mut done = 0usize;
            while done < out.len() {
                let n = file.seek_read(&mut out[done..], offset + done as u64)?;
                if n == 0 {
                    return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "spilled fact truncated"));
                }
                done += n;
            }
            Ok(())
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::FileExt;
            file.read_exact_at(out, offset)
        }
    }
}

fn facts(file: &RecordingFile) -> Result<Facts, Refused> {
    let mut packs = Vec::with_capacity(file.facts().len());
    for listed in file.facts() {
        let pack = if let Some((_, read, offset, length)) = file.fact_extent(&listed.name).map_err(refused)? {
            Pack::Sliced { read, offset, length, loaded: Arc::new(std::sync::OnceLock::new()) }
        } else if let Some((_, length, load)) = file.fact_loader(&listed.name).map_err(refused)? {
            let spilled: Arc<dyn crate::ReadAt + Send + Sync> = Arc::new(SpilledFact {
                length,
                load,
                file: std::sync::OnceLock::new(),
            });
            Pack::Sliced {
                read: spilled,
                offset: 0,
                length,
                loaded: Arc::new(std::sync::OnceLock::new()),
            }
        } else {
            continue;
        };
        packs.push(FactPack { name: listed.name.clone(), format: listed.format, pack });
    }
    Ok(Facts { packs })
}

pub fn run_directories(file: &RecordingFile) -> impl Iterator<Item = Result<RunDir, Refused>> + '_ {
    file.runs().iter().map(move |listed| file.run_dir(listed.run).map_err(refused))
}

impl File {
    pub(crate) fn open_from_previous(previous: &File, read: Arc<dyn crate::ReadAt + Send + Sync>) -> Result<File, Refused> {
        let file = RecordingFile::open(read).map_err(refused)?;
        let held = file.revision();
        let revision = Revision { number: held.number, length: held.length, root: held.root };
        let forms = &file.root().forms;
        let reused: HashMap<recording_format::RunRef, usize> = previous
            .file
            .runs()
            .iter()
            .enumerate()
            .map(|(at, &listed)| (listed, at))
            .collect();
        let mut runs = Vec::with_capacity(file.runs().len());
        let mut dirs = Vec::with_capacity(file.runs().len());
        let mut lexicon_lens = Vec::with_capacity(file.runs().len());
        let mut fresh = Vec::new();
        for &listed in file.runs() {
            if let Some(&old) = reused.get(&listed) {
                runs.push(previous.runs[old].clone());
                dirs.push(previous.dirs[old].clone());
                lexicon_lens.push(previous.lexicon_lens[old]);
                continue;
            }
            let dir = file.run_dir(listed.run).map_err(refused)?;
            let lexicon = file.lexicon(&dir).map_err(refused)?;
            lexicon_lens.push(u32::try_from(lexicon.len()).unwrap_or(u32::MAX));
            runs.push(run_info(&dir, &lexicon, forms));
            dirs.push(dir);
            fresh.push(runs.len() - 1);
        }
        for at in fresh {
            mark_rereads(&file, &mut runs, &dirs, at);
        }
        let facts = facts(&file)?;
        Ok(File {
            file: Arc::new(file),
            revision,
            runs,
            dirs,
            lexicon_lens,
            facts,
            log_blocks: Mutex::new(BlockLru::default()),
            log_blocks_flight: SingleFlight::default(),
            amendments: Mutex::new(BlockLru::default()),
            amendments_flight: SingleFlight::default(),
            compact_epochs: RwLock::new(CompactCache::default()),
            release_gen: AtomicU64::new(0),
        })
    }

    pub fn open(read: Arc<dyn crate::ReadAt + Send + Sync>) -> Result<File, Refused> {
        let file = RecordingFile::open(read).map_err(refused)?;
        Self::from_file(file)
    }

    pub(crate) fn open_inline(read: Arc<dyn crate::ReadAt + Send + Sync>) -> Result<File, Refused> {
        let file = RecordingFile::open(read).map_err(refused)?;
        Self::from_file_inner(file, false, false)
    }

    pub(crate) fn open_overlay(read: Arc<dyn crate::ReadAt + Send + Sync>) -> Result<File, Refused> {
        let file = RecordingFile::open(read).map_err(refused)?;
        Self::from_file_inner(file, true, false)
    }

    pub fn from_file(file: RecordingFile) -> Result<File, Refused> {
        Self::from_file_inner(file, false, true)
    }

    fn from_file_inner(file: RecordingFile, overlay: bool, spread: bool) -> Result<File, Refused> {
        let held = file.revision();
        let revision = Revision { number: held.number, length: held.length, root: held.root };
        let forms = &file.root().forms;
        let listed_runs = file.runs();
        let (mut runs, dirs, lexicon_lens) = if spread && listed_runs.len() >= 2 {
            let file_ref = &file;
            let loaded: Result<Vec<(RunInfo, RunDir, u32)>, Refused> = std::thread::scope(|scope| {
                let mut handles = Vec::with_capacity(listed_runs.len());
                for &listed in listed_runs {
                    handles.push(scope.spawn(move || -> Result<(RunInfo, RunDir, u32), Refused> {
                        let dir = file_ref.run_dir(listed.run).map_err(refused)?;
                        let lexicon = file_ref.lexicon(&dir).map_err(refused)?;
                        let lex_len = u32::try_from(lexicon.len()).unwrap_or(u32::MAX);
                        let info = run_info(&dir, &lexicon, forms);
                        Ok((info, dir, lex_len))
                    }));
                }
                let mut out = Vec::with_capacity(handles.len());
                for handle in handles {
                    out.push(handle.join().expect("run directory loader panicked")?);
                }
                Ok(out)
            });
            let loaded = loaded?;
            let mut runs = Vec::with_capacity(loaded.len());
            let mut dirs = Vec::with_capacity(loaded.len());
            let mut lexicon_lens = Vec::with_capacity(loaded.len());
            for (info, dir, lex_len) in loaded {
                runs.push(info);
                dirs.push(dir);
                lexicon_lens.push(lex_len);
            }
            (runs, dirs, lexicon_lens)
        } else {
            let mut runs = Vec::with_capacity(listed_runs.len());
            let mut dirs = Vec::with_capacity(listed_runs.len());
            let mut lexicon_lens = Vec::with_capacity(listed_runs.len());
            for dir in run_directories(&file) {
                let dir = dir?;
                let lexicon = file.lexicon(&dir).map_err(refused)?;
                lexicon_lens.push(u32::try_from(lexicon.len()).unwrap_or(u32::MAX));
                runs.push(run_info(&dir, &lexicon, forms));
                dirs.push(dir);
            }
            (runs, dirs, lexicon_lens)
        };
        if !overlay {
            if spread && runs.len() >= 2 {
                let file_ref = &file;
                let runs_ref = &runs;
                let dirs_ref = &dirs;
                let flags: Vec<(Option<bool>, Vec<bool>)> = std::thread::scope(|scope| {
                    let mut handles = Vec::with_capacity(runs_ref.len());
                    for at in 0..runs_ref.len() {
                        handles.push(scope.spawn(move || {
                            let child = &dirs_ref[at];
                            let rereads = |parent: &Parent| {
                                let found = runs_ref.binary_search_by_key(&parent.run, |held| held.id).ok();
                                found.is_some_and(|parent_at| crate::links::rereads(file_ref, &dirs_ref[parent_at], child, parent.hour))
                            };
                            let parent = runs_ref[at].parent.as_ref().map(rereads);
                            let candidates: Vec<bool> = runs_ref[at].candidates.iter().map(rereads).collect();
                            (parent, candidates)
                        }));
                    }
                    handles.into_iter().map(|h| h.join().expect("mark_rereads worker panicked")).collect()
                });
                for (run, (parent, candidates)) in runs.iter_mut().zip(flags) {
                    if let (Some(held), Some(rereads)) = (run.parent.as_mut(), parent) {
                        held.rereads = rereads;
                    }
                    for (held, rereads) in run.candidates.iter_mut().zip(candidates) {
                        held.rereads = rereads;
                    }
                }
            } else {
                for at in 0..runs.len() {
                    mark_rereads(&file, &mut runs, &dirs, at);
                }
            }
        }
        let facts = if overlay { Facts::default() } else { facts(&file)? };
        Ok(File {
            file: Arc::new(file),
            revision,
            runs,
            dirs,
            lexicon_lens,
            facts,
            log_blocks: Mutex::new(BlockLru::default()),
            log_blocks_flight: SingleFlight::default(),
            amendments: Mutex::new(BlockLru::default()),
            amendments_flight: SingleFlight::default(),
            compact_epochs: RwLock::new(CompactCache::default()),
            release_gen: AtomicU64::new(0),
        })
    }

    pub fn recording_file(&self) -> &RecordingFile {
        &self.file
    }

    pub(crate) fn lexicon_len(&self, run: RunId) -> u32 {
        self.runs.binary_search_by_key(&run, |held| held.id).map_or(0, |at| self.lexicon_lens[at])
    }

    fn dir(&self, run: RunId) -> io::Result<&RunDir> {
        self.runs.binary_search_by_key(&run, |held| held.id).map(|at| &self.dirs[at]).map_err(|_| io::Error::other(format!("session {} is not in this recording", run.0)))
    }

    fn table(&self, run: RunId, table: TableId) -> io::Result<(&RunDir, &TableDir)> {
        let dir = self.dir(run)?;
        let held = dir.table(table).ok_or_else(|| io::Error::other(format!("session {} holds no table {table:?}", run.0)))?;
        Ok((dir, held))
    }

    fn info(&self, run: RunId, table: TableId) -> io::Result<&TableInfo> {
        let at = self.runs.binary_search_by_key(&run, |held| held.id).map_err(|_| io::Error::other(format!("session {} is not in this recording", run.0)))?;
        self.runs[at].table(table).ok_or_else(|| io::Error::other(format!("session {} holds no table {table:?}", run.0)))
    }

    fn load_log_block(&self, run: RunId, table: TableId, block: &LogBlockEntry) -> io::Result<Arc<recording_format::LogRows>> {
        let key = (run, table, block.first_row);
        let gen_before = self.release_gen.load(Ordering::Acquire);
        if let Some(rows) = self.log_blocks.lock().unwrap_or_else(PoisonError::into_inner).get(key) {
            return Ok(rows);
        }
        self.log_blocks_flight.run(key, || {
            if let Some(rows) = self.log_blocks.lock().unwrap_or_else(PoisonError::into_inner).get(key) {
                return Ok(rows);
            }
            let rows = Arc::new(self.file.log_rows(block).map_err(|error| in_hours(&self.title(run, table), "the log block", block.first, block.last, error))?);
            let size = log_rows_bytes(&rows);
            let mut cache = self.log_blocks.lock().unwrap_or_else(PoisonError::into_inner);
            if self.release_gen.load(Ordering::Acquire) == gen_before {
                cache.insert(key, Arc::clone(&rows), size, LOG_BLOCK_CACHE_CAP, LOG_BLOCK_CACHE_BYTES);
            }
            Ok(rows)
        })
    }

    fn blocks(&self, run: RunId, table: TableId, wanted: &[&LogBlockEntry]) -> io::Result<Vec<Arc<recording_format::LogRows>>> {
        if wanted.is_empty() {
            return Ok(Vec::new());
        }
        let mut slots: Vec<Option<Arc<recording_format::LogRows>>> = Vec::with_capacity(wanted.len());
        let mut missing: Vec<(usize, &LogBlockEntry)> = Vec::new();
        {
            let mut cache = self.log_blocks.lock().unwrap_or_else(PoisonError::into_inner);
            for (i, &block) in wanted.iter().enumerate() {
                if let Some(rows) = cache.get((run, table, block.first_row)) {
                    slots.push(Some(rows));
                } else {
                    slots.push(None);
                    missing.push((i, block));
                }
            }
        }
        if missing.len() >= 2 {
            let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8).min(missing.len());
            let chunk = missing.len().div_ceil(threads);
            let loaded: Vec<io::Result<Vec<(usize, Arc<recording_format::LogRows>)>>> = std::thread::scope(|scope| {
                let handles: Vec<_> = missing
                    .chunks(chunk)
                    .map(|slice| {
                        scope.spawn(move || {
                            let mut part = Vec::with_capacity(slice.len());
                            for &(idx, block) in slice {
                                part.push((idx, self.load_log_block(run, table, block)?));
                            }
                            Ok(part)
                        })
                    })
                    .collect();
                handles.into_iter().map(|h| h.join().expect("log block worker panicked")).collect()
            });
            for part in loaded {
                for (idx, rows) in part? {
                    slots[idx] = Some(rows);
                }
            }
        } else {
            for (idx, block) in missing {
                slots[idx] = Some(self.load_log_block(run, table, block)?);
            }
        }
        Ok(slots.into_iter().map(|s| s.expect("every requested log block loaded")).collect())
    }

    fn amendments_blocks(&self, run: RunId, table: TableId, wanted: &[&AmendEntry], column_kinds: &[ColumnKind]) -> io::Result<Vec<Arc<recording_format::Amendments>>> {
        if wanted.is_empty() {
            return Ok(Vec::new());
        }
        let mut slots: Vec<Option<Arc<recording_format::Amendments>>> = Vec::with_capacity(wanted.len());
        let mut missing: Vec<(usize, &AmendEntry)> = Vec::new();
        {
            let mut cache = self.amendments.lock().unwrap_or_else(PoisonError::into_inner);
            for (i, &entry) in wanted.iter().enumerate() {
                if let Some(decoded) = cache.get((run, table, entry.extent.offset)) {
                    slots.push(Some(decoded));
                } else {
                    slots.push(None);
                    missing.push((i, entry));
                }
            }
        }
        if missing.len() >= 2 {
            let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8).min(missing.len());
            let chunk = missing.len().div_ceil(threads);
            let loaded: Vec<io::Result<Vec<(usize, Arc<recording_format::Amendments>)>>> = std::thread::scope(|scope| {
                let handles: Vec<_> = missing
                    .chunks(chunk)
                    .map(|slice| {
                        scope.spawn(move || {
                            let mut part = Vec::with_capacity(slice.len());
                            for &(idx, entry) in slice {
                                part.push((idx, self.amendments_block(run, table, entry, column_kinds)?));
                            }
                            Ok(part)
                        })
                    })
                    .collect();
                handles.into_iter().map(|h| h.join().expect("amendments block worker panicked")).collect()
            });
            for part in loaded {
                for (idx, decoded) in part? {
                    slots[idx] = Some(decoded);
                }
            }
        } else {
            for (idx, entry) in missing {
                slots[idx] = Some(self.amendments_block(run, table, entry, column_kinds)?);
            }
        }
        Ok(slots.into_iter().map(|s| s.expect("every requested amendments block loaded")).collect())
    }

    fn amendments_block(&self, run: RunId, table: TableId, entry: &AmendEntry, column_kinds: &[ColumnKind]) -> io::Result<Arc<recording_format::Amendments>> {
        let key = (run, table, entry.extent.offset);
        let gen_before = self.release_gen.load(Ordering::Acquire);
        if let Some(decoded) = self.amendments.lock().unwrap_or_else(PoisonError::into_inner).get(key) {
            return Ok(decoded);
        }
        self.amendments_flight.run(key, || {
            if let Some(decoded) = self.amendments.lock().unwrap_or_else(PoisonError::into_inner).get(key) {
                return Ok(decoded);
            }
            let decoded = Arc::new(self.file.amendments(entry, column_kinds).map_err(|error| in_hours(&self.title(run, table), "the amendments", entry.first, entry.last, error))?);
            let size = amendments_bytes(&decoded);
            let mut cache = self.amendments.lock().unwrap_or_else(PoisonError::into_inner);
            if self.release_gen.load(Ordering::Acquire) == gen_before {
                cache.insert(key, Arc::clone(&decoded), size, AMENDMENT_CACHE_CAP, AMENDMENT_CACHE_BYTES);
            }
            Ok(decoded)
        })
    }

    pub(crate) fn log_through_selected(&self, run: RunId, table: TableId, rows: Range<u64>, through: Hour, fields: Option<&[u16]>, reason_offset: u32) -> io::Result<(Vec<LogRow>, Vec<Cell<'static>>, usize)> {
        let (_, held) = self.table(run, table)?;
        let kinds = &self.info(run, table)?.kinds;
        let columns = kinds.len();
        if rows.start >= rows.end {
            return Ok((Vec::new(), Vec::new(), columns));
        }
        let wanted_field: Option<Vec<bool>> = fields.map(|selected| {
            let mut mask = vec![false; columns];
            for &field in selected {
                if let Some(slot) = mask.get_mut(usize::from(field)) {
                    *slot = true;
                }
            }
            mask
        });
        let wanted: Vec<&LogBlockEntry> = held
            .log_blocks
            .iter()
            .filter(|block| block.first_row < rows.end && block.first_row + u64::from(block.rows) > rows.start && block.first <= through)
            .collect();
        let cap: usize = wanted
            .iter()
            .map(|block| {
                let start = block.first_row.max(rows.start);
                let end = (block.first_row + u64::from(block.rows)).min(rows.end);
                usize::try_from(end.saturating_sub(start)).unwrap_or(0)
            })
            .sum();
        let mut out_rows = Vec::with_capacity(cap);
        let mut out_cells = Vec::with_capacity(cap.saturating_mul(columns));
        for decoded in self.blocks(run, table, &wanted)? {
            for at in 0..decoded.rows() {
                let row = decoded.first_row + at as u64;
                if !rows.contains(&row) || decoded.born[at] > through {
                    continue;
                }
                out_rows.push(LogRow { row, key: decoded.keys[at], born: decoded.born[at] });
                for (field, &kind) in kinds.iter().enumerate() {
                    if wanted_field.as_ref().is_some_and(|mask| !mask[field]) {
                        out_cells.push(Cell::Absent);
                        continue;
                    }
                    let cell = if field < decoded.fields.len() { decoded.cell(at, field) } else { recording_format::Cell::Unrecorded };
                    out_cells.push(Convert { kind, alive: false, run_first: 0, reason_offset }.owned(cell)?);
                }
            }
        }
        if out_rows.is_empty() || held.amendments.is_empty() {
            return Ok((out_rows, out_cells, columns));
        }
        let first_row = out_rows[0].row;
        let last_row = out_rows[out_rows.len() - 1].row;
        let contiguous = out_rows.len() as u64 == (last_row - first_row + 1);
        let column_kinds: Vec<ColumnKind> = held.spec.columns.iter().map(|column| column.kind).collect();
        let mut seen_low: Vec<u64> = vec![0u64; out_rows.len()];
        let mut seen_high: std::collections::HashSet<(usize, u16)> = std::collections::HashSet::new();
        let amend_entries: Vec<&AmendEntry> = held
            .amendments
            .iter()
            .rev()
            .filter(|entry| entry.first <= through && entry.low <= last_row && entry.high >= first_row)
            .collect();
        for decoded in self.amendments_blocks(run, table, &amend_entries, &column_kinds)? {
            let end = decoded.through(through);
            for at in (0..end).rev() {
                let field = decoded.fields[at];
                if wanted_field.as_ref().is_some_and(|mask| !mask.get(usize::from(field)).copied().unwrap_or(false)) {
                    continue;
                }
                let row = decoded.rows[at];
                if row < first_row || row > last_row {
                    continue;
                }
                let index = if contiguous {
                    (row - first_row) as usize
                } else {
                    match out_rows.binary_search_by_key(&row, |held| held.row) {
                        Ok(index) => index,
                        Err(_) => continue,
                    }
                };
                let Some(&kind) = kinds.get(usize::from(field)) else { continue };
                if field < 64 {
                    let bit = 1u64 << field;
                    if seen_low[index] & bit != 0 {
                        continue;
                    }
                    seen_low[index] |= bit;
                } else if !seen_high.insert((index, field)) {
                    continue;
                }
                out_cells[index * columns + usize::from(field)] = Convert { kind, alive: false, run_first: 0, reason_offset }.owned(decoded.cell(at))?;
            }
        }
        Ok((out_rows, out_cells, columns))
    }

    pub(crate) fn log_through_rows_exact(&self, run: RunId, table: TableId, rows: &[u64], through: Hour, reason_offset: u32) -> io::Result<(Vec<LogRow>, Vec<Cell<'static>>, usize)> {
        let (_, held) = self.table(run, table)?;
        let kinds = &self.info(run, table)?.kinds;
        let columns = kinds.len();
        if rows.is_empty() {
            return Ok((Vec::new(), Vec::new(), columns));
        }
        let wanted: Vec<&LogBlockEntry> = held
            .log_blocks
            .iter()
            .filter(|block| {
                if block.first > through {
                    return false;
                }
                let end = block.first_row + u64::from(block.rows);
                let pos = rows.partition_point(|&r| r < block.first_row);
                pos < rows.len() && rows[pos] < end
            })
            .collect();
        let mut out_rows = Vec::with_capacity(rows.len());
        let mut out_cells = Vec::with_capacity(rows.len().saturating_mul(columns));
        for decoded in self.blocks(run, table, &wanted)? {
            let block_start = decoded.first_row;
            let block_end = block_start + decoded.rows() as u64;
            let mut pos = rows.partition_point(|&r| r < block_start);
            while pos < rows.len() && rows[pos] < block_end {
                let row = rows[pos];
                pos += 1;
                let at = (row - block_start) as usize;
                if decoded.born[at] > through {
                    continue;
                }
                out_rows.push(LogRow { row, key: decoded.keys[at], born: decoded.born[at] });
                for (field, &kind) in kinds.iter().enumerate() {
                    let cell = if field < decoded.fields.len() { decoded.cell(at, field) } else { recording_format::Cell::Unrecorded };
                    out_cells.push(Convert { kind, alive: false, run_first: 0, reason_offset }.owned(cell)?);
                }
            }
        }
        if out_rows.is_empty() || held.amendments.is_empty() {
            return Ok((out_rows, out_cells, columns));
        }
        let column_kinds: Vec<ColumnKind> = held.spec.columns.iter().map(|column| column.kind).collect();
        let mut seen_low: Vec<u64> = vec![0u64; out_rows.len()];
        let mut seen_high: std::collections::HashSet<(usize, u16)> = std::collections::HashSet::new();
        let amend_entries: Vec<&AmendEntry> = held
            .amendments
            .iter()
            .rev()
            .filter(|entry| {
                if entry.first > through {
                    return false;
                }
                let pos = out_rows.partition_point(|r| r.row < entry.low);
                pos < out_rows.len() && out_rows[pos].row <= entry.high
            })
            .collect();
        for decoded in self.amendments_blocks(run, table, &amend_entries, &column_kinds)? {
            let end = decoded.through(through);
            for at in (0..end).rev() {
                let row = decoded.rows[at];
                let Ok(index) = out_rows.binary_search_by_key(&row, |held| held.row) else { continue };
                let field = decoded.fields[at];
                let Some(&kind) = kinds.get(usize::from(field)) else { continue };
                if field < 64 {
                    let bit = 1u64 << field;
                    if seen_low[index] & bit != 0 {
                        continue;
                    }
                    seen_low[index] |= bit;
                } else if !seen_high.insert((index, field)) {
                    continue;
                }
                out_cells[index * columns + usize::from(field)] = Convert { kind, alive: false, run_first: 0, reason_offset }.owned(decoded.cell(at))?;
            }
        }
        Ok((out_rows, out_cells, columns))
    }
}

enum Bound {
    Row(u64),
    Inside(usize),
}

fn bound(table: &TableDir, hour: Hour, through: bool) -> Bound {
    for (at, block) in table.log_blocks.iter().enumerate() {
        let after = if through { block.first > hour } else { block.first >= hour };
        if after {
            return Bound::Row(block.first_row);
        }
        let inside = if through { block.last > hour } else { block.last >= hour };
        if inside {
            return Bound::Inside(at);
        }
    }
    Bound::Row(table.rows())
}

fn bound_in(rows: &recording_format::LogRows, hour: Hour, through: bool) -> u64 {
    let within = if through { rows.born.partition_point(|&born| born <= hour) } else { rows.born.partition_point(|&born| born < hour) };
    rows.first_row + within as u64
}

fn damaged(what: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.into())
}

fn in_hours(title: &str, part: &str, first: Hour, last: Hour, error: recording_format::Refused) -> io::Error {
    if matches!(error, recording_format::Refused::Superseded { .. }) {
        return io::Error::from(error);
    }
    let error = io::Error::from(error);
    if error.kind() == io::ErrorKind::InvalidData { damaged(format!("{title}, {part} of hours {first} to {last}: {error}")) } else { error }
}

impl File {
    fn title(&self, run: RunId, table: TableId) -> String {
        self.info(run, table).map_or_else(|_| format!("{table:?}"), |info| info.title.to_string())
    }
}

fn optional(kind: Kind) -> bool {
    matches!(kind, Kind::OptionalI32 | Kind::OptionalU32)
}

pub(crate) enum Read<'a> {
    Number(u64),
    Bytes(&'a [u8]),
    State(u8, u32),
}

#[inline]
fn shift_reason(id: u32, offset: u32) -> u32 {
    if offset == 0 || id == NONE_REASON.0 {
        id
    } else {
        id.saturating_add(offset)
    }
}

pub(crate) struct Convert {
    pub kind: Kind,
    pub alive: bool,
    pub run_first: Hour,
    pub reason_offset: u32,
}

impl Convert {
    pub(crate) fn read<'a>(&self, cell: recording_format::Cell<'a>) -> io::Result<Read<'a>> {
        Ok(match cell {
            recording_format::Cell::Value(recording_format::Value::Number(value)) if self.alive => match Birth::from_number(value, self.run_first) {
                Some(Birth::At(hour)) => Read::Number(u64::from(hour as u32)),
                Some(Birth::BeforeStretch) => Read::Number(u64::from(self.run_first as u32)),
                None => return Err(damaged(format!("an alive value ({value}) names no birth"))),
            },
            recording_format::Cell::Value(recording_format::Value::Number(value)) if optional(self.kind) && value == OPTIONAL_NONE => Read::State(MISSING, NONE_REASON.0),
            recording_format::Cell::Value(recording_format::Value::Number(value)) => match self.kind {
                Kind::OptionalI32 | Kind::OptionalU32 => Read::Number(u64::from(value as u32)),
                _ => Read::Number(value as u64),
            },
            recording_format::Cell::Value(recording_format::Value::Bytes(bytes)) if matches!(self.kind, Kind::OptionalI64 | Kind::OptionalU64) => match bytes.len() {
                0 => Read::State(MISSING, NONE_REASON.0),
                8 => Read::Number(u64::from_le_bytes(bytes.try_into().expect("eight bytes"))),
                other => return Err(damaged(format!("an optional 64-bit value holds {other} bytes"))),
            },
            recording_format::Cell::Value(recording_format::Value::Bytes(bytes)) => Read::Bytes(bytes),
            recording_format::Cell::Missing(reason) => Read::State(MISSING, shift_reason(reason.0, self.reason_offset)),
            recording_format::Cell::Unrecorded => Read::State(UNRECORDED, 0),
            recording_format::Cell::Absent => Read::State(ABSENT, 0),
        })
    }

    pub(crate) fn plane(&self, plane: &mut Plane, cell: recording_format::Cell<'_>) -> io::Result<()> {
        match self.read(cell)? {
            Read::Number(word) => plane.push_value(word),
            Read::Bytes(bytes) => plane.push_bytes(bytes),
            Read::State(state, reason) => plane.push_state(state, reason),
        }
        Ok(())
    }

    fn change(&self, changes: &mut Changes, hour: Hour, ordinal: u32, cell: recording_format::Cell<'_>) -> io::Result<()> {
        match self.read(cell)? {
            Read::Number(word) => changes.push_value(hour, ordinal, word),
            Read::Bytes(bytes) => changes.push_bytes(hour, ordinal, bytes),
            Read::State(state, reason) => changes.push_state(hour, ordinal, state, reason),
        }
        Ok(())
    }

    fn bulk(&self, words: &Words) -> bool {
        !self.alive && !matches!(words, Words::Var(_))
    }

    fn supports_plane_prior(&self) -> bool {
        !self.alive && !matches!(self.kind, Kind::OptionalI32 | Kind::OptionalU32 | Kind::OptionalI64 | Kind::OptionalU64)
    }

    fn owned(&self, cell: recording_format::Cell<'_>) -> io::Result<Cell<'static>> {
        let mut plane = Plane::new(self.kind);
        self.plane(&mut plane, cell)?;
        Ok(plane.cell(0).into_owned())
    }
}
pub(crate) struct Sink {
    pub(crate) convert: Convert,
    pub(crate) epoch: Option<Epoch>,
}

const _: () = assert!(
    VALUE == recording_format::State::Value as u8
        && MISSING == recording_format::State::Missing as u8
        && UNRECORDED == recording_format::State::Unrecorded as u8
        && ABSENT == recording_format::State::Absent as u8
);

fn plain_word(number: i64) -> u64 {
    number as u64
}

fn optional_word(number: i64) -> u64 {
    u64::from(number as u32)
}

fn plain_missing_shifted(state: u8, number: i64, offset: u32) -> Option<u32> {
    (state == MISSING).then(|| shift_reason(recording_format::cell::reason_of(number).0, offset))
}

fn optional_missing_shifted(state: u8, number: i64, offset: u32) -> Option<u32> {
    match state {
        VALUE if number == OPTIONAL_NONE => Some(NONE_REASON.0),
        _ => plain_missing_shifted(state, number, offset),
    }
}

fn format_damage(error: io::Error) -> recording_format::Refused {
    recording_format::Refused::Damaged { what: "an epoch", detail: error.to_string() }
}

impl recording_format::EpochSink for Sink {
    fn begin(&mut self, _kind: ColumnKind, first: Hour, through: Hour, keys: usize, changes: usize) -> Result<(), recording_format::Refused> {
        let mut snapshot = Plane::new(self.convert.kind);
        snapshot.reserve(keys);
        let mut run = Changes::new(self.convert.kind);
        run.reserve(changes);
        self.epoch = Some(Epoch { first, last: through, snapshot, changes: run });
        Ok(())
    }

    fn snapshot(&mut self, _ordinal: u32, cell: recording_format::Cell<'_>) -> Result<(), recording_format::Refused> {
        let Some(epoch) = &mut self.epoch else { return Err(format_damage(io::Error::other("a snapshot before its epoch began"))) };
        self.convert.plane(&mut epoch.snapshot, cell).map_err(format_damage)
    }

    fn part(&mut self, _after: Hour, through: Hour, changes: usize) -> Result<(), recording_format::Refused> {
        if let Some(epoch) = &mut self.epoch {
            epoch.last = through;
            epoch.changes.reserve(changes);
        }
        Ok(())
    }

    fn change(&mut self, hour: Hour, ordinal: u32, cell: recording_format::Cell<'_>) -> Result<(), recording_format::Refused> {
        let Some(epoch) = &mut self.epoch else { return Err(format_damage(io::Error::other("a change before its epoch began"))) };
        self.convert.change(&mut epoch.changes, hour, ordinal, cell).map_err(format_damage)
    }

    fn snapshot_absent(&mut self, _from: u32, count: usize) -> Result<(), recording_format::Refused> {
        let Some(epoch) = &mut self.epoch else { return Err(format_damage(io::Error::other("a snapshot before its epoch began"))) };
        epoch.snapshot.grow(epoch.snapshot.len() + count);
        Ok(())
    }

    fn snapshot_numbers(&mut self, states: &[u8], numbers: &[i64]) -> Result<(), recording_format::Refused> {
        let Some(epoch) = &mut self.epoch else { return Err(format_damage(io::Error::other("a snapshot before its epoch began"))) };
        let offset = self.convert.reason_offset;
        if self.convert.bulk(&epoch.snapshot.words) {
            match optional(self.convert.kind) {
                true => epoch.snapshot.extend_numbers(states, numbers, optional_word, |s, n| optional_missing_shifted(s, n, offset)),
                false => epoch.snapshot.extend_plain_numbers(states, numbers, plain_word, |s, n| plain_missing_shifted(s, n, offset)),
            }
            return Ok(());
        }
        if self.convert.alive && !matches!(epoch.snapshot.words, Words::Var(_)) {
            let run_first = self.convert.run_first;
            for (&state, &number) in states.iter().zip(numbers) {
                if state == VALUE && Birth::from_number(number, run_first).is_none() {
                    return Err(format_damage(damaged(format!("an alive value ({number}) names no birth"))));
                }
            }
            epoch.snapshot.extend_plain_numbers(
                states,
                numbers,
                |number| if number == 0 { u64::from(run_first as u32) } else { u64::from((i64::from(run_first) + number - 1) as i32 as u32) },
                |s, n| plain_missing_shifted(s, n, offset),
            );
            return Ok(());
        }
        for (&state, &number) in states.iter().zip(numbers) {
            self.convert.plane(&mut epoch.snapshot, recording_format::number_cell(state, number)).map_err(format_damage)?;
        }
        Ok(())
    }

    fn snapshot_bytes(&mut self, states: &[u8], indices: &[i64], heap: &[u8], spans: &[(u32, u32)]) -> Result<(), recording_format::Refused> {
        let Some(epoch) = &mut self.epoch else { return Err(format_damage(io::Error::other("a snapshot before its epoch began"))) };
        let offset = self.convert.reason_offset;
        if matches!(epoch.snapshot.words, Words::Var(_)) && !matches!(self.convert.kind, Kind::OptionalI64 | Kind::OptionalU64) {
            epoch.snapshot.extend_bytes_bulk(states, indices, heap, spans, |s, n| plain_missing_shifted(s, n, offset));
            return Ok(());
        }
        for (at, (&state, &idx)) in states.iter().zip(indices).enumerate() {
            let cell = match state {
                VALUE => {
                    let (off, len) = spans.get(idx as usize).copied().unwrap_or((0, 0));
                    recording_format::Cell::Value(recording_format::Value::Bytes(&heap[off as usize..(off + len) as usize]))
                }
                MISSING => recording_format::Cell::Missing(recording_format::cell::reason_of(idx)),
                UNRECORDED => recording_format::Cell::Unrecorded,
                _ => recording_format::Cell::Absent,
            };
            self.convert.plane(&mut epoch.snapshot, cell).map_err(format_damage)?;
            let _ = at;
        }
        Ok(())
    }

    fn numbers(&mut self, hour: Hour, ordinals: &[u32], states: &[u8], values: &[i64]) -> Result<(), recording_format::Refused> {
        let Some(epoch) = &mut self.epoch else { return Err(format_damage(io::Error::other("a change before its epoch began"))) };
        let offset = self.convert.reason_offset;
        if self.convert.bulk(&epoch.changes.words) {
            match optional(self.convert.kind) {
                true => epoch.changes.extend_numbers(hour, ordinals, states, values, optional_word, |s, n| optional_missing_shifted(s, n, offset)),
                false => epoch.changes.extend_numbers(hour, ordinals, states, values, plain_word, |s, n| plain_missing_shifted(s, n, offset)),
            }
            return Ok(());
        }
        for ((&ordinal, &state), &value) in ordinals.iter().zip(states).zip(values) {
            self.convert.change(&mut epoch.changes, hour, ordinal, recording_format::number_cell(state, value)).map_err(format_damage)?;
        }
        Ok(())
    }

    fn end(&mut self, last: Hour) -> Result<(), recording_format::Refused> {
        if let Some(epoch) = &mut self.epoch {
            epoch.last = epoch.last.max(last);
        }
        Ok(())
    }
}

struct PlaneSink<'a> {
    convert: &'a Convert,
    plane: &'a mut Plane,
    undo: Option<&'a mut Undo>,
}

struct SkipSnapshot(bool);

impl recording_format::EpochSink for SkipSnapshot {
    fn begin(&mut self, _kind: ColumnKind, _first: Hour, _through: Hour, _keys: usize, _changes: usize) -> Result<(), recording_format::Refused> {
        Ok(())
    }

    fn snapshot(&mut self, _ordinal: u32, _cell: recording_format::Cell<'_>) -> Result<(), recording_format::Refused> {
        Ok(())
    }

    fn snapshot_absent(&mut self, _from: u32, _count: usize) -> Result<(), recording_format::Refused> {
        Ok(())
    }

    fn snapshot_numbers(&mut self, _states: &[u8], _numbers: &[i64]) -> Result<(), recording_format::Refused> {
        Ok(())
    }

    fn snapshot_bytes(&mut self, _states: &[u8], _indices: &[i64], _heap: &[u8], _spans: &[(u32, u32)]) -> Result<(), recording_format::Refused> {
        Ok(())
    }

    fn part(&mut self, _after: Hour, _through: Hour, _changes: usize) -> Result<(), recording_format::Refused> {
        Ok(())
    }

    fn change(&mut self, _hour: Hour, _ordinal: u32, _cell: recording_format::Cell<'_>) -> Result<(), recording_format::Refused> {
        Ok(())
    }

    fn provides_prior(&self) -> bool {
        self.0
    }

    fn end(&mut self, _last: Hour) -> Result<(), recording_format::Refused> {
        Ok(())
    }
}

impl recording_format::EpochSink for PlaneSink<'_> {
    fn begin(&mut self, _kind: ColumnKind, _first: Hour, _through: Hour, keys: usize, _changes: usize) -> Result<(), recording_format::Refused> {
        self.plane.clear();
        self.plane.reserve(keys);
        Ok(())
    }

    fn snapshot(&mut self, _ordinal: u32, cell: recording_format::Cell<'_>) -> Result<(), recording_format::Refused> {
        self.convert.plane(self.plane, cell).map_err(format_damage)
    }

    fn part(&mut self, _after: Hour, _through: Hour, _changes: usize) -> Result<(), recording_format::Refused> {
        Ok(())
    }

    fn change(&mut self, hour: Hour, ordinal: u32, cell: recording_format::Cell<'_>) -> Result<(), recording_format::Refused> {
        let at = ordinal as usize;
        if let Some(undo) = self.undo.as_deref_mut() {
            self.plane.save_undo(undo, hour, ordinal);
        }
        match self.convert.read(cell).map_err(format_damage)? {
            Read::Number(word) => {
                self.plane.put_word(at, word);
                self.plane.record_word(hour, ordinal, word);
            }
            Read::Bytes(bytes) => {
                self.plane.put_bytes(at, bytes);
                self.plane.record_bytes(hour, ordinal, bytes);
            }
            Read::State(state, reason) => {
                self.plane.put_state(at, state, reason);
                self.plane.record_state(hour, ordinal, state, reason);
            }
        }
        Ok(())
    }

    fn snapshot_absent(&mut self, _from: u32, count: usize) -> Result<(), recording_format::Refused> {
        self.plane.grow(self.plane.len() + count);
        Ok(())
    }

    fn snapshot_numbers(&mut self, states: &[u8], numbers: &[i64]) -> Result<(), recording_format::Refused> {
        let offset = self.convert.reason_offset;
        if self.convert.bulk(&self.plane.words) {
            match optional(self.convert.kind) {
                true => self.plane.extend_numbers(states, numbers, optional_word, |s, n| optional_missing_shifted(s, n, offset)),
                false => self.plane.extend_plain_numbers(states, numbers, plain_word, |s, n| plain_missing_shifted(s, n, offset)),
            }
            return Ok(());
        }
        if self.convert.alive && !matches!(self.plane.words, Words::Var(_)) {
            let run_first = self.convert.run_first;
            for (&state, &number) in states.iter().zip(numbers) {
                if state == VALUE && Birth::from_number(number, run_first).is_none() {
                    return Err(format_damage(damaged(format!("an alive value ({number}) names no birth"))));
                }
            }
            self.plane.extend_plain_numbers(
                states,
                numbers,
                |number| if number == 0 { u64::from(run_first as u32) } else { u64::from((i64::from(run_first) + number - 1) as i32 as u32) },
                |s, n| plain_missing_shifted(s, n, offset),
            );
            return Ok(());
        }
        for (&state, &number) in states.iter().zip(numbers) {
            self.convert.plane(self.plane, recording_format::number_cell(state, number)).map_err(format_damage)?;
        }
        Ok(())
    }

    fn snapshot_bytes(&mut self, states: &[u8], indices: &[i64], heap: &[u8], spans: &[(u32, u32)]) -> Result<(), recording_format::Refused> {
        let offset = self.convert.reason_offset;
        if matches!(self.plane.words, Words::Var(_)) && !matches!(self.convert.kind, Kind::OptionalI64 | Kind::OptionalU64) {
            self.plane.extend_bytes_bulk(states, indices, heap, spans, |s, n| plain_missing_shifted(s, n, offset));
            return Ok(());
        }
        for (&state, &idx) in states.iter().zip(indices) {
            let cell = match state {
                VALUE => {
                    let (off, len) = spans.get(idx as usize).copied().unwrap_or((0, 0));
                    recording_format::Cell::Value(recording_format::Value::Bytes(&heap[off as usize..(off + len) as usize]))
                }
                MISSING => recording_format::Cell::Missing(recording_format::cell::reason_of(idx)),
                UNRECORDED => recording_format::Cell::Unrecorded,
                _ => recording_format::Cell::Absent,
            };
            self.convert.plane(self.plane, cell).map_err(format_damage)?;
        }
        Ok(())
    }

    fn snapshot_bytes_owned(&mut self, states: Vec<u8>, indices: &[i64], heap: Vec<u8>, spans: &[(u32, u32)]) -> Result<(), recording_format::Refused> {
        let offset = self.convert.reason_offset;
        if matches!(self.plane.words, Words::Var(_)) && !matches!(self.convert.kind, Kind::OptionalI64 | Kind::OptionalU64) {
            self.plane.extend_bytes_bulk_owned(states, indices, heap, spans, |s, n| plain_missing_shifted(s, n, offset));
            return Ok(());
        }
        self.snapshot_bytes(&states, indices, &heap, spans)
    }

    fn number_run(&mut self, groups: &[(Hour, usize)], ordinals: &[u32], states: &[u8], values: &[i64]) -> Result<(), recording_format::Refused> {
        match groups {
            [(hour, _), ..] if self.convert.bulk(&self.plane.words) && !self.plane.recording_events() && self.undo.is_none() => self.numbers(*hour, ordinals, states, values),
            _ => {
                let mut at = 0;
                for &(hour, held) in groups {
                    self.numbers(hour, &ordinals[at..at + held], &states[at..at + held], &values[at..at + held])?;
                    at += held;
                }
                Ok(())
            }
        }
    }

    fn number_deltas(&mut self, groups: &[(Hour, usize)], ordinals: &[u32], states: &[u8], deltas: &[i64]) -> Result<(), recording_format::Refused> {
        let offset = self.convert.reason_offset;
        if self.convert.bulk(&self.plane.words) && !optional(self.convert.kind) && !self.plane.recording_events() && self.undo.is_none() {
            self.plane.put_number_deltas(ordinals, states, deltas, |s, n| plain_missing_shifted(s, n, offset));
            return Ok(());
        }
        let mut at = 0;
        let mut delta = deltas.iter();
        let mut values = Vec::new();
        for &(hour, held) in groups {
            values.clear();
            let mut last: Option<(u32, u8, i64)> = None;
            for (&ordinal, &state) in ordinals[at..at + held].iter().zip(&states[at..at + held]) {
                let raw = if state <= MISSING { delta.next().copied().unwrap_or(0) } else { 0 };
                let previous = match last {
                    Some((key, status, value)) if key == ordinal => (status == VALUE).then_some(value),
                    _ => self.plane.prior_number(ordinal as usize),
                };
                let number = match (state == VALUE, previous) {
                    (true, Some(previous)) => previous.wrapping_add(raw),
                    _ => raw,
                };
                last = Some((ordinal, state, number));
                values.push(number);
            }
            self.numbers(hour, &ordinals[at..at + held], &states[at..at + held], &values)?;
            at += held;
        }
        Ok(())
    }

    fn numbers(&mut self, hour: Hour, ordinals: &[u32], states: &[u8], values: &[i64]) -> Result<(), recording_format::Refused> {
        let offset = self.convert.reason_offset;
        if self.convert.bulk(&self.plane.words) {
            if let Some(undo) = self.undo.as_deref_mut() {
                self.plane.save_undo_numbers(undo, hour, ordinals);
            }
            match optional(self.convert.kind) {
                true => {
                    self.plane.put_numbers(ordinals, states, values, optional_word, |s, n| optional_missing_shifted(s, n, offset));
                    self.plane.record_numbers(hour, ordinals, states, values, optional_word, |s, n| optional_missing_shifted(s, n, offset));
                }
                false => {
                    self.plane.put_numbers(ordinals, states, values, plain_word, |s, n| plain_missing_shifted(s, n, offset));
                    self.plane.record_numbers(hour, ordinals, states, values, plain_word, |s, n| plain_missing_shifted(s, n, offset));
                }
            }
            return Ok(());
        }
        for ((&ordinal, &state), &value) in ordinals.iter().zip(states).zip(values) {
            self.change(hour, ordinal, recording_format::number_cell(state, value))?;
        }
        Ok(())
    }

    fn provides_prior(&self) -> bool {
        self.convert.supports_plane_prior()
    }

    fn prior_number(&self, ordinal: u32) -> Option<i64> {
        self.plane.prior_number(ordinal as usize)
    }

    fn prior_bytes(&self, ordinal: u32) -> Option<&[u8]> {
        self.plane.prior_bytes(ordinal as usize)
    }

    fn end(&mut self, _last: Hour) -> Result<(), recording_format::Refused> {
        Ok(())
    }
}

struct Points<'a> {
    convert: Convert,
    wanted: &'a [u32],
    hour: Hour,
    at: u32,
    held: Vec<Cell<'static>>,
}

impl Points<'_> {
    fn put(&mut self, ordinal: u32, cell: recording_format::Cell<'_>) -> Result<(), recording_format::Refused> {
        if let Ok(at) = self.wanted.binary_search(&ordinal) {
            self.held[at] = self.convert.owned(cell).map_err(format_damage)?;
        }
        Ok(())
    }
}

impl recording_format::EpochSink for Points<'_> {
    fn begin(&mut self, _kind: ColumnKind, _first: Hour, _through: Hour, _keys: usize, _changes: usize) -> Result<(), recording_format::Refused> {
        self.at = 0;
        Ok(())
    }

    fn snapshot(&mut self, _ordinal: u32, cell: recording_format::Cell<'_>) -> Result<(), recording_format::Refused> {
        self.at += 1;
        self.put(self.at - 1, cell)
    }

    fn part(&mut self, _after: Hour, _through: Hour, _changes: usize) -> Result<(), recording_format::Refused> {
        Ok(())
    }

    fn change(&mut self, hour: Hour, ordinal: u32, cell: recording_format::Cell<'_>) -> Result<(), recording_format::Refused> {
        if hour > self.hour {
            return Ok(());
        }
        self.put(ordinal, cell)
    }

    fn snapshot_absent(&mut self, _from: u32, count: usize) -> Result<(), recording_format::Refused> {
        self.at += count as u32;
        Ok(())
    }

    fn snapshot_numbers(&mut self, states: &[u8], numbers: &[i64]) -> Result<(), recording_format::Refused> {
        for (&state, &number) in states.iter().zip(numbers) {
            self.at += 1;
            self.put(self.at - 1, recording_format::number_cell(state, number))?;
        }
        Ok(())
    }

    fn numbers(&mut self, hour: Hour, ordinals: &[u32], states: &[u8], values: &[i64]) -> Result<(), recording_format::Refused> {
        if hour > self.hour {
            return Ok(());
        }
        for ((&ordinal, &state), &value) in ordinals.iter().zip(states).zip(values) {
            self.put(ordinal, recording_format::number_cell(state, value))?;
        }
        Ok(())
    }

    fn end(&mut self, _last: Hour) -> Result<(), recording_format::Refused> {
        Ok(())
    }
}

struct FileCursor {
    file: Arc<RecordingFile>,
    entry: EpochEntry,
    cursor: recording_format::EpochCursor<Vec<u8>>,
    convert: Convert,
    title: Arc<str>,
}

pub(crate) fn damaged_epoch(error: recording_format::Refused, title: &str, first: Hour) -> io::Error {
    if matches!(error, recording_format::Refused::Superseded { .. }) {
        return io::Error::from(error);
    }
    let error = io::Error::from(error);
    if error.kind() == io::ErrorKind::InvalidData { damaged(format!("{title} from hour {first}: {error}")) } else { error }
}

impl Cursor for FileCursor {
    fn first(&self) -> Hour {
        self.cursor.first()
    }

    fn restart(&mut self, plane: &mut Plane) -> io::Result<()> {
        let mut sink = PlaneSink { convert: &self.convert, plane, undo: None };
        self.file.restart_streaming(&self.entry, &mut self.cursor, &mut sink).map_err(|error| damaged_epoch(error, &self.title, self.cursor.first()))
    }

    fn advance(&mut self, plane: &mut Plane, undo: Option<&mut Undo>, hour: Hour) -> io::Result<()> {
        let mut sink = PlaneSink { convert: &self.convert, plane, undo };
        let advanced = self.file.advance_streaming(&self.entry, &mut self.cursor, hour, &mut sink).map_err(|error| damaged_epoch(error, &self.title, self.cursor.first()));
        advanced
    }

    fn done(&self) -> bool {
        self.cursor.done()
    }

    fn held(&self) -> usize {
        self.cursor.held() + std::mem::size_of::<Self>()
    }

    fn recycle(self: Box<Self>) -> Box<dyn std::any::Any + Send> {
        self
    }
}

struct UnrecordedCursor {
    first: Hour,
    keys: usize,
}

fn fill_unrecorded(plane: &mut Plane, keys: usize) {
    plane.clear();
    plane.reserve(keys);
    for _ in 0..keys {
        plane.push_state(UNRECORDED, 0);
    }
}

impl Cursor for UnrecordedCursor {
    fn first(&self) -> Hour {
        self.first
    }

    fn restart(&mut self, plane: &mut Plane) -> io::Result<()> {
        fill_unrecorded(plane, self.keys);
        Ok(())
    }

    fn advance(&mut self, _plane: &mut Plane, _undo: Option<&mut Undo>, _hour: Hour) -> io::Result<()> {
        Ok(())
    }

    fn done(&self) -> bool {
        true
    }

    fn held(&self) -> usize {
        std::mem::size_of::<Self>()
    }

    fn recycle(self: Box<Self>) -> Box<dyn std::any::Any + Send> {
        self
    }
}

impl File {
    pub(crate) fn epoch_shifted(&self, run: RunId, column: ColumnId, entry: &EpochEntry, chunks: Chunks, reason_offset: u32) -> io::Result<Epoch> {
        let info = self.info(run, column.table)?;
        let kind = info.kind(column.field).ok_or_else(|| io::Error::other(format!("{:?} has no column {:?}", column.table, column.field)))?;
        if entry.parts.is_empty() {
            let mut snapshot = Plane::new(kind);
            fill_unrecorded(&mut snapshot, entry.keys as usize);
            return Ok(Epoch { first: entry.first, last: entry.last, snapshot, changes: Changes::new(kind) });
        }
        let run_first = self.dir(run)?.start.first;
        let mut sink = Sink { convert: Convert { kind, alive: column.field == Field::Alive, run_first, reason_offset }, epoch: None };
        match self.file.epoch_into(entry, chunks.first..chunks.end, &mut sink) {
            Ok(()) => sink.epoch.ok_or_else(|| damaged(format!("{} from hour {}: an epoch decoded nothing", info.title, entry.first))),
            Err(error) => Err(damaged_epoch(error, &info.title, entry.first)),
        }
    }

    pub(crate) fn cells_shifted(&self, run: RunId, column: ColumnId, entry: &EpochEntry, chunks: Chunks, hour: Hour, wanted: &[u32], reason_offset: u32) -> io::Result<Vec<Cell<'static>>> {
        let info = self.info(run, column.table)?;
        let kind = info.kind(column.field).ok_or_else(|| io::Error::other(format!("{:?} has no column {:?}", column.table, column.field)))?;
        if entry.parts.is_empty() {
            return Ok(wanted.iter().map(|&ordinal| if ordinal < entry.keys { Cell::Unrecorded } else { Cell::Absent }).collect());
        }
        let run_first = self.dir(run)?.start.first;
        let mut sink = Points { convert: Convert { kind, alive: column.field == Field::Alive, run_first, reason_offset }, wanted, hour, at: 0, held: vec![Cell::Absent; wanted.len()] };
        self.file.seek_epoch_into(entry, chunks.first..chunks.end, hour, &mut sink).map_err(|error| damaged_epoch(error, &info.title, entry.first))?;
        Ok(sink.held)
    }

    pub(crate) fn seek_plane_shifted(&self, run: RunId, column: ColumnId, entry: &EpochEntry, chunks: Chunks, hour: Hour, plane: &mut Plane, reason_offset: u32) -> io::Result<bool> {
        let info = self.info(run, column.table)?;
        let kind = info.kind(column.field).ok_or_else(|| io::Error::other(format!("{:?} has no column {:?}", column.table, column.field)))?;
        if entry.parts.is_empty() {
            fill_unrecorded(plane, entry.keys as usize);
            return Ok(true);
        }
        let run_first = self.dir(run)?.start.first;
        let convert = Convert { kind, alive: column.field == Field::Alive, run_first, reason_offset };
        let mut sink = PlaneSink { convert: &convert, plane, undo: None };
        self.file
            .seek_epoch_into(entry, chunks.first..chunks.end, hour, &mut sink)
            .map_err(|error| damaged_epoch(error, &info.title, entry.first))?;
        Ok(true)
    }

    pub(crate) fn seek_bundle_planes_shifted(
        &self,
        run: RunId,
        requests: &[(ColumnId, &EpochEntry, Chunks, Hour)],
        planes: &mut [&mut Plane],
        reason_offset: u32,
    ) -> io::Result<bool> {
        if requests.len() < 2 {
            return Ok(false);
        }
        let run_first = self.dir(run)?.start.first;
        let mut converts: Vec<Convert> = Vec::with_capacity(requests.len());
        let mut file_reqs: Vec<(&EpochEntry, std::ops::Range<u32>, Hour)> = Vec::with_capacity(requests.len());
        let mut first_title: Option<Arc<str>> = None;
        for &(column, entry, chunks, hour) in requests {
            if entry.parts.is_empty() {
                return Ok(false);
            }
            let info = self.info(run, column.table)?;
            if first_title.is_none() {
                first_title = Some(Arc::clone(&info.title));
            }
            let kind = info.kind(column.field).ok_or_else(|| io::Error::other(format!("{:?} has no column {:?}", column.table, column.field)))?;
            converts.push(Convert { kind, alive: column.field == Field::Alive, run_first, reason_offset });
            file_reqs.push((entry, chunks.first..chunks.end, hour));
        }
        let mut sinks: Vec<PlaneSink<'_>> = converts
            .iter()
            .zip(planes.iter_mut())
            .map(|(convert, plane)| PlaneSink { convert, plane: &mut **plane, undo: None })
            .collect();
        let title = first_title.as_deref().unwrap_or("bundle");
        self.file
            .seek_bundle_epochs_into(&file_reqs, &mut sinks)
            .map_err(|error| damaged_epoch(error, title, requests[0].1.first))
    }

    pub(crate) fn cursor_shifted(&self, run: RunId, column: ColumnId, entry: &EpochEntry, plane: &mut Plane, reuse: Option<Box<dyn Cursor>>, skip_snapshot: bool, reason_offset: u32) -> io::Result<Box<dyn Cursor>> {
        let info = self.info(run, column.table)?;
        let kind = info.kind(column.field).ok_or_else(|| io::Error::other(format!("{:?} has no column {:?}", column.table, column.field)))?;
        if entry.parts.is_empty() {
            if !skip_snapshot {
                fill_unrecorded(plane, entry.keys as usize);
            }
            return Ok(Box::new(UnrecordedCursor { first: entry.first, keys: entry.keys as usize }));
        }
        let run_first = self.dir(run)?.start.first;
        let convert = Convert { kind, alive: column.field == Field::Alive, run_first, reason_offset };
        let mut held = match reuse.map(|held| held.recycle().downcast::<FileCursor>()) {
            Some(Ok(held)) => held,
            _ => Box::new(FileCursor {
                file: Arc::clone(&self.file),
                entry: entry.clone(),
                cursor: recording_format::EpochCursor::default(),
                convert: Convert { kind, alive: false, run_first, reason_offset },
                title: Arc::clone(&info.title),
            }),
        };
        held.file = Arc::clone(&self.file);
        held.entry = entry.clone();
        held.convert = convert;
        held.title = Arc::clone(&info.title);
        let FileCursor { cursor, convert, .. } = &mut *held;
        if skip_snapshot {
            self.file.reopen_streaming(entry, cursor, &mut SkipSnapshot(convert.supports_plane_prior())).map_err(|error| damaged_epoch(error, &info.title, entry.first))?;
        } else {
            let mut sink = PlaneSink { convert, plane, undo: None };
            self.file.reopen_streaming(entry, cursor, &mut sink).map_err(|error| damaged_epoch(error, &info.title, entry.first))?;
        }
        Ok(held)
    }

    pub(crate) fn log_shifted(&self, run: RunId, table: TableId, rows: Range<u64>, reason_offset: u32) -> io::Result<LogRows> {
        let (_, held) = self.table(run, table)?;
        let kinds = &self.info(run, table)?.kinds;
        let columns = kinds.len();
        let mut out = LogRows { columns, rows: Vec::new(), cells: Vec::new(), amendments: Vec::new() };
        let wanted: Vec<&LogBlockEntry> = held.log_blocks.iter().filter(|block| block.first_row < rows.end && block.first_row + u64::from(block.rows) > rows.start).collect();
        for decoded in self.blocks(run, table, &wanted)? {
            for at in 0..decoded.rows() {
                let row = decoded.first_row + at as u64;
                if !rows.contains(&row) {
                    continue;
                }
                out.rows.push(LogRow { row, key: decoded.keys[at], born: decoded.born[at] });
                for (field, &kind) in kinds.iter().enumerate() {
                    let cell = if field < decoded.fields.len() { decoded.cell(at, field) } else { recording_format::Cell::Unrecorded };
                    out.cells.push(Convert { kind, alive: false, run_first: 0, reason_offset }.owned(cell)?);
                }
            }
        }
        let column_kinds: Vec<ColumnKind> = held.spec.columns.iter().map(|column| column.kind).collect();
        for entry in held.amendments.iter().filter(|entry| entry.low < rows.end && entry.high >= rows.start) {
            let decoded = self.amendments_block(run, table, entry, &column_kinds)?;
            for at in 0..decoded.len() {
                let row = decoded.rows[at];
                if !rows.contains(&row) {
                    continue;
                }
                let field = decoded.fields[at];
                let Some(&kind) = kinds.get(usize::from(field)) else { continue };
                out.amendments.push(Amendment { hour: decoded.hours[at], row, column: field, cell: Convert { kind, alive: false, run_first: 0, reason_offset }.owned(decoded.cell(at))? });
            }
        }
        out.amendments.sort_by_key(|amendment| amendment.hour);
        Ok(out)
    }
}

impl Source for File {
    fn revision(&self) -> Revision {
        self.revision
    }

    fn facts(&self) -> &Facts {
        &self.facts
    }

    fn runs(&self) -> &[RunInfo] {
        &self.runs
    }

    fn year(&self, run: RunId, column: ColumnId, year: u32) -> io::Result<YearPage> {
        let (dir, table) = self.table(run, column.table)?;
        let Some(at) = table.spec.column(column.field) else {
            let info = self.info(run, column.table)?;
            if info.kind(column.field).is_some() {
                let epochs = if year == 0 {
                    vec![EpochEntry { first: dir.start.first, last: dir.through.max(dir.start.first), closed: dir.finished, keys: table.keys, changes: 0, parts: crate::source::EpochParts::empty() }]
                } else {
                    Vec::new()
                };
                return Ok(YearPage { epochs });
            }
            return Err(io::Error::other(format!("{:?} has no column {:?}", column.table, column.field)));
        };
        let held = &table.columns[at];
        let mut epochs: Vec<EpochEntry> = match held.years.get(year as usize) {
            Some(Some(extent)) => self.file.year_page(extent)?.epochs,
            _ => Vec::new(),
        };
        epochs.extend(held.recent.iter().filter(|entry| year_of(dir.start.first, entry.first) == year).cloned());
        epochs.sort_by_key(|entry| entry.first);
        epochs.dedup_by_key(|entry| entry.first);
        epochs.shrink_to_fit();
        Ok(YearPage { epochs })
    }

    fn latest_year_at(&self, run: RunId, column: ColumnId, max_year: u32) -> Option<u32> {
        let Ok((dir, table)) = self.table(run, column.table) else {
            return Some(max_year);
        };
        let Some(at) = table.spec.column(column.field) else {
            return match self.info(run, column.table) {
                Ok(info) if info.kind(column.field).is_some() => Some(0),
                _ => Some(max_year),
            };
        };
        let held = &table.columns[at];
        let mut best: Option<u32> = None;
        let top = (max_year as usize).min(held.years.len().saturating_sub(1));
        if !held.years.is_empty() {
            for y in (0..=top).rev() {
                if held.years[y].is_some() {
                    best = Some(y as u32);
                    break;
                }
            }
        }
        for entry in &held.recent {
            let y = year_of(dir.start.first, entry.first);
            if y <= max_year && best.is_none_or(|b| y > b) {
                best = Some(y);
            }
        }
        best
    }

    fn epoch(&self, run: RunId, column: ColumnId, entry: &EpochEntry, chunks: Chunks) -> io::Result<Epoch> {
        self.epoch_shifted(run, column, entry, chunks, 0)
    }

    fn cursors(&self) -> bool {
        true
    }

    fn cells(&self, run: RunId, column: ColumnId, entry: &EpochEntry, chunks: Chunks, hour: Hour, wanted: &[u32]) -> io::Result<Vec<Cell<'static>>> {
        self.cells_shifted(run, column, entry, chunks, hour, wanted, 0)
    }

    fn cursor(&self, run: RunId, column: ColumnId, entry: &EpochEntry, plane: &mut Plane, reuse: Option<Box<dyn Cursor>>, skip_snapshot: bool) -> io::Result<Box<dyn Cursor>> {
        self.cursor_shifted(run, column, entry, plane, reuse, skip_snapshot, 0)
    }

    fn seek_plane(&self, run: RunId, column: ColumnId, entry: &EpochEntry, chunks: Chunks, hour: Hour, plane: &mut Plane) -> io::Result<bool> {
        self.seek_plane_shifted(run, column, entry, chunks, hour, plane, 0)
    }

    fn seek_bundle_planes(&self, run: RunId, requests: &[(ColumnId, &EpochEntry, Chunks, Hour)], planes: &mut [&mut Plane]) -> io::Result<bool> {
        self.seek_bundle_planes_shifted(run, requests, planes, 0)
    }

    fn compact_cached(&self, run: RunId, column: ColumnId, entry: &EpochEntry, chunks: Chunks) -> Option<Arc<CompactEpoch>> {
        if chunks != Chunks::ALL || entry.parts.is_empty() {
            return None;
        }
        let key = (run, column.table, column.field, entry.first);
        self.compact_epochs.read().unwrap_or_else(PoisonError::into_inner).get(key)
    }

    fn is_compact_hot(&self, run: RunId, column: ColumnId, entry: &EpochEntry, chunks: Chunks) -> bool {
        if chunks != Chunks::ALL || entry.parts.is_empty() {
            return false;
        }
        let key = (run, column.table, column.field, entry.first);
        self.compact_epochs.read().unwrap_or_else(PoisonError::into_inner).is_hot(key)
    }

    fn note_compact_seen(&self, run: RunId, column: ColumnId, entry: &EpochEntry, chunks: Chunks) {
        if chunks != Chunks::ALL || entry.parts.is_empty() {
            return;
        }
        let key = (run, column.table, column.field, entry.first);
        let already = {
            let cache = self.compact_epochs.read().unwrap_or_else(PoisonError::into_inner);
            cache.seen.contains(&key) || cache.aborted.contains(&key)
        };
        if !already {
            self.compact_epochs.write().unwrap_or_else(PoisonError::into_inner).note_seen(key);
        }
    }

    fn build_compact_epoch(&self, run: RunId, column: ColumnId, entry: &EpochEntry, chunks: Chunks) -> io::Result<Option<Arc<CompactEpoch>>> {
        if chunks != Chunks::ALL || entry.parts.is_empty() {
            return Ok(None);
        }
        let key = (run, column.table, column.field, entry.first);
        {
            let cache = self.compact_epochs.read().unwrap_or_else(PoisonError::into_inner);
            if let Some(hit) = cache.get(key) {
                return Ok(Some(hit));
            }
            if cache.aborted.contains(&key) {
                return Ok(None);
            }
        }
        let info = self.info(run, column.table)?;
        let Some(kind) = info.kind(column.field) else {
            return Ok(None);
        };
        let run_first = self.dir(run)?.start.first;
        let Some(map) = compact_map(column, kind, run_first) else {
            return Ok(None);
        };
        let gen_before = self.release_gen.load(Ordering::Acquire);
        let built = self
            .file
            .build_compact_epoch(entry, map)
            .map_err(|error| damaged_epoch(error, &info.title, entry.first))?;
        match built {
            Some(raw) => {
                let arc = Arc::new(raw_to_compact(kind, raw));
                let mut cache = self.compact_epochs.write().unwrap_or_else(PoisonError::into_inner);
                if self.release_gen.load(Ordering::Acquire) == gen_before {
                    cache.insert(key, Arc::clone(&arc));
                }
                Ok(Some(arc))
            }
            None => {
                self.compact_epochs.write().unwrap_or_else(PoisonError::into_inner).note_aborted(key);
                Ok(None)
            }
        }
    }

    fn build_bundle_compact_epochs(&self, run: RunId, requests: &[(ColumnId, &EpochEntry, Chunks)]) -> io::Result<Option<Vec<Option<Arc<CompactEpoch>>>>> {
        if requests.len() < 2 {
            return Ok(None);
        }
        let run_first = self.dir(run)?.start.first;
        let mut kinds = Vec::with_capacity(requests.len());
        let mut file_reqs: Vec<(&EpochEntry, recording_format::CompactMap)> = Vec::with_capacity(requests.len());
        let mut first_title: Option<Arc<str>> = None;
        for &(column, entry, chunks) in requests {
            if chunks != Chunks::ALL || entry.parts.is_empty() {
                return Ok(None);
            }
            let info = self.info(run, column.table)?;
            if first_title.is_none() {
                first_title = Some(Arc::clone(&info.title));
            }
            let Some(kind) = info.kind(column.field) else {
                return Ok(None);
            };
            let Some(map) = compact_map(column, kind, run_first) else {
                return Ok(None);
            };
            kinds.push(kind);
            file_reqs.push((entry, map));
        }
        let gen_before = self.release_gen.load(Ordering::Acquire);
        let title = first_title.as_deref().unwrap_or("bundle");
        let Some(raws) = self
            .file
            .build_bundle_compact_epochs(&file_reqs)
            .map_err(|error| damaged_epoch(error, title, requests[0].1.first))?
        else {
            return Ok(None);
        };
        let mut out = Vec::with_capacity(raws.len());
        let mut cache = self.compact_epochs.write().unwrap_or_else(PoisonError::into_inner);
        let keep = self.release_gen.load(Ordering::Acquire) == gen_before;
        for ((&(column, entry, _), kind), raw_opt) in requests.iter().zip(kinds).zip(raws) {
            let key = (run, column.table, column.field, entry.first);
            match raw_opt {
                Some(raw) => {
                    let arc = Arc::new(raw_to_compact(kind, raw));
                    if keep {
                        cache.insert(key, Arc::clone(&arc));
                    }
                    out.push(Some(arc));
                }
                None => {
                    cache.note_aborted(key);
                    out.push(None);
                }
            }
        }
        Ok(Some(out))
    }

    fn keys(&self, run: RunId, table: TableId) -> io::Result<Vec<Key>> {
        let (_, held) = self.table(run, table)?;
        Ok(self.file.keys(held)?.into_keys())
    }

    fn lexicon(&self, run: RunId) -> io::Result<Lexicon> {
        let held = self.file.lexicon(self.dir(run)?)?;
        let mut lexicon = Lexicon::default();
        for id in 0..held.len() {
            lexicon.push(held.get(recording_format::StringId(id as u32)).unwrap_or_default());
        }
        Ok(lexicon)
    }

    fn log(&self, run: RunId, table: TableId, rows: Range<u64>) -> io::Result<LogRows> {
        self.log_shifted(run, table, rows, 0)
    }

    fn log_through(&self, run: RunId, table: TableId, rows: Range<u64>, through: Hour) -> io::Result<(Vec<LogRow>, Vec<Cell<'static>>, usize)> {
        self.log_through_selected(run, table, rows, through, None, 0)
    }

    fn log_through_fields(&self, run: RunId, table: TableId, rows: Range<u64>, through: Hour, fields: &[u16]) -> io::Result<(Vec<LogRow>, Vec<Cell<'static>>, usize)> {
        self.log_through_selected(run, table, rows, through, Some(fields), 0)
    }

    fn log_through_rows(&self, run: RunId, table: TableId, rows: &[u64], through: Hour) -> io::Result<(Vec<LogRow>, Vec<Cell<'static>>, usize)> {
        self.log_through_rows_exact(run, table, rows, through, 0)
    }

    fn births(&self, run: RunId, table: TableId, hours: RangeInclusive<Hour>) -> io::Result<Range<u64>> {
        let (_, held) = self.table(run, table)?;
        let bounds = [bound(held, *hours.start(), false), bound(held, *hours.end(), true)];
        let mut wanted: Vec<&LogBlockEntry> = Vec::new();
        for bound in &bounds {
            if let Bound::Inside(at) = *bound
                && !wanted.iter().any(|block| block.first_row == held.log_blocks[at].first_row)
            {
                wanted.push(&held.log_blocks[at]);
            }
        }
        let decoded = self.blocks(run, table, &wanted)?;
        let [low, high] = [(0, false), (1, true)].map(|(side, through)| match bounds[side] {
            Bound::Row(row) => row,
            Bound::Inside(at) => decoded.iter().find(|rows| rows.first_row == held.log_blocks[at].first_row).map_or(held.log_blocks[at].first_row, |rows| bound_in(rows, if through { *hours.end() } else { *hours.start() }, through)),
        });
        Ok(low..high.max(low))
    }

    fn has_amendments(&self, run: RunId, table: TableId, hours: RangeInclusive<Hour>) -> io::Result<bool> {
        let dir = self.dir(run)?;
        let Some(held) = dir.table(table) else { return Ok(false) };
        let (first, last) = (*hours.start(), *hours.end());
        if first > last {
            return Ok(false);
        }
        let column_kinds: Vec<ColumnKind> = held.spec.columns.iter().map(|column| column.kind).collect();
        for entry in held.amendments.iter().filter(|entry| entry.first <= last && entry.last >= first) {
            let decoded = self.amendments_block(run, table, entry, &column_kinds)?;
            let at = decoded.hours.partition_point(|&h| h < first);
            if decoded.hours.get(at).is_some_and(|&h| h <= last) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn amended_rows(&self, run: RunId, table: TableId, hours: RangeInclusive<Hour>) -> io::Result<Option<Vec<(u64, u16)>>> {
        let dir = self.dir(run)?;
        let Some(held) = dir.table(table) else { return Ok(Some(Vec::new())) };
        let (first, last) = (*hours.start(), *hours.end());
        let mut out = Vec::new();
        if first > last {
            return Ok(Some(out));
        }
        let column_kinds: Vec<ColumnKind> = held.spec.columns.iter().map(|column| column.kind).collect();
        for entry in held.amendments.iter().filter(|entry| entry.first <= last && entry.last >= first) {
            let decoded = self.amendments_block(run, table, entry, &column_kinds)?;
            let mut at = decoded.hours.partition_point(|&h| h < first);
            while let Some(&h) = decoded.hours.get(at) {
                if h > last {
                    break;
                }
                out.push((decoded.rows[at], decoded.fields[at]));
                at += 1;
            }
        }
        Ok(Some(out))
    }

    fn marks(&self, run: RunId) -> io::Result<Option<Marks>> {
        crate::file::marks(&self.file, self.dir(run)?)
    }

    fn superseded(&self) -> bool {
        self.file.superseded()
    }

    fn form_declaration(&self, name: &str) -> Option<Option<(u32, bool)>> {
        Some(self.file.root().forms.iter().find(|decl| decl.name == name).map(|decl| (decl.version, decl.derived)))
    }

    fn cache_bytes(&self) -> usize {
        self.log_blocks.lock().unwrap_or_else(PoisonError::into_inner).bytes
            + self.amendments.lock().unwrap_or_else(PoisonError::into_inner).bytes
            + self.compact_epochs.read().unwrap_or_else(PoisonError::into_inner).bytes
    }

    fn cache_cap_bytes(&self) -> usize {
        LOG_BLOCK_CACHE_BYTES + AMENDMENT_CACHE_BYTES + COMPACT_EPOCH_CACHE_BYTES
    }

    fn release_inactive_caches(&self) {
        self.release_gen.fetch_add(1, Ordering::AcqRel);
        self.log_blocks.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.amendments.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.compact_epochs.write().unwrap_or_else(PoisonError::into_inner).clear();
        self.file.clear_bundle_cache();
    }
}

fn marks(file: &RecordingFile, dir: &RunDir) -> io::Result<Option<Marks>> {
    let Some(form) = file.root().forms.iter().position(|form| form.name == READS) else { return Ok(None) };
    let form = u16::try_from(form).map_err(|_| damaged("the recorder's read marks name a form past the last"))?;
    let Some(held) = dir.table(TableId::Carry(FormId(form))) else { return Ok(None) };
    if !held.amendments.is_empty() {
        return Err(damaged("the recorder's read marks were amended"));
    }
    let wide = held.spec.columns.len() > usize::from(WHOLE);
    let mut rows = Vec::new();
    for block in &held.log_blocks {
        let decoded = file.log_rows(block).map_err(|error| in_hours(READS, "the log block", block.first, block.last, error))?;
        for at in 0..decoded.rows() {
            let table = u16::try_from(decoded.keys[at]).map(TableId::Recorded).map_err(|_| damaged(format!("a read mark names table key {}", decoded.keys[at])))?;
            let flag = |field: u16| match decoded.cell(at, usize::from(field)) {
                recording_format::Cell::Value(recording_format::Value::Number(0)) => Ok(false),
                recording_format::Cell::Value(recording_format::Value::Number(1)) => Ok(true),
                other => Err(damaged(format!("a read mark of {table:?} at hour {} holds {other:?}", decoded.born[at]))),
            };
            let mark = match (flag(READ)?, wide && flag(WHOLE)?) {
                (false, false) => Mark::Unread,
                (true, false) => Mark::Read,
                (true, true) => Mark::Whole,
                (false, true) => return Err(damaged(format!("a read mark of {table:?} at hour {} is whole and not read", decoded.born[at]))),
            };
            rows.push((table, decoded.born[at], mark));
        }
    }
    Marks::of_rows(rows).map(Some).map_err(damaged)
}

impl crate::source::FileSource for File {
    fn file(&self) -> Option<&RecordingFile> {
        Some(&self.file)
    }

    fn reopen(&self, file: Arc<dyn crate::ReadAt + Send + Sync>) -> Result<Arc<dyn crate::source::FileSource>, Refused> {
        Ok(Arc::new(File::open_from_previous(self, file)?))
    }
}
