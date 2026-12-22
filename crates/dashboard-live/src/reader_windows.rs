use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::sync::Arc;

use dataset::chart_read::{self, Changes};
use dataset::country_series::{CountrySeries, Key, Part, Said};
use dataset::fold::{Holding, Seed};
use dataset::level::{Held, RECORDED, bucket_start};
use crate::windows::Walked;
use dataset::stream::{Dark, Kind, Reading};
use dataset::{Instance, Registration};
use recorder_forms::back::{self, Route};
use recorder_forms::decl::Decl;
use recorder_forms::windows::{self as forms, Timeline};
use recording::{ColumnId, Field, FormId, Keys, TableId};
use timeline::Span;
use views::{Base, Gain, Scope, Slice, Window};

use crate::live::{Generation, NOT_LIVE, Refusal, SeriesOf, UNREADABLE};
use crate::on_reader::{OnReader, refusal};
use crate::windows::{Buckets, Charted, Coverage, Kind as PieceKind, Piece, ShutChunks, pieces_of};

pub(crate) const OUTPUT_NOT_STORED: &str = "stream output not stored";
pub(crate) const NOT_OVER_TIME: &str = "not held over time";

fn refused(name: &'static str, detail: String) -> Refusal {
    Refusal::Refused { name, detail: Arc::from(detail) }
}

pub enum Windowed {
    Walked(&'static dataset::Dataset),
    Chart(CountrySeries),
    SeriesRows(Registration, i32),
    BattleDetails(Registration),
    Form(Registration),
    Log(&'static Decl, Registration),
    Raw(Registration),
    Spans(Registration),
}

fn series_rows_warmup(instance: &Instance) -> i32 {
    if instance.name() == "production.produced" {
        match instance.params.get("measure").unwrap_or("day") {
            "week" => 7 * 24 + 7 * 24 + 1,
            "month" => 31 * 24 + 7 * 24 + 1,
            "total" => 0,
            _ => 24 + 7 * 24 + 1,
        }
    } else {
        0
    }
}

fn celled(registration: Registration, series: Option<CountrySeries>) -> Option<CountrySeries> {
    let (Registration::Stream(dataset), Some(series)) = (registration, series) else { return None };
    (std::ptr::eq(series.descriptor, dataset.descriptor) && dataset.kind == Kind::Series && dataset.seed == Seed::HourBefore).then_some(series)
}

pub fn windowed(registered: fn(&str) -> Option<Registration>, series: SeriesOf, instance: &Instance, scope: &Scope) -> Result<Windowed, Refusal> {
    let name = instance.name();
    let Some(registration) = registered(name) else {
        return Err(refused(NOT_LIVE, format!("{instance} is not read live as a window")));
    };
    let stream = registration.streams().filter(|_| !registration.chain());
    match back::route(registration) {
        Route::Unwritten(why) => Err(refusal(back::unwritten(registration, why))),
        Route::Walked => match (registration, &scope.log) {
            (Registration::Chain(dataset), None) if dataset.series => Ok(Windowed::Walked(dataset)),
            _ => Err(refused(NOT_LIVE, format!("{instance} is read at an hour, not as a window"))),
        },
        Route::Form(decl) => match (stream, &scope.log) {
            (Some(Kind::Log), Some(_)) => {
                back::names_resolve(decl, registration).map_err(refusal)?;
                Ok(Windowed::Log(decl, registration))
            }
            (Some(Kind::Log), None) => Err(refused(NOT_LIVE, format!("{instance} is a log, read as a page of its occurrences, and the view asked for no page"))),
            (Some(Kind::History), None) => Ok(Windowed::Spans(registration)),
            (Some(Kind::Series), None) if !recorder_forms::is_stored_instance(instance) => Ok(Windowed::SeriesRows(registration, series_rows_warmup(instance))),
            (Some(Kind::Series), None) => Ok(Windowed::Form(registration)),
            (Some(Kind::History | Kind::Series), Some(_)) => Err(refused(NOT_LIVE, format!("{instance} is not a log, and the view asked for a page of one"))),
            (None, None) if registration.streams() == Some(Kind::Series) && !recorder_forms::is_stored_instance(instance) => Ok(Windowed::SeriesRows(registration, series_rows_warmup(instance))),
            (None, None) if registration.streams() == Some(Kind::Series) => Ok(Windowed::Form(registration)),
            (None, _) => Err(refused(NOT_LIVE, format!("{instance} is read at an hour, not as a window"))),
        },
        Route::Rows => match celled(registration, series(instance)).filter(|_| scope.log.is_none()) {
            Some(series) => Ok(Windowed::Chart(series)),
            None => match (stream, recorder_forms::decl::written_of(name), &scope.log) {
                (Some(Kind::Series), Some(_), None) if !recorder_forms::is_stored_instance(instance) => Ok(Windowed::SeriesRows(registration, series_rows_warmup(instance))),
                (Some(Kind::Series), Some(_), None) => Ok(Windowed::Form(registration)),
                (Some(Kind::History), Some(_), None) => Ok(Windowed::Spans(registration)),
                (Some(Kind::Log), Some(decl), Some(_)) if matches!(decl.shape, recorder_forms::decl::Shape::Counts) => Ok(Windowed::Raw(registration)),
                (Some(Kind::Log), Some(decl), Some(_)) => {
                    back::names_resolve(decl, registration).map_err(refusal)?;
                    Ok(Windowed::Log(decl, registration))
                }
                (Some(Kind::Log), None, Some(_)) if name == "land.battle-details" => Ok(Windowed::BattleDetails(registration)),
                (Some(Kind::Log), _, None) => Err(refused(NOT_LIVE, format!("{instance} is a log, read as a page of its occurrences, and the view asked for no page"))),
                (Some(Kind::History | Kind::Series), Some(_), Some(_)) => Err(refused(NOT_LIVE, format!("{instance} is not a log, and the view asked for a page of one"))),
                (Some(Kind::Series), None, None) if matches!(registration.seed(), Seed::Hour | Seed::HourBefore) => {
                    Ok(Windowed::SeriesRows(registration, i32::from(registration.seed() == Seed::HourBefore)))
                }
                (Some(_), _, _) => Err(refused(
                    OUTPUT_NOT_STORED,
                    format!("{instance} is charted from its stream's output, which the recording does not store, so its windows are not read from this recording format"),
                )),
                (None, Some(_), None) if registration.chain() && registration.streams() == Some(Kind::Series) && !recorder_forms::is_stored_instance(instance) => {
                    Ok(Windowed::SeriesRows(registration, series_rows_warmup(instance)))
                }
                (None, Some(_), None) if registration.chain() && registration.streams() == Some(Kind::Series) => Ok(Windowed::Form(registration)),
                (None, None, None) if registration.chain() && registration.streams() == Some(Kind::Series) && matches!(registration.seed(), Seed::Hour | Seed::HourBefore) => {
                    Ok(Windowed::SeriesRows(registration, i32::from(registration.seed() == Seed::HourBefore)))
                }
                (None, _, None) if registration.chain() && registration.streams() == Some(Kind::Series) => Ok(Windowed::Form(registration)),
                (None, _, _) => Err(refused(NOT_LIVE, format!("{instance} is not read live as a window"))),
            },
        },
    }
}

pub fn series_form(on: &OnReader, registration: Registration, instance: &Instance) -> Result<(FormId, String), Refusal> {
    forms::series_form(on.reader(), registration, instance).map_err(|why| match (registration.chain(), &why) {
        (true, recording::Refusal::Refused { name, .. }) if *name == back::NOT_CURRENT => refusal(why),
        (true, _) => refused(NOT_OVER_TIME, format!("{instance} is not read live as a window: the recording stores no chart series for this table")),
        (false, _) => refusal(why),
    })
}

pub(crate) struct FromForm<'a> {
    pub on: &'a OnReader,
    pub name: String,
    pub form: FormId,
    pub generation: &'a Generation,
    pub span: Span,
    pub cursor: &'a mut Option<forms::SeriesCursor>,
}

fn coverages_of(timeline: &Changes, span: Span, shift: u32, buckets: Range<i64>) -> Vec<Coverage> {
    if buckets.is_empty() {
        return Vec::new();
    }
    let start = |bucket: i64| i32::try_from(bucket_start(bucket, shift)).unwrap_or(i32::MAX).max(span.first());
    let last_end = start(buckets.end) - 1;
    let mut runs: Vec<(i32, &Held)> = Vec::new();
    for (hour, changes) in timeline {
        if *hour > last_end {
            break;
        }
        if let Some((_, now)) = changes.iter().find(|(key, _)| *key == RECORDED) {
            runs.push((*hour, now));
        }
    }
    let mut out = Vec::with_capacity((buckets.end - buckets.start) as usize);
    let mut run_idx = 0usize;
    for bucket in buckets {
        let first = start(bucket);
        let last = start(bucket + 1) - 1;
        let mut coverage = Coverage { hours: u32::try_from(i64::from(last) - i64::from(first) + 1).unwrap_or(0), ..Coverage::default() };
        if !runs.is_empty() && first <= last {
            while run_idx + 1 < runs.len() && runs[run_idx + 1].0 <= first {
                run_idx += 1;
            }
            let mut k = run_idx;
            while k < runs.len() {
                let (since, held) = runs[k];
                if since > last {
                    break;
                }
                let to = runs.get(k + 1).map_or(last, |(next, _)| (*next - 1).min(last));
                let lo = since.max(first);
                let hi = to.min(last);
                if lo <= hi {
                    let hours = u32::try_from(i64::from(hi) - i64::from(lo) + 1).unwrap_or(0);
                    match held {
                        Held::Dark(Dark::Gap(_)) => coverage.gap += hours,
                        Held::Dark(Dark::Blind(_)) => coverage.unrecorded += hours,
                        _ => coverage.recorded += hours,
                    }
                }
                if to >= last {
                    break;
                }
                k += 1;
            }
        }
        out.push(coverage);
    }
    out
}

impl FromForm<'_> {
    fn timeline(&mut self, from: i32, through: i32) -> Result<Option<Vec<(i32, Vec<(u64, Held)>)>>, String> {
        let standings = match self.on.standings(TableId::Form(self.form), from, through, self.generation) {
            Ok(s) => s,
            Err(recording::Refusal::Cancelled | recording::Refusal::Late | recording::Refusal::Superseded) => return Ok(None),
            Err(other) => return Err(format!("{} could not be read: {}", self.name, told(&other))),
        };
        match forms::series_timeline_with(self.on.reader(), self.on.line(), self.generation, &self.name, self.form, from, through, Some(&standings), Some(self.cursor)) {
            Ok(timeline) => Ok(Some(timeline)),
            Err(recording::Refusal::Cancelled | recording::Refusal::Late | recording::Refusal::Superseded) => Ok(None),
            Err(other) => Err(format!("{} could not be read: {}", self.name, told(&other))),
        }
    }
}

