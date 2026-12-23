use std::io;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use crate::cache::{Cache, Held, Item, KeyMap};
use crate::clock::Clock;
use crate::interest::{Asker, DEFAULT};
use crate::lanes::{LaneWork, Lanes, Work};
use crate::line::{self, Branches, Choices, Resolved};
use crate::reads::Marks;
use crate::source::{Chunks, Epoch, EpochEntry, Lexicon, RunInfo, Source, YearPage};
use crate::threads::Threads;
use crate::{Batch, BranchId, ColumnId, Facts, FormId, Frontier, Generation, Hour, Interest, Line, LineId, Place, Refused, Revision, RunId, StringId, TableId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub epoch_cache: u64,
    pub materialised: u64,
}

impl Limits {
    pub const ASSIGNED: Limits = Limits { epoch_cache: 12 << 20, materialised: 6 << 20 };
}

impl Default for Limits {
    fn default() -> Self {
        Self::ASSIGNED
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stored {
    Current(FormId),
    Stale,
    Undeclared,
    Absent,
}

impl Stored {
    pub fn current(self) -> Option<FormId> {
        match self {
            Stored::Current(form) => Some(form),
            Stored::Stale | Stored::Undeclared | Stored::Absent => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReaderMemory {
    pub directory: u64,
    pub cache: u64,
    pub cache_cap: u64,
    pub block_cache: u64,
    pub block_cache_cap: u64,
    pub materialised: u64,
    pub materialised_cap: u64,
    pub kept: u64,
    pub kept_epochs: u64,
    pub followed_own: u64,
    pub lexicons: u64,
    pub facts: u64,
    pub marks: u64,
}

pub(crate) struct CarryPrior {
    pub key: (crate::LineId, crate::FormId, usize),
    pub rows: Arc<std::collections::BTreeMap<crate::Key, Vec<crate::Cell<'static>>>>,
    pub note: Option<crate::Reason>,
    pub bytes: usize,
    pub tick: u64,
}

#[derive(Default)]
pub(crate) struct CarryPriors {
    pub entries: Vec<CarryPrior>,
    pub tick: u64,
    pub bytes: usize,
}

pub(crate) struct Inner {
    pub source: Arc<dyn Source>,
    pub revision: Revision,
    pub limits: Limits,
    pub clock: Arc<dyn Clock>,
    pub branches: Branches,
    pub cache: Arc<Cache>,
    pub lanes: Mutex<Lanes>,
    pub work: Work,
    pub lexicons: Vec<OnceLock<Lexicon>>,
    pub empty_keys: Arc<KeyMap>,
    pub threads: Threads,
    pub inline: usize,
    pub marks: Vec<OnceLock<Result<Option<Marks>, Refused>>>,
    pub carry_priors: Mutex<CarryPriors>,
}

#[derive(Clone)]
pub struct Reader {
    pub(crate) inner: Arc<Inner>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(crate) fn unreadable(error: &io::Error) -> Refused {
    if error.get_ref().and_then(|inner| inner.source()).is_some_and(|cause| cause.is::<recording_index::revision::Superseded>()) {
        return Refused::new(crate::SUPERSEDED, error.to_string());
    }
    if error.kind() == io::ErrorKind::InvalidData {
        return Refused::new("damaged", format!("The recording is damaged: {error}"));
    }
    Refused::new("unreadable", format!("The recording could not be read: {error}"))
}

impl Reader {
    pub fn new(source: Arc<dyn Source>, limits: Limits, clock: Arc<dyn Clock>, threads: Threads) -> Reader {
        Self::with_cache(source, limits, clock, threads, None, None, None)
    }

    pub fn replace_source(&self, source: Arc<dyn Source>, threads: Option<Threads>) -> Reader {
        Self::new(source, self.inner.limits, Arc::clone(&self.inner.clock), threads.unwrap_or_else(|| self.inner.threads.clone()))
    }

    pub fn extend_source(&self, source: Arc<dyn Source>, stable_ids: bool, added_lex_runs: Vec<bool>) -> Reader {
        let reused_cache = stable_ids.then(|| Arc::clone(&self.inner.cache));
        let lexicons: Vec<OnceLock<Lexicon>> = self
            .inner
            .lexicons
            .iter()
            .zip(added_lex_runs)
            .map(|(old, lex_changed)| {
                let cell = OnceLock::new();
                if !lex_changed
                    && let Some(lex) = old.get()
                {
                    let _ = cell.set(lex.clone());
                }
                cell
            })
            .collect();
        let marks: Vec<OnceLock<Result<Option<Marks>, Refused>>> = self
            .inner
            .marks
            .iter()
            .map(|old| {
                let cell = OnceLock::new();
                if let Some(held) = old.get() {
                    let _ = cell.set(held.clone());
                }
                cell
            })
            .collect();
        Self::with_cache(
            source,
            self.inner.limits,
            Arc::clone(&self.inner.clock),
            self.inner.threads.clone(),
            reused_cache,
            Some(lexicons),
            Some(marks),
        )
    }

    fn with_cache(
        source: Arc<dyn Source>,
        limits: Limits,
        clock: Arc<dyn Clock>,
        threads: Threads,
        cache: Option<Arc<Cache>>,
        lexicons: Option<Vec<OnceLock<Lexicon>>>,
        marks: Option<Vec<OnceLock<Result<Option<Marks>, Refused>>>>,
    ) -> Reader {
        let runs = source.runs();
        let branches = Branches::of(runs);
        let lexicons = lexicons.filter(|v| v.len() == runs.len()).unwrap_or_else(|| runs.iter().map(|_| OnceLock::new()).collect());
        let marks = marks.filter(|v| v.len() == runs.len()).unwrap_or_else(|| runs.iter().map(|_| OnceLock::new()).collect());
        let cache = cache.unwrap_or_else(|| Arc::new(Cache::new(limits.epoch_cache)));
        let inner = Inner {
            revision: source.revision(),
            limits,
            clock,
            branches,
            cache,
            lanes: Mutex::new(Lanes::default()),
            work: Work::default(),
            lexicons,
            empty_keys: Arc::new(KeyMap::default()),
            threads,
            inline: crate::batch::INLINE_LANES,
            marks,
            carry_priors: Mutex::new(CarryPriors::default()),
            source,
        };
        Reader { inner: Arc::new(inner) }
    }

    pub fn revision(&self) -> Revision {
        self.inner.revision
    }

    pub fn superseded(&self) -> bool {
        self.inner.source.superseded()
    }

    pub fn facts(&self) -> &Facts {
        self.inner.source.facts()
    }

    pub fn branches(&self) -> &Branches {
        &self.inner.branches
    }

    pub fn holds(&self, table: TableId) -> bool {
        self.inner.source.runs().iter().any(|run| run.table(table).is_some())
    }

    pub fn run_holds(&self, run: RunId, table: TableId) -> bool {
        self.inner.source.runs().iter().find(|held| held.id == run).is_some_and(|held| held.table(table).is_some())
    }

    pub fn key_map(&self, run: RunId, table: TableId) -> Result<Arc<crate::cache::KeyMap>, crate::Refusal> {
        if let Some(keys) = self.inner.cached_keys(run, table) {
            return Ok(keys);
        }
        self.inner.keys(run, table).map_err(|error| crate::Refusal::refused("unreadable", error.to_string()))
    }

    pub fn line(&self, branch: BranchId, choices: &Choices) -> Result<Line, Refused> {
        let resolved = line::resolve(self.inner.source.runs(), branch, choices)?;
        let line = resolved.line.clone();
        self.inner.cache.add_line(line.id, Arc::new(resolved));
        Ok(line)
    }

    pub fn place(&self, line: &Line, hour: Hour) -> Place {
        match self.inner.resolved(line.id) {
            Some(resolved) => resolved.place(self.inner.source.runs(), hour),
            None => Place::Outside { first: hour, last: hour - 1 },
        }
    }

    pub fn frontier(&self, line: &Line) -> Frontier {
        match self.inner.resolved(line.id) {
            Some(resolved) => resolved.frontier(),
            None => Frontier { through: line.stretches.last().map_or(Hour::MIN, |stretch| stretch.last), live: false },
        }
    }

    pub fn interest(&self, line: &Line, wanted: &[Interest]) {
        let _ = line;
        locked(&self.inner.lanes).declare(DEFAULT, wanted.iter().map(|interest| interest.column));
    }

    pub fn interest_held(&self) -> Vec<ColumnId> {
        locked(&self.inner.lanes).interest()
    }

    pub fn asker(&self) -> Asker {
        Asker::new(Arc::downgrade(&self.inner))
    }

    pub fn kept_asker(&self) -> Asker {
        Asker::kept(Arc::downgrade(&self.inner))
    }

    pub fn form(&self, name: &str, version: u32) -> Stored {
        let held = self.inner.source.runs().iter().flat_map(|run| &run.tables).find_map(|table| match table.table {
            TableId::Form(form) | TableId::Carry(form) if &*table.title == name => Some(form),
            TableId::Recorded(_) | TableId::Form(_) | TableId::Carry(_) => None,
        });
        let declared = self.inner.source.form_declaration(name);
        match (held, declared) {
            (_, Some(Some((decl_version, derived)))) if derived && decl_version != version => Stored::Stale,
            (_, Some(None)) => Stored::Undeclared,
            (Some(form), _) => Stored::Current(form),
            (None, _) => Stored::Absent,
        }
    }

    pub fn log_amended(&self, line: &Line, table: TableId, hours: std::ops::RangeInclusive<Hour>) -> bool {
        let (first, last) = (*hours.start(), *hours.end());
        if first > last {
            return false;
        }
        for (index, stretch) in line.stretches.iter().enumerate() {
            let Some((lo, hi)) = line.read_within(index, first, last) else { continue };
            if self.inner.source.has_amendments(stretch.run, table, lo..=hi).unwrap_or(true) {
                return true;
            }
        }
        false
    }

    pub fn log_amended_rows(&self, line: &Line, table: TableId, hours: std::ops::RangeInclusive<Hour>) -> Option<Vec<(RunId, u64, u16)>> {
        let (first, last) = (*hours.start(), *hours.end());
        let mut out = Vec::new();
        if first > last {
            return Some(out);
        }
        for stretch in line.stretches.iter() {
            if stretch.last < first || stretch.first > last {
                continue;
            }
            let lo = stretch.first.max(first);
            let hi = stretch.last.min(last);
            let rows = self.inner.source.amended_rows(stretch.run, table, lo..=hi).ok()??;
            out.extend(rows.into_iter().map(|(row, field)| (stretch.run, row, field)));
        }
        Some(out)
    }

    pub fn batch<'r>(&'r self, generation: &Generation) -> Batch<'r> {
        Batch::new(self, generation.clone())
    }

    pub fn release_inactive_caches(&self) {
        locked(&self.inner.lanes).clear_unkept();
        {
            let mut priors = locked(&self.inner.carry_priors);
            priors.entries.clear();
            priors.entries.shrink_to_fit();
            priors.bytes = 0;
        }
        self.inner.cache.trim_to(1 << 20);
        self.inner.source.release_inactive_caches();
        self.facts().release_deferred();
        crate::release_scratch();
        replay_columnar::unit::reader::release_spare();
    }

    pub fn memory(&self) -> ReaderMemory {
        let cache = &self.inner.cache;
        let (directory, cache_cap) = (cache.directory(), cache.cap());
        let (materialised, followed_own, decoders, (kept, kept_epochs)) = {
            let lanes = locked(&self.inner.lanes);
            (lanes.held(), lanes.own(), lanes.decoders(), lanes.kept())
        };
        let cache = cache.held().saturating_sub(directory) + decoders;
        let block_cache = self.inner.source.cache_bytes() as u64;
        let block_cache_cap = self.inner.source.cache_cap_bytes() as u64;
        let lexicons = self.inner.lexicons.iter().filter_map(OnceLock::get).map(|lexicon| lexicon.held() as u64).sum();
        let facts = self.inner.source.facts().held() as u64;
        let marks: u64 = self.inner.marks.iter().filter_map(OnceLock::get).filter_map(|held| held.as_ref().ok().and_then(Option::as_ref)).map(|marks| marks.held() as u64).sum();
        ReaderMemory { directory, cache, cache_cap, block_cache, block_cache_cap, materialised, materialised_cap: self.inner.limits.materialised, kept, kept_epochs, followed_own, lexicons, facts, marks }
    }

    pub fn spread<T: Send, R: Send>(&self, items: Vec<T>, work: impl Fn(T) -> R + Sync + Send) -> Vec<R> {
        use rayon::prelude::*;
        if !self.inner.threads.spread(items.len(), 1) {
            return items.into_iter().map(work).collect();
        }
        let context = job_priority::context();
        self.inner.threads.run(|| items.into_par_iter().with_max_len(1).map(|item| job_priority::with_context(context, || work(item))).collect())
    }

    pub fn lane_work(&self) -> LaneWork {
        self.inner.work.load()
    }

    pub fn run(&self, id: RunId) -> Option<&RunInfo> {
        self.inner.run(id)
    }

    pub fn loads(&self, line: &Line) -> Vec<Hour> {
        (0..line.stretches.len()).map(|index| (line.stretches[index].run, line.readings_from(index))).filter(|&(run, from)| self.inner.run(run).is_some_and(|run| run.loaded == Some(from))).map(|(_, from)| from).collect()
    }

    pub fn text(&self, run: RunId, id: StringId) -> Option<&str> {
        if id == crate::NONE_REASON {
            return Some(crate::NONE_TEXT);
        }
        self.inner.lexicon(run).ok()?.get(id.0)
    }
}

impl Inner {
    pub fn resolved(&self, line: LineId) -> Option<Arc<Resolved>> {
        self.cache.line(line)
    }

    pub fn run(&self, id: RunId) -> Option<&RunInfo> {
        let runs = self.source.runs();
        runs.binary_search_by_key(&id, |run| run.id).ok().map(|at| &runs[at])
    }

    pub fn cache(&self) -> &Cache {
        &self.cache
    }

    pub fn lanes(&self) -> MutexGuard<'_, Lanes> {
        locked(&self.lanes)
    }

    pub fn lexicon(&self, run: RunId) -> io::Result<&Lexicon> {
        let runs = self.source.runs();
        let at = runs.binary_search_by_key(&run, |held| held.id).map_err(|_| io::Error::other(format!("session {} is not in this recording", run.0)))?;
        if let Some(lexicon) = self.lexicons[at].get() {
            return Ok(lexicon);
        }
        let loaded = self.source.lexicon(run)?;
        let _ = self.lexicons[at].set(loaded);
        self.lexicons[at].get().ok_or_else(|| io::Error::other("a session's lexicon could not be kept"))
    }

    pub fn marks(&self, run: RunId) -> Result<Option<&Marks>, Refused> {
        let runs = self.source.runs();
        let at = runs.binary_search_by_key(&run, |held| held.id).map_err(|_| Refused::new("no such session", format!("session {} is not in this recording", run.0)))?;
        let held = self.marks[at].get_or_init(|| self.source.marks(run).map_err(|error| unreadable(&error)));
        held.as_ref().map(Option::as_ref).map_err(Clone::clone)
    }

    pub fn cached_page(&self, run: RunId, column: ColumnId, year: u32) -> Option<Arc<YearPage>> {
        match self.cache().get(&Item::Page { run, column, year }) {
            Some(Held::Page(page)) => Some(page),
            _ => None,
        }
    }

    pub fn page(&self, run: RunId, column: ColumnId, year: u32) -> io::Result<Arc<YearPage>> {
        if let Some(page) = self.cached_page(run, column, year) {
            return Ok(page);
        }
        let page = Arc::new(self.source.year(run, column, year)?);
        let bytes = page.held() as u64;
        self.cache().insert(Item::Page { run, column, year }, Held::Page(Arc::clone(&page)), bytes);
        Ok(page)
    }

    pub fn decode_page(&self, run: RunId, column: ColumnId, year: u32) -> io::Result<Arc<YearPage>> {
        Ok(Arc::new(self.source.year(run, column, year)?))
    }

    pub fn cached_epoch(&self, run: RunId, column: ColumnId, first: Hour, chunks: Chunks) -> Option<Arc<Epoch>> {
        match self.cache().get(&Item::Epoch { run, column, first, chunks }) {
            Some(Held::Epoch(epoch)) => Some(epoch),
            _ => self.lanes().epoch((run, column, chunks), first),
        }
    }

    pub fn decode(&self, run: RunId, column: ColumnId, entry: &EpochEntry, chunks: Chunks) -> io::Result<Arc<Epoch>> {
        let epoch = Arc::new(self.source.epoch(run, column, entry, chunks)?);
        let bytes = epoch.held() as u64;
        self.cache().insert(Item::Epoch { run, column, first: entry.first, chunks }, Held::Epoch(Arc::clone(&epoch)), bytes);
        Ok(epoch)
    }

    pub fn has_epoch(&self, run: RunId, column: ColumnId, first: Hour, chunks: Chunks) -> bool {
        self.cache().contains(&Item::Epoch { run, column, first, chunks })
    }

    pub fn decode_if_room(&self, run: RunId, column: ColumnId, entry: &EpochEntry, chunks: Chunks) -> io::Result<bool> {
        let epoch = self.source.epoch(run, column, entry, chunks)?;
        let bytes = epoch.held() as u64;
        let cache = self.cache();
        if !cache.room(bytes) {
            return Ok(false);
        }
        cache.insert(Item::Epoch { run, column, first: entry.first, chunks }, Held::Epoch(Arc::new(epoch)), bytes);
        Ok(true)
    }

    pub fn cached_keys(&self, run: RunId, table: TableId) -> Option<Arc<KeyMap>> {
        match self.cache().get(&Item::Keys { run, table }) {
            Some(Held::Keys(keys)) => Some(keys),
            _ => None,
        }
    }

    pub fn keys(&self, run: RunId, table: TableId) -> io::Result<Arc<KeyMap>> {
        let item = Item::Keys { run, table };
        if let Some(Held::Keys(keys)) = self.cache().get(&item) {
            return Ok(keys);
        }
        let keys = Arc::new(KeyMap::new(self.source.keys(run, table)?));
        let bytes = keys.held() as u64;
        self.cache().insert(item, Held::Keys(Arc::clone(&keys)), bytes);
        Ok(keys)
    }

    pub fn decode_keys(&self, run: RunId, table: TableId) -> io::Result<Arc<KeyMap>> {
        Ok(Arc::new(KeyMap::new(self.source.keys(run, table)?)))
    }
}

impl Reader {
    pub fn warm_directory(&self, line: &Line, columns: &[(TableId, crate::Field)], cancel: &std::sync::atomic::AtomicBool) {
        use rayon::prelude::*;
        use std::sync::atomic::Ordering;

        if line.stretches.len() <= 1 || columns.is_empty() || cancel.load(Ordering::Acquire) {
            return;
        }
        let dir_cap = self.inner.cache.cap() / 4;
        if self.inner.cache.directory() >= dir_cap {
            return;
        }

        let mut tables: Vec<TableId> = columns.iter().map(|&(t, _)| t).collect();
        tables.sort_unstable();
        tables.dedup();

        let mut missing_keys: Vec<(RunId, TableId)> = Vec::new();
        let mut missing_pages: Vec<(RunId, ColumnId, u32)> = Vec::new();
        {
            let view = self.inner.cache.read();
            for stretch in line.stretches.iter() {
                if cancel.load(Ordering::Acquire) {
                    return;
                }
                let run = stretch.run;
                let Some(run_info) = self.inner.source.runs().iter().find(|r| r.id == run) else { continue };
                for &table in &tables {
                    if run_info.table(table).is_none() {
                        continue;
                    }
                    if view.get(&Item::Keys { run, table }).is_none() {
                        missing_keys.push((run, table));
                    }
                }
                for &(table, field) in columns {
                    let Some(tinfo) = run_info.table(table) else { continue };
                    if tinfo.years == 0 || tinfo.kind(field).is_none() {
                        continue;
                    }
                    let column = ColumnId { table, field };
                    let y0 = run_info.year_of(stretch.first).min(tinfo.years - 1);
                    let y1 = run_info.year_of(stretch.last).min(tinfo.years - 1);
                    for year in y0..=y1 {
                        if let Some(actual) = self.inner.source.latest_year_at(run, column, year)
                            && view.get(&Item::Page { run, column, year: actual }).is_none()
                        {
                            missing_pages.push((run, column, actual));
                        }
                    }
                }
            }
        }
        if missing_keys.is_empty() && missing_pages.is_empty() {
            return;
        }
        missing_keys.sort_unstable();
        missing_keys.dedup();
        missing_pages.sort_unstable();
        missing_pages.dedup();

        let staged = std::sync::atomic::AtomicU64::new(self.inner.cache.directory());
        let (decoded_pages, decoded_keys): (Vec<(Item, Held, u64)>, Vec<(Item, Held, u64)>) = self.inner.threads.run(|| {
            rayon::join(
                || {
                    missing_pages
                        .par_iter()
                        .with_max_len(4)
                        .filter_map(|&(run, column, year)| {
                            if cancel.load(Ordering::Acquire) || staged.load(Ordering::Relaxed) >= dir_cap {
                                return None;
                            }
                            let decoded = self.inner.decode_page(run, column, year).ok()?;
                            let bytes = decoded.held() as u64;
                            if staged.fetch_add(bytes, Ordering::Relaxed).saturating_add(bytes) > dir_cap {
                                return None;
                            }
                            Some((Item::Page { run, column, year }, Held::Page(decoded), bytes))
                        })
                        .collect()
                },
                || {
                    missing_keys
                        .par_iter()
                        .with_max_len(2)
                        .filter_map(|&(run, table)| {
                            if cancel.load(Ordering::Acquire) || staged.load(Ordering::Relaxed) >= dir_cap {
                                return None;
                            }
                            let decoded = self.inner.decode_keys(run, table).ok()?;
                            let bytes = decoded.held() as u64;
                            if staged.fetch_add(bytes, Ordering::Relaxed).saturating_add(bytes) > dir_cap {
                                return None;
                            }
                            Some((Item::Keys { run, table }, Held::Keys(decoded), bytes))
                        })
                        .collect()
                },
            )
        });
        let mut to_cache = Vec::with_capacity(decoded_pages.len() + decoded_keys.len());
        to_cache.extend(decoded_pages);
        to_cache.extend(decoded_keys);
        if !to_cache.is_empty() && !cancel.load(Ordering::Acquire) {
            self.inner.cache.insert_many(to_cache);
        }
        engine_allocation::collect();
    }
}
