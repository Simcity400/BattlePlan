use std::cell::RefCell;
use std::collections::HashMap;
use std::marker::PhantomData;
use std::ops::{Deref, Range, RangeInclusive};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use rayon::prelude::*;

use crate::answers::Answer;
use crate::cache::{Held, Item, KeyMap, View};
use crate::cells::{AliveRef, ColumnRef, Filter};
use crate::lanes::{Follow, Lane, LaneKey};
use crate::line::Resolved;
use crate::plane::{Plane, VALUE};
use crate::reader::{Inner, unreadable};
use crate::source::{Chunks, Epoch, EpochEntry, RunInfo, TableInfo, YearPage};
use crate::{
    AliveAt, At, Births, CarriedAt, CarriedView, CellsAt, Changed, ColumnAt, ColumnId, CountryId, Field, FormId, Generation, History, Hour, HourRows, Key, Keys, Kind, Lifetimes, Line, LineId, LogAt,
    Moves, OpenSpan, Place, Reader, Refusal, RunId, SPAN_BEGAN, SPAN_FROM, SPAN_VALUES, SampledAt, SpansAt, Standing, Standings, Stretch, TableId, TableMaskChanges, Upcoming,
};

pub const INLINE_LANES: usize = 16;

pub struct Slot<T> {
    index: usize,
    _answer: PhantomData<fn() -> T>,
}

impl<T> Slot<T> {
    fn new(index: usize) -> Self {
        Self { index, _answer: PhantomData }
    }

    pub(crate) fn index(&self) -> usize {
        self.index
    }
}

impl<T> Clone for Slot<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Slot<T> {}

impl<T> std::fmt::Debug for Slot<T> {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "Slot({})", self.index)
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Scope {
    All,
    Chunks(Range<u32>),
    Owned(CountryId),
    Listed(Arc<[Key]>),
}

impl From<Keys<'_>> for Scope {
    fn from(keys: Keys<'_>) -> Self {
        match keys {
            Keys::All => Scope::All,
            Keys::Chunks(chunks) => Scope::Chunks(chunks),
            Keys::Owned(country) => Scope::Owned(country),
            Keys::Listed(keys) => Scope::Listed(Arc::from(keys)),
        }
    }
}

pub(crate) enum Ask {
    Column { at: At, column: ColumnId, scope: Scope, events: bool },
    Alive { at: At, table: TableId, scope: Scope, events: bool },
    Rows { at: At, tables: Vec<(TableId, u64)>, since: Option<Hour> },
    Changed { from: At, to: At, columns: Vec<ColumnId> },
    TableChanges { from: At, to: At, watched: Vec<(TableId, u64)> },
    Moves { from: At, to: At, column: ColumnId },
    Next { at: At, columns: Vec<ColumnId>, scope: Scope },
    History { line: Line, column: ColumnId, key: Key, hours: RangeInclusive<Hour> },
    Born { line: Line, table: TableId, hours: RangeInclusive<Hour>, optional: bool },
    Lifetimes { line: Line, table: TableId, hours: RangeInclusive<Hour> },
    Log { at: At, table: TableId, rows: Range<u64> },
    LineLog { at: At, table: TableId, stretch: usize, rows: Range<u64>, fields: Option<Box<[u16]>> },
    LineLogRows { at: At, table: TableId, stretch: usize, rows: Vec<u64> },
    Spans { at: At, form: FormId, scope: Scope },
    Carried { at: At, form: FormId },
    CarriedView { at: At, form: FormId },
    Appended { at: At, table: TableId },
    Sampled { at: At, table: TableId },
    Standings { line: Line, table: TableId, hours: RangeInclusive<Hour> },
    Cells { at: At, column: ColumnId, ordinals: Vec<u32> },
}