impl Buckets for FromForm<'_> {
    fn span(&self) -> Span {
        self.span
    }

    fn closed(&mut self, shift: u32, buckets: Range<i64>, going: &dyn Fn() -> bool) -> Result<Option<ShutChunks>, String> {
        if buckets.is_empty() {
            return Ok(Some(ShutChunks::default()));
        }
        let span = self.span;
        let start = |bucket: i64| i32::try_from(bucket_start(bucket, shift)).unwrap_or(i32::MAX).max(span.first());
        let through = start(buckets.end) - 1;
        let from = start(buckets.start);
        if !span.contains(from) {
            return Err(format!("{} asked a window outside its line", self.name));
        }
        let Some(timeline) = self.timeline(from, through)? else { return Ok(None) };
        self.on.counted(2, 0, 0);
        if !going() {
            return Ok(None);
        }
        let chunks = chart_read::closed_chunks_of(span, from, &timeline, shift, buckets.clone(), true).map_err(|why| format!("{} could not be read: {why}", self.name))?;
        let coverage = coverages_of(&timeline, span, shift, buckets);
        Ok(Some(ShutChunks { chunks, coverage }))
    }

    fn hours(&mut self, from: i32, through: i32) -> Result<Walked, String> {
        let Some(timeline) = self.timeline(from, through)? else { return Err(format!("{} was cancelled", self.name)) };
        self.on.counted(2, 0, 0);
        let (first, hours, _) = chart_read::walked_of(&timeline, from, through);
        Ok(Walked { first, hours })
    }
}

pub(crate) struct FromWalk<'a> {
    pub on: &'a OnReader,
    pub dataset: &'static dataset::Dataset,
    pub instance: &'a Instance,
    pub span: Span,
    pub generation: &'a Generation,
    pub expected: u64,
}

impl FromWalk<'_> {
    fn timeline_until(&self, from: i32, through: i32, going: &dyn Fn() -> bool) -> Result<Option<Vec<(i32, Vec<(u64, Held)>)>>, String> {
        let through = match self.on.reached(through) {
            Ok(()) => through,
            Err(crate::live::Refusal::Beyond { through: reached }) => reached.max(from - 1),
            Err(_) => through,
        };
        self.on.walks().timeline_until(self.dataset, self.instance, self.on.facts(), &self.on.stretches(), from, through, || !going())
    }
}

impl Buckets for FromWalk<'_> {
    fn span(&self) -> Span {
        self.span
    }

    fn closed(&mut self, shift: u32, buckets: Range<i64>, going: &dyn Fn() -> bool) -> Result<Option<ShutChunks>, String> {
        if buckets.is_empty() {
            return Ok(Some(ShutChunks::default()));
        }
        let span = self.span;
        let start = |bucket: i64| i32::try_from(bucket_start(bucket, shift)).unwrap_or(i32::MAX).max(span.first());
        let through = start(buckets.end) - 1;
        let from = start(buckets.start);
        if !span.contains(from) {
            return Err(format!("{} asked a window outside its line", self.instance));
        }
        let Some(timeline) = self.timeline_until(from, through, going)? else {
            return Ok(None);
        };
        if !going() {
            return Ok(None);
        }
        let chunks = chart_read::closed_chunks_of(span, from, &timeline, shift, buckets.clone(), true).map_err(|why| format!("{} could not be read: {why}", self.instance))?;
        let coverage = coverages_of(&timeline, span, shift, buckets);
        Ok(Some(ShutChunks { chunks, coverage }))
    }

    fn hours(&mut self, from: i32, through: i32) -> Result<Walked, String> {
        let going = || self.generation.load() == self.expected;
        let Some(timeline) = self.timeline_until(from, through, &going)? else {
            return Err(format!("{} was cancelled", self.instance));
        };
        let (first, hours, _) = chart_read::walked_of(&timeline, from, through);
        Ok(Walked { first, hours })
    }
}

pub struct ReaderCursor {
    hour: i32,
    run: u32,
    rows: HashMap<u128, Box<[Option<i64>]>>,
    holding: Holding,
    shown: BTreeMap<u64, Held>,
}

impl ReaderCursor {
    pub fn bytes(&self) -> usize {
        let rows = self.rows.capacity() * (std::mem::size_of::<(u128, Box<[Option<i64>]>)>() + 8)
            + self.rows.values().map(|slice| slice.len() * std::mem::size_of::<Option<i64>>()).sum::<usize>();
        let shown = self.shown.len() * (std::mem::size_of::<(u64, Held)>() + 16);
        rows + shown
    }
}

pub(crate) struct FromReader<'a> {
    pub on: &'a OnReader,
    pub cells: Cells,
    pub generation: &'a Generation,
    pub span: Span,
    pub cursor: &'a mut Option<ReaderCursor>,
}

pub struct Cells {
    instance: Instance,
    series: CountrySeries,
    source: replay_data::rows::TableId,
    table: TableId,
    fields: Vec<u16>,
    parts: Vec<(usize, Option<usize>)>,
}

impl Cells {
    pub fn of(series: CountrySeries, instance: &Instance) -> Result<Self, String> {
        let table = series.table();
        let mut fields: Vec<u16> = Vec::new();
        let mut field = |name: &str| {
            let at = u16::try_from(dataset::fold::column(table, name)).map_err(|_| format!("{instance} charts a column this format cannot name"))?;
            Ok::<usize, String>(fields.iter().position(|&held| held == at).unwrap_or_else(|| {
                fields.push(at);
                fields.len() - 1
            }))
        };
        let parts = series.parts.iter().map(|part| Ok((field(part.value)?, part.reasons.map(|reasons| field(reasons.column)).transpose()?))).collect::<Result<Vec<_>, String>>()?;
        Ok(Self { instance: instance.clone(), series, source: table, table: TableId::from(table), fields, parts })
    }
}

fn told(refusal: &recording::Refusal) -> String {
    match refusal {
        recording::Refusal::Refused { name, detail } => format!("{name}: {detail}"),
        other => format!("{other:?}"),
    }
}

fn number(cell: &recording::Cell<'_>) -> Option<i64> {
    match *cell {
        recording::Cell::Value(recording::Scalar::Int(value)) => Some(value),
        recording::Cell::Value(recording::Scalar::Uint(value)) => i64::try_from(value).ok(),
        recording::Cell::Value(recording::Scalar::Bool(value)) => Some(i64::from(value)),
        _ => None,
    }
}

struct Told {
    unrecorded: Arc<str>,
    said: Vec<(Said, Arc<str>)>,
}

impl Told {
    fn held(&mut self, part: &Part, said: Said) -> Held {
        match said {
            Said::Value(value) => Held::Value(value),
            Said::Unrecorded => Held::Missing(Arc::clone(&self.unrecorded)),
            Said::Refused(_) | Said::Reason(_) => {
                if let Some((_, held)) = self.said.iter().find(|(was, _)| *was == said) {
                    return Held::Missing(Arc::clone(held));
                }
                let held: Arc<str> = match part.told(said) {
                    Reading::Missing(held) => held,
                    Reading::Value(_) | Reading::AtLeast(..) => Arc::clone(&self.unrecorded),
                };
                self.said.push((said, Arc::clone(&held)));
                Held::Missing(held)
            }
        }
    }
}

struct State<'c> {
    cells: &'c Cells,
    told: Vec<Told>,
    rows: HashMap<u128, Box<[Option<i64>]>>,
    holding: Holding,
}

