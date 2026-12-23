use std::cell::RefCell;
use std::collections::HashMap;
use std::marker::PhantomData;
use std::ops::{Deref, Range, RangeInclusive};
use std::sync::Arc;
use std::time::Instant;

use crate::answers::Answer;
use crate::cache::{Held, Item, KeyMap, View};
use crate::cells::{AliveRef, ColumnRef, Filter};
use crate::lanes::{Follow, Lane, LaneKey, Stay, Want};
use crate::line::Resolved;
use crate::plane::{Plane, VALUE};
use crate::reader::{Inner, unreadable};
use crate::source::{Chunks, Epoch, EpochEntry, RowSet, RunInfo, Start, TableInfo, Window, YearPage};
use crate::{
    AliveAt, At, Births, CarriedAt, CarriedView, CellsAt, Changed, ColumnAt, ColumnId, CountryId, Field, FormId, Generation, History, Hour, HourRows, Key, Keys, Kind, Lifetimes, Line, LineId, LogAt,
    Moves, OpenSpan, Place, Reader, Refusal, RunId, SPAN_BEGAN, SPAN_FROM, SPAN_VALUES, SampledAt, SpansAt, Standing, Standings, Stretch, TableId, TableMaskChanges, Upcoming,
};

pub(crate) const INLINE_LANES: usize = 16;
pub(crate) const WORTH_SPREADING: u64 = 1 << 17;

fn looks(entry: &EpochEntry) -> u64 {
    u64::from(entry.changes) + u64::from(entry.keys)
}

pub(crate) fn share(entry: &EpochEntry, low: Hour, high: Hour) -> u64 {
    let hours = u64::from(high.min(entry.last).abs_diff(low.max(entry.first)));
    u64::from(entry.keys) + u64::from(entry.changes) * hours / u64::from(entry.last.abs_diff(entry.first)).max(1)
}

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
pub enum Scope {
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
    Cells { at: At, column: ColumnId, rows: Vec<u32> },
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
pub struct EntryRef {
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

    pub(crate) fn need_chunks(&mut self, run: RunId, table: &TableInfo, field: Field, hour: Hour, chunks: Chunks) -> Result<usize, Refusal> {
        self.need_events(run, table, field, hour, chunks, false)
    }

    pub(crate) fn need_events(&mut self, run: RunId, table: &TableInfo, field: Field, hour: Hour, chunks: Chunks, events: bool) -> Result<usize, Refusal> {
        let column = ColumnId { table: table.table, field };
        let kind = table.kind(field).ok_or_else(|| Refusal::refused(crate::NO_SUCH_COLUMN, format!("{} has no column {field:?}", table.title)))?;
        if let Some(&at) = self.index.get(&(run, column, hour, chunks)) {
            self.list[at].events |= events;
            return Ok(at);
        }
        self.list.push(Need { run, table: table.table, column, kind, hour, chunks, events, entry: None, keys: None });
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
    }
}

pub type Stored = Vec<Option<Result<Answer, Refusal>>>;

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

pub fn release_scratch() {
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
        self.ask(Ask::Cells { at: *at, column, rows: ordinals.to_vec() })
    }

    pub fn standings(&mut self, line: &Line, table: TableId, hours: RangeInclusive<Hour>) -> Slot<Standings> {
        self.ask(Ask::Standings { line: line.clone(), table, hours })
    }

    pub fn run(mut self, deadline: Option<Instant>) -> crate::Answers<'r> {
        let reader: &'r Reader = self.reader;
        let inner: &'r Inner = &reader.inner;
        let mut s = std::mem::take(&mut self.scratch);
        let mut answers = stored();
        let mut ctx = Ctx { inner, generation: self.generation.clone(), expected: self.expected, deadline, follow: self.follow, ahead: HashMap::new(), lines: std::mem::take(&mut s.lines) };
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
        ctx.materialise(&mut s);
        ctx.read_ahead(&s.asks);
        for (ask, answer) in crate::moves::moves(&ctx, &s.asks).into_iter().chain(crate::scan::named(&ctx, &s.asks)) {
            s.planned[ask] = answer.map(|answer| Planned::Answered(Box::new(answer)));
        }
        let later_count = s.planned.iter().filter(|p| matches!(p, Ok(Planned::Later))).count();
        if ctx.inner.threads.spread(later_count, 1) {
            let planned: Vec<(&Ask, Result<Planned, Refusal>)> = s.asks.iter().zip(s.planned.drain(..)).collect();
            answers.extend(ctx.inner.threads.map(planned, 1, |(ask, planned)| {
                let out = planned.and_then(|planned| answer(&ctx, ask, planned, &s.planes, &s.needs.list));
                let out = match out {
                    Ok(_) if ctx.admit_generation().is_err() => Err(Refusal::Cancelled),
                    other => other,
                };
                engine_allocation::collect();
                Some(out)
            }));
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
        s.lines = std::mem::take(&mut ctx.lines);
        keep(s);
        crate::Answers::new(answers)
    }
}

