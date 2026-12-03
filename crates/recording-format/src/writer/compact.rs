use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap, VecDeque};
use std::io;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError, mpsc};

use super::{ColumnWriter, FileWriter, LOG_BLOCK_ROWS, Pending, Piece};
use crate::bits::{Out, check};
use crate::cell::{Cell, ColumnKind};
use crate::close::{CloseRule, CloseRules};
use crate::codec::Codec;
use crate::directory::{AmendEntry, EpochEntry, LogBlockEntry, Revision, Root, RunDir, Shape, SummaryEntry};
use crate::envelope::{Extent, FOOTER_BYTES, FOOTER_MAGIC, SectionKind, open_section, read_footer, section};
use crate::epoch::{ChangeRun, EpochSink, decode_parts_into, encode_epoch, head_snapshot};
use crate::file::RecordingFile;
use crate::header::HEADER_BYTES;
use crate::ids::{Hour, Ordinal};
use crate::keys::encode_keys;
use crate::log::{AmendWriter, LogBlockWriter, LogRows};
use crate::read_at::{ReadAt, Sink};
use crate::refused::Refused;
use crate::summary::{LEVELS, SummaryBlock};

const PIECES_A_THREAD: usize = 8;

pub const WINDOW_A_THREAD: usize = 2;

const COPY_BYTES: usize = 1 << 20;

pub struct Compaction<'a> {
    pub codec: Codec,
    pub rules: CloseRules,
    pub threads: usize,
    pub stop: &'a dyn Fn() -> bool,
    pub resident: Option<&'a Resident>,
}

#[derive(Debug, Default)]
pub struct Resident {
    pieces: AtomicUsize,
    bytes: AtomicU64,
    pub peak_pieces: AtomicUsize,
    pub peak_bytes: AtomicU64,
    pub largest: AtomicU64,
    pub total: AtomicU64,
    pub count: AtomicUsize,
}

impl Resident {
    fn taken(&self) {
        let pieces = self.pieces.fetch_add(1, Ordering::AcqRel) + 1;
        self.peak_pieces.fetch_max(pieces, Ordering::AcqRel);
    }

    fn prepared(&self, held: u64) {
        let bytes = self.bytes.fetch_add(held, Ordering::AcqRel) + held;
        self.peak_bytes.fetch_max(bytes, Ordering::AcqRel);
        self.largest.fetch_max(held, Ordering::AcqRel);
        self.total.fetch_add(held, Ordering::AcqRel);
        self.count.fetch_add(1, Ordering::AcqRel);
    }

    fn written(&self, held: u64) {
        self.bytes.fetch_sub(held, Ordering::AcqRel);
        self.pieces.fetch_sub(1, Ordering::AcqRel);
    }
}

pub type Named<'n, S> = dyn FnMut(&mut FileWriter<S>, &RecordingFile, &Root, u64) -> io::Result<()> + 'n;

pub const STOPPED: &str = "compaction stopped before its replace";

fn refused(detail: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, Refused::damaged("a recording compacted", detail))
}

struct Prefix {
    read: Arc<dyn ReadAt + Send + Sync>,
    length: u64,
}

impl ReadAt for Prefix {
    fn len(&self) -> io::Result<u64> {
        Ok(self.length)
    }

    fn read_at(&self, at: u64, out: &mut [u8]) -> io::Result<()> {
        if at.checked_add(out.len() as u64).is_none_or(|end| end > self.length) {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
        }
        self.read.read_at(at, out)
    }
}

pub fn revision_at(file: &RecordingFile, length: u64) -> Result<RecordingFile, Refused> {
    RecordingFile::open(Arc::new(Prefix { read: Arc::clone(file.reader()), length: length.min(file.revision().length) }))
}

fn holding(file: &RecordingFile, revision: Revision, what: &str) -> Result<RecordingFile, Refused> {
    let held = revision_at(file, revision.length)?;
    if held.revision() != revision {
        return Err(Refused::damaged("a recording compacted", format!("does not hold the revision {what}")));
    }
    Ok(held)
}