impl State<'_> {
    fn row(&self, key: u128) -> u128 {
        match self.cells.series.key {
            Key::Slot => key,
            Key::Object => u128::from(key as u32),
        }
    }

    fn put(&mut self, key: u128, alive: bool) {
        let row = self.row(key);
        if !alive {
            self.rows.remove(&row);
            return;
        }
        let width = self.cells.fields.len();
        self.rows.entry(row).or_insert_with(|| vec![None; width].into_boxed_slice());
    }

    fn set(&mut self, key: u128, field: usize, cell: &recording::Cell<'_>) {
        self.set_number(key, field, number(cell));
    }

    fn set_number(&mut self, key: u128, field: usize, value: Option<i64>) {
        let row = self.row(key);
        if let Some(cells) = self.rows.get_mut(&row) {
            cells[field] = value;
        }
    }

    fn held(&mut self, row: Option<u128>, part: usize) -> Held {
        let Some(held) = row.and_then(|row| self.rows.get(&row)) else { return Held::Absent };
        let (value, reason) = self.cells.parts[part];
        let part_of = &self.cells.series.parts[part];
        let said = part_of.said(held[value], || reason.and_then(|reason| held[reason]));
        self.told[part].held(part_of, said)
    }

    fn lines(&mut self, line_of: u128, row: Option<u128>, into: &mut Vec<(u64, Held)>) {
        self.lines_masked(line_of, row, u64::MAX, into);
    }

    fn lines_masked(&mut self, line_of: u128, row: Option<u128>, mask: u64, into: &mut Vec<(u64, Held)>) {
        let series = self.cells.series;
        for part in 0..series.parts.len() {
            if mask != u64::MAX {
                let (value, reason) = self.cells.parts[part];
                let hit = (value < 64 && (mask & (1u64 << value)) != 0)
                    || reason.is_some_and(|r| r < 64 && (mask & (1u64 << r)) != 0)
                    || value >= 64
                    || reason.is_some_and(|r| r >= 64);
                if !hit {
                    continue;
                }
            }
            let line = series.line(line_of, part);
            if !series.skip.contains(&line) {
                let held = self.held(row, part);
                into.push((line, held));
            }
        }
    }

    fn slot(&mut self, slot: u32, into: &mut Vec<(u64, Held)>) {
        let id = self.holding.held(slot).then(|| self.holding.ids_of_slot(slot).find(|&id| self.rows.contains_key(&u128::from(id)))).flatten();
        self.lines(u128::from(slot), id.map(u128::from), into);
    }

    fn whole(&mut self) -> BTreeMap<u64, Held> {
        let mut lines = Vec::new();
        match self.cells.series.key {
            Key::Slot => {
                let rows: Vec<u128> = self.rows.keys().copied().collect();
                for row in rows {
                    self.lines(row, Some(row), &mut lines);
                }
            }
            Key::Object => {
                let slots: BTreeSet<u32> = self.rows.keys().flat_map(|&id| self.holding.slots_of_id(id as u32)).filter(|&slot| self.holding.held(slot)).collect();
                for slot in slots {
                    self.slot(slot, &mut lines);
                }
            }
        }
        let mut now: BTreeMap<u64, Held> = lines.into_iter().filter(|(_, held)| *held != Held::Absent).collect();
        now.insert(RECORDED, Held::Value(1));
        now
    }
}

#[derive(Clone, Copy)]
enum Change {
    Holder(u128, bool),
    Alive(u128, bool),
    Value(u128, usize, Option<i64>),
}

fn joint<'p>(sets: &[&'p [Piece]]) -> Vec<(i32, i32, Vec<&'p PieceKind>)> {
    let mut at = vec![0usize; sets.len()];
    let mut out = Vec::new();
    loop {
        let Some(now) = sets.iter().zip(&at).map(|(set, &i)| set.get(i)).collect::<Option<Vec<&Piece>>>() else { return out };
        let first = now.iter().map(|piece| piece.first).max().unwrap_or(i32::MAX);
        let last = now.iter().map(|piece| piece.last).min().unwrap_or(i32::MIN);
        if first <= last {
            out.push((first, last, now.iter().map(|piece| &piece.kind).collect()));
        }
        for (i, piece) in at.iter_mut().zip(&now) {
            if piece.last == last {
                *i += 1;
            }
        }
    }
}