#[derive(Clone)]
pub struct Placed {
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

pub struct Ctx<'r> {
    pub inner: &'r Inner,
    generation: Generation,
    expected: u64,
    deadline: Option<Instant>,
    follow: Option<Follow>,
    ahead: HashMap<(RunId, ColumnId, Hour), Vec<Arc<Epoch>>>,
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

fn located(inner: &Inner, view: &View<'_>, run: &RunInfo, table: &TableInfo, column: ColumnId, hour: Hour) -> Option<Result<EntryRef, Refusal>> {
    let none = || Refusal::refused("damaged", format!("no epoch of {} holds hour {hour}", table.title));
    if table.years == 0 {
        return Some(Err(none()));
    }
    let mut cap = run.year_of(hour).min(table.years - 1);
    loop {
        let Some(year) = inner.source.with(|source| source.latest_year_at(run.id, column, cap)) else {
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
        self.inner.source.with(|source| source.runs())
    }

    pub fn run(&self, run: RunId) -> Result<&'r RunInfo, Refusal> {
        self.inner.run(run).ok_or_else(|| Refusal::refused("no such session", format!("session {} is not in this recording", run.0)))
    }

    pub fn table(&self, run: RunId, table: TableId) -> Result<(&'r RunInfo, &'r TableInfo), Refusal> {
        self.table_if_held(run, table)?.ok_or_else(|| Refusal::refused("not in format", format!("session {}: {table:?} {}", run.0, replay_data::scope::NOT_IN_SESSION)))
    }

    pub(crate) fn table_if_held(&self, run: RunId, table: TableId) -> Result<Option<(&'r RunInfo, &'r TableInfo)>, Refusal> {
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
            let Some(year) = self.inner.source.with(|source| source.latest_year_at(run.id, column, cap)) else {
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

    pub(crate) fn window(&self, run: RunId, column: ColumnId, kind: Kind, entry: &EpochEntry, window: &Window<'_>) -> Result<Arc<Epoch>, Refusal> {
        let read = |window: &Window<'_>| {
            self.admit()?;
            self.inner.source.with(|source| source.window(run, column, entry, window, Start::Fresh)).map(Arc::new).map_err(|error| Refusal::from(unreadable(&error)))
        };
        if window.only.is_some() {
            return read(window);
        }
        let covers = |epoch: &&Arc<Epoch>| epoch.first <= window.after && window.through <= epoch.last;
        if window.chunks == Chunks::ALL
            && let Some(epoch) = self.ahead.get(&(run, column, entry.first)).and_then(|ahead| ahead.iter().find(covers))
        {
            return Ok(Arc::clone(epoch));
        }
        let kept = self.inner.cached_epoch(run, column, entry.first, window.chunks);
        if let Some(epoch) = kept.as_ref().filter(covers) {
            return Ok(Arc::clone(epoch));
        }
        let stay = Stay::of(entry, kind);
        if !stay.is_glimpse(window.after, window.through) {
            return read(window);
        }
        let (after, through) = stay.around(window.after, window.through, kept.as_deref());
        let epoch = read(&Window { after, through, ..*window })?;
        self.inner.keep_epoch(run, column, entry.first, window.chunks, &epoch);
        Ok(epoch)
    }

    fn closing_entry(&self, need: &Need, first: Hour) -> Option<EntryRef> {
        let (run, table) = self.table(need.run, need.table).ok()?;
        self.entry(run, table, need.column, first).ok().filter(|entry| entry.first < first && entry.last == first)
    }

    pub fn entries(&self, run: &RunInfo, table: &TableInfo, column: ColumnId, first: Hour, last: Hour) -> Result<Vec<EntryRef>, Refusal> {
        let mut entries = vec![self.entry(run, table, column, first)?];
        while let Some(end) = entries.last().map(|entry| entry.last).filter(|&end| end < last && end < run.last) {
            let next = self.entry(run, table, column, end + 1)?;
            if next.first > last {
                break;
            }
            entries.push(next);
        }
        Ok(entries)
    }

    pub(crate) fn windows(&self, run: RunId, column: ColumnId, kind: Kind, entries: &[EntryRef], span: &Window<'_>, mut take: impl FnMut(&Arc<Epoch>)) -> Result<(), Refusal> {
        let read = |entry: &EntryRef| {
            let window = Window { after: span.after.max(entry.first), through: span.through.min(entry.last), ..*span };
            self.window(run, column, kind, entry, &window)
        };
        let threads = self.inner.threads;
        for wave in entries.chunks(threads.width()) {
            if wave.iter().map(|entry| looks(entry)).sum::<u64>() >= WORTH_SPREADING && threads.spread(wave.len(), 1) {
                for epoch in threads.map(wave, 1, read) {
                    take(&epoch?);
                }
            } else {
                for entry in wave {
                    take(&read(entry)?);
                }
            }
        }
        Ok(())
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
        need.entry = located(self.inner, view, run, table, need.column, need.hour);
    }

    fn locate_rest(&self, needs: &mut [Need]) {
        let threads = self.inner.threads;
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
                        if let Some(year) = self.inner.source.with(|source| source.latest_year_at(run_id, column, cap))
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
                ) = threads.join(
                    || {
                        let read = |&(run_id, column, year): &(RunId, ColumnId, u32)| {
                            self.admit().ok()?;
                            let decoded = self.inner.decode_page(run_id, column, year).ok()?;
                            let bytes = decoded.held() as u64;
                            Some((Item::Page { run: run_id, column, year }, Held::Page(decoded), bytes))
                        };
                        threads.map(&unique_pages, 2, read).into_iter().flatten().collect()
                    },
                    || {
                        let read = |&(run, table): &(RunId, TableId)| {
                            let keys = self.admit().ok().and_then(|()| self.inner.decode_keys(run, table).ok());
                            ((run, table), keys)
                        };
                        if do_pre_keys { threads.map(&pre_missing_keys, 1, read) } else { Vec::new() }
                    },
                );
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
                        need.entry = located(self.inner, &view, run, table, need.column, need.hour);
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
                        threads.map(&fallback_queries, 4, |&(run_id, table_id, column, hour)| {
                            let mut local_pages: Vec<(Item, Held, u64)> = Vec::new();
                            let res = self.table(run_id, table_id).and_then(|(run, table)| {
                                let none = || Refusal::refused("damaged", format!("no epoch of {} holds hour {hour}", table.title));
                                if table.years == 0 {
                                    return Err(none());
                                }
                                let mut cap = run.year_of(hour).min(table.years - 1);
                                loop {
                                    let Some(year) = self.inner.source.with(|source| source.latest_year_at(run_id, column, cap)) else {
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
            let decoded: Vec<((RunId, TableId), Option<Arc<KeyMap>>)> = threads.map(&missing_keys, 1, |&(run, table)| {
                let keys = self.admit().ok().and_then(|()| self.inner.decode_keys(run, table).ok());
                engine_allocation::collect();
                ((run, table), keys)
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

    fn materialise(&self, s: &mut Scratch) {
        let Scratch { needs, planes, order, lanes, .. } = s;
        let needs = &needs.list;
        planes.clear();
        planes.extend(needs.iter().map(|need| match &need.entry {
            Some(Err(refusal)) => Err(refusal.clone()),
            _ => Err(Refusal::Late),
        }));
        order.clear();
        order.extend((0..needs.len()).filter(|&at| matches!(needs[at].entry, Some(Ok(_)))));
        order.sort_unstable_by_key(|&at| (needs[at].run, needs[at].column, needs[at].chunks, needs[at].hour));
        {
            let mut held = self.inner.lanes();
            held.begin();
            let mut start = 0;
            while start < order.len() {
                let key_of = |at: usize| -> LaneKey { (needs[at].run, needs[at].column, needs[at].chunks) };
                let key = key_of(order[start]);
                let end = start + order[start..].iter().take_while(|&&at| key_of(at) == key).count();
                lanes.push((key, held.take_for(key, self.follow), start..end));
                start = end;
            }
        }
        let section = |need: &Need, entry: &EpochEntry| entry.parts.first().filter(|part| part.slot.is_some()).map(|part| (need.run, need.table, part.extent.offset));
        let mut busiest: HashMap<(RunId, TableId, u64), u32> = HashMap::new();
        for need in order.iter().map(|&at| &needs[at]) {
            if let Some(Ok(entry)) = &need.entry
                && let Some(section) = section(need, entry)
            {
                let most = busiest.entry(section).or_default();
                *most = entry.changes.max(*most);
            }
        }
        let mut reads: Vec<Read> = Vec::new();
        for (at, (_, lane, range)) in lanes.iter_mut().enumerate() {
            let mut wants = Vec::new();
            let mut sources: Vec<(&Need, Option<EntryRef>)> = Vec::new();
            for &need in &order[range.clone()] {
                let need = &needs[need];
                let Some(Ok(entry)) = &need.entry else { continue };
                let mut closing = None;
                let beside = section(need, entry).and_then(|section| busiest.get(&section)).copied().unwrap_or(0);
                lane.plan(need.kind, Stay::of(entry, need.kind).beside(beside), need.hour, need.events, self.follow, &mut wants, || {
                    closing = self.closing_entry(need, entry.first);
                    closing.as_deref().map(|entry| Stay::of(entry, need.kind))
                });
                for want in &wants[sources.len()..] {
                    sources.push((need, if want.closing { closing.clone() } else { Some(entry.clone()) }));
                }
            }
            reads.extend(wants.into_iter().zip(sources).filter_map(|(want, (need, entry))| Some(Read { lane: at, run: need.run, column: need.column, chunks: need.chunks, entry: entry?, want, just: None, only: None, done: None })));
        }
        self.read_all(&mut reads);
        for read in reads {
            if let Some(done) = read.done {
                lanes[read.lane].1.give(&read.want, done);
            }
        }
        let land = |(_, lane, _): &mut (LaneKey, Lane, Range<usize>)| lane.land();
        if self.inner.threads.spread(lanes.len(), self.inner.inline) {
            self.inner.threads.map(&mut *lanes, 8, land);
        } else {
            lanes.iter_mut().for_each(land);
        }
        let mut held = self.inner.lanes();
        for (key, mut lane, range) in lanes.drain(..) {
            for (&at, plane) in order[range].iter().zip(lane.served.drain(..)) {
                planes[at] = plane;
            }
            held.put_back(key, lane);
        }
        held.trim(self.inner.limits.materialised);
    }

    pub(crate) fn part(&self, lane: usize, run: RunId, column: ColumnId, kind: Kind, entry: EntryRef, (low, high): (Hour, Hour)) -> Result<Arc<Epoch>, Box<Read>> {
        let (from, to) = (low.max(entry.first), high.min(entry.last));
        let stay = Stay::of(&entry, kind);
        let kept = self.inner.cached_epoch(run, column, entry.first, Chunks::ALL);
        if let Some(kept) = kept.as_ref().filter(|kept| kept.first <= from && to <= kept.last) {
            return Ok(Arc::clone(kept));
        }
        let (after, through) = if stay.is_glimpse(from, to) { stay.around(from, to, kept.as_deref()) } else { (from, to) };
        let want = Want { plan: 0, closing: false, low: from, high: to, after, through, start: Start::Fresh };
        Err(Box::new(Read { lane, run, column, chunks: Chunks::ALL, entry, want, just: Some((low, high)), only: None, done: None }))
    }

    pub(crate) fn row_read(&self, lane: usize, run: RunId, column: ColumnId, entry: EntryRef, hour: Hour) -> Read {
        let want = Want { plan: 0, closing: false, low: hour, high: hour, after: hour, through: hour, start: Start::Fresh };
        Read { lane, run, column, chunks: Chunks::ALL, entry, want, just: Some((hour, hour)), only: None, done: None }
    }

    pub(crate) fn landed(&self, read: Read) -> Option<Result<Arc<Epoch>, Refusal>> {
        let epoch = match read.done? {
            Ok(epoch) => Arc::new(epoch),
            Err(refusal) => return Some(Err(refusal)),
        };
        if Stay::of(&read.entry, epoch.snapshot.kind).is_glimpse(read.want.low, read.want.high) {
            self.inner.keep_epoch(read.run, read.column, read.entry.first, Chunks::ALL, &epoch);
        }
        Some(Ok(epoch))
    }

    fn read_ahead(&mut self, asks: &[Ask]) {
        let mut reads: Vec<Read> = Vec::new();
        for ask in asks {
            let (from, to, columns): (&At, &At, Vec<ColumnId>) = match ask {
                Ask::Changed { from, to, columns } => {
                    let alive = columns.iter().map(|column| ColumnId { table: column.table, field: Field::Alive });
                    (from, to, columns.iter().copied().chain(alive).collect())
                }
                Ask::TableChanges { from, to, watched } => {
                    let columns = watched.iter().flat_map(|&(table, mask)| {
                        std::iter::once(Field::Alive).chain((0..64).filter(move |column| mask & 1 << column != 0).map(Field::Value)).map(move |field| ColumnId { table, field })
                    });
                    (from, to, columns.collect())
                }
                _ => continue,
            };
            let (low, high) = (from.hour.min(to.hour), from.hour.max(to.hour));
            let (Ok(first), Ok(last)) = (self.place(from), self.place(to)) else { continue };
            if first.index != last.index || low == high {
                continue;
            }
            let run = first.stretch.run;
            for column in columns {
                let Ok(Some((held, info))) = self.table_if_held(run, column.table) else { continue };
                let Some(kind) = info.kind(column.field).filter(|_| !info.log && has_values(&info.standing_at(high))) else { continue };
                let Ok(entry) = self.entry(held, info, column, low) else { continue };
                if entry.changes > 0 && high <= entry.last {
                    reads.extend(self.part(0, run, column, kind, entry, (low, high)).err().map(|read| *read));
                }
            }
        }
        reads.sort_by(|a, b| (a.section(), a.column).cmp(&(b.section(), b.column)));
        reads.dedup_by(|a, b| (a.section(), a.column) == (b.section(), b.column));
        let shared: Vec<bool> = (0..reads.len()).map(|at| [at.checked_sub(1), Some(at + 1)].into_iter().flatten().filter_map(|other| reads.get(other)).any(|other| reads[at].shares(other))).collect();
        let mut shared = shared.into_iter();
        reads.retain(|_| shared.next().unwrap_or(false));
        self.read_all(&mut reads);
        for read in reads {
            let at = (read.run, read.column, read.entry.first);
            if let Some(Ok(epoch)) = self.landed(read) {
                self.ahead.entry(at).or_default().push(epoch);
            }
        }
    }

    pub(crate) fn read_all(&self, reads: &mut [Read]) {
        if reads.is_empty() {
            return;
        }
        reads.sort_by(|a, b| (a.section(), &a.only, a.skips()).cmp(&(b.section(), &b.only, b.skips())));
        let mut groups: Vec<&mut [Read]> = reads.chunk_by_mut(|a, b| a.shares(b)).collect();
        let work = |group: &[Read]| group.iter().map(|read| looks(&read.entry)).sum::<u64>();
        groups.sort_by_key(|group| std::cmp::Reverse(work(group)));
        if groups.iter().map(|group| work(group)).sum::<u64>() < WORTH_SPREADING || !self.inner.threads.spread(groups.len(), 1) {
            groups.into_iter().for_each(|group| self.read_group(group));
            return;
        }
        self.inner.threads.map(groups, 1, |group| {
            self.read_group(group);
            engine_allocation::collect();
        });
    }

    fn read_group(&self, group: &mut [Read]) {
        if let Err(refusal) = self.admit() {
            group.iter_mut().for_each(|read| read.done = Some(Err(refusal.clone())));
            return;
        }
        let refused = |error: std::io::Error| -> Refusal { unreadable(&error).into() };
        let wants = || group.iter().map(|read| &read.want);
        let after = wants().map(|want| want.after).max().unwrap_or(Hour::MIN).min(wants().map(|want| want.low).min().unwrap_or(Hour::MIN));
        let through = wants().map(|want| want.through).min().unwrap_or(Hour::MAX).max(wants().map(|want| want.high).max().unwrap_or(Hour::MAX));
        let only = group[0].only.clone();
        let window = Window { chunks: group[0].chunks, only: only.as_ref(), after, through };
        if group.len() > 1 {
            let (run, skipped) = (group[0].run, group[0].skips());
            let mut starts: Vec<Start> = group.iter_mut().map(|read| std::mem::take(&mut read.want.start)).collect();
            let columns: Vec<(ColumnId, &EpochEntry)> = group.iter().map(|read| (read.column, &*read.entry)).collect();
            match self.inner.source.with(|source| source.window_bundle(run, &columns, &window, &mut starts)) {
                Ok(Some(epochs)) => {
                    group.iter_mut().zip(epochs).for_each(|(read, epoch)| read.done = Some(Ok(epoch)));
                    return;
                }
                Ok(None) => group.iter_mut().zip(starts).for_each(|(read, start)| read.want.start = start),
                Err(_) => group.iter_mut().filter(|_| skipped).for_each(|read| read.want.start = Start::Skipped),
            }
        }
        for read in group {
            if let Err(refusal) = self.admit() {
                read.done = Some(Err(refusal));
                continue;
            }
            let window = Window { after: read.want.after, through: read.want.through, ..window };
            let epoch = self.inner.source.with(|source| source.window(read.run, read.column, &read.entry, &window, std::mem::take(&mut read.want.start))).map_err(refused);
            read.done = Some(epoch);
        }
    }
}

pub(crate) struct Read {
    pub lane: usize,
    pub run: RunId,
    pub column: ColumnId,
    chunks: Chunks,
    pub entry: EntryRef,
    want: Want,
    just: Option<(Hour, Hour)>,
    pub only: Option<RowSet>,
    pub done: Option<Result<Epoch, Refusal>>,
}

impl Read {
    pub fn section(&self) -> (RunId, u64, Option<(Hour, Hour)>) {
        let offset = self.entry.parts.first().map_or(0, |part| part.extent.offset);
        (self.run, offset, self.just)
    }

    fn skips(&self) -> bool {
        matches!(self.want.start, Start::Skipped)
    }

    fn shares(&self, other: &Self) -> bool {
        let part = |read: &Self| read.entry.parts.first().filter(|part| part.slot.is_some()).map(|part| part.extent);
        self.run == other.run && self.chunks == other.chunks && self.just == other.just && self.only == other.only && self.skips() == other.skips() && part(self).is_some() && part(self) == part(other)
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
    Answered(Box<Answer>),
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
        (_, Planned::Answered(answer)) => Ok(*answer),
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
        (Ask::History { line, column, key, hours }, Planned::Later) => crate::scan::history(ctx, line, *column, *key, hours.clone()).map(Answer::History),
        (Ask::Born { line, table, hours, optional }, Planned::Later) => born(ctx, line, *table, hours.clone(), *optional).map(Answer::Born),
        (Ask::Lifetimes { line, table, hours }, Planned::Later) => crate::lives::lifetimes(ctx, line, *table, hours.clone()).map(Answer::Lifetimes),
        (Ask::Log { at, table, rows }, Planned::Later) => log(ctx, at, *table, rows.clone()).map(Answer::Log),
        (Ask::LineLog { at, table, stretch, rows, fields }, Planned::Later) => crate::carry::line_log(ctx, at, *table, *stretch, rows.clone(), fields.as_deref()).map(Answer::Log),
        (Ask::LineLogRows { at, table, stretch, rows }, Planned::Later) => crate::carry::line_log_rows(ctx, at, *table, *stretch, rows).map(Answer::Log),
        (Ask::Appended { at, table }, Planned::Later) => crate::logs::appended(ctx, at, *table).map(Answer::Log),
        (Ask::Standings { line, table, hours }, Planned::Later) => crate::scan::standings(ctx, line, *table, hours.clone()).map(Answer::Standings),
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
        let rows = ctx.inner.source.with(|source| source.births(stretch.run, table, first..=last)).map_err(|error| Refusal::from(unreadable(&error)))?;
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
    let (kept_rows, kept_cells, columns) = ctx.inner.source.with(|source| source.log_through(run, table, rows, at.hour)).map_err(|error| Refusal::from(unreadable(&error)))?;
    Ok(LogAt { at: *at, run, standing, columns, rows: kept_rows, cells: kept_cells })
}