pub fn base(file: &RecordingFile, kept: Option<Revision>) -> Result<Option<Revision>, Refused> {
    let Some(kept) = kept else { return Ok(None) };
    let held = holding(file, kept, "kept outside it")?;
    let mut end = None;
    for open in &held.root().open {
        let finished = file.root().open.iter().all(|run| run.run != open.run);
        let directory = file.runs().iter().find(|run| run.run == open.run).and_then(|run| run.directory).filter(|_| finished);
        let Some(directory) = directory else { return Ok(Some(file.revision())) };
        end = end.max(Some(directory.end()));
    }
    match end {
        None => Ok(Some(kept)),
        Some(end) => Ok(Some(revision_after(file, end)?.revision())),
    }
}

pub fn compacted_through(file: &RecordingFile) -> Result<Option<Revision>, Refused> {
    let finished = |run: &crate::RunId| file.root().open.iter().all(|open| open.run != *run);
    let mut ends: Vec<u64> = file.runs().iter().filter(|run| finished(&run.run)).filter_map(|run| run.directory.map(|extent| extent.end())).collect();
    ends.sort_unstable();
    let mut through: Option<Revision> = None;
    for end in ends {
        let ended = revision_after(file, end)?;
        let revision = ended.revision();
        if !ended.root().open.is_empty() || revision.number != through.map_or(0, |held| held.number) + 1 {
            break;
        }
        through = Some(revision);
    }
    Ok(through)
}

fn revision_after(file: &RecordingFile, from: u64) -> Result<RecordingFile, Refused> {
    const WINDOW: u64 = 1 << 16;
    let length = file.revision().length;
    let mut window = Vec::new();
    let mut at = from;
    while at + FOOTER_BYTES as u64 <= length {
        let end = (at + WINDOW + FOOTER_BYTES as u64).min(length);
        window.resize((end - at) as usize, 0);
        file.reader().read_at(at, &mut window)?;
        let starts = (window.len() + 1).saturating_sub(FOOTER_BYTES).min(WINDOW as usize);
        for start in 0..starts {
            let candidate = &window[start..start + FOOTER_BYTES];
            if candidate[32..] != *FOOTER_MAGIC {
                continue;
            }
            let footer_end = at + (start + FOOTER_BYTES) as u64;
            let bytes: &[u8; FOOTER_BYTES] = candidate.try_into().map_err(|_| Refused::NoRevision)?;
            if read_footer(bytes, footer_end).is_some()
                && let Ok(held) = revision_at(file, footer_end)
                && held.revision().length == footer_end
            {
                return Ok(held);
            }
        }
        at += WINDOW;
    }
    Err(Refused::damaged("a recording compacted", format!("holds no revision after its run's directory at {from}")))
}

struct Stored {
    bytes: Vec<u8>,
    raw: u32,
    codec: Codec,
    held: u64,
}

fn compressed(codec: Codec, raw: Vec<u8>, read: u64) -> io::Result<Stored> {
    let length = u32::try_from(raw.len()).map_err(|_| io::Error::other("a recording section of 4 GiB or more"))?;
    let (codec, bytes) = codec.compress(raw);
    let held = read + u64::from(length) + bytes.len() as u64;
    Ok(Stored { bytes, raw: length, codec, held })
}

enum Work {
    Copy(Extent),
    Merge { entry: EpochEntry, kind: ColumnKind },
    Raw(Vec<u8>),
    Summary { level: u8, columns: Vec<u32>, entries: Vec<SummaryEntry> },
}

struct Job {
    work: Work,
    pending: Pending,
}

struct Merge {
    column: ColumnWriter,
    run: ChangeRun,
    applied: u64,
}

impl EpochSink for Merge {
    fn begin(&mut self, _kind: ColumnKind, _first: Hour, _through: Hour, keys: usize, _changes: usize) -> Result<(), Refused> {
        self.column.grow(keys);
        Ok(())
    }

    fn snapshot(&mut self, ordinal: Ordinal, cell: Cell<'_>) -> Result<(), Refused> {
        if cell != Cell::Absent {
            self.column.store(ordinal, &cell.owned());
        }
        Ok(())
    }

    fn part(&mut self, _after: Hour, _through: Hour, _changes: usize) -> Result<(), Refused> {
        Ok(())
    }

    fn change(&mut self, hour: Hour, ordinal: Ordinal, cell: Cell<'_>) -> Result<(), Refused> {
        self.run.push(hour, ordinal, cell, self.column.current(ordinal));
        self.applied += CloseRule::cost_of(cell);
        self.column.store(ordinal, &cell.owned());
        Ok(())
    }