impl FromReader<'_> {
    fn timeline(&mut self, from: i32, through: i32) -> Result<Option<Vec<(i32, Vec<(u64, Held)>)>>, String> {
        let (on, cells) = (self.on, &self.cells);
        let unreadable = |why: &recording::Refusal| format!("{} could not be read: {}", cells.instance, told(why));
        let refused = |why: recording::Refusal| match why {
            recording::Refusal::Cancelled | recording::Refusal::Late | recording::Refusal::Superseded => Ok(None),
            other => Err(unreadable(&other)),
        };
        let (reader, line) = (on.reader(), on.line());
        let at = |hour: i32| recording::At { revision: reader.revision(), line: line.id, hour };
        let held_by = dataset::fold::HOLDER_TABLES[0].table;
        let holders = TableId::from(held_by);
        let tables: Vec<(TableId, replay_data::rows::TableId)> = match cells.series.key {
            Key::Slot => vec![(cells.table, cells.source)],
            Key::Object => vec![(cells.table, cells.source), (holders, held_by)],
        };
        let mut standings = Vec::with_capacity(tables.len());
        for &(table, _) in &tables {
            match on.standings(table, from, through, self.generation) {
                Ok(s) => standings.push(pieces_of(&s)),
                Err(why) => return refused(why),
            }
        }
        let sets: Vec<&[Piece]> = standings.iter().map(Vec::as_slice).collect();
        let pieces = joint(&sets);
        let column = |table: TableId, field: Field| ColumnId { table, field };
        let can_advance = self.cursor.as_ref().is_some_and(|held_cursor| {
            pieces.len() == 1
                && light_of(&pieces[0].2, cells.series.holders_first).is_none()
                && pieces[0].0 == from
                && pieces[0].1 == through
                && matches!(pieces[0].2.first(), Some(PieceKind::Read(run)) if *run == held_cursor.run)
                && (held_cursor.hour == from || held_cursor.hour + 1 == from)
        });
        if can_advance
            && let Some(mut held_cursor) = self.cursor.take()
        {
            let start_from = held_cursor.hour;
            let mut timeline = Timeline::default();
            let mut shown = std::mem::take(&mut held_cursor.shown);
            if start_from == from {
                timeline.whole(from, shown);
                shown = BTreeMap::new();
            }
            if through > start_from {
                let (first_at, last_at) = (at(start_from), at(through));
                let mut batch = reader.batch(self.generation);
                batch.follow(recording::Follow::Own);
                let mut asked = vec![batch.moves(&first_at, &last_at, column(cells.table, Field::Alive))];
                asked.extend(cells.fields.iter().map(|&field| batch.moves(&first_at, &last_at, column(cells.table, Field::Value(field)))));
                let held = (tables.len() > 1).then(|| batch.moves(&first_at, &last_at, column(holders, Field::Alive)));
                let mut answers = batch.run(None);
                let mut changes: Vec<(i32, Change)> = Vec::new();
                for (at_i, slot) in asked.into_iter().enumerate() {
                    match answers.take(slot) {
                        Ok(recording::Moves::Set(set)) => changes.extend(set.into_iter().map(|(hour, key, cell)| match at_i {
                            0 => (hour, Change::Alive(key, !matches!(cell, recording::Cell::Absent))),
                            _ => (hour, Change::Value(key, at_i - 1, number(&cell))),
                        })),
                        Ok(recording::Moves::Whole(why)) => return Err(format!("{} moved as a whole ({why:?}) inside hours of one standing", cells.instance)),
                        Err(why) => return refused(why),
                    }
                }
                if let Some(held) = held {
                    match answers.take(held) {
                        Ok(recording::Moves::Set(set)) => changes.extend(set.into_iter().map(|(hour, key, cell)| (hour, Change::Holder(key, !matches!(cell, recording::Cell::Absent))))),
                        Ok(recording::Moves::Whole(why)) => return Err(format!("{} moved its holders as a whole ({why:?}) inside hours of one standing", cells.instance)),
                        Err(why) => return refused(why),
                    }
                }
                changes.sort_unstable_by_key(|(hour, change)| {
                    (*hour, match change {
                        Change::Holder(..) => 0,
                        Change::Alive(..) => 1,
                        Change::Value(..) => 2,
                    })
                });
                let told = cells.series.parts.iter().map(|part| Told { unrecorded: Arc::from(part.unrecorded()), said: Vec::new() }).collect();
                let mut state = State { cells, told, rows: std::mem::take(&mut held_cursor.rows), holding: std::mem::take(&mut held_cursor.holding) };
                let mut moved: Vec<(u64, Held)> = Vec::new();
                let mut slots: Vec<u32> = Vec::new();
                let mut rows: Vec<(u128, u64)> = Vec::new();
                let mut next = 0;
                let mut emitted_first = start_from == from;
                while next < changes.len() {
                    let hour = changes[next].0;
                    if !emitted_first && hour > from {
                        timeline.whole(from, std::mem::take(&mut shown));
                        emitted_first = true;
                    }
                    moved.clear();
                    slots.clear();
                    rows.clear();
                    while next < changes.len() && changes[next].0 == hour {
                        match changes[next].1 {
                            Change::Holder(key, alive) => {
                                let mut holder_slots = BTreeSet::new();
                                state.holding.keyed(key, alive, &mut holder_slots);
                                slots.extend(holder_slots);
                            }
                            Change::Alive(key, alive) => {
                                state.put(key, alive);
                                rows.push((state.row(key), u64::MAX));
                            }
                            Change::Value(key, field, value) => {
                                state.set_number(key, field, value);
                                let bit = if field < 64 { 1u64 << field } else { u64::MAX };
                                rows.push((state.row(key), bit));
                            }
                        }
                        next += 1;
                    }
                    rows.sort_unstable_by_key(|&(row, _)| row);
                    let mut write = 0usize;
                    for read in 0..rows.len() {
                        let (row, mask) = rows[read];
                        if write > 0 && rows[write - 1].0 == row {
                            rows[write - 1].1 |= mask;
                        } else {
                            rows[write] = (row, mask);
                            write += 1;
                        }
                    }
                    rows.truncate(write);
                    match cells.series.key {
                        Key::Slot => {
                            for &(row, mask) in &rows {
                                state.lines_masked(row, Some(row), mask, &mut moved);
                            }
                        }
                        Key::Object => {
                            for &(row, _) in &rows {
                                slots.extend(state.holding.slots_of_id(row as u32));
                            }
                            slots.sort_unstable();
                            slots.dedup();
                            for &slot in &slots {
                                state.slot(slot, &mut moved);
                            }
                        }
                    }
                    if !emitted_first && hour == from {
                        for (key, held) in moved.drain(..) {
                            if held == Held::Absent {
                                shown.remove(&key);
                            } else {
                                shown.insert(key, held);
                            }
                        }
                        timeline.whole(from, std::mem::take(&mut shown));
                        emitted_first = true;
                    } else {
                        timeline.put_unique(hour, &mut moved);
                    }
                }
                if !emitted_first {
                    timeline.whole(from, std::mem::take(&mut shown));
                }
                held_cursor.rows = state.rows;
                held_cursor.holding = state.holding;
            } else if start_from != from {
                timeline.whole(from, shown);
            }
            let (out, shown) = timeline.into_parts();
            held_cursor.hour = through;
            held_cursor.shown = shown;
            *self.cursor = Some(held_cursor);
            return Ok(Some(out));
        }
        let mut batch = reader.batch(self.generation);
        batch.follow(recording::Follow::Own);
        let planned: Vec<_> = pieces
            .iter()
            .map(|(first, last, kinds)| {
                light_of(kinds, cells.series.holders_first).is_none().then(|| {
                    let (first, last) = (at(*first), at(*last));
                    let values: Vec<_> = cells.fields.iter().map(|&field| batch.column(&first, column(cells.table, Field::Value(field)), Keys::All)).collect();
                    let alive = batch.alive(&first, cells.table, Keys::All);
                    let held = (tables.len() > 1).then(|| batch.alive(&first, holders, Keys::All));
                    let moves = (last.hour > first.hour).then(|| {
                        let mut asked = vec![batch.moves(&first, &last, column(cells.table, Field::Alive))];
                        asked.extend(cells.fields.iter().map(|&field| batch.moves(&first, &last, column(cells.table, Field::Value(field)))));
                        let held = (tables.len() > 1).then(|| batch.moves(&first, &last, column(holders, Field::Alive)));
                        (asked, held)
                    });
                    (alive, values, held, moves)
                })
            })
            .collect();
        let mut answers = batch.run(None);
        let mut timeline = Timeline::default();
        let told = cells.series.parts.iter().map(|part| Told { unrecorded: Arc::from(part.unrecorded()), said: Vec::new() }).collect();
        let mut state = State { cells, told, rows: HashMap::new(), holding: Holding::default() };
        let mut changes: Vec<(i32, Change)> = Vec::new();
        let mut moved: Vec<(u64, Held)> = Vec::new();
        let mut slots: Vec<u32> = Vec::new();
        let mut last_run: Option<u32> = None;
        for ((first, _, kinds), asked) in pieces.iter().zip(planned) {
            let Some((alive, values, held, moves)) = asked else {
                if let Some(dark) = light_of(kinds, cells.series.holders_first) {
                    timeline.whole(*first, BTreeMap::from([(RECORDED, Held::Dark(dark))]));
                }
                last_run = None;
                continue;
            };
            last_run = match kinds.first() {
                Some(PieceKind::Read(run)) => Some(*run),
                _ => None,
            };
            state.rows.clear();
            state.holding = Holding::default();
            let alive = match answers.take(alive) {
                Ok(alive) => alive,
                Err(why) => return refused(why),
            };
            for (key, _) in alive.keys.iter() {
                state.put(key, true);
            }
            for (field, slot) in values.into_iter().enumerate() {
                let values = match answers.take(slot) {
                    Ok(values) => values,
                    Err(why) => return refused(why),
                };
                for (key, _) in alive.keys.iter() {
                    state.set(key, field, &values.values.get(key));
                }
            }
            if let Some(held) = held {
                let held = match answers.take(held) {
                    Ok(held) => held,
                    Err(why) => return refused(why),
                };
                let mut holder_slots = BTreeSet::new();
                for (key, _) in held.keys.iter() {
                    state.holding.keyed(key, true, &mut holder_slots);
                }
            }
            timeline.whole(*first, state.whole());
            let Some((asked, held)) = moves else { continue };
            changes.clear();
            for (at, slot) in asked.into_iter().enumerate() {
                match answers.take(slot) {
                    Ok(recording::Moves::Set(set)) => changes.extend(set.into_iter().map(|(hour, key, cell)| match at {
                        0 => (hour, Change::Alive(key, !matches!(cell, recording::Cell::Absent))),
                        _ => (hour, Change::Value(key, at - 1, number(&cell))),
                    })),
                    Ok(recording::Moves::Whole(why)) => return Err(format!("{} moved as a whole ({why:?}) inside hours of one standing", cells.instance)),
                    Err(why) => return refused(why),
                }
            }
            if let Some(held) = held {
                match answers.take(held) {
                    Ok(recording::Moves::Set(set)) => changes.extend(set.into_iter().map(|(hour, key, cell)| (hour, Change::Holder(key, !matches!(cell, recording::Cell::Absent))))),
                    Ok(recording::Moves::Whole(why)) => return Err(format!("{} moved its holders as a whole ({why:?}) inside hours of one standing", cells.instance)),
                    Err(why) => return refused(why),
                }
            }
            changes.sort_unstable_by_key(|(hour, change)| {
                (*hour, match change {
                    Change::Holder(..) => 0,
                    Change::Alive(..) => 1,
                    Change::Value(..) => 2,
                })
            });
            let mut rows: Vec<(u128, u64)> = Vec::new();
            let mut next = 0;
            while next < changes.len() {
                let hour = changes[next].0;
                moved.clear();
                slots.clear();
                rows.clear();
                while next < changes.len() && changes[next].0 == hour {
                    match changes[next].1 {
                        Change::Holder(key, alive) => {
                            let mut holder_slots = BTreeSet::new();
                            state.holding.keyed(key, alive, &mut holder_slots);
                            slots.extend(holder_slots);
                        }
                        Change::Alive(key, alive) => {
                            state.put(key, alive);
                            rows.push((state.row(key), u64::MAX));
                        }
                        Change::Value(key, field, value) => {
                            state.set_number(key, field, value);
                            let bit = if field < 64 { 1u64 << field } else { u64::MAX };
                            rows.push((state.row(key), bit));
                        }
                    }
                    next += 1;
                }
                rows.sort_unstable_by_key(|&(row, _)| row);
                let mut write = 0usize;
                for read in 0..rows.len() {
                    let (row, mask) = rows[read];
                    if write > 0 && rows[write - 1].0 == row {
                        rows[write - 1].1 |= mask;
                    } else {
                        rows[write] = (row, mask);
                        write += 1;
                    }
                }
                rows.truncate(write);
                match cells.series.key {
                    Key::Slot => {
                        for &(row, mask) in &rows {
                            state.lines_masked(row, Some(row), mask, &mut moved);
                        }
                    }
                    Key::Object => {
                        for &(row, _) in &rows {
                            slots.extend(state.holding.slots_of_id(row as u32));
                        }
                        slots.sort_unstable();
                        slots.dedup();
                        for &slot in &slots {
                            state.slot(slot, &mut moved);
                        }
                    }
                }
                timeline.put_unique(hour, &mut moved);
            }
        }
        let (out, shown) = timeline.into_parts();
        *self.cursor = last_run.map(|run| ReaderCursor { hour: through, run, rows: state.rows, holding: state.holding, shown });
        Ok(Some(out))
    }
}

const SHUT_VERSION: u32 = 2;

fn shut_cache_key(on: &OnReader, instance: &Instance, version: u32, shift: u32, buckets: &Range<i64>) -> Vec<u8> {
    let rev = recorder_forms::local_cache::reader_identity(on.reader());
    let line = on.line();
    let name = instance.rows().map_or_else(|| instance.to_string(), |rows| format!("{instance} {rows}"));
    let mut key = Vec::with_capacity(96 + line.stretches.len() * 12 + name.len());
    key.extend_from_slice(&SHUT_VERSION.to_le_bytes());
    key.extend_from_slice(&rev.number.to_le_bytes());
    key.extend_from_slice(&rev.length.to_le_bytes());
    key.extend_from_slice(&rev.root);
    key.extend_from_slice(&line.id.0.to_le_bytes());
    key.extend_from_slice(&(line.stretches.len() as u32).to_le_bytes());
    for stretch in line.stretches.iter() {
        key.extend_from_slice(&stretch.run.0.to_le_bytes());
        key.extend_from_slice(&stretch.first.to_le_bytes());
        key.extend_from_slice(&stretch.last.to_le_bytes());
    }
    key.extend_from_slice(&version.to_le_bytes());
    key.extend_from_slice(&(name.len() as u32).to_le_bytes());
    key.extend_from_slice(name.as_bytes());
    key.extend_from_slice(&shift.to_le_bytes());
    key.extend_from_slice(&buckets.start.to_le_bytes());
    key.extend_from_slice(&buckets.end.to_le_bytes());
    key.extend_from_slice(&recording_facts::content_told(on.facts()));
    key.push(u8::from(on.facts().show_hidden));
    key
}

fn encode_shut_chunks(shut: &ShutChunks) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(64 + shut.coverage.len() * 16 + shut.chunks.len() * 256);
    out.extend_from_slice(&u32::try_from(shut.coverage.len()).ok()?.to_le_bytes());
    for cov in &shut.coverage {
        out.extend_from_slice(&cov.hours.to_le_bytes());
        out.extend_from_slice(&cov.recorded.to_le_bytes());
        out.extend_from_slice(&cov.unrecorded.to_le_bytes());
        out.extend_from_slice(&cov.gap.to_le_bytes());
    }
    out.extend_from_slice(&u32::try_from(shut.chunks.len()).ok()?.to_le_bytes());
    for (first, chunk) in &shut.chunks {
        out.extend_from_slice(&first.to_le_bytes());
        chunk.encode_bytes(&mut out)?;
    }
    Some(out)
}