impl Ask {
    fn lines(&self) -> [Option<LineId>; 2] {
        match self {
            Ask::Column { at, .. }
            | Ask::Alive { at, .. }
            | Ask::Rows { at, .. }
            | Ask::Next { at, .. }
            | Ask::Log { at, .. }
            | Ask::LineLog { at, .. }
            | Ask::LineLogRows { at, .. }
            | Ask::Spans { at, .. }
            | Ask::Carried { at, .. }
            | Ask::CarriedView { at, .. }
            | Ask::Appended { at, .. }
            | Ask::Sampled { at, .. }
            | Ask::Cells { at, .. } => [Some(at.line), None],
            Ask::Changed { from, to, .. } | Ask::TableChanges { from, to, .. } | Ask::Moves { from, to, .. } => [Some(from.line), Some(to.line)],
            Ask::History { line, .. } | Ask::Born { line, .. } | Ask::Lifetimes { line, .. } | Ask::Standings { line, .. } => [Some(line.id), None],
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct EntryRef {
    page: Arc<YearPage>,
    at: usize,
}

impl Deref for EntryRef {
    type Target = EpochEntry;

    fn deref(&self) -> &EpochEntry {
        &self.page.epochs[self.at]
    }
}

pub(crate) struct Need {
    pub run: RunId,
    pub table: TableId,
    pub column: ColumnId,
    pub kind: Kind,
    pub hour: Hour,
    pub chunks: Chunks,
    pub events: bool,
    pub entry: Option<Result<EntryRef, Refusal>>,
    pub epoch: Option<Result<Arc<Epoch>, Refusal>>,
    pub keys: Option<Arc<KeyMap>>,
}

#[derive(Default)]
pub(crate) struct Needs {
    pub list: Vec<Need>,
    index: HashMap<(RunId, ColumnId, Hour, Chunks), usize>,
}

impl Needs {
    pub fn need(&mut self, run: RunId, table: &TableInfo, field: Field, hour: Hour) -> Result<usize, Refusal> {
        self.need_chunks(run, table, field, hour, Chunks::ALL)
    }

    pub fn need_chunks(&mut self, run: RunId, table: &TableInfo, field: Field, hour: Hour, chunks: Chunks) -> Result<usize, Refusal> {
        self.need_events(run, table, field, hour, chunks, false)
    }

    pub fn need_events(&mut self, run: RunId, table: &TableInfo, field: Field, hour: Hour, chunks: Chunks, events: bool) -> Result<usize, Refusal> {
        let column = ColumnId { table: table.table, field };
        let kind = table.kind(field).ok_or_else(|| Refusal::refused("no such column", format!("{} has no column {field:?}", table.title)))?;
        if let Some(&at) = self.index.get(&(run, column, hour, chunks)) {
            self.list[at].events |= events;
            return Ok(at);
        }
        self.list.push(Need { run, table: table.table, column, kind, hour, chunks, events, entry: None, epoch: None, keys: None });
        let at = self.list.len() - 1;
        self.index.insert((run, column, hour, chunks), at);
        Ok(at)
    }

    fn clear(&mut self) {
        self.list.clear();
        self.index.clear();
    }
}

#[derive(Default)]
pub(crate) struct Scratch {
    asks: Vec<Ask>,
    needs: Needs,
    planned: Vec<Result<Planned, Refusal>>,
    planes: Vec<Result<Arc<Plane>, Refusal>>,
    lines: Vec<(LineId, Arc<Resolved>)>,
    order: Vec<usize>,
    lanes: Vec<(LaneKey, Lane, Range<usize>)>,
    moved: Vec<Moved>,
}

impl Scratch {
    fn clear(&mut self) {
        self.asks.clear();
        self.needs.clear();
        self.planned.clear();
        self.planes.clear();
        self.lines.clear();
        self.order.clear();
        self.lanes.clear();
        self.moved.clear();
    }
}

pub(crate) type Stored = Vec<Option<Result<Answer, Refusal>>>;

thread_local! {
    static SCRATCH: RefCell<Vec<Scratch>> = const { RefCell::new(Vec::new()) };
    static ANSWERS: RefCell<Vec<Stored>> = const { RefCell::new(Vec::new()) };
}

fn scratch() -> Scratch {
    SCRATCH.try_with(|held| held.borrow_mut().pop()).ok().flatten().unwrap_or_default()
}

fn keep(mut scratch: Scratch) {
    scratch.clear();
    let _ = SCRATCH.try_with(move |held| held.borrow_mut().push(scratch));
}

fn stored() -> Stored {
    ANSWERS.try_with(|held| held.borrow_mut().pop()).ok().flatten().unwrap_or_default()
}

pub(crate) fn keep_stored(mut answers: Stored) {
    answers.clear();
    let _ = ANSWERS.try_with(move |held| held.borrow_mut().push(answers));
}

pub(crate) fn release_scratch() {
    let _ = SCRATCH.try_with(|held| *held.borrow_mut() = Vec::new());
    let _ = ANSWERS.try_with(|held| *held.borrow_mut() = Vec::new());
}

pub struct Batch<'r> {
    reader: &'r Reader,
    generation: Generation,
    expected: u64,
    follow: Option<Follow>,
    scratch: Scratch,
}

impl<'r> Batch<'r> {
    pub(crate) fn new(reader: &'r Reader, generation: Generation) -> Self {
        let expected = generation.load();
        Self { reader, generation, expected, follow: None, scratch: scratch() }
    }

    pub fn follow(&mut self, follow: Follow) {
        self.follow = Some(follow);
    }

    fn ask<T>(&mut self, ask: Ask) -> Slot<T> {
        self.scratch.asks.push(ask);
        Slot::new(self.scratch.asks.len() - 1)
    }

    pub fn column(&mut self, at: &At, column: ColumnId, keys: Keys<'_>) -> Slot<ColumnAt<'r>> {
        self.ask(Ask::Column { at: *at, column, scope: keys.into(), events: false })
    }

    pub fn column_events(&mut self, at: &At, column: ColumnId, keys: Keys<'_>) -> Slot<ColumnAt<'r>> {
        self.ask(Ask::Column { at: *at, column, scope: keys.into(), events: true })
    }

    pub fn alive(&mut self, at: &At, table: TableId, keys: Keys<'_>) -> Slot<AliveAt<'r>> {
        self.ask(Ask::Alive { at: *at, table, scope: keys.into(), events: false })
    }

    pub fn alive_events(&mut self, at: &At, table: TableId, keys: Keys<'_>) -> Slot<AliveAt<'r>> {
        self.ask(Ask::Alive { at: *at, table, scope: keys.into(), events: true })
    }

    pub fn rows(&mut self, at: &At, tables: &[TableId]) -> Slot<HourRows> {
        self.ask(Ask::Rows { at: *at, tables: tables.iter().map(|&t| (t, u64::MAX)).collect(), since: None })
    }

    pub fn rows_masked(&mut self, at: &At, tables: &[(TableId, u64)]) -> Slot<HourRows> {
        self.ask(Ask::Rows { at: *at, tables: tables.to_vec(), since: None })
    }

    pub fn rows_since(&mut self, at: &At, tables: &[TableId], since: Hour) -> Slot<HourRows> {
        self.ask(Ask::Rows { at: *at, tables: tables.iter().map(|&t| (t, u64::MAX)).collect(), since: Some(since) })
    }

    pub fn changed(&mut self, from: &At, to: &At, columns: &[ColumnId]) -> Slot<Changed> {
        self.ask(Ask::Changed { from: *from, to: *to, columns: columns.to_vec() })
    }

    pub fn table_changes(&mut self, from: &At, to: &At, watched: &[(TableId, u64)]) -> Slot<TableMaskChanges> {
        self.ask(Ask::TableChanges { from: *from, to: *to, watched: watched.to_vec() })
    }

    pub fn moves(&mut self, from: &At, to: &At, column: ColumnId) -> Slot<Moves> {
        self.ask(Ask::Moves { from: *from, to: *to, column })
    }

    pub fn next(&mut self, at: &At, columns: &[ColumnId], keys: Keys<'_>) -> Slot<Vec<(Key, Upcoming)>> {
        self.ask(Ask::Next { at: *at, columns: columns.to_vec(), scope: keys.into() })
    }

    pub fn history(&mut self, line: &Line, column: ColumnId, key: Key, hours: RangeInclusive<Hour>) -> Slot<History> {
        self.ask(Ask::History { line: line.clone(), column, key, hours })
    }

    pub fn born(&mut self, line: &Line, table: TableId, hours: RangeInclusive<Hour>) -> Slot<Births> {
        self.ask(Ask::Born { line: line.clone(), table, hours, optional: false })
    }

    pub fn born_if_held(&mut self, line: &Line, table: TableId, hours: RangeInclusive<Hour>) -> Slot<Births> {
        self.ask(Ask::Born { line: line.clone(), table, hours, optional: true })
    }

    pub fn lifetimes(&mut self, line: &Line, table: TableId, hours: RangeInclusive<Hour>) -> Slot<Lifetimes> {
        self.ask(Ask::Lifetimes { line: line.clone(), table, hours })
    }

    pub fn log(&mut self, at: &At, table: TableId, rows: Range<u64>) -> Slot<LogAt> {
        self.ask(Ask::Log { at: *at, table, rows })
    }

    pub fn line_log(&mut self, at: &At, table: TableId, stretch: usize, rows: Range<u64>) -> Slot<LogAt> {
        self.ask(Ask::LineLog { at: *at, table, stretch, rows, fields: None })
    }

    pub fn line_log_fields(&mut self, at: &At, table: TableId, stretch: usize, rows: Range<u64>, fields: &[u16]) -> Slot<LogAt> {
        self.ask(Ask::LineLog { at: *at, table, stretch, rows, fields: Some(fields.into()) })
    }

    pub fn line_log_rows(&mut self, at: &At, table: TableId, stretch: usize, rows: Vec<u64>) -> Slot<LogAt> {
        self.ask(Ask::LineLogRows { at: *at, table, stretch, rows })
    }

    pub fn spans(&mut self, at: &At, form: FormId, keys: Keys<'_>) -> Slot<SpansAt> {
        self.ask(Ask::Spans { at: *at, form, scope: keys.into() })
    }

    pub fn carried(&mut self, at: &At, form: FormId) -> Slot<CarriedAt> {
        self.ask(Ask::Carried { at: *at, form })
    }

    pub fn carried_view(&mut self, at: &At, form: FormId) -> Slot<CarriedView> {
        self.ask(Ask::CarriedView { at: *at, form })
    }

    pub fn appended(&mut self, at: &At, table: TableId) -> Slot<LogAt> {
        self.ask(Ask::Appended { at: *at, table })
    }

    pub fn sampled(&mut self, at: &At, table: TableId) -> Slot<SampledAt> {
        self.ask(Ask::Sampled { at: *at, table })
    }

    pub fn cells(&mut self, at: &At, column: ColumnId, ordinals: &[u32]) -> Slot<CellsAt> {
        self.ask(Ask::Cells { at: *at, column, ordinals: ordinals.to_vec() })
    }

    pub fn standings(&mut self, line: &Line, table: TableId, hours: RangeInclusive<Hour>) -> Slot<Standings> {
        self.ask(Ask::Standings { line: line.clone(), table, hours })
    }

    pub fn run(mut self, deadline: Option<Instant>) -> crate::Answers<'r> {
        let reader: &'r Reader = self.reader;
        let inner: &'r Inner = &reader.inner;
        let mut s = std::mem::take(&mut self.scratch);
        let mut answers = stored();
        let mut ctx = Ctx { inner, generation: self.generation.clone(), expected: self.expected, deadline, follow: self.follow, held: Mutex::new(HashMap::new()), lines: std::mem::take(&mut s.lines) };
        if ctx.admit_generation().is_err() {
            answers.extend(s.asks.iter().map(|_| Some(Err(Refusal::Cancelled))));
            s.lines = ctx.lines;
            keep(s);
            return crate::Answers::new(answers);
        }
        {
            let view = inner.cache.read();
            for ask in &s.asks {
                for id in ask.lines().into_iter().flatten() {
                    if !ctx.lines.iter().any(|(held, _)| *held == id)
                        && let Some(resolved) = view.line(id)
                    {
                        ctx.lines.push((id, resolved));
                    }
                }
            }
            for ask in &s.asks {
                let planned = plan(&ctx, &mut s.needs, ask);
                s.planned.push(planned);
            }
            for need in &mut s.needs.list {
                ctx.locate_resident(&view, need);
            }
        }
        ctx.locate_rest(&mut s.needs.list);
        ctx.warm(&mut s.needs.list, &mut s.order);
        ctx.materialise(&mut s);
        let later_count = s.planned.iter().filter(|p| matches!(p, Ok(Planned::Later))).count();
        if ctx.inner.threads.spread(later_count, 1) {
            let planned_vec = std::mem::take(&mut s.planned);
            let results: Vec<_> = ctx.inner.threads.run(|| {
                s.asks
                    .par_iter()
                    .zip(planned_vec.into_par_iter())
                    .with_max_len(1)
                    .map(|(ask, planned)| {
                        let out = planned.and_then(|planned| answer(&ctx, ask, planned, &s.planes, &s.needs.list));
                        let out = match out {
                            Ok(_) if ctx.admit_generation().is_err() => Err(Refusal::Cancelled),
                            other => other,
                        };
                        engine_allocation::collect();
                        Some(out)
                    })
                    .collect()
            });
            answers.extend(results);
        } else {
            for (ask, planned) in s.asks.iter().zip(s.planned.drain(..)) {
                let answer = planned.and_then(|planned| answer(&ctx, ask, planned, &s.planes, &s.needs.list));
                let answer = match answer {
                    Ok(_) if ctx.admit_generation().is_err() => Err(Refusal::Cancelled),
                    other => other,
                };
                answers.push(Some(answer));
            }
        }
        ctx.prefetch(&s.moved);
        s.lines = std::mem::take(&mut ctx.lines);
        keep(s);
        crate::Answers::new(answers)
    }
}

#[derive(Clone)]
pub(crate) struct Placed {
    pub line: Arc<Resolved>,
    pub index: usize,
    pub stretch: Stretch,
    pub hour: Hour,
}

impl Placed {
    pub fn readings_from(&self) -> Hour {
        self.line.line.readings_from(self.index)
    }

    pub fn frontier(&self) -> Option<Hour> {
        Some(self.line.frontier().through)
    }
}

pub(crate) struct Moved {
    pub run: RunId,
    pub table: TableId,
    pub column: ColumnId,
    pub chunks: Chunks,
    pub entry: EntryRef,
    pub direction: i8,
}

pub(crate) struct Ctx<'r> {
    pub inner: &'r Inner,
    generation: Generation,
    expected: u64,
    deadline: Option<Instant>,
    follow: Option<Follow>,
    held: Mutex<HashMap<(RunId, ColumnId, Hour, Chunks), Result<Arc<Epoch>, Refusal>>>,
    lines: Vec<(LineId, Arc<Resolved>)>,
}

pub(crate) fn has_values(standing: &Standing) -> bool {
    matches!(standing, Standing::Complete | Standing::Truncated { .. })
}

fn holding(epochs: &[EpochEntry], hour: Hour) -> Option<usize> {
    let closing = epochs.partition_point(|entry| entry.first < hour);
    match closing.checked_sub(1) {
        Some(at) if epochs[at].last >= hour => Some(at),
        _ => epochs.get(closing).filter(|entry| entry.first == hour).map(|_| closing).or_else(|| closing.checked_sub(1)),
    }
}

fn located(source: &dyn crate::source::Source, view: &View<'_>, run: &RunInfo, table: &TableInfo, column: ColumnId, hour: Hour) -> Option<Result<EntryRef, Refusal>> {
    let none = || Refusal::refused("damaged", format!("no epoch of {} holds hour {hour}", table.title));
    if table.years == 0 {
        return Some(Err(none()));
    }
    let mut cap = run.year_of(hour).min(table.years - 1);
    loop {
        let Some(year) = source.latest_year_at(run.id, column, cap) else {
            return Some(Err(none()));
        };
        let Some(Held::Page(page)) = view.get(&Item::Page { run: run.id, column, year }) else { return None };
        if let Some(at) = holding(&page.epochs, hour) {
            return Some(if page.epochs[at].last >= hour { Ok(EntryRef { page, at }) } else { Err(none()) });
        }
        if year == 0 {
            return Some(Err(none()));
        }
        cap = year - 1;
    }
}

impl<'r> Ctx<'r> {
    pub fn admit_generation(&self) -> Result<(), Refusal> {
        if self.generation.load() != self.expected { Err(Refusal::Cancelled) } else { Ok(()) }
    }

    pub fn admit(&self) -> Result<(), Refusal> {
        self.admit_generation()?;
        match self.deadline {
            Some(deadline) if self.inner.clock.now() >= deadline => Err(Refusal::Late),
            _ => Ok(()),
        }
    }

    pub fn runs(&self) -> &'r [RunInfo] {
        self.inner.source.runs()
    }

    pub fn run(&self, run: RunId) -> Result<&'r RunInfo, Refusal> {
        self.inner.run(run).ok_or_else(|| Refusal::refused("no such session", format!("session {} is not in this recording", run.0)))
    }

    pub fn table(&self, run: RunId, table: TableId) -> Result<(&'r RunInfo, &'r TableInfo), Refusal> {
        self.table_if_held(run, table)?.ok_or_else(|| Refusal::refused("not in format", format!("session {}: {table:?} {}", run.0, replay_data::scope::NOT_IN_SESSION)))
    }

    pub fn table_if_held(&self, run: RunId, table: TableId) -> Result<Option<(&'r RunInfo, &'r TableInfo)>, Refusal> {
        let held = self.run(run)?;
        match held.table(table) {
            None => Ok(None),
            Some(info) => match &info.refused {
                Some(refused) => Err(refused.clone().into()),
                None => Ok(Some((held, info))),
            },
        }
    }

    fn resolved(&self, line: LineId) -> Result<Arc<Resolved>, Refusal> {
        self.lines
            .iter()
            .find(|(held, _)| *held == line)
            .map(|(_, resolved)| Arc::clone(resolved))
            .ok_or_else(|| Refusal::refused("unknown line", "the line was not resolved by this reader"))
    }

    pub fn line(&self, line: &Line) -> Result<Arc<Resolved>, Refusal> {
        self.resolved(line.id)
    }

    pub fn place(&self, at: &At) -> Result<Placed, Refusal> {
        if at.revision != self.inner.revision {
            return Err(Refusal::refused("another revision", "the hour was asked of another revision of the recording"));
        }
        let line = self.resolved(at.line)?;
        match line.place(self.runs(), at.hour) {
            Place::Recorded { .. } => {
                let (index, stretch) = line.stretch_at(at.hour).ok_or_else(|| Refusal::refused("damaged", "a recorded hour holds no stretch"))?;
                Ok(Placed { line, index, stretch, hour: at.hour })
            }
            Place::Gap(gap) => Err(Refusal::Gap(gap)),
            Place::Outside { first, last } => Err(Refusal::Outside { first, last }),
            Place::Beyond { through } => Err(Refusal::Beyond { through }),
        }
    }

    pub fn page(&self, run: RunId, column: ColumnId, year: u32) -> Result<Arc<YearPage>, Refusal> {
        if let Some(page) = self.inner.cached_page(run, column, year) {
            return Ok(page);
        }
        self.admit()?;
        self.inner.page(run, column, year).map_err(|error| unreadable(&error).into())
    }

    pub fn entry(&self, run: &RunInfo, table: &TableInfo, column: ColumnId, hour: Hour) -> Result<EntryRef, Refusal> {
        let none = || Refusal::refused("damaged", format!("no epoch of {} holds hour {hour}", table.title));
        if table.years == 0 {
            return Err(none());
        }
        let mut cap = run.year_of(hour).min(table.years - 1);
        loop {
            let Some(year) = self.inner.source.latest_year_at(run.id, column, cap) else {
                return Err(none());
            };
            let page = self.page(run.id, column, year)?;
            if let Some(at) = holding(&page.epochs, hour) {
                return if page.epochs[at].last >= hour { Ok(EntryRef { page, at }) } else { Err(none()) };
            }
            if year == 0 {
                return Err(none());
            }
            cap = year - 1;
        }
    }

    pub fn epoch(&self, run: RunId, column: ColumnId, entry: &EpochEntry) -> Result<Arc<Epoch>, Refusal> {
        self.epoch_chunks(run, column, entry, Chunks::ALL)
    }

    pub fn epoch_chunks(&self, run: RunId, column: ColumnId, entry: &EpochEntry, chunks: Chunks) -> Result<Arc<Epoch>, Refusal> {
        let key = (run, column, entry.first, chunks);
        if let Some(held) = self.held().get(&key) {
            return held.clone();
        }
        let result = match self.inner.cached_epoch(run, column, entry.first, chunks) {
            Some(epoch) => Ok(epoch),
            None => self.admit().and_then(|()| self.inner.decode(run, column, entry, chunks).map_err(|error| unreadable(&error).into())),
        };
        self.held().insert(key, result.clone());
        result
    }

    fn closing_entry(&self, need: &Need, first: Hour) -> Option<EntryRef> {
        let (run, table) = self.table(need.run, need.table).ok()?;
        self.entry(run, table, need.column, first).ok().filter(|entry| entry.first < first && entry.last == first)
    }

    fn closing(&self, need: &Need, first: Hour) -> Option<Arc<Epoch>> {
        let entry = self.closing_entry(need, first)?;
        self.epoch_chunks(need.run, need.column, &entry, need.chunks).ok()
    }

    pub fn epoch_at(&self, run: &RunInfo, table: &TableInfo, column: ColumnId, hour: Hour) -> Result<(EntryRef, Arc<Epoch>), Refusal> {
        let entry = self.entry(run, table, column, hour)?;
        let epoch = self.epoch(run.id, column, &entry)?;
        Ok((entry, epoch))
    }

    fn held(&self) -> std::sync::MutexGuard<'_, HashMap<(RunId, ColumnId, Hour, Chunks), Result<Arc<Epoch>, Refusal>>> {
        self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn keys(&self, run: RunId, table: TableId) -> Result<Arc<KeyMap>, Refusal> {
        if let Some(keys) = self.inner.cached_keys(run, table) {
            return Ok(keys);
        }
        self.admit()?;
        self.inner.keys(run, table).map_err(|error| unreadable(&error).into())
    }

    fn locate_resident(&self, view: &View<'_>, need: &mut Need) {
        let (run, table) = match self.table(need.run, need.table) {
            Ok(found) => found,
            Err(refusal) => {
                need.entry = Some(Err(refusal));
                return;
            }
        };
        if let Some(Held::Keys(keys)) = view.get(&Item::Keys { run: need.run, table: need.table }) {
            need.keys = Some(keys);
        }
        need.entry = located(&*self.inner.source, view, run, table, need.column, need.hour);
        if let Some(Ok(entry)) = &need.entry
            && let Some(Held::Epoch(epoch)) = view.get(&Item::Epoch { run: need.run, column: need.column, first: entry.first, chunks: need.chunks })
        {
            need.epoch = Some(Ok(epoch));
        }
    }

    fn locate_rest(&self, needs: &mut [Need]) {
        let missing_entries: Vec<usize> = needs.iter().enumerate().filter(|(_, need)| need.entry.is_none()).map(|(at, _)| at).collect();
        if !self.inner.threads.spread(missing_entries.len(), self.inner.inline) {
            for at in missing_entries {
                let need = &mut needs[at];
                need.entry = Some(self.table(need.run, need.table).and_then(|(run, table)| self.entry(run, table, need.column, need.hour)));
            }
        } else {
            let mut unique_queries: Vec<(RunId, TableId, ColumnId, Hour)> = Vec::with_capacity(missing_entries.len());
            for &at in &missing_entries {
                let need = &needs[at];
                unique_queries.push((need.run, need.table, need.column, need.hour));
            }
            unique_queries.sort_unstable();
            unique_queries.dedup();
            let mut unique_pages: Vec<(RunId, ColumnId, u32)> = Vec::new();
            {
                let view = self.inner.cache().read();
                for &(run_id, table_id, column, hour) in &unique_queries {
                    if let Ok((run, table)) = self.table(run_id, table_id)
                        && table.years > 0
                    {
                        let cap = run.year_of(hour).min(table.years - 1);
                        if let Some(year) = self.inner.source.latest_year_at(run_id, column, cap)
                            && view.get(&Item::Page { run: run_id, column, year }).is_none()
                        {
                            unique_pages.push((run_id, column, year));
                        }
                    }
                }
            }
            if !unique_pages.is_empty() {
                unique_pages.sort_unstable();
                unique_pages.dedup();
            }
            let mut pre_missing_keys: Vec<(RunId, TableId)> = needs
                .iter()
                .filter(|need| need.keys.is_none() && self.table(need.run, need.table).is_ok())
                .map(|need| (need.run, need.table))
                .collect();
            pre_missing_keys.sort_unstable();
            pre_missing_keys.dedup();
            let do_pre_keys = !pre_missing_keys.is_empty() && self.inner.threads.spread(pre_missing_keys.len(), self.inner.inline);
            if !unique_pages.is_empty() || do_pre_keys {
                let (decoded_pages, decoded_keys): (
                    Vec<(Item, Held, u64)>,
                    Vec<((RunId, TableId), Option<Arc<KeyMap>>)>,
                ) = self.inner.threads.run(|| {
                    rayon::join(
                        || {
                            if unique_pages.is_empty() {
                                return Vec::new();
                            }
                            unique_pages
                                .par_iter()
                                .with_max_len(2)
                                .filter_map(|&(run_id, column, year)| {
                                    self.admit().ok()?;
                                    let decoded = self.inner.decode_page(run_id, column, year).ok()?;
                                    let bytes = decoded.held() as u64;
                                    Some((Item::Page { run: run_id, column, year }, Held::Page(decoded), bytes))
                                })
                                .collect()
                        },
                        || {
                            if !do_pre_keys {
                                return Vec::new();
                            }
                            pre_missing_keys
                                .par_iter()
                                .with_max_len(1)
                                .map(|&(run, table)| {
                                    let keys = self.admit().ok().and_then(|()| self.inner.decode_keys(run, table).ok());
                                    ((run, table), keys)
                                })
                                .collect()
                        },
                    )
                });
                let mut to_cache: Vec<(Item, Held, u64)> = Vec::with_capacity(decoded_pages.len() + decoded_keys.len());
                if !decoded_pages.is_empty() {
                    to_cache.extend(decoded_pages);
                }
                if !decoded_keys.is_empty() {
                    for &((run, table), ref keys) in &decoded_keys {
                        if let Some(k) = keys {
                            to_cache.push((Item::Keys { run, table }, Held::Keys(Arc::clone(k)), k.held() as u64));
                        }
                    }
                    for need in needs.iter_mut() {
                        if need.keys.is_none()
                            && let Ok(idx) = decoded_keys.binary_search_by_key(&(need.run, need.table), |&(k, _)| k)
                        {
                            need.keys = decoded_keys[idx].1.clone();
                        }
                    }
                }
                if !to_cache.is_empty() {
                    self.inner.cache().insert_many(to_cache);
                }
                if do_pre_keys {
                    engine_allocation::collect();
                }
            }
            let mut still_missing: Vec<usize> = Vec::new();
            {
                let view = self.inner.cache().read();
                for &at in &missing_entries {
                    let need = &mut needs[at];
                    if let Ok((run, table)) = self.table(need.run, need.table) {
                        need.entry = located(&*self.inner.source, &view, run, table, need.column, need.hour);
                    }
                    if need.entry.is_none() {
                        still_missing.push(at);
                    }
                }
            }
            if !still_missing.is_empty() {
                let mut fallback_queries: Vec<(RunId, TableId, ColumnId, Hour)> = still_missing
                    .iter()
                    .map(|&at| {
                        let need = &needs[at];
                        (need.run, need.table, need.column, need.hour)
                    })
                    .collect();
                fallback_queries.sort_unstable();
                fallback_queries.dedup();
                let (resolved_entries, all_new_pages): (
                    Vec<((RunId, TableId, ColumnId, Hour), Result<EntryRef, Refusal>)>,
                    Vec<(Item, Held, u64)>,
                ) = {
                    let parts: Vec<(((RunId, TableId, ColumnId, Hour), Result<EntryRef, Refusal>), Vec<(Item, Held, u64)>)> =
                        self.inner.threads.run(|| {
                            fallback_queries
                                .par_iter()
                                .with_max_len(4)
                                .map(|&(run_id, table_id, column, hour)| {
                                    let mut local_pages: Vec<(Item, Held, u64)> = Vec::new();
                                    let res = self.table(run_id, table_id).and_then(|(run, table)| {
                                        let none = || Refusal::refused("damaged", format!("no epoch of {} holds hour {hour}", table.title));
                                        if table.years == 0 {
                                            return Err(none());
                                        }
                                        let mut cap = run.year_of(hour).min(table.years - 1);
                                        loop {
                                            let Some(year) = self.inner.source.latest_year_at(run_id, column, cap) else {
                                                return Err(none());
                                            };
                                            let cached = {
                                                let view = self.inner.cache().read();
                                                match view.get(&Item::Page { run: run_id, column, year }) {
                                                    Some(Held::Page(page)) => Some(page),
                                                    _ => None,
                                                }
                                            };
                                            let page = match cached {
                                                Some(page) => page,
                                                None => {
                                                    self.admit()?;
                                                    let decoded = self.inner.decode_page(run_id, column, year).map_err(|error| Refusal::from(unreadable(&error)))?;
                                                    local_pages.push((Item::Page { run: run_id, column, year }, Held::Page(Arc::clone(&decoded)), decoded.held() as u64));
                                                    decoded
                                                }
                                            };
                                            if let Some(at) = holding(&page.epochs, hour) {
                                                return if page.epochs[at].last >= hour { Ok(EntryRef { page, at }) } else { Err(none()) };
                                            }
                                            if year == 0 {
                                                return Err(none());
                                            }
                                            cap = year - 1;
                                        }
                                    });
                                    (((run_id, table_id, column, hour), res), local_pages)
                                })
                                .collect()
                        });
                    let mut entries = Vec::with_capacity(parts.len());
                    let mut pages = Vec::new();
                    for (entry, local) in parts {
                        entries.push(entry);
                        pages.extend(local);
                    }
                    (entries, pages)
                };
                if !all_new_pages.is_empty() {
                    self.inner.cache().insert_many(all_new_pages);
                }
                for at in still_missing {
                    let need = &mut needs[at];
                    let key = (need.run, need.table, need.column, need.hour);
                    if let Ok(idx) = resolved_entries.binary_search_by_key(&key, |&(k, _)| k) {
                        need.entry = Some(resolved_entries[idx].1.clone());
                    } else {
                        need.entry = Some(self.table(need.run, need.table).and_then(|(run, table)| self.entry(run, table, need.column, need.hour)));
                    }
                }
            }
        }
        let mut missing_keys: Vec<(RunId, TableId)> = needs
            .iter()
            .filter(|need| need.keys.is_none() && matches!(need.entry, Some(Ok(_))))
            .map(|need| (need.run, need.table))
            .collect();
        if missing_keys.is_empty() {
            return;
        }
        missing_keys.sort_unstable();
        missing_keys.dedup();
        let resolved: Vec<((RunId, TableId), Option<Arc<KeyMap>>)> = if !self.inner.threads.spread(missing_keys.len(), self.inner.inline) {
            missing_keys.into_iter().map(|(run, table)| ((run, table), self.keys(run, table).ok())).collect()
        } else {
            let decoded: Vec<((RunId, TableId), Option<Arc<KeyMap>>)> = self.inner.threads.run(|| {
                missing_keys
                    .par_iter()
                    .with_max_len(1)
                    .map(|&(run, table)| {
                        let keys = self.admit().ok().and_then(|()| self.inner.decode_keys(run, table).ok());
                        engine_allocation::collect();
                        ((run, table), keys)
                    })
                    .collect()
            });
            let to_cache: Vec<(Item, Held, u64)> = decoded
                .iter()
                .filter_map(|&((run, table), ref keys)| keys.as_ref().map(|k| (Item::Keys { run, table }, Held::Keys(Arc::clone(k)), k.held() as u64)))
                .collect();
            self.inner.cache().insert_many(to_cache);
            decoded
        };
        for need in needs.iter_mut() {
            if need.keys.is_none()
                && matches!(need.entry, Some(Ok(_)))
                && let Ok(idx) = resolved.binary_search_by_key(&(need.run, need.table), |&(k, _)| k)
            {
                need.keys = resolved[idx].1.clone();
            }
        }
    }

    fn warm(&self, needs: &mut [Need], order: &mut Vec<usize>) {
        order.clear();
        if self.inner.source.cursors() {
            return;
        }
        order.extend(needs.iter().enumerate().filter(|(_, need)| need.epoch.is_none() && matches!(need.entry, Some(Ok(_)))).map(|(at, _)| at));
        if order.is_empty() {
            return;
        }
        order.sort_unstable_by_key(|&at| needs[at].entry.as_ref().and_then(|entry| entry.as_ref().ok()).map_or(0, |entry| crate::source::stored(entry)));
        let decode = |need: &Need| match &need.entry {
            Some(Ok(entry)) => self.epoch_chunks(need.run, need.column, entry, need.chunks),
            _ => Err(Refusal::Late),
        };
        if !self.inner.threads.spread(order.len(), self.inner.inline) {
            for &at in order.iter() {
                let result = decode(&needs[at]);
                needs[at].epoch = Some(result);
            }
            return;
        }
        let shared: &[Need] = needs;
        let order: &[usize] = order;
        let results: Vec<(usize, Result<Arc<Epoch>, Refusal>)> = self.inner.threads.run(|| {
            order
                .par_iter()
                .with_max_len(1)
                .map(|&at| {
                    let result = decode(&shared[at]);
                    engine_allocation::collect();
                    (at, result)
                })
                .collect()
        });
        for (at, result) in results {
            needs[at].epoch = Some(result);
        }
    }

    fn materialise(&self, s: &mut Scratch) {
        let needs = &s.needs.list;
        s.planes.clear();
        s.planes.extend(needs.iter().map(|need| match (&need.entry, &need.epoch) {
            (Some(Err(refusal)), _) | (_, Some(Err(refusal))) => Err(refusal.clone()),
            _ => Err(Refusal::Late),
        }));
        s.order.clear();
        let cursors = self.inner.source.cursors();
        s.order.extend(needs.iter().enumerate().filter(|(_, need)| matches!(need.epoch, Some(Ok(_))) || (cursors && need.epoch.is_none() && matches!(need.entry, Some(Ok(_))))).map(|(at, _)| at));
        s.order.sort_unstable_by_key(|&at| (needs[at].run, needs[at].column, needs[at].chunks, needs[at].hour));
        if s.order.is_empty() {
            let mut lanes = self.inner.lanes();
            lanes.begin();
            lanes.trim(self.inner.limits.materialised, self.decoder_room());
            return;
        }
        {
            let mut lanes = self.inner.lanes();
            lanes.begin();
            let mut start = 0;
            while start < s.order.len() {
                let first = &needs[s.order[start]];
                let key: LaneKey = (first.run, first.column, first.chunks);
                let mut end = start + 1;
                while end < s.order.len() && {
                    let next = &needs[s.order[end]];
                    (next.run, next.column, next.chunks) == key
                } {
                    end += 1;
                }
                s.lanes.push((key, lanes.take_for(key, self.follow), start..end));
                start = end;
            }
        }
        let order = &s.order;
        let built_compact_this_batch = std::sync::atomic::AtomicBool::new(false);
        let serve = |(_, lane, range): &mut (LaneKey, Lane, Range<usize>)| {
            lane.served.clear();
            for &at in &order[range.clone()] {
                let need = &needs[at];
                let Some(Ok(entry)) = &need.entry else {
                    lane.served.push(Err(Refusal::Late));
                    continue;
                };
                let epoch = match &need.epoch {
                    Some(Ok(epoch)) => Some(epoch),
                    _ => None,
                };
                let compact_val_bytes: u64 = match need.kind {
                    Kind::Bool | Kind::U8 | Kind::I8 => 1,
                    Kind::U16 | Kind::I16 => 2,
                    Kind::U32 | Kind::I32 | Kind::OptionalU32 | Kind::OptionalI32 => 4,
                    _ => 8,
                };
                let est_compact_bytes = u64::from(entry.changes)
                    .saturating_mul(2 + compact_val_bytes)
                    .saturating_add(u64::from(entry.keys).saturating_mul(compact_val_bytes + 1));
                let compact_eligible = cursors
                    && epoch.is_none()
                    && !need.events
                    && need.chunks == Chunks::ALL
                    && !entry.parts.is_empty()
                    && entry.changes >= 150_000
                    && est_compact_bytes <= (3 << 20)
                    && entry.keys <= 65_535
                    && entry.last > entry.first
                    && (entry.last - entry.first) >= 1_000
                    && (entry.last - entry.first) <= 65_535
                    && !matches!(
                        need.kind,
                        Kind::Bytes | Kind::U32List | Kind::U64List | Kind::Opaque | Kind::OptionalI64 | Kind::OptionalU64
                    );
                let compact = if cursors && epoch.is_none() && !need.events && need.chunks == Chunks::ALL && !entry.parts.is_empty() {
                    if let Some(found) = self.inner.source.compact_cached(need.run, need.column, entry, need.chunks) {
                        Some(found)
                    } else if compact_eligible
                        && self.inner.source.is_compact_hot(need.run, need.column, entry, need.chunks)
                        && !built_compact_this_batch.swap(true, std::sync::atomic::Ordering::AcqRel)
                    {
                        match self.inner.source.build_compact_epoch(need.run, need.column, entry, need.chunks) {
                            Ok(found) => found,
                            Err(error) => {
                                lane.served.push(Err(unreadable(&error).into()));
                                continue;
                            }
                        }
                    } else {
                        None
                    }
                } else {
                    None
                };
                let seek = |plane: &mut Plane| {
                    self.admit()?;
                    if compact_eligible {
                        self.inner.source.note_compact_seen(need.run, need.column, entry, need.chunks);
                    }
                    self.inner.source.seek_plane(need.run, need.column, entry, need.chunks, need.hour, plane).map_err(|error| unreadable(&error).into())
                };
                let open = |plane: &mut Plane, reuse, skip_snapshot| {
                    self.admit()?;
                    self.inner.source.cursor(need.run, need.column, entry, plane, reuse, skip_snapshot).map_err(|error| unreadable(&error).into())
                };
                let via = (epoch.is_some() && lane.crossing(entry.first, self.follow)).then(|| self.closing(need, entry.first)).flatten();
                let via_cursor = (epoch.is_none() && compact.is_none() && lane.crossing(entry.first, self.follow)).then(|| self.closing_entry(need, entry.first).map(|entry| entry.first)).flatten();
                let bundled = entry.parts.first().is_some_and(|part| part.slot.is_some());
                let plane = lane.serve(need.kind, entry.first, entry.last, entry.keys, entry.changes, bundled, epoch, compact.as_ref(), via.as_ref(), via_cursor, need.hour, need.events, self.follow, &self.inner.work, seek, open);
                lane.served.push(plane);
            }
        };
        enum LaneWork {
            Single((LaneKey, Lane, Range<usize>)),
            Bundle(RunId, Vec<(LaneKey, Lane, Range<usize>, usize)>),
        }
        let mut work_items: Vec<LaneWork> = Vec::with_capacity(s.lanes.len());
        if cursors && s.lanes.len() >= 2 {
            let mut by_extent: HashMap<(RunId, u64, u32), Vec<usize>> = HashMap::new();
            for (li, (_, lane, range)) in s.lanes.iter().enumerate() {
                if range.len() != 1 {
                    continue;
                }
                let need = &needs[order[range.start]];
                if need.epoch.is_some() || need.events || need.kind == Kind::Bytes {
                    continue;
                }
                let Some(Ok(entry)) = &need.entry else { continue };
                let Some(part0) = entry.parts.first() else { continue };
                if part0.slot.is_none() {
                    continue;
                }
                if !lane.can_bundle_seek(entry.first, entry.changes, need.hour, self.follow) {
                    continue;
                }
                if need.chunks == Chunks::ALL
                    && !entry.parts.is_empty()
                    && self.inner.source.compact_cached(need.run, need.column, entry, need.chunks).is_some()
                {
                    continue;
                }
                by_extent.entry((need.run, part0.extent.offset, part0.extent.stored)).or_default().push(li);
            }
            let mut slots: Vec<Option<(LaneKey, Lane, Range<usize>)>> = s.lanes.drain(..).map(Some).collect();
            for ((run, _, _), indices) in by_extent {
                if indices.len() < 2 {
                    continue;
                }
                let mut group = Vec::with_capacity(indices.len());
                for li in indices {
                    let (key, mut lane, range) = slots[li].take().expect("bundle lane present");
                    let need = &needs[order[range.start]];
                    let entry = need.entry.as_ref().and_then(|e| e.as_ref().ok()).expect("entry checked");
                    let buf_idx = lane.begin_bundle_seek(need.kind, entry.first, need.hour, self.follow);
                    group.push((key, lane, range, buf_idx));
                }
                work_items.push(LaneWork::Bundle(run, group));
            }
            for item in slots.into_iter().flatten() {
                work_items.push(LaneWork::Single(item));
            }
        } else {
            for item in s.lanes.drain(..) {
                work_items.push(LaneWork::Single(item));
            }
        }

        let serve_bundle = |run: RunId, group: &mut Vec<(LaneKey, Lane, Range<usize>, usize)>| {
            let admit = self.admit();
            if let Err(refusal) = admit {
                for (_, lane, _, buf_idx) in group.iter_mut() {
                    lane.fail_bundle_seek(*buf_idx, refusal.clone());
                }
                return;
            }
            let is_eligible = |range: &Range<usize>| {
                let need = &needs[order[range.start]];
                let entry = need.entry.as_ref().and_then(|e| e.as_ref().ok()).expect("entry checked");
                let val_bytes: u64 = match need.kind {
                    Kind::Bool | Kind::U8 | Kind::I8 => 1,
                    Kind::U16 | Kind::I16 => 2,
                    Kind::U32 | Kind::I32 | Kind::OptionalU32 | Kind::OptionalI32 => 4,
                    _ => 8,
                };
                let est_bytes = u64::from(entry.changes)
                    .saturating_mul(2 + val_bytes)
                    .saturating_add(u64::from(entry.keys).saturating_mul(val_bytes + 1));
                need.chunks == Chunks::ALL
                    && !entry.parts.is_empty()
                    && entry.changes >= 150_000
                    && est_bytes <= (3 << 20)
                    && entry.keys <= 65_535
                    && entry.last > entry.first
                    && (entry.last - entry.first) >= 1_000
                    && (entry.last - entry.first) <= 65_535
                    && !matches!(
                        need.kind,
                        Kind::Bytes | Kind::U32List | Kind::U64List | Kind::Opaque | Kind::OptionalI64 | Kind::OptionalU64
                    )
            };
            let eligible_indices: Vec<usize> = group
                .iter()
                .enumerate()
                .filter_map(|(idx, (_, _, range, _))| is_eligible(range).then_some(idx))
                .collect();
            let bundle_worth_compact = !eligible_indices.is_empty();
            let bundle_hot = eligible_indices.len() >= 2
                && bundle_worth_compact
                && eligible_indices.iter().any(|&idx| {
                    let need = &needs[order[group[idx].2.start]];
                    let entry = need.entry.as_ref().and_then(|e| e.as_ref().ok()).expect("entry checked");
                    self.inner.source.is_compact_hot(run, need.column, entry, need.chunks)
                })
                && !built_compact_this_batch.swap(true, std::sync::atomic::Ordering::AcqRel);
            if bundle_hot {
                let compact_reqs: Vec<(ColumnId, &EpochEntry, Chunks)> = eligible_indices
                    .iter()
                    .map(|&idx| {
                        let need = &needs[order[group[idx].2.start]];
                        let entry = need.entry.as_ref().and_then(|e| e.as_ref().ok()).expect("entry checked");
                        (need.column, &**entry, need.chunks)
                    })
                    .collect();
                match self.inner.source.build_bundle_compact_epochs(run, &compact_reqs) {
                    Ok(Some(built)) => {
                        let mut done = vec![false; group.len()];
                        for (&idx, ce_opt) in eligible_indices.iter().zip(built) {
                            if let Some(ce) = ce_opt {
                                let (_, lane, range, buf_idx) = &mut group[idx];
                                let need = &needs[order[range.start]];
                                let entry = need.entry.as_ref().and_then(|e| e.as_ref().ok()).expect("entry checked");
                                lane.finish_bundle_compact(*buf_idx, ce, entry.first, entry.last, need.hour, &self.inner.work);
                                done[idx] = true;
                            }
                        }
                        let remaining: Vec<usize> = (0..group.len()).filter(|&idx| !done[idx]).collect();
                        if remaining.is_empty() {
                            return;
                        }
                        if remaining.len() >= 2 {
                            let reqs: Vec<(ColumnId, &EpochEntry, Chunks, Hour)> = remaining
                                .iter()
                                .map(|&idx| {
                                    let need = &needs[order[group[idx].2.start]];
                                    let entry = need.entry.as_ref().and_then(|e| e.as_ref().ok()).expect("entry checked");
                                    (need.column, &**entry, need.chunks, need.hour)
                                })
                                .collect();
                            let res = {
                                let mut planes: Vec<&mut Plane> = Vec::with_capacity(remaining.len());
                                for (idx, (_, lane, _, buf_idx)) in group.iter_mut().enumerate() {
                                    if !done[idx] {
                                        planes.push(lane.bundle_plane_mut(*buf_idx));
                                    }
                                }
                                self.inner.source.seek_bundle_planes(run, &reqs, &mut planes)
                            };
                            match res {
                                Ok(true) => {
                                    for &idx in &remaining {
                                        let (_, lane, range, buf_idx) = &mut group[idx];
                                        let need = &needs[order[range.start]];
                                        let entry = need.entry.as_ref().and_then(|e| e.as_ref().ok()).expect("entry checked");
                                        lane.finish_bundle_seek(*buf_idx, entry.first, entry.last, entry.changes, need.hour, &self.inner.work);
                                    }
                                    return;
                                }
                                Ok(false) => {}
                                Err(error) => {
                                    let refusal: Refusal = unreadable(&error).into();
                                    for &idx in &remaining {
                                        let (_, lane, _, buf_idx) = &mut group[idx];
                                        lane.fail_bundle_seek(*buf_idx, refusal.clone());
                                    }
                                    return;
                                }
                            }
                        }
                        for &idx in &remaining {
                            let (key, lane, range, buf_idx) = &mut group[idx];
                            lane.cancel_bundle_seek(*buf_idx);
                            let mut tmp = (*key, std::mem::take(lane), range.clone());
                            serve(&mut tmp);
                            *lane = tmp.1;
                        }
                        return;
                    }
                    Ok(None) => {}
                    Err(error) => {
                        let refusal: Refusal = unreadable(&error).into();
                        for (_, lane, _, buf_idx) in group.iter_mut() {
                            lane.fail_bundle_seek(*buf_idx, refusal.clone());
                        }
                        return;
                    }
                }
            }
            let reqs: Vec<(ColumnId, &EpochEntry, Chunks, Hour)> = group
                .iter()
                .map(|(_, _, range, _)| {
                    let need = &needs[order[range.start]];
                    let entry = need.entry.as_ref().and_then(|e| e.as_ref().ok()).expect("entry checked");
                    (need.column, &**entry, need.chunks, need.hour)
                })
                .collect();
            let res = {
                let mut planes: Vec<&mut Plane> = group.iter_mut().map(|(_, lane, _, buf_idx)| lane.bundle_plane_mut(*buf_idx)).collect();
                self.inner.source.seek_bundle_planes(run, &reqs, &mut planes)
            };
            match res {
                Ok(true) => {
                    for (_, lane, range, buf_idx) in group.iter_mut() {
                        let need = &needs[order[range.start]];
                        let entry = need.entry.as_ref().and_then(|e| e.as_ref().ok()).expect("entry checked");
                        if bundle_worth_compact && is_eligible(range) {
                            self.inner.source.note_compact_seen(run, need.column, entry, need.chunks);
                        }
                        lane.finish_bundle_seek(*buf_idx, entry.first, entry.last, entry.changes, need.hour, &self.inner.work);
                    }
                }
                Ok(false) => {
                    for (key, lane, range, buf_idx) in group.iter_mut() {
                        lane.cancel_bundle_seek(*buf_idx);
                        let mut tmp = (*key, std::mem::take(lane), range.clone());
                        serve(&mut tmp);
                        *lane = tmp.1;
                    }
                }
                Err(error) => {
                    let refusal: Refusal = unreadable(&error).into();
                    for (_, lane, _, buf_idx) in group.iter_mut() {
                        lane.fail_bundle_seek(*buf_idx, refusal.clone());
                    }
                }
            }
        };

        let total_lanes: usize = work_items
            .iter()
            .map(|item| match item {
                LaneWork::Single(_) => 1,
                LaneWork::Bundle(_, group) => group.len(),
            })
            .sum();
        let has_bundle = work_items.iter().any(|item| matches!(item, LaneWork::Bundle(..)));
        let inline_cap = if (has_bundle && total_lanes >= 4) || total_lanes > self.inner.inline { 1 } else { self.inner.inline };
        if !self.inner.threads.spread(work_items.len(), inline_cap) {
            for item in &mut work_items {
                match item {
                    LaneWork::Single(lane) => serve(lane),
                    LaneWork::Bundle(run, group) => serve_bundle(*run, group),
                }
            }
        } else {
            let est_range = |range: &Range<usize>| -> u64 {
                order[range.clone()]
                    .iter()
                    .map(|&at| match &needs[at].entry {
                        Some(Ok(e)) => u64::from(e.keys).saturating_add(u64::from(e.changes)),
                        _ => 0,
                    })
                    .sum()
            };
            work_items.sort_unstable_by(|a, b| {
                let est = |item: &LaneWork| -> u64 {
                    match item {
                        LaneWork::Single((_, _, range)) => est_range(range),
                        LaneWork::Bundle(_, group) => group.iter().map(|(_, _, range, _)| est_range(range)).sum(),
                    }
                };
                est(b).cmp(&est(a))
            });
            struct CollectOnDrop;
            impl Drop for CollectOnDrop {
                fn drop(&mut self) {
                    engine_allocation::collect();
                }
            }
            self.inner.threads.run(|| {
                work_items.par_iter_mut().with_max_len(1).for_each_init(
                    || CollectOnDrop,
                    |_, item| match item {
                        LaneWork::Single(lane) => serve(lane),
                        LaneWork::Bundle(run, group) => serve_bundle(*run, group),
                    },
                );
            });
        }
        for item in work_items {
            match item {
                LaneWork::Single(lane) => s.lanes.push(lane),
                LaneWork::Bundle(_, group) => {
                    for (key, lane, range, _) in group {
                        s.lanes.push((key, lane, range));
                    }
                }
            }
        }
        for (_, lane, range) in &mut s.lanes {
            for (&at, plane) in order[range.clone()].iter().zip(lane.served.drain(..)) {
                s.planes[at] = plane;
            }
            if self.deadline.is_some() {
                let need = &needs[order[range.start]];
                if let Some(Ok(entry)) = &need.entry {
                    s.moved.push(Moved { run: need.run, table: need.table, column: need.column, chunks: need.chunks, entry: entry.clone(), direction: lane.direction });
                }
            }
        }
        let mut lanes = self.inner.lanes();
        for (key, lane, _) in s.lanes.drain(..) {
            lanes.put_back(key, lane);
        }
        lanes.trim(self.inner.limits.materialised, self.decoder_room());
    }

    fn decoder_room(&self) -> u64 {
        self.inner.limits.epoch_cache.saturating_sub(self.inner.cache.held())
    }

    fn prefetch(&self, moved: &[Moved]) {
        if self.inner.source.cursors() || self.deadline.is_none() || moved.is_empty() {
            return;
        }
        let mut next: Vec<(RunId, ColumnId, Chunks, EntryRef)> = Vec::new();
        for item in moved {
            if self.admit().is_err() {
                return;
            }
            let Ok((run, table)) = self.table(item.run, item.table) else { continue };
            let hour = if item.direction < 0 { item.entry.first - 1 } else { item.entry.last + 1 };
            if hour < run.first || hour > run.last {
                continue;
            }
            if let Ok(entry) = self.entry(run, table, item.column, hour)
                && !self.inner.has_epoch(item.run, item.column, entry.first, item.chunks)
            {
                next.push((item.run, item.column, item.chunks, entry));
            }
        }
        next.sort_unstable_by_key(|(.., entry)| crate::source::stored(entry));
        next.dedup_by_key(|(run, column, chunks, entry)| (*run, *column, *chunks, entry.first));
        for (run, column, chunks, entry) in next {
            if self.admit().is_err() {
                return;
            }
            match self.inner.decode_if_room(run, column, &entry, chunks) {
                Ok(true) => {}
                Ok(false) | Err(_) => return,
            }
        }
    }
}
pub(crate) enum Planned {
    Column { placed: Placed, standing: Standing, value: Option<usize>, read: Option<usize>, owner: Option<usize> },
    Alive { placed: Placed, standing: Standing, alive: Option<usize>, owner: Option<usize> },
    Rows { placed: Placed, tables: Vec<crate::rows::Planned> },
    Spans { placed: Placed, standing: Standing, alive: Option<usize>, from: Option<usize>, began: Option<usize>, values: Vec<usize>, owner: Option<usize> },
    Next { placed: Placed, alive: Option<usize>, owner: Option<usize> },
    Carried(crate::carry::Plan),
    Sampled(Option<usize>),
    Later,
}

fn owner_need(needs: &mut Needs, run: RunId, table: &TableInfo, scope: &Scope, hour: Hour) -> Result<Option<usize>, Refusal> {
    match scope {
        Scope::Owned(_) => {
            let column = table.owner.ok_or_else(|| Refusal::refused("no owner", format!("{} has no owning country to choose rows by", table.title)))?;
            needs.need(run, table, Field::Value(column), hour).map(Some)
        }
        Scope::All | Scope::Chunks(_) | Scope::Listed(_) => Ok(None),
    }
}

fn plan(ctx: &Ctx<'_>, needs: &mut Needs, ask: &Ask) -> Result<Planned, Refusal> {
    match ask {
        Ask::Column { at, column, scope, events } => {
            let placed = ctx.place(at)?;
            let run = placed.stretch.run;
            let (_, table) = ctx.table(run, column.table)?;
            let standing = table.standing_at(at.hour);
            if !has_values(&standing) {
                return Ok(Planned::Column { placed, standing, value: None, read: None, owner: None });
            }
            let chunks = match scope {
                Scope::Chunks(range) => Chunks::of(range),
                Scope::All | Scope::Owned(_) | Scope::Listed(_) => Chunks::ALL,
            };
            let value = Some(needs.need_events(run, table, column.field, at.hour, chunks, *events)?);
            let read = match standing {
                Standing::Truncated { .. } if table.truncatable && column.field != Field::Read => Some(needs.need_chunks(run, table, Field::Read, at.hour, chunks)?),
                _ => None,
            };
            let owner = owner_need(needs, run, table, scope, at.hour)?;
            Ok(Planned::Column { placed, standing, value, read, owner })
        }
        Ask::Alive { at, table, scope, events } => {
            let placed = ctx.place(at)?;
            let run = placed.stretch.run;
            let (_, info) = ctx.table(run, *table)?;
            let standing = info.standing_at(at.hour);
            if !has_values(&standing) {
                return Ok(Planned::Alive { placed, standing, alive: None, owner: None });
            }
            let alive = Some(needs.need_events(run, info, Field::Alive, at.hour, Chunks::ALL, *events)?);
            let owner = owner_need(needs, run, info, scope, at.hour)?;
            Ok(Planned::Alive { placed, standing, alive, owner })
        }
        Ask::Rows { at, tables, .. } => {
            let placed = ctx.place(at)?;
            let planned = crate::rows::plan(ctx, needs, &placed, tables)?;
            Ok(Planned::Rows { placed, tables: planned })
        }
        Ask::Spans { at, form, scope } => {
            let placed = ctx.place(at)?;
            let run = placed.stretch.run;
            let (_, table) = ctx.table(run, TableId::Form(*form))?;
            let standing = table.standing_at(at.hour);
            if !has_values(&standing) {
                return Ok(Planned::Spans { placed, standing, alive: None, from: None, began: None, values: Vec::new(), owner: None });
            }
            let alive = Some(needs.need(run, table, Field::Alive, at.hour)?);
            let from = Some(needs.need(run, table, Field::Value(SPAN_FROM), at.hour)?);
            let began = Some(needs.need(run, table, Field::Value(SPAN_BEGAN), at.hour)?);
            let values = (SPAN_VALUES..table.kinds.len() as u16).map(|column| needs.need(run, table, Field::Value(column), at.hour)).collect::<Result<Vec<_>, _>>()?;
            let owner = owner_need(needs, run, table, scope, at.hour)?;
            Ok(Planned::Spans { placed, standing, alive, from, began, values, owner })
        }
        Ask::Next { at, columns, scope } => {
            let placed = ctx.place(at)?;
            let run = placed.stretch.run;
            let first = columns.first().ok_or_else(|| Refusal::refused("no columns", "a next change was asked of no column"))?;
            if columns.iter().any(|column| column.table != first.table) {
                return Err(Refusal::refused("columns of several tables", "a next change is asked of one table's columns"));
            }
            let (_, table) = ctx.table(run, first.table)?;
            let standing = table.standing_at(at.hour);
            if !has_values(&standing) {
                return Ok(Planned::Next { placed, alive: None, owner: None });
            }
            let alive = Some(needs.need(run, table, Field::Alive, at.hour)?);
            let owner = owner_need(needs, run, table, scope, at.hour)?;
            Ok(Planned::Next { placed, alive, owner })
        }
        Ask::Carried { at, form } | Ask::CarriedView { at, form } => {
            let placed = ctx.place(at)?;
            crate::carry::plan(ctx, needs, placed, *form).map(Planned::Carried)
        }
        Ask::Changed { .. } | Ask::TableChanges { .. } | Ask::Moves { .. } | Ask::History { .. } | Ask::Born { .. } | Ask::Lifetimes { .. } | Ask::Log { .. } | Ask::LineLog { .. } | Ask::LineLogRows { .. } | Ask::Appended { .. } | Ask::Standings { .. } | Ask::Cells { .. } => Ok(Planned::Later),
        Ask::Sampled { at, table } => crate::reads::plan(ctx, needs, at, *table).map(Planned::Sampled),
    }
}

pub(crate) fn plane(planes: &[Result<Arc<Plane>, Refusal>], at: Option<usize>) -> Result<Option<Arc<Plane>>, Refusal> {
    match at {
        None => Ok(None),
        Some(at) => planes.get(at).cloned().unwrap_or(Err(Refusal::Late)).map(Some),
    }
}

pub(crate) fn filter(scope: &Scope, keys: &KeyMap, owner: Option<Arc<Plane>>) -> Filter {
    match scope {
        Scope::All => Filter::All,
        Scope::Chunks(chunks) => Filter::Chunks(chunks.clone()),
        Scope::Owned(country) => match owner {
            Some(plane) => Filter::Owned { plane, country: u64::from(country.0) },
            None => Filter::Listed(Arc::from(Vec::new())),
        },
        Scope::Listed(listed) => {
            let mut ordinals: Vec<u32> = listed.iter().filter_map(|&key| keys.ordinal(key)).collect();
            ordinals.sort_unstable();
            ordinals.dedup();
            Filter::Listed(ordinals.into())
        }
    }
}

fn keys_of(ctx: &Ctx<'_>, needs: &[Need], at: Option<usize>, run: RunId, table: TableId) -> Result<Arc<KeyMap>, Refusal> {
    match at.and_then(|at| needs.get(at)).and_then(|need| need.keys.clone()) {
        Some(keys) => Ok(keys),
        None if at.is_none() => Ok(Arc::clone(&ctx.inner.empty_keys)),
        None => ctx.keys(run, table),
    }
}

fn answer(ctx: &Ctx<'_>, ask: &Ask, planned: Planned, planes: &[Result<Arc<Plane>, Refusal>], needs: &[Need]) -> Result<Answer, Refusal> {
    match (ask, planned) {
        (Ask::Column { at, column, scope, .. }, Planned::Column { placed, standing, value, read, owner }) => {
            let run = placed.stretch.run;
            let (_, table) = ctx.table(run, column.table)?;
            let keys = keys_of(ctx, needs, value, run, column.table)?;
            let value = plane(planes, value)?;
            let read = plane(planes, read)?;
            let owner = plane(planes, owner)?;
            let values = match value {
                None => ColumnRef::unrecorded(keys, run),
                Some(value) => {
                    let filter = filter(scope, &keys, owner);
                    ColumnRef::new(value, keys, run, filter, read)
                }
            };
            let sampled = crate::reads::column_sampled(ctx, run, table, at.hour, placed.readings_from());
            Ok(Answer::Column(ColumnAt { at: *at, standing, sampled, frontier: placed.frontier(), values }))
        }
        (Ask::Alive { at, table, scope, .. }, Planned::Alive { placed, standing, alive, owner }) => {
            let run = placed.stretch.run;
            let opened = ctx.run(run)?.first;
            let keys = keys_of(ctx, needs, alive, run, *table)?;
            let alive = plane(planes, alive)?;
            let owner = plane(planes, owner)?;
            let filter = filter(scope, &keys, owner);
            Ok(Answer::Alive(AliveAt { at: *at, standing, frontier: placed.frontier(), keys: AliveRef::new(alive, keys, opened, filter) }))
        }
        (Ask::Rows { at, since, .. }, Planned::Rows { placed, tables }) => crate::rows::answer(ctx, at, &placed, tables, planes, *since).map(|rows| Answer::Rows(Box::new(rows))),
        (Ask::Spans { at, form, scope }, Planned::Spans { placed, standing, alive, from, began, values, owner }) => {
            let run = placed.stretch.run;
            let keys = keys_of(ctx, needs, alive, run, TableId::Form(*form))?;
            let mut spans = Vec::new();
            if let (Some(alive), Some(from), Some(began)) = (plane(planes, alive)?, plane(planes, from)?, plane(planes, began)?) {
                let values = values.iter().map(|&at| plane(planes, Some(at)).map(|held| held.expect("a planned value column"))).collect::<Result<Vec<_>, _>>()?;
                let owner = plane(planes, owner)?;
                let filter = filter(scope, &keys, owner);
                for ordinal in filter.ordinals(alive.len() as u32) {
                    let at_ordinal = ordinal as usize;
                    if alive.state(at_ordinal) != VALUE || from.state(at_ordinal) != VALUE {
                        continue;
                    }
                    let Some(key) = keys.key(at_ordinal) else { continue };
                    let opened = from.word(at_ordinal) as u32 as i32;
                    let begun = began.state(at_ordinal) == VALUE && began.word(at_ordinal) != 0 && opened == at.hour;
                    spans.push(OpenSpan { key, from: opened, began: begun, values: values.iter().map(|plane| plane.cell(at_ordinal).into_owned()).collect() });
                }
            }
            Ok(Answer::Spans(SpansAt { at: *at, standing, spans }))
        }
        (Ask::Next { at, columns, scope }, Planned::Next { placed, alive, owner }) => {
            let alive = plane(planes, alive)?;
            let owner = plane(planes, owner)?;
            crate::scan::next(ctx, at, &placed, columns, scope, alive, owner).map(Answer::Next)
        }
        (Ask::Carried { at, .. }, Planned::Carried(plan)) => crate::carry::answer(ctx, at, plan, planes).map(Answer::Carried),
        (Ask::CarriedView { at, .. }, Planned::Carried(plan)) => crate::carry::answer_view(ctx, at, plan, planes).map(Answer::CarriedView),
        (Ask::Changed { from, to, columns }, Planned::Later) => crate::scan::changed(ctx, from, to, columns).map(Answer::Changed),
        (Ask::TableChanges { from, to, watched }, Planned::Later) => crate::scan::table_changes(ctx, from, to, watched).map(|c| Answer::TableChanges(Box::new(c))),
        (Ask::Moves { from, to, column }, Planned::Later) => crate::scan::moves(ctx, from, to, *column).map(Answer::Moves),
        (Ask::History { line, column, key, hours }, Planned::Later) => crate::scan::history(ctx, line, *column, *key, hours.clone()).map(Answer::History),
        (Ask::Born { line, table, hours, optional }, Planned::Later) => born(ctx, line, *table, hours.clone(), *optional).map(Answer::Born),
        (Ask::Lifetimes { line, table, hours }, Planned::Later) => crate::lives::lifetimes(ctx, line, *table, hours.clone()).map(Answer::Lifetimes),
        (Ask::Log { at, table, rows }, Planned::Later) => log(ctx, at, *table, rows.clone()).map(Answer::Log),
        (Ask::LineLog { at, table, stretch, rows, fields }, Planned::Later) => crate::carry::line_log(ctx, at, *table, *stretch, rows.clone(), fields.as_deref()).map(Answer::Log),
        (Ask::LineLogRows { at, table, stretch, rows }, Planned::Later) => crate::carry::line_log_rows(ctx, at, *table, *stretch, rows).map(Answer::Log),
        (Ask::Appended { at, table }, Planned::Later) => crate::logs::appended(ctx, at, *table).map(Answer::Log),
        (Ask::Standings { line, table, hours }, Planned::Later) => crate::scan::standings(ctx, line, *table, hours.clone()).map(Answer::Standings),
        (Ask::Cells { at, column, ordinals }, Planned::Later) => crate::scan::cells(ctx, at, *column, ordinals).map(Answer::Cells),
        (Ask::Sampled { at, table }, Planned::Sampled(reads)) => {
            let slices = match reads.and_then(|index| needs.get(index)) {
                None => None,
                Some(need) => {
                    let keys = keys_of(ctx, needs, reads, need.run, need.table)?;
                    plane(planes, reads)?.map(|plane| (plane, keys))
                }
            };
            crate::reads::answer(ctx, at, *table, slices).map(Answer::Sampled)
        }
        _ => Err(Refusal::refused("damaged", "an ask was planned as another")),
    }
}

fn born(ctx: &Ctx<'_>, line: &Line, table: TableId, hours: RangeInclusive<Hour>, optional: bool) -> Result<Births, Refusal> {
    let resolved = ctx.line(line)?;
    let mut stretches = Vec::new();
    for (index, stretch) in resolved.line.stretches.iter().enumerate() {
        let Some((first, last)) = resolved.line.read_within(index, *hours.start(), *hours.end()) else { continue };
        let info = if optional {
            let Some((_, info)) = ctx.table_if_held(stretch.run, table)? else { continue };
            info
        } else {
            ctx.table(stretch.run, table)?.1
        };
        if !info.log {
            return Err(Refusal::refused("not a log", format!("{} is not a log table", info.title)));
        }
        ctx.admit()?;
        let rows = ctx.inner.source.births(stretch.run, table, first..=last).map_err(|error| Refusal::from(unreadable(&error)))?;
        stretches.push((*stretch, rows));
    }
    Ok(Births { table, stretches })
}

fn log(ctx: &Ctx<'_>, at: &At, table: TableId, rows: Range<u64>) -> Result<LogAt, Refusal> {
    let placed = ctx.place(at)?;
    let run = placed.stretch.run;
    let (_, info) = ctx.table(run, table)?;
    if !info.log {
        return Err(Refusal::refused("not a log", format!("{} is not a log table", info.title)));
    }
    ctx.admit()?;
    let standing = info.standing_at(at.hour);
    let (kept_rows, kept_cells, columns) = ctx.inner.source.log_through(run, table, rows, at.hour).map_err(|error| Refusal::from(unreadable(&error)))?;
    Ok(LogAt { at: *at, run, standing, columns, rows: kept_rows, cells: kept_cells })
}