    fn end(&mut self, _last: Hour) -> Result<(), Refused> {
        Ok(())
    }
}

fn merged(input: &RecordingFile, entry: &EpochEntry, kind: ColumnKind) -> Result<(Merge, Vec<u8>, u64), Refused> {
    let mut raws = Vec::new();
    input.parts_into(entry, &mut raws)?;
    let head = raws.first().ok_or_else(|| Refused::damaged("an epoch", "names no parts"))?;
    let parts: Vec<&[u8]> = raws.iter().map(Vec::as_slice).collect();
    let mut merge = Merge { column: ColumnWriter::new(kind, CloseRule::START), run: ChangeRun::new(entry.first), applied: 0 };
    decode_parts_into(&parts, entry.chunks(), &mut merge)?;
    if merge.run.len() != entry.changes as usize {
        return Err(Refused::damaged("an epoch", format!("of hour {} holds {} changes where its entry names {}", entry.first, merge.run.len(), entry.changes)));
    }
    let raw = encode_epoch(kind, entry.first, entry.last, entry.keys as usize, head_snapshot(head)?, &merge.run);
    let read = raws.iter().map(|part| part.len() as u64).sum();
    Ok((merge, raw, read))
}

fn summary(input: &RecordingFile, level: u8, columns: &[u32], entries: &[SummaryEntry]) -> Result<Vec<u8>, Refused> {
    let mut out = Out::new();
    let buckets = entries.iter().map(|entry| entry.buckets as usize).sum();
    SummaryBlock::encode_head(&mut out, level, columns, buckets);
    for entry in entries {
        let block = input.summary(entry)?;
        if block.columns != columns {
            return Err(Refused::damaged("a summary block", format!("of hour {} holds other columns than its table summarises", entry.first)));
        }
        for bucket in &block.buckets {
            SummaryBlock::encode_bucket(&mut out, bucket);
        }
    }
    Ok(section(SectionKind::Summary, &out.bytes))
}

fn prepare(input: &RecordingFile, codec: Codec, work: Work) -> io::Result<Stored> {
    match work {
        Work::Copy(extent) => {
            let mut bytes = vec![0; extent.stored as usize];
            extent.read_stored(&**input.reader(), input.revision().length, &mut bytes)?;
            Ok(Stored { held: bytes.len() as u64, bytes, raw: extent.raw, codec: extent.codec })
        }
        Work::Merge { entry, kind } => {
            let (_, raw, read) = merged(input, &entry, kind)?;
            compressed(codec, raw, read)
        }
        Work::Raw(raw) => compressed(codec, raw, 0),
        Work::Summary { level, columns, entries } => compressed(codec, summary(input, level, &columns, &entries)?, 0),
    }
}

fn workers(threads: usize) -> usize {
    match threads {
        0 => std::thread::available_parallelism().map_or(1, std::num::NonZero::get),
        threads => threads,
    }
}

fn parallel<T: Send, R: Send>(threads: usize, items: Vec<T>, work: impl Fn(T) -> R + Sync) -> io::Result<Vec<R>> {
    let threads = threads.min(items.len()).max(1);
    if threads == 1 {
        return Ok(items.into_iter().map(work).collect());
    }
    let count = items.len();
    let mut lanes: Vec<Vec<(usize, T)>> = (0..threads).map(|_| Vec::new()).collect();
    for (at, item) in items.into_iter().enumerate() {
        lanes[at % threads].push((at, item));
    }
    let mut out: Vec<Option<R>> = (0..count).map(|_| None).collect();
    let work = &work;
    let done = std::thread::scope(|scope| {
        let handles: Vec<_> = lanes.into_iter().map(|lane| scope.spawn(move || lane.into_iter().map(|(at, item)| (at, work(item))).collect::<Vec<_>>())).collect();
        let mut done = true;
        for handle in handles {
            match handle.join() {
                Ok(results) => {
                    for (at, result) in results {
                        out[at] = Some(result);
                    }
                }
                Err(_) => done = false,
            }
        }
        done
    });
    if !done {
        return Err(io::Error::other("a compaction worker failed"));
    }
    Ok(out.into_iter().flatten().collect())
}