fn decode_shut_chunks(bytes: &[u8]) -> Option<ShutChunks> {
    let mut pos = 0usize;
    let take = |pos: &mut usize, len: usize| -> Option<&[u8]> {
        let end = pos.checked_add(len)?;
        let slice = bytes.get(*pos..end)?;
        *pos = end;
        Some(slice)
    };
    let cov_count = usize::try_from(u32::from_le_bytes(take(&mut pos, 4)?.try_into().ok()?)).ok()?;
    let mut coverage = Vec::with_capacity(cov_count.min((bytes.len().saturating_sub(pos)) / 16));
    for _ in 0..cov_count {
        coverage.push(Coverage {
            hours: u32::from_le_bytes(take(&mut pos, 4)?.try_into().ok()?),
            recorded: u32::from_le_bytes(take(&mut pos, 4)?.try_into().ok()?),
            unrecorded: u32::from_le_bytes(take(&mut pos, 4)?.try_into().ok()?),
            gap: u32::from_le_bytes(take(&mut pos, 4)?.try_into().ok()?),
        });
    }
    let chunk_count = usize::try_from(u32::from_le_bytes(take(&mut pos, 4)?.try_into().ok()?)).ok()?;
    let mut chunks = Vec::with_capacity(chunk_count.min((bytes.len().saturating_sub(pos)) / 12));
    for _ in 0..chunk_count {
        let first = i64::from_le_bytes(take(&mut pos, 8)?.try_into().ok()?);
        let chunk = dataset::closed::ClosedChunk::decode_bytes(bytes, &mut pos)?;
        chunks.push((first, Arc::new(chunk)));
    }
    (pos == bytes.len()).then_some(ShutChunks { chunks, coverage })
}

impl Buckets for FromReader<'_> {
    fn span(&self) -> Span {
        self.span
    }

    fn closed(&mut self, shift: u32, buckets: Range<i64>, going: &dyn Fn() -> bool) -> Result<Option<ShutChunks>, String> {
        if buckets.is_empty() {
            return Ok(Some(ShutChunks::default()));
        }
        let span = self.span;
        let start = |bucket: i64| i32::try_from(bucket_start(bucket, shift)).unwrap_or(i32::MAX).max(span.first());
        let through = start(buckets.end) - 1;
        let from = start(buckets.start);
        if !span.contains(from) {
            return Err(format!("{} asked a window outside its line", self.cells.instance));
        }
        let cache_key = (buckets.end - buckets.start >= 4)
            .then(|| self.on.told_in().map(|dir| (dir, shut_cache_key(self.on, &self.cells.instance, self.cells.series.descriptor.version, shift, &buckets))))
            .flatten();
        if let Some((dir, key)) = &cache_key
            && let Some(raw) = recorder_forms::local_cache::read_verified_blob(dir, "shut", key)
            && let Some(hit) = decode_shut_chunks(&raw)
        {
            self.on.counted(2, 0, 0);
            return Ok(Some(hit));
        }
        let Some(timeline) = self.timeline(from, through)? else { return Ok(None) };
        self.on.counted(2, 0, 0);
        if !going() {
            return Ok(None);
        }
        let chunks = chart_read::closed_chunks_of(span, from, &timeline, shift, buckets.clone(), true).map_err(|why| format!("{} could not be read: {why}", self.cells.instance))?;
        let range = buckets.clone();
        let coverage = coverages_of(&timeline, span, shift, buckets);
        let shut = ShutChunks { chunks, coverage };
        if let Some((dir, key)) = cache_key
            && key == shut_cache_key(self.on, &self.cells.instance, self.cells.series.descriptor.version, shift, &range)
            && let Some(encoded) = encode_shut_chunks(&shut)
        {
            recorder_forms::local_cache::write_verified_blob(&dir, "shut", &key, &encoded);
        }
        Ok(Some(shut))
    }

    fn hours(&mut self, from: i32, through: i32) -> Result<Walked, String> {
        let Some(timeline) = self.timeline(from, through)? else { return Err(format!("{} was cancelled", self.cells.instance)) };
        self.on.counted(2, 0, 0);
        let (first, hours, _) = chart_read::walked_of(&timeline, from, through);
        Ok(Walked { first, hours })
    }
}

pub fn log(on: &OnReader, decl: &'static Decl, registration: Registration, instance: &Instance, scope: &Scope, hour: i32, generation: &Generation, span: Span, prev: Option<&forms::LogCursor>) -> Result<(Charted, forms::LogCursor), Refusal> {
    let Some(log_ask) = scope.log.as_ref() else {
        return Err(refused(NOT_LIVE, format!("{instance} is a log, read as a page of its occurrences, and the view asked for no page")));
    };
    let ask = log_ask.ask();
    let form = forms::log_form(on.reader(), decl, registration, instance, on.facts()).map_err(refusal)?;
    let cursor = match &log_ask.feed_kinds {
        Some(kinds) => forms::feed_page_cached(on.reader(), on.line(), generation, &form, hour, (&ask, kinds), prev, Some(&|| on.told_in())),
        None => forms::page_with_cursor_shallow(on.reader(), on.line(), generation, &form, hour, &ask, prev, !log_ask.shallow),
    }.map_err(refusal)?;
    on.counted(4, 0, 0);
    let first = span.first();
    let window = Window::new(Base::Log(Box::new(cursor.page.clone())), first, hour, Vec::new());
    Ok((Charted { first, last: hour, shift: 0, slice: Slice { window, through: hour }, coverage: Vec::new() }, cursor))
}

pub fn history_window(
    on: &OnReader,
    registration: Registration,
    instance: &Instance,
    first: i32,
    end: i32,
    prev: Option<(Arc<Window>, forms::HistoryCursor)>,
    generation: &Generation,
) -> Result<(Arc<Window>, forms::HistoryCursor), Refusal> {
    let form = forms::span_form(on.reader(), registration, instance).map_err(refusal)?;
    if let Some((window, cursor)) = prev {
        let (cursor, delta) = forms::history_from(on.reader(), on.line(), generation, registration.name(), form, first, end, Some(cursor)).map_err(refusal)?;
        on.counted(2, 0, 0);
        let gains = delta.into_iter().map(|(hour, records)| (hour, Gain::History { hour, records })).collect();
        if window.extend(end, gains) {
            return Ok((window, cursor));
        }
    }
    let (cursor, gains) = forms::history_from(on.reader(), on.line(), generation, registration.name(), form, first, end, None).map_err(refusal)?;
    on.counted(2, 0, 0);
    let gains = gains.into_iter().map(|(hour, records)| (hour, Gain::History { hour, records })).collect();
    Ok((Window::new(Base::History { from: first }, first, end, gains), cursor))
}

fn light_of(kinds: &[&PieceKind], holders_first: bool) -> Option<Dark> {
    let dark = |kind: &PieceKind| match kind {
        PieceKind::Dark(dark) => Some(dark.clone()),
        PieceKind::Blind(status) => Some(Dark::Blind(Arc::from(dataset::fold::refusal_of(*status).as_str()))),
        PieceKind::Read(_) => None,
    };
    let holders = |kind: &PieceKind| match kind {
        PieceKind::Blind(status) => Some(Dark::Blind(Arc::from(dataset::fold::refused_as(dataset::fold::COUNTRIES_ARE, *status).as_str()))),
        other => dark(other),
    };
    let source = kinds.first().copied().and_then(dark);
    let Some(held) = kinds.get(1).copied() else { return source };
    if let Some(gap) = kinds.iter().filter_map(|kind| dark(kind)).find(|dark| matches!(dark, Dark::Gap(_))) {
        return Some(gap);
    }
    match holders_first {
        true => holders(held).or(source),
        false => source.or_else(|| holders(held)),
    }
}

fn unread(name: &str, why: &recording::Refusal) -> Refusal {
    refused(UNREADABLE, format!("{name} could not be read: {}", told(why)))
}

fn taken<T>(name: &str, answer: Result<T, recording::Refusal>) -> Result<T, Refusal> {
    answer.map_err(|why| match why {
        recording::Refusal::Cancelled => Refusal::Cancelled,
        recording::Refusal::Late => Refusal::Late,
        recording::Refusal::Superseded => Refusal::Superseded,
        other => unread(name, &other),
    })
}

fn position_of(lit: &[(recording::Stretch, Range<u64>)], stretch: recording::Stretch, row: u64) -> Option<u64> {
    let mut at = 0u64;
    for (held, rows) in lit {
        if *held == stretch && rows.contains(&row) {
            return Some(at + row - rows.start);
        }
        at += rows.end - rows.start;
    }
    None
}

pub(crate) struct RawLogCursor {
    pub hour: i32,
    pub page: dataset::log_read::Page,
    pub gaps: Vec<dataset::log::Run>,
    pub head: i32,
}

const RAW_SCANNED: u64 = 4096;
const RAW_FOLDED: usize = 32;

