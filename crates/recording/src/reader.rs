use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use crate::cache::{Cache, Held, Item, KeyMap};
use crate::clock::{Clock, Wall};
use crate::lanes::Lanes;
use crate::line::{self, Branches, Choices, Resolved};
use crate::source::{Chunks, Epoch, EpochEntry, Lexicon, RunInfo, Source, YearPage};
use crate::{Batch, BranchId, ColumnId, Facts, Frontier, Generation, Hour, Interest, Line, LineId, Place, ReadAt, Refused, Revision, RunId, StringId, TableId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub epoch_cache: u64,
    pub materialised: u64,
}

impl Limits {
    pub const ASSIGNED: Limits = Limits { epoch_cache: 48 << 20, materialised: 31 << 20 };
}

impl Default for Limits {
    fn default() -> Self {
        Self::ASSIGNED
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReaderMemory {
    pub directory: u64,
    pub cache: u64,
    pub cache_cap: u64,
    pub materialised: u64,
    pub materialised_cap: u64,
    pub lexicons: u64,
    pub facts: u64,
}

pub(crate) struct Inner {
    pub source: Arc<dyn Source>,
    pub revision: Revision,
    pub limits: Limits,
    pub clock: Arc<dyn Clock>,
    pub branches: Branches,
    pub cache: Cache,
    pub lanes: Mutex<Lanes>,
    pub lexicons: Vec<OnceLock<Lexicon>>,
    pub empty_keys: Arc<KeyMap>,
    pub askers: AtomicU64,
}

#[derive(Clone)]
pub struct Reader {
    pub(crate) inner: Arc<Inner>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    #[cfg(test)]
    crate::counts::lock();
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(crate) fn unreadable(error: &io::Error) -> Refused {
    if error.kind() == io::ErrorKind::InvalidData {
        return Refused::new("damaged", format!("The recording is damaged: {error}"));
    }
    Refused::new("unreadable", format!("The recording could not be read: {error}"))
}

impl Reader {
    pub fn open(file: Arc<dyn ReadAt + Send + Sync>, limits: Limits) -> Result<Reader, Refused> {
        let source = crate::source::open(file)?;
        Ok(Self::with(source, limits, Arc::new(Wall)))
    }

    pub fn open_clocked(file: Arc<dyn ReadAt + Send + Sync>, limits: Limits, clock: Arc<dyn Clock>) -> Result<Reader, Refused> {
        let source = crate::source::open(file)?;
        Ok(Self::with(source, limits, clock))
    }

    #[doc(hidden)]
    pub fn from_source(source: Arc<dyn Source>, limits: Limits) -> Reader {
        Self::with(source, limits, Arc::new(Wall))
    }

    pub(crate) fn with(source: Arc<dyn Source>, limits: Limits, clock: Arc<dyn Clock>) -> Reader {
        let runs = source.runs();
        let branches = Branches::of(runs);
        let lexicons = runs.iter().map(|_| OnceLock::new()).collect();
        let inner = Inner {
            revision: source.revision(),
            limits,
            clock,
            branches,
            cache: Cache::new(limits.epoch_cache),
            lanes: Mutex::new(Lanes::default()),
            lexicons,
            empty_keys: Arc::new(KeyMap::default()),
            askers: AtomicU64::new(1),
            source,
        };
        Reader { inner: Arc::new(inner) }
    }

    pub fn revision(&self) -> Revision {
        self.inner.revision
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
        locked(&self.inner.lanes).declare(0, wanted.iter().map(|interest| interest.column));
    }

    pub fn asker(&self) -> Asker {
        Asker { reader: self.clone(), id: self.inner.askers.fetch_add(1, Ordering::Relaxed) }
    }

    pub fn batch<'r>(&'r self, generation: &Generation) -> Batch<'r> {
        Batch::new(self, generation.clone())
    }

    pub fn memory(&self) -> ReaderMemory {
        let cache = &self.inner.cache;
        let (directory, cache_cap) = (cache.directory(), cache.cap());
        let cache = cache.held().saturating_sub(directory);
        let materialised = locked(&self.inner.lanes).held();
        let lexicons = self.inner.lexicons.iter().filter_map(OnceLock::get).map(|lexicon| lexicon.held() as u64).sum();
        let facts = self.inner.source.facts().held() as u64;
        ReaderMemory { directory, cache, cache_cap, materialised, materialised_cap: self.inner.limits.materialised, lexicons, facts }
    }

    pub fn text(&self, run: RunId, id: StringId) -> Option<&str> {
        if id == crate::NONE_REASON {
            return Some(crate::NONE_TEXT);
        }
        self.inner.lexicon(run).ok()?.get(id.0)
    }
}

pub struct Asker {
    reader: Reader,
    id: u64,
}

impl Asker {
    pub fn reader(&self) -> &Reader {
        &self.reader
    }

    pub fn interest(&self, line: &Line, wanted: &[Interest]) {
        let _ = line;
        locked(&self.reader.inner.lanes).declare(self.id, wanted.iter().map(|interest| interest.column));
    }
}

impl Drop for Asker {
    fn drop(&mut self) {
        locked(&self.reader.inner.lanes).withdraw(self.id);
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

    pub fn cached_epoch(&self, run: RunId, column: ColumnId, first: Hour, chunks: Chunks) -> Option<Arc<Epoch>> {
        match self.cache().get(&Item::Epoch { run, column, first, chunks }) {
            Some(Held::Epoch(epoch)) => Some(epoch),
            _ => None,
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

    pub fn summary(&self, run: RunId, table: TableId, entry: &crate::source::SummaryEntry) -> io::Result<Arc<crate::source::SummaryBlock>> {
        let item = Item::Summary { run, table, level: entry.level, first: entry.first };
        if let Some(Held::Summary(block)) = self.cache().get(&item) {
            return Ok(block);
        }
        let block = Arc::new(self.source.summary(run, table, entry)?);
        let bytes = crate::source::summary_held(&block) as u64;
        self.cache().insert(item, Held::Summary(Arc::clone(&block)), bytes);
        Ok(block)
    }

    pub fn cached_summary(&self, run: RunId, table: TableId, entry: &crate::source::SummaryEntry) -> Option<Arc<crate::source::SummaryBlock>> {
        match self.cache().get(&Item::Summary { run, table, level: entry.level, first: entry.first }) {
            Some(Held::Summary(block)) => Some(block),
            _ => None,
        }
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
}