struct Writing<'w, 'h, S: Sink> {
    out: &'w mut FileWriter<S>,
    at: usize,
    input: &'w RecordingFile,
    how: &'w Compaction<'h>,
    threads: usize,
    jobs: Vec<Job>,
}

impl<S: Sink> Writing<'_, '_, S> {
    fn push(&mut self, job: Job) -> io::Result<()> {
        self.jobs.push(job);
        if self.jobs.len() >= self.threads * PIECES_A_THREAD { self.flush() } else { Ok(()) }
    }

    fn flush(&mut self) -> io::Result<()> {
        if (self.how.stop)() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, STOPPED));
        }
        let (works, pendings): (Vec<Work>, Vec<Pending>) = std::mem::take(&mut self.jobs).into_iter().map(|job| (job.work, job.pending)).unzip();
        let (input, codec) = (self.input, self.how.codec);
        let resident = self.how.resident;
        let prepared = |work| {
            if let Some(resident) = resident {
                resident.taken();
            }
            let stored = prepare(input, codec, work);
            if let (Some(resident), Ok(stored)) = (resident, &stored) {
                resident.prepared(stored.held);
            }
            stored
        };
        let (out, at) = (&mut *self.out, self.at);
        let mut pendings = pendings.into_iter();
        pipeline(self.threads, works, prepared, |stored: Stored| {
            let pending = pendings.next().ok_or_else(|| io::Error::other("a compaction wrote more pieces than it took"))?;
            let offset = out.sink.len();
            out.sink.append(&stored.bytes)?;
            let extent = Extent { offset, stored: stored.bytes.len() as u32, raw: stored.raw, codec: stored.codec, check: check(&stored.bytes) };
            out.runs[at].place(pending, Some(extent));
            if let Some(resident) = resident {
                resident.written(stored.held);
            }
            Ok(())
        })
    }
}

struct Gate {
    taken: usize,
    written: usize,
    failed: bool,
}

fn pipeline<T: Send, R: Send>(threads: usize, items: Vec<T>, work: impl Fn(T) -> io::Result<R> + Sync, mut write: impl FnMut(R) -> io::Result<()>) -> io::Result<()> {
    let count = items.len();
    let threads = threads.min(count).max(1);
    let window = threads * WINDOW_A_THREAD;
    let items: Vec<Mutex<Option<T>>> = items.into_iter().map(|item| Mutex::new(Some(item))).collect();
    let gate = (Mutex::new(Gate { taken: 0, written: 0, failed: false }), Condvar::new());
    let lock = || gate.0.lock().unwrap_or_else(PoisonError::into_inner);
    let (items, work, gate, lock) = (&items, &work, &gate, &lock);
    std::thread::scope(|scope| {
        let (tell, told) = mpsc::channel::<(usize, io::Result<R>)>();
        for _ in 0..threads {
            let tell = tell.clone();
            scope.spawn(move || {
                loop {
                    let at = {
                        let mut held = lock();
                        while !held.failed && held.taken < count && held.taken >= held.written + window {
                            held = gate.1.wait(held).unwrap_or_else(PoisonError::into_inner);
                        }
                        if held.failed || held.taken >= count {
                            return;
                        }
                        held.taken += 1;
                        held.taken - 1
                    };
                    let item = items[at].lock().unwrap_or_else(PoisonError::into_inner).take();
                    let done = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| item.map(work))) {
                        Ok(Some(done)) => done,
                        _ => Err(io::Error::other("a compaction worker failed")),
                    };
                    if tell.send((at, done)).is_err() {
                        return;
                    }
                }
            });
        }
        drop(tell);
        let mut ready = BTreeMap::new();
        let mut result = Ok(());
        let mut next = 0;
        while next < count && result.is_ok() {
            let Ok((at, done)) = told.recv() else {
                result = Err(io::Error::other("a compaction worker failed"));
                break;
            };
            ready.insert(at, done);
            while let Some(done) = ready.remove(&next) {
                result = done.and_then(&mut write);
                if result.is_err() {
                    break;
                }
                next += 1;
                lock().written = next;
                gate.1.notify_all();
            }
        }
        if result.is_err() {
            lock().failed = true;
            gate.1.notify_all();
        }
        result
    })
}