fn raw_births(on: &OnReader, registration: Registration, instance: &Instance, log: TableId, hours: &[i32], generation: &Generation) -> Result<Vec<(i32, Vec<dataset::log::Birth>)>, Refusal> {
    let (reader, line) = (on.reader(), on.line());
    let name = instance.to_string();
    let at = |hour: i32| recording::At { revision: reader.revision(), line: line.id, hour };
    on.declare(&[registration]);
    let mut batch = reader.batch(generation);
    batch.follow(recording::Follow::Own);
    let planned: Vec<_> = hours.iter().map(|&h| (h, batch.born(line, log, h..=h), back::Rows::fresh(&mut batch, &[(registration, instance)], on.facts(), back::place_run(reader, line, h).unwrap_or(recording::RunId(0)), &at(h)))).collect();
    let mut answers = batch.run(None);
    let mut out = Vec::with_capacity(planned.len());
    for (h, born, rows) in planned {
        let held: u64 = taken(&name, answers.take(born))?.stretches.iter().map(|(_, rows)| rows.end - rows.start).sum();
        let entries = taken(&name, rows.logged(&mut answers, reader, generation, on.facts()))?.into_iter().next().unwrap_or_else(|| Err(format!("{name} was not folded")));
        let entries = entries.map_err(|why| refused(UNREADABLE, format!("{name} could not be read at hour {h}: {why}")))?;
        let births: Vec<dataset::log::Birth> = entries
            .into_iter()
            .filter_map(|entry| match entry {
                dataset::log::Entry::Born(birth) => Some(birth),
                _ => None,
            })
            .collect();
        if births.len() as u64 != held {
            return Err(refused(UNREADABLE, format!("{name} bears {} occurrences at hour {h}, where {held} rows of its log were born", births.len())));
        }
        out.push((h, births));
    }
    on.counted(4, hours.len() as u64, hours.len() as u64);
    Ok(out)
}

fn raw_counted(on: &OnReader, name: &str, lit_hours: &[(i32, i32)], filter: &dataset::log::Filter, generation: &Generation) -> Result<Option<u64>, Refusal> {
    let [value] = filter.values() else { return Ok(None) };
    let (reader, line) = (on.reader(), on.line());
    let counts = recorder_forms::back::companion_of(reader, &format!("{name}{}", recorder_forms::COUNTS)).map_err(refusal)?.ok_or_else(|| refused(forms::FILTER_NOT_STORED, format!("{name} is read through a filter, and the recording keeps no count of its occurrences by the value filtered on")))?;
    let mut through: Vec<(recording::RunId, i32)> = Vec::new();
    for stretch in line.stretches.iter() {
        let Some(last) = lit_hours.iter().filter(|&&(first, last)| first <= stretch.last && last >= stretch.first).map(|&(_, last)| last.min(stretch.last)).max() else { continue };
        match through.iter_mut().find(|(run, _)| *run == stretch.run) {
            Some((_, held)) => *held = (*held).max(last),
            None => through.push((stretch.run, last)),
        }
    }
    let key = [recorder_forms::logs::count_key(filter.column, *value)];
    let column = ColumnId { table: TableId::Form(counts), field: Field::Value(recorder_forms::logs::COUNT) };
    let mut batch = reader.batch(generation);
    let slots: Vec<_> = through.iter().map(|&(_, last)| batch.column(&recording::At { revision: reader.revision(), line: line.id, hour: last }, column, Keys::Listed(&key))).collect();
    let mut answers = batch.run(None);
    let mut total = 0u64;
    for slot in slots {
        let held = taken(name, answers.take(slot))?;
        if let Some(count) = number(&held.values.get(key[0])) {
            total += u64::try_from(count).map_err(|_| refused(UNREADABLE, format!("{name} holds a negative count of its occurrences")))?;
        }
    }
    Ok(Some(total))
}

fn raw_division_event_matches(filter: &dataset::log::Filter, row: &recording::LogRow, cells: &[recording::Cell<'_>]) -> bool {
    static COLS: std::sync::OnceLock<(usize, usize)> = std::sync::OnceLock::new();
    let &(slot_col, killer_col) = COLS.get_or_init(|| {
        (
            dataset::fold::column(replay_data::rows::TableId::DivisionEvents, "slot"),
            dataset::fold::column(replay_data::rows::TableId::DivisionEvents, "killer_slot"),
        )
    });
    let slot_of = |col: usize| -> Option<u64> {
        let cell = cells.get(col)?;
        let val = number(cell)?;
        let slot = u32::try_from(val).ok()?;
        (slot != replay_data::rows::TagHolderRow::NONE).then(|| u64::from(slot))
    };
    let kind = (row.key >> 96) as u8;
    let class = u64::from(kind != replay_data::rows::DivisionEventRow::CREATED);
    match filter.column {
        4 => {
            let owner = slot_of(slot_col);
            let killer = slot_of(killer_col);
            filter.values().iter().any(|&v| owner == Some(v) || killer == Some(v))
        }
        10 => filter.values().contains(&class),
        11 => {
            let owner = slot_of(slot_col);
            let killer = slot_of(killer_col);
            filter.values().iter().any(|&v| owner.is_some_and(|s| s * 2 + class == v) || killer.is_some_and(|s| s * 2 + class == v))
        }
        _ => true,
    }
}

fn raw_filtered(on: &OnReader, registration: Registration, instance: &Instance, hour: i32, ask: &dataset::log_read::Ask, filter: Option<&dataset::log::Filter>, generation: &Generation, prev: Option<&RawLogCursor>) -> Result<RawLogCursor, Refusal> {
    let (reader, line) = (on.reader(), on.line());
    let name = instance.to_string();
    let inputs = registration.inputs();
    let source = inputs.last().map(|input| input.table).ok_or_else(|| refused(UNREADABLE, format!("{name} reads no table")))?;
    let held_by = dataset::fold::HOLDER_TABLES[0].table;
    let log = TableId::from(source);
    let mut tables = vec![(log, source)];
    if inputs.contains(&dataset::fold::HOLDER_TABLES[0]) {
        tables.push((TableId::from(held_by), held_by));
    }
    let head = line.stretches.first().map_or(hour, |stretch| stretch.first);
    let standings: Vec<Vec<Piece>> = tables.iter().map(|&(table, _)| taken(&name, on.standings(table, head, hour, generation)).map(|s| pieces_of(&s))).collect::<Result<_, _>>()?;
    let sets: Vec<&[Piece]> = standings.iter().map(Vec::as_slice).collect();
    let mut all_gaps: Vec<dataset::log::Run> = Vec::new();
    let mut lit_hours: Vec<(i32, i32)> = Vec::new();
    let loads = on.reader().loads(on.line());
    for (first, last, kinds) in &joint(&sets) {
        match light_of(kinds, true) {
            Some(dark) => dataset::log::dark_run(&mut all_gaps, *first, *last, dark, &loads),
            None => lit_hours.push((*first, *last)),
        }
    }
    let lit: Vec<(recording::Stretch, Range<u64>)> = {
        let mut batch = reader.batch(generation);
        batch.follow(recording::Follow::Own);
        let slots: Vec<_> = lit_hours.iter().map(|&(first, last)| batch.born(line, log, first..=last)).collect();
        let mut answers = batch.run(None);
        let mut out = Vec::new();
        for slot in slots {
            out.extend(taken(&name, answers.take(slot))?.stretches.into_iter().filter(|(_, rows)| rows.start < rows.end));
        }
        out
    };
    let counted = match filter.filter(|_| ask.sift.is_plain()) {
        Some(filter) => raw_counted(on, &name, &lit_hours, filter, generation)?,
        None => None,
    };
    let ordered = ask.sift.order.is_some();
    let mut every: Vec<(Option<dataset::log_sift::Key>, dataset::log::Occurrence)> = Vec::new();
    let page_of = |total: u64, rows: Vec<dataset::log_read::Row>| {
        let reaches_head = ordered || total.saturating_sub(ask.offset) <= u64::from(ask.limit);
        let from = if reaches_head { head } else { rows.last().map_or(hour, |row: &dataset::log_read::Row| row.occurrence.born) };
        let mut gaps = all_gaps.clone();
        gaps.retain(|run| run.last >= from);
        let light = gaps.last().filter(|run| run.last == hour).map(|run| run.dark.clone());
        dataset::log_read::Page { hour, ask: ask.clone(), total, bounded: !all_gaps.is_empty(), rows, gaps, light, cost: dataset::log_read::Cost::default() }
    };
    if let (Some(prev), Some(total)) = (prev, counted)
        && ask.offset == 0
        && prev.page.ask == *ask
        && hour >= prev.hour
        && total == prev.page.total
    {
        return Ok(RawLogCursor { hour, page: page_of(total, prev.page.rows.clone()), gaps: all_gaps.clone(), head });
    }
    let wanted = ask.offset..ask.offset + u64::from(ask.limit);
    let mut found: Vec<(u64, dataset::log::Occurrence)> = Vec::new();
    let mut rank = 0u64;
    let mut folded: BTreeSet<i32> = BTreeSet::new();
    let at = |hour: i32| recording::At { revision: reader.revision(), line: line.id, hour };
    let stop_at = counted.map(|total| wanted.end.min(total));
    'scan: for (stretch, rows) in lit.iter().rev() {
        let mut end = rows.end;
        while end > rows.start {
            if stop_at.is_some_and(|limit| rank >= limit) {
                break 'scan;
            }
            let start = end.saturating_sub(RAW_SCANNED).max(rows.start);
            let mut hours: Vec<i32> = {
                let mut batch = reader.batch(generation);
                batch.follow(recording::Follow::Own);
                let slot = batch.log(&at(stretch.last.min(hour)), log, start..end);
                let log_read = taken(&name, batch.run(None).take(slot))?;
                let filter_divisions = source == replay_data::rows::TableId::DivisionEvents && filter.is_some();
                if filter_divisions {
                    let f = filter.expect("filter checked");
                    let mut matched = Vec::new();
                    for idx in 0..log_read.rows.len() {
                        if let Some((row, cells)) = log_read.row(idx)
                            && !folded.contains(&row.born)
                            && raw_division_event_matches(f, row, cells)
                        {
                            matched.push(row.born);
                        }
                    }
                    matched
                } else {
                    log_read.rows.iter().map(|row| row.born).filter(|born| !folded.contains(born)).collect()
                }
            };
            hours.sort_unstable_by(|a, b| b.cmp(a));
            hours.dedup();
            for chunk in hours.chunks(RAW_FOLDED) {
                if stop_at.is_some_and(|limit| rank >= limit) {
                    break 'scan;
                }
                folded.extend(chunk.iter().copied());
                for (born, births) in raw_births(on, registration, instance, log, chunk, generation)? {
                    for birth in births.into_iter().rev() {
                        if !birth.matches(filter) || !ask.sift.admits(&birth.cells) {
                            continue;
                        }
                        if ordered {
                            every.push((ask.sift.key(&birth.cells), dataset::log::Occurrence::of(born, birth)));
                        } else if wanted.contains(&rank) {
                            found.push((rank, dataset::log::Occurrence::of(born, birth)));
                        }
                        rank += 1;
                    }
                }
            }
            end = start;
        }
    }
    let total = match counted {
        Some(total) if rank > total || (rank < wanted.end && rank != total) => return Err(refused(UNREADABLE, format!("{name}'s count of {total} occurrences by the value filtered on disagrees with the {rank} its log holds"))),
        Some(total) => total,
        None => rank,
    };
    let rows = if ordered {
        every.reverse();
        let admitted: Vec<(u64, Option<dataset::log_sift::Key>)> = every.iter().enumerate().map(|(source, (key, _))| (source as u64, key.clone())).collect();
        ask.sift.window(&admitted, ask.offset, ask.limit).into_iter().map(|(position, source)| dataset::log_read::Row { position, occurrence: every[source as usize].1.clone() }).collect()
    } else {
        found.into_iter().map(|(rank, occurrence)| dataset::log_read::Row { position: total - 1 - rank, occurrence }).collect()
    };
    Ok(RawLogCursor { hour, page: page_of(total, rows), gaps: all_gaps, head })
}