fn epoch_job(table: u32, column: u32, kind: ColumnKind, entry: EpochEntry) -> Job {
    let whole = entry.closed && entry.parts.len() == 1 && entry.parts[0].after == entry.first && entry.parts[0].through == entry.last;
    let piece = Piece::Head { first: entry.first, through: entry.last, keys: entry.keys, changes: entry.changes, closed: true, raw: Vec::new() };
    let pending = Pending::Epoch { table, column, piece };
    let work = if whole { Work::Copy(entry.parts[0].extent) } else { Work::Merge { entry, kind } };
    Job { work, pending }
}

struct ColumnSource {
    table: u32,
    column: u32,
    kind: ColumnKind,
    years: VecDeque<Extent>,
    epochs: VecDeque<EpochEntry>,
}

impl ColumnSource {
    fn next_last(&mut self, input: &RecordingFile) -> Result<Option<Hour>, Refused> {
        while self.epochs.is_empty() {
            let Some(extent) = self.years.pop_front() else { return Ok(None) };
            self.epochs = input.year_page(&extent)?.epochs.into();
        }
        Ok(self.epochs.front().map(|entry| entry.last))
    }
}

struct LogSource {
    table: u32,
    kinds: Vec<ColumnKind>,
    blocks: VecDeque<LogBlockEntry>,
    rows: Option<(LogRows, usize)>,
    block: LogBlockWriter,
    ready: Option<(Hour, Job)>,
}

impl LogSource {
    fn close(&mut self) -> Option<Job> {
        let (first, last) = (self.block.first_hour()?, self.block.last_hour()?);
        let next = self.block.first_row() + self.block.rows() as u64;
        let block = std::mem::replace(&mut self.block, LogBlockWriter::new(next, self.kinds.clone()));
        let pending = Pending::Rows { table: self.table, first_row: block.first_row(), rows: block.rows() as u32, first, last, raw: Vec::new() };
        Some(Job { work: Work::Raw(block.encode()), pending })
    }

    fn next_hour(&mut self, input: &RecordingFile) -> Result<Option<Hour>, Refused> {
        while self.ready.is_none() {
            let (rows, at) = match &mut self.rows {
                Some((rows, at)) if *at < rows.rows() => (rows, at),
                _ => {
                    let Some(entry) = self.blocks.pop_front() else { return Ok(None) };
                    self.rows = Some((input.log_rows(&entry)?, 0));
                    continue;
                }
            };
            let cells: Vec<Cell<'_>> = (0..self.kinds.len()).map(|field| rows.cell(*at, field)).collect();
            let born = rows.born[*at];
            self.block.push(born, rows.keys[*at], &cells);
            *at += 1;
            if self.block.rows() >= LOG_BLOCK_ROWS {
                self.ready = self.close().map(|job| (born, job));
            }
        }
        Ok(self.ready.as_ref().map(|(hour, _)| *hour))
    }
}

enum Source {
    Column(ColumnSource),
    Log(Box<LogSource>),
}

impl Source {
    fn order(&self) -> (u32, u32) {
        match self {
            Source::Column(source) => (source.table, source.column),
            Source::Log(source) => (source.table, 0),
        }
    }

    fn next_hour(&mut self, input: &RecordingFile) -> Result<Option<Hour>, Refused> {
        match self {
            Source::Column(source) => source.next_last(input),
            Source::Log(source) => source.next_hour(input),
        }
    }

    fn take(&mut self) -> Option<Event> {
        match self {
            Source::Column(source) => source.epochs.pop_front().map(|entry| Event::Epoch { table: source.table, column: source.column, kind: source.kind, entry }),
            Source::Log(source) => source.ready.take().map(|(_, job)| Event::Log(job)),
        }
    }
}

enum Event {
    Epoch { table: u32, column: u32, kind: ColumnKind, entry: EpochEntry },
    Log(Job),
}

struct Sources<'f> {
    input: &'f RecordingFile,
    sources: Vec<Source>,
    heap: BinaryHeap<Reverse<(Hour, u32, u32, usize)>>,
}

impl<'f> Sources<'f> {
    fn new(input: &'f RecordingFile, dir: &RunDir) -> Result<Sources<'f>, Refused> {
        let mut sources = Vec::new();
        for (table, held) in dir.tables.iter().enumerate() {
            let table = table as u32;
            match held.spec.shape {
                Shape::State => {
                    for (column, columns) in held.columns.iter().enumerate() {
                        let years = columns.years.iter().flatten().copied().collect();
                        let kind = held.spec.columns[column].kind;
                        sources.push(Source::Column(ColumnSource { table, column: column as u32, kind, years, epochs: columns.recent.iter().cloned().collect() }));
                    }
                }
                Shape::Log => {
                    let kinds: Vec<ColumnKind> = held.spec.columns.iter().map(|column| column.kind).collect();
                    let block = LogBlockWriter::new(0, kinds.clone());
                    sources.push(Source::Log(Box::new(LogSource { table, kinds, blocks: held.log_blocks.iter().copied().collect(), rows: None, block, ready: None })));
                }
            }
        }
        let mut held = Sources { input, sources, heap: BinaryHeap::new() };
        for at in 0..held.sources.len() {
            held.queue(at)?;
        }
        Ok(held)
    }

    fn queue(&mut self, at: usize) -> Result<(), Refused> {
        if let Some(hour) = self.sources[at].next_hour(self.input)? {
            let (table, column) = self.sources[at].order();
            self.heap.push(Reverse((hour, table, column, at)));
        }
        Ok(())
    }

    fn next(&mut self, before: Hour) -> Result<Option<Event>, Refused> {
        let Some(&Reverse((hour, _, _, at))) = self.heap.peek() else { return Ok(None) };
        if hour >= before {
            return Ok(None);
        }
        self.heap.pop();
        let event = self.sources[at].take();
        self.queue(at)?;
        Ok(event)
    }

    fn log_rest(&mut self, table: u32) -> Option<Job> {
        self.sources.iter_mut().find_map(|source| match source {
            Source::Log(source) if source.table == table => source.close(),
            _ => None,
        })
    }
}

fn last_hour_closes(input: &RecordingFile, dir: &RunDir, finals: &[(u32, u32, ColumnKind, EpochEntry)], rules: &CloseRules, last: Hour, threads: usize) -> io::Result<Vec<bool>> {
    let wanted: Vec<usize> = (0..finals.len()).filter(|&at| finals[at].1 == 0 || finals[at].2 == ColumnKind::Bytes).collect();
    let decoded = parallel(threads, wanted.clone(), |at| {
        let (_, _, kind, entry) = &finals[at];
        merged(input, entry, *kind).map(|(merge, _, _)|(merge.column.values, merge.column.held, merge.applied))
    })?;
    let mut states: HashMap<(u32, u32), (u64, u64, u64)> = HashMap::new();
    for (at, state) in wanted.into_iter().zip(decoded) {
        states.insert((finals[at].0, finals[at].1), state?);
    }
    let mut closes = Vec::with_capacity(finals.len());
    for (table, column, kind, entry) in finals {
        let rule = rules.of(dir.tables[*table as usize].spec.columns[*column as usize].class);
        let (held, applied) = match kind {
            ColumnKind::Number => {
                let live = states.get(&(*table, 0)).map_or(0, |&(values, _, _)| values);
                (live.saturating_mul(CloseRule::NUMBER_BYTES), u64::from(entry.changes) * CloseRule::NUMBER_BYTES)
            }
            ColumnKind::Bytes => states.get(&(*table, *column)).map_or((0, 0), |&(_, held, applied)| (held, applied)),
        };
        closes.push(entry.first < last && rule.closes(entry.first, last, applied, CloseRule::held_for(held)));
    }
    Ok(closes)
}

fn write_facts<S: Sink>(out: &mut FileWriter<S>, input: &RecordingFile, root: &Root, base: u64, copied: &mut HashMap<String, u64>) -> io::Result<()> {
    for fact in &root.facts {
        if fact.extent.offset < base || copied.get(&fact.name) == Some(&fact.extent.offset) {
            continue;
        }
        let raw = input.section(&fact.extent)?;
        let body = open_section(SectionKind::Facts, &raw)?.raw(raw.len() - 1)?;
        out.fact(&fact.name, fact.format, body)?;
        copied.insert(fact.name.clone(), fact.extent.offset);
    }
    Ok(())
}

#[derive(Default)]
pub struct NamedCopy {
    copied: HashMap<String, u64>,
}

impl NamedCopy {
    pub fn copy<S: Sink>(&mut self, out: &mut FileWriter<S>, input: &RecordingFile, name: &str, extent: Extent, base: u64) -> io::Result<()> {
        if extent.offset < base || self.copied.get(name) == Some(&extent.offset) {
            return Ok(());
        }
        let raw = input.section(&extent)?;
        let body = open_section(SectionKind::Named, &raw)?.raw(raw.len() - 1)?;
        out.named(name, body)?;
        self.copied.insert(name.to_owned(), extent.offset);
        Ok(())
    }
}

struct Run<'r, 'h, 'n, S: Sink> {
    input: &'r RecordingFile,
    how: &'r Compaction<'h>,
    base: u64,
    facts: &'r mut HashMap<String, u64>,
    named: &'r mut Named<'n, S>,
}