fn raw_page(on: &OnReader, registration: Registration, instance: &Instance, hour: i32, ask: &dataset::log_read::Ask, generation: &Generation, prev: Option<&RawLogCursor>) -> Result<RawLogCursor, Refusal> {
    if ask.filter.is_some() || !ask.sift.is_plain() {
        return raw_filtered(on, registration, instance, hour, ask, ask.filter.as_ref(), generation, prev);
    }
    let (reader, line) = (on.reader(), on.line());
    let name = instance.to_string();
    let inputs = registration.inputs();
    let source = inputs.last().map(|input| input.table).ok_or_else(|| refused(UNREADABLE, format!("{name} reads no table")))?;
    let held_by = dataset::fold::HOLDER_TABLES[0].table;
    let log = TableId::from(source);
    let mut tables = vec![(log, source)];
    if inputs.contains(&dataset::fold::HOLDER_TABLES[0]) {
        tables.push((TableId::from(held_by), held_by));
    }
    let head = line.stretches.first().map_or(hour, |stretch| stretch.first);
    let at = |hour: i32| recording::At { revision: reader.revision(), line: line.id, hour };
    if let Some(prev) = prev
        && ask.offset == 0
        && prev.page.ask == *ask
        && hour >= prev.hour
    {
        if hour == prev.hour {
            return Ok(RawLogCursor { hour: prev.hour, page: prev.page.clone(), gaps: prev.gaps.clone(), head: prev.head });
        }
        let delta_standings: Vec<Vec<Piece>> = tables.iter().map(|&(table, _)| taken(&name, on.standings(table, prev.hour + 1, hour, generation)).map(|s| pieces_of(&s))).collect::<Result<_, _>>()?;
        let sets: Vec<&[Piece]> = delta_standings.iter().map(Vec::as_slice).collect();
        let pieces = joint(&sets);
        let mut gaps = prev.gaps.clone();
        let mut lit_delta: Vec<(i32, i32)> = Vec::new();
        let loads = on.reader().loads(on.line());
        for (first, last, kinds) in &pieces {
            match light_of(kinds, true) {
                Some(dark) => dataset::log::dark_run(&mut gaps, *first, *last, dark, &loads),
                None => lit_delta.push((*first, *last)),
            }
        }
        let new_lit: Vec<(recording::Stretch, Range<u64>)> = if lit_delta.is_empty() {
            Vec::new()
        } else {
            let mut batch = reader.batch(generation);
            batch.follow(recording::Follow::Own);
            let slots: Vec<_> = lit_delta.iter().map(|&(first, last)| batch.born(line, log, first..=last)).collect();
            let mut answers = batch.run(None);
            let mut out = Vec::new();
            for slot in slots {
                out.extend(taken(&name, answers.take(slot))?.stretches.into_iter().filter(|(_, rows)| rows.start < rows.end));
            }
            out
        };
        let added_count: u64 = new_lit.iter().map(|(_, rows)| rows.end - rows.start).sum();
        if added_count == 0 {
            let mut page = prev.page.clone();
            page.hour = hour;
            page.bounded = !gaps.is_empty();
            let lo = page.total.saturating_sub(u64::from(ask.limit));
            let from = if lo == 0 { prev.head } else { page.rows.last().map_or(hour, |r| r.occurrence.born) };
            let mut shown_gaps = gaps.clone();
            shown_gaps.retain(|run| run.last >= from);
            page.light = shown_gaps.last().filter(|run| run.last == hour).map(|run| run.dark.clone());
            page.gaps = shown_gaps;
            return Ok(RawLogCursor { hour, page, gaps, head: prev.head });
        }
        let mut hours: Vec<i32> = Vec::new();
        {
            let mut batch = reader.batch(generation);
            batch.follow(recording::Follow::Own);
            let slots: Vec<_> = new_lit.iter().map(|(stretch, rows)| batch.log(&at(stretch.last.min(hour)), log, rows.clone())).collect();
            let mut answers = batch.run(None);
            for slot in slots {
                hours.extend(taken(&name, answers.take(slot))?.rows.iter().map(|row| row.born));
            }
        }
        hours.sort_unstable();
        hours.dedup();
        let total = prev.page.total + added_count;
        let limit = usize::try_from(ask.limit).unwrap_or(usize::MAX);
        let mut added_rows: Vec<(u64, dataset::log::Occurrence)> = Vec::new();
        if !hours.is_empty() {
            on.declare(&[registration]);
            let mut batch = reader.batch(generation);
            batch.follow(recording::Follow::Own);
            let planned: Vec<_> = hours.iter().map(|&h| (h, batch.born(line, log, h..=h), back::Rows::fresh(&mut batch, &[(registration, instance)], on.facts(), back::place_run(reader, line, h).unwrap_or(recording::RunId(0)), &at(h)))).collect();
            let mut answers = batch.run(None);
            for (h, born, rows) in planned {
                let births = taken(&name, answers.take(born))?;
                let Some((stretch, rows_born)) = births.stretches.into_iter().find(|(_, rows)| rows.start < rows.end) else {
                    return Err(refused(UNREADABLE, format!("{name} holds no row born at hour {h}, where a row of its page was born")));
                };
                let first = position_of(&new_lit, stretch, rows_born.start).ok_or_else(|| refused(UNREADABLE, format!("{name}'s rows born at hour {h} lie outside its lit hours")))?;
                let entries = taken(&name, rows.logged(&mut answers, reader, generation, on.facts()))?.into_iter().next().unwrap_or_else(|| Err(format!("{name} was not folded")));
                let entries = entries.map_err(|why| refused(UNREADABLE, format!("{name} could not be read at hour {h}: {why}")))?;
                let births: Vec<dataset::log::Birth> = entries
                    .into_iter()
                    .filter_map(|entry| match entry {
                        dataset::log::Entry::Born(birth) => Some(birth),
                        _ => None,
                    })
                    .collect();
                if births.len() as u64 != rows_born.end - rows_born.start {
                    return Err(refused(UNREADABLE, format!("{name} bears {} occurrences at hour {h}, where {} rows of its log were born", births.len(), rows_born.end - rows_born.start)));
                }
                for (i, birth) in births.into_iter().enumerate() {
                    added_rows.push((prev.page.total + first + i as u64, dataset::log::Occurrence::of(h, birth)));
                }
            }
        }
        added_rows.sort_by_key(|(pos, _)| *pos);
        let mut rows: Vec<dataset::log_read::Row> = added_rows.into_iter().rev().map(|(position, occurrence)| dataset::log_read::Row { position, occurrence }).collect();
        if rows.len() < limit {
            let need = limit - rows.len();
            rows.extend(prev.page.rows.iter().take(need).cloned());
        } else {
            rows.truncate(limit);
        }
        let lo = total.saturating_sub(u64::from(ask.limit));
        let from = if lo == 0 { prev.head } else { rows.last().map_or(hour, |r| r.occurrence.born) };
        let mut shown_gaps = gaps.clone();
        shown_gaps.retain(|run| run.last >= from);
        let light = shown_gaps.last().filter(|run| run.last == hour).map(|run| run.dark.clone());
        let page = dataset::log_read::Page { hour, ask: ask.clone(), total, bounded: !gaps.is_empty(), rows, gaps: shown_gaps, light, cost: dataset::log_read::Cost::default() };
        on.counted(4, hours.len() as u64, hours.len() as u64);
        return Ok(RawLogCursor { hour, page, gaps, head: prev.head });
    }
    let standings: Vec<Vec<Piece>> = tables.iter().map(|&(table, _)| taken(&name, on.standings(table, head, hour, generation)).map(|s| pieces_of(&s))).collect::<Result<_, _>>()?;
    let sets: Vec<&[Piece]> = standings.iter().map(Vec::as_slice).collect();
    let pieces = joint(&sets);
    let mut all_gaps: Vec<dataset::log::Run> = Vec::new();
    let mut lit: Vec<(i32, i32)> = Vec::new();
    let loads = on.reader().loads(on.line());
    for (first, last, kinds) in &pieces {
        match light_of(kinds, true) {
            Some(dark) => dataset::log::dark_run(&mut all_gaps, *first, *last, dark, &loads),
            None => lit.push((*first, *last)),
        }
    }
    let lit: Vec<(recording::Stretch, Range<u64>)> = {
        let mut batch = reader.batch(generation);
        batch.follow(recording::Follow::Own);
        let slots: Vec<_> = lit.iter().map(|&(first, last)| batch.born(line, log, first..=last)).collect();
        let mut answers = batch.run(None);
        let mut out = Vec::new();
        for slot in slots {
            out.extend(taken(&name, answers.take(slot))?.stretches.into_iter().filter(|(_, rows)| rows.start < rows.end));
        }
        out
    };
    let bounded = !all_gaps.is_empty();
    let total: u64 = lit.iter().map(|(_, rows)| rows.end - rows.start).sum();
    let hi = total.saturating_sub(ask.offset);
    let lo = hi.saturating_sub(u64::from(ask.limit));
    let mut wanted: Vec<(recording::Stretch, Range<u64>)> = Vec::new();
    let mut position = 0u64;
    for (stretch, rows) in &lit {
        let count = rows.end - rows.start;
        let (from, to) = (lo.max(position), hi.min(position + count));
        if from < to {
            wanted.push((*stretch, rows.start + (from - position)..rows.start + (to - position)));
        }
        position += count;
    }
    let mut hours: Vec<i32> = Vec::new();
    if !wanted.is_empty() {
        let mut batch = reader.batch(generation);
        batch.follow(recording::Follow::Own);
        let slots: Vec<_> = wanted.iter().map(|(stretch, rows)| batch.log(&at(stretch.last.min(hour)), log, rows.clone())).collect();
        let mut answers = batch.run(None);
        for slot in slots {
            hours.extend(taken(&name, answers.take(slot))?.rows.iter().map(|row| row.born));
        }
    }
    hours.sort_unstable();
    hours.dedup();
    let mut found: Vec<(u64, dataset::log::Occurrence)> = Vec::new();
    if !hours.is_empty() {
        on.declare(&[registration]);
        let mut batch = reader.batch(generation);
        batch.follow(recording::Follow::Own);
        let planned: Vec<_> = hours.iter().map(|&hour| (hour, batch.born(line, log, hour..=hour), back::Rows::fresh(&mut batch, &[(registration, instance)], on.facts(), back::place_run(reader, line, hour).unwrap_or(recording::RunId(0)), &at(hour)))).collect();
        let mut answers = batch.run(None);
        for (hour, born, rows) in planned {
            let births = taken(&name, answers.take(born))?;
            let Some((stretch, rows_born)) = births.stretches.into_iter().find(|(_, rows)| rows.start < rows.end) else {
                return Err(refused(UNREADABLE, format!("{name} holds no row born at hour {hour}, where a row of its page was born")));
            };
            let first = position_of(&lit, stretch, rows_born.start).ok_or_else(|| refused(UNREADABLE, format!("{name}'s rows born at hour {hour} lie outside its lit hours")))?;
            let entries = taken(&name, rows.logged(&mut answers, reader, generation, on.facts()))?.into_iter().next().unwrap_or_else(|| Err(format!("{name} was not folded")));
            let entries = entries.map_err(|why| refused(UNREADABLE, format!("{name} could not be read at hour {hour}: {why}")))?;
            let births: Vec<dataset::log::Birth> = entries
                .into_iter()
                .filter_map(|entry| match entry {
                    dataset::log::Entry::Born(birth) => Some(birth),
                    _ => None,
                })
                .collect();
            if births.len() as u64 != rows_born.end - rows_born.start {
                return Err(refused(UNREADABLE, format!("{name} bears {} occurrences at hour {hour}, where {} rows of its log were born", births.len(), rows_born.end - rows_born.start)));
            }
            for (at, birth) in births.into_iter().enumerate() {
                let position = first + at as u64;
                if (lo..hi).contains(&position) {
                    found.push((position, dataset::log::Occurrence::of(hour, birth)));
                }
            }
        }
    }
    found.sort_by_key(|(position, _)| *position);
    let from = if lo == 0 { head } else { found.first().map_or(hour, |(_, occurrence)| occurrence.born) };
    let mut gaps = all_gaps.clone();
    gaps.retain(|run| run.last >= from);
    let light = gaps.last().filter(|run| run.last == hour).map(|run| run.dark.clone());
    let rows = found.into_iter().rev().map(|(position, occurrence)| dataset::log_read::Row { position, occurrence }).collect();
    on.counted(4, hours.len() as u64, hours.len() as u64);
    let page = dataset::log_read::Page { hour, ask: ask.clone(), total, bounded, rows, gaps, light, cost: dataset::log_read::Cost::default() };
    Ok(RawLogCursor { hour, page, gaps: all_gaps, head })
}