impl<S: Sink> Run<'_, '_, '_, S> {
    fn root(&mut self, out: &mut FileWriter<S>, root: &Root) -> io::Result<()> {
        write_facts(out, self.input, root, self.base, self.facts)?;
        (self.named)(out, self.input, root, self.base)?;
        out.forms = root.forms.clone();
        Ok(())
    }

    fn write(&mut self, out: &mut FileWriter<S>, dir: &RunDir, root: &Root) -> io::Result<Revision> {
        let (input, how) = (self.input, self.how);
        let run = dir.run;
        out.begin_run(run, dir.start.clone())?;
        let at = out.at(run)?;
        for held in &dir.tables {
            out.runs[at].declare(held.spec.clone());
        }
        let last = dir.through;
        out.runs[at].ended = (last >= dir.start.first).then_some(last);
        let mut sources = Sources::new(input, dir)?;
        let threads = workers(how.threads);
        let mut writing = Writing { out, at, input, how, threads, jobs: Vec::new() };
        while let Some(event) = sources.next(last)? {
            writing.push(match event {
                Event::Epoch { entry, .. } if !entry.closed => return Err(refused(format!("holds an epoch of hour {} open in a finished run", entry.first))),
                Event::Epoch { table, column, kind, entry } => epoch_job(table, column, kind, entry),
                Event::Log(job) => job,
            })?;
        }
        let mut finals = Vec::new();
        let mut logs = Vec::new();
        while let Some(event) = sources.next(Hour::MAX)? {
            match event {
                Event::Epoch { table, column, kind, entry } if entry.last == last => finals.push((table, column, kind, entry)),
                Event::Epoch { entry, .. } => return Err(refused(format!("an epoch of hour {} ends after its run's last hour {last}", entry.first))),
                Event::Log(job) => logs.push(job),
            }
        }
        let closes = last_hour_closes(input, dir, &finals, &how.rules, last, threads)?;
        let mut in_hour: Vec<((u32, u32), Job)> = Vec::new();
        for job in logs {
            let Pending::Rows { table, .. } = job.pending else { return Err(refused("a log block out of place")) };
            in_hour.push(((table, 0), job));
        }
        let mut at_end: Vec<Vec<Job>> = (0..dir.tables.len()).map(|_| Vec::new()).collect();
        for ((table, column, kind, entry), closes) in finals.into_iter().zip(closes) {
            let job = epoch_job(table, column, kind, entry);
            if closes {
                in_hour.push(((table, column), job));
            } else {
                at_end[table as usize].push(job);
            }
        }
        in_hour.sort_by_key(|(order, _)| *order);
        for (_, job) in in_hour {
            writing.push(job)?;
        }
        writing.flush()?;
        self.root(writing.out, root)?;
        for (table, held) in dir.tables.iter().enumerate() {
            let index = table as u32;
            for job in std::mem::take(&mut at_end[table]) {
                writing.push(job)?;
            }
            match held.spec.shape {
                Shape::State => {
                    let columns = held.spec.summarised();
                    for level in 0..LEVELS {
                        let entries: Vec<SummaryEntry> = held.summaries.iter().filter(|entry| entry.level == level).copied().collect();
                        let (Some(first), Some(last)) = (entries.first(), entries.last()) else { continue };
                        let buckets = entries.iter().map(|entry| entry.buckets).sum();
                        let pending = Pending::Summary { table: index, level, first: first.first, last: last.last, buckets, raw: Vec::new() };
                        writing.push(Job { work: Work::Summary { level, columns: columns.clone(), entries }, pending })?;
                    }
                    let keys = input.keys(held)?;
                    if !keys.is_empty() {
                        let pending = Pending::Keys { table: index, first: 0, count: keys.len() as u32, raw: Vec::new() };
                        writing.push(Job { work: Work::Raw(encode_keys(0, keys.keys())), pending })?;
                    }
                }
                Shape::Log => {
                    if let Some(job) = sources.log_rest(index) {
                        writing.push(job)?;
                    }
                    if let Some(job) = amendments(input, index, held.spec.columns.iter().map(|column| column.kind).collect(), &held.amendments)? {
                        writing.push(job)?;
                    }
                }
            }
        }
        if let Some(raw) = input.lexicon(dir)?.whole_block() {
            writing.push(Job { work: Work::Raw(raw), pending: Pending::Lexicon { raw: Vec::new() } })?;
        }
        writing.flush()?;
        let out = writing.out;
        for (table, held) in dir.tables.iter().enumerate() {
            out.runs[at].dir.tables[table].standings = held.standings.clone();
        }
        out.finish_run(run)
    }
}

fn amendments(input: &RecordingFile, table: u32, kinds: Vec<ColumnKind>, entries: &[AmendEntry]) -> Result<Option<Job>, Refused> {
    let mut amend = AmendWriter::default();
    for entry in entries {
        let held = input.amendments(entry, &kinds)?;
        for at in 0..held.len() {
            amend.push(held.hours[at], held.rows[at], held.fields[at], held.cell(at));
        }
    }
    amend.settle();
    let Some((first, last, low, high)) = amend.span() else { return Ok(None) };
    let count = amend.len() as u32;
    let raw = amend.encode(&kinds);
    Ok(Some(Job { work: Work::Raw(raw), pending: Pending::Amend { table, first, last, low, high, count, raw: Vec::new() } }))
}

pub fn compact<S: Sink>(input: &RecordingFile, base: Option<Revision>, sink: S, how: &Compaction<'_>, named: &mut Named<'_, S>) -> io::Result<Option<(FileWriter<S>, Revision)>> {
    let root = input.root();
    if !root.open.is_empty() {
        return Err(refused("holds a run under way; it is compacted once a recorder finishes that run"));
    }
    let base_length = base.map_or(HEADER_BYTES as u64, |base| base.length);
    let mut runs: Vec<(u64, crate::RunId)> = input.runs().iter().filter_map(|run| run.directory.filter(|extent| extent.offset >= base_length).map(|extent| (extent.end(), run.run))).collect();
    if runs.is_empty() {
        return Ok(None);
    }
    runs.sort_unstable();
    let mut out = match base {
        None => FileWriter::create(sink)?.with_codec(how.codec).with_rules(how.rules),
        Some(base) => {
            let at_base = holding(input, base, "compaction keeps")?;
            if !at_base.root().open.is_empty() {
                return Err(refused("is compacted after a revision that holds a run under way"));
            }
            let mut sink = sink;
            if sink.len() != 0 {
                return Err(io::Error::other("a recording is compacted into an empty file"));
            }
            let mut buffer = vec![0; COPY_BYTES];
            let mut at = 0;
            while at < base.length {
                let length = ((base.length - at) as usize).min(COPY_BYTES);
                input.reader().read_at(at, &mut buffer[..length])?;
                sink.append(&buffer[..length])?;
                at += length as u64;
            }
            FileWriter::resume(sink, &at_base, how.codec, how.rules)?
        }
    };
    let mut facts = HashMap::new();
    let mut writing = Run { input, how, base: base_length, facts: &mut facts, named };
    let mut revision = None;
    let mut written = base_length;
    for (end, run) in runs {
        let dir = input.run_dir(run)?;
        if !dir.finished {
            return Err(refused(format!("names run {} finished where its directory does not", run.0)));
        }
        let ended = revision_after(input, end)?;
        if !ended.root().open.is_empty() {
            return Err(refused(format!("holds another run under way when run {} ends", run.0)));
        }
        written = ended.revision().length;
        revision = Some(writing.write(&mut out, &dir, ended.root())?);
    }
    if written != input.revision().length {
        writing.root(&mut out, root)?;
        revision = Some(out.commit()?);
    }
    let revision = revision.ok_or_else(|| refused("wrote no revision"))?;
    Ok(Some((out, revision)))
}