pub(crate) fn raw_log(on: &OnReader, registration: Registration, instance: &Instance, scope: &Scope, hour: i32, generation: &Generation, span: Span, prev: Option<&RawLogCursor>) -> Result<(Charted, RawLogCursor), Refusal> {
    let Some(ask) = scope.log.as_ref().map(views::LogAsk::ask) else {
        return Err(refused(NOT_LIVE, format!("{instance} is a log, read as a page of its occurrences, and the view asked for no page")));
    };
    let cursor = raw_page(on, registration, instance, hour, &ask, generation, prev)?;
    let first = span.first();
    let window = Window::new(Base::Log(Box::new(cursor.page.clone())), first, hour, Vec::new());
    Ok((Charted { first, last: hour, shift: 0, slice: Slice { window, through: hour }, coverage: Vec::new() }, cursor))
}

pub(crate) struct FromSeriesRows<'a> {
    pub on: &'a OnReader,
    pub registration: Registration,
    pub instance: &'a Instance,
    pub span: Span,
    pub warmup: i32,
    pub generation: &'a Generation,
    pub expected: u64,
}

impl FromSeriesRows<'_> {
    fn timeline(&self, from: i32, through: i32) -> Result<Option<Vec<(i32, Vec<(u64, Held)>)>>, String> {
        match recorder_forms::series_rows::timeline_with_warmup(
            self.on.reader(),
            self.on.line(),
            self.generation,
            self.registration,
            self.instance,
            self.on.facts(),
            from,
            through,
            self.warmup,
            self.expected,
        ) {
            Ok(out) => Ok(out),
            Err(recording::Refusal::Cancelled | recording::Refusal::Late | recording::Refusal::Superseded) => Ok(None),
            Err(other) => Err(format!("{} could not be read: {}", self.instance, told(&other))),
        }
    }
}

impl Buckets for FromSeriesRows<'_> {
    fn span(&self) -> Span {
        self.span
    }

    fn closed(&mut self, shift: u32, buckets: Range<i64>, going: &dyn Fn() -> bool) -> Result<Option<ShutChunks>, String> {
        if buckets.is_empty() {
            return Ok(Some(ShutChunks::default()));
        }
        let span = self.span;
        let start = |bucket: i64| i32::try_from(bucket_start(bucket, shift)).unwrap_or(i32::MAX).max(span.first());
        let through = start(buckets.end) - 1;
        let from = start(buckets.start);
        if !span.contains(from) {
            return Err(format!("{} asked a window outside its line", self.instance));
        }
        let cache_key = (buckets.end - buckets.start >= 4)
            .then(|| self.on.told_in().map(|dir| (dir, shut_cache_key(self.on, self.instance, recorder_forms::version_of_dataset(self.registration), shift, &buckets))))
            .flatten();
        if let Some((dir, key)) = &cache_key
            && let Some(raw) = recorder_forms::local_cache::read_verified_blob(dir, "shut", key)
            && let Some(hit) = decode_shut_chunks(&raw)
        {
            self.on.counted(2, 0, 0);
            return Ok(Some(hit));
        }
        let Some(timeline) = self.timeline(from, through)? else {
            return Ok(None);
        };
        self.on.counted(2, 0, 0);
        if !going() {
            return Ok(None);
        }
        let chunks = chart_read::closed_chunks_of(span, from, &timeline, shift, buckets.clone(), true).map_err(|why| format!("{} could not be read: {why}", self.instance))?;
        let range = buckets.clone();
        let coverage = coverages_of(&timeline, span, shift, buckets);
        let shut = ShutChunks { chunks, coverage };
        if let Some((dir, key)) = cache_key
            && key == shut_cache_key(self.on, self.instance, recorder_forms::version_of_dataset(self.registration), shift, &range)
            && let Some(encoded) = encode_shut_chunks(&shut)
        {
            recorder_forms::local_cache::write_verified_blob(&dir, "shut", &key, &encoded);
        }
        Ok(Some(shut))
    }

    fn hours(&mut self, from: i32, through: i32) -> Result<Walked, String> {
        let Some(timeline) = self.timeline(from, through)? else {
            return Err(format!("{} was cancelled", self.instance));
        };
        self.on.counted(2, 0, 0);
        let (first, hours, _) = chart_read::walked_of(&timeline, from, through);
        Ok(Walked { first, hours })
    }
}

pub(crate) fn battle_details_log(on: &OnReader, registration: Registration, instance: &Instance, scope: &Scope, hour: i32, generation: &Generation, span: Span) -> Result<Charted, Refusal> {
    let Some(ask) = scope.log.as_ref().map(views::LogAsk::ask) else {
        return Err(refused(NOT_LIVE, format!("{instance} is a log, read as a page of its occurrences, and the view asked for no page")));
    };
    let page = recorder_forms::battle_details::page(on.reader(), on.line(), generation, registration, instance, on.facts(), hour, &ask).map_err(refusal)?;
    on.counted(4, 0, 0);
    let first = span.first();
    let window = Window::new(Base::Log(Box::new(page)), first, hour, Vec::new());
    Ok(Charted { first, last: hour, shift: 0, slice: Slice { window, through: hour }, coverage: Vec::new() })
}
