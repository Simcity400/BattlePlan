use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::sync::Arc;

use dataset::chart_read::{self, Changes};
use dataset::country_series::{CountrySeries, Key, Part, Said};
use dataset::fold::{Holding, Seed};
use dataset::level::{Held, RECORDED, bucket_start};
use dataset::live::Walked;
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
use crate::windows::{Buckets, Charted, Coverage, Kind as PieceKind, Piece, Shut, pieces_of, shape, shown};

pub const OUTPUT_NOT_STORED: &str = "stream output not stored";
pub const NOT_OVER_TIME: &str = "not held over time";

fn refused(name: &'static str, detail: String) -> Refusal {
    Refusal::Refused { name, detail: Arc::from(detail) }
}

pub(crate) enum Windowed {
    Walked(&'static dataset::Dataset),
    Chart(CountrySeries),
    Form(Registration),
    Log(&'static Decl, Registration),
    Raw(Registration),
    Spans(Registration),
}

fn celled(registration: Registration, series: Option<CountrySeries>) -> Option<CountrySeries> {
    let (Registration::Stream(dataset), Some(series)) = (registration, series) else { return None };
    (std::ptr::eq(series.descriptor, dataset.descriptor) && dataset.kind == Kind::Series && dataset.seed == Seed::HourBefore).then_some(series)
}

pub(crate) fn windowed(registered: fn(&str) -> Option<Registration>, series: SeriesOf, instance: &Instance, scope: &Scope) -> Result<Windowed, Refusal> {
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
            (Some(Kind::Series), None) => Ok(Windowed::Form(registration)),
            (Some(Kind::History | Kind::Series), Some(_)) => Err(refused(NOT_LIVE, format!("{instance} is not a log, and the view asked for a page of one"))),
            (None, None) if registration.streams() == Some(Kind::Series) => Ok(Windowed::Form(registration)),
            (None, _) => Err(refused(NOT_LIVE, format!("{instance} is read at an hour, not as a window"))),
        },
        Route::Rows => match celled(registration, series(instance)).filter(|_| scope.log.is_none()) {
            Some(series) => Ok(Windowed::Chart(series)),
            None => match (stream, recorder_forms::decl::written_of(name), &scope.log) {
                (Some(Kind::Series), Some(_), None) => Ok(Windowed::Form(registration)),
                (Some(Kind::History), Some(_), None) => Ok(Windowed::Spans(registration)),
                (Some(Kind::Log), Some(decl), Some(ask)) if matches!(decl.shape, recorder_forms::decl::Shape::Counts) => match ask.filter {
                    Some(_) => Err(refused(forms::FILTER_NOT_STORED, format!("{instance} is read through a filter, and the recording keeps no count of a log's occurrences by the value filtered on"))),
                    None => Ok(Windowed::Raw(registration)),
                },
                (Some(Kind::Log), Some(decl), Some(_)) => {
                    back::names_resolve(decl, registration).map_err(refusal)?;
                    Ok(Windowed::Log(decl, registration))
                }
                (Some(Kind::Log), _, None) => Err(refused(NOT_LIVE, format!("{instance} is a log, read as a page of its occurrences, and the view asked for no page"))),
                (Some(Kind::History | Kind::Series), Some(_), Some(_)) => Err(refused(NOT_LIVE, format!("{instance} is not a log, and the view asked for a page of one"))),
                (Some(_), _, _) => Err(refused(
                    OUTPUT_NOT_STORED,
                    format!("{instance} is charted from its stream's output, which the recording does not store, so its windows are not read from this recording format"),
                )),
                (None, _, None) if registration.chain() && registration.streams() == Some(Kind::Series) => Ok(Windowed::Form(registration)),
                (None, _, _) => Err(refused(NOT_LIVE, format!("{instance} is not read live as a window"))),
            },
        },
    }
}

pub(crate) fn series_form(on: &OnReader, registration: Registration, instance: &Instance) -> Result<(FormId, String), Refusal> {
    forms::series_form(on.reader(), registration, instance).map_err(|why| match registration.chain() {
        true => refused(NOT_OVER_TIME, format!("{instance} is not read live as a window: the recording stores no chart series for this table")),
        false => refusal(why),
    })
}

pub(crate) struct FromForm<'a> {
    pub on: &'a OnReader,
    pub name: String,
    pub form: FormId,
    pub generation: &'a Generation,
    pub span: Span,
}

fn coverage_of(timeline: &Changes, first: i32, last: i32) -> Coverage {
    let mut coverage = Coverage { hours: u32::try_from(i64::from(last) - i64::from(first) + 1).unwrap_or(0), ..Coverage::default() };
    let mut count = |from: i32, to: i32, held: &Held| {
        let (lo, hi) = (from.max(first), to.min(last));
        if lo > hi {
            return;
        }
        let hours = u32::try_from(i64::from(hi) - i64::from(lo) + 1).unwrap_or(0);
        match held {
            Held::Dark(Dark::Gap(_)) => coverage.gap += hours,
            Held::Dark(Dark::Blind(_)) => coverage.unrecorded += hours,
            _ => coverage.recorded += hours,
        }
    };
    let mut light: Option<(i32, &Held)> = None;
    for (hour, changes) in timeline {
        if *hour > last {
            break;
        }
        if let Some((_, now)) = changes.iter().find(|(key, _)| *key == RECORDED) {
            if let Some((since, was)) = light {
                count(since, hour - 1, was);
            }
            light = Some((*hour, now));
        }
    }
    if let Some((since, was)) = light {
        count(since, last, was);
    }
    coverage
}

impl FromForm<'_> {
    fn timeline(&self, from: i32, through: i32) -> Result<Option<Vec<(i32, Vec<(u64, Held)>)>>, String> {
        match forms::series_timeline(self.on.reader(), self.on.line(), self.generation, &self.name, self.form, from, through) {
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

    fn closed(&mut self, shift: u32, buckets: Range<i64>, going: &dyn Fn() -> bool) -> Result<Option<Vec<Shut>>, String> {
        if buckets.is_empty() {
            return Ok(Some(Vec::new()));
        }
        let span = self.span;
        let start = |bucket: i64| i32::try_from(bucket_start(bucket, shift)).unwrap_or(i32::MAX).max(span.first());
        let through = start(buckets.end) - 1;
        let from = chart_read::chunk_first(span, start(buckets.start)).ok_or_else(|| format!("{} asked a window outside its line", self.name))?;
        let Some(timeline) = self.timeline(from, through)? else { return Ok(None) };
        self.on.counted(2, 0, 0);
        if !going() {
            return Ok(None);
        }
        let closed = chart_read::closed_of(span, from, &timeline, shift, buckets.clone()).map_err(|why| format!("{} could not be read: {why}", self.name))?;
        Ok(Some(closed.into_iter().zip(buckets).map(|(read, bucket)| (shown(read), coverage_of(&timeline, start(bucket), start(bucket + 1) - 1))).collect()))
    }

    fn hours(&mut self, from: i32, through: i32) -> Result<Walked, String> {
        let Some(timeline) = self.timeline(from, through)? else { return Err(format!("{} was cancelled", self.name)) };
        self.on.counted(2, 0, 0);
        let (first, hours, state) = chart_read::walked_of(&timeline, from, through);
        Ok(Walked { first, hours, state, standing: recording::Standing::Complete })
    }
}

pub(crate) struct FromWalk<'a> {
    pub on: &'a OnReader,
    pub dataset: &'static dataset::Dataset,
    pub instance: &'a Instance,
    pub span: Span,
}

impl FromWalk<'_> {
    fn timeline(&self, from: i32, through: i32) -> Result<Vec<(i32, Vec<(u64, Held)>)>, String> {
        let through = match self.on.reached(through) {
            Ok(()) => through,
            Err(crate::live::Refusal::Beyond { through: reached }) => reached.max(from - 1),
            Err(_) => through,
        };
        self.on.walks().timeline(self.dataset, self.instance, self.on.facts(), &self.on.stretches(), from, through)
    }
}

impl Buckets for FromWalk<'_> {
    fn span(&self) -> Span {
        self.span
    }

    fn closed(&mut self, shift: u32, buckets: Range<i64>, going: &dyn Fn() -> bool) -> Result<Option<Vec<Shut>>, String> {
        if buckets.is_empty() {
            return Ok(Some(Vec::new()));
        }
        let span = self.span;
        let start = |bucket: i64| i32::try_from(bucket_start(bucket, shift)).unwrap_or(i32::MAX).max(span.first());
        let through = start(buckets.end) - 1;
        let from = chart_read::chunk_first(span, start(buckets.start)).ok_or_else(|| format!("{} asked a window outside its line", self.instance))?;
        let timeline = self.timeline(from, through)?;
        if !going() {
            return Ok(None);
        }
        let closed = chart_read::closed_of(span, from, &timeline, shift, buckets.clone()).map_err(|why| format!("{} could not be read: {why}", self.instance))?;
        Ok(Some(closed.into_iter().zip(buckets).map(|(read, bucket)| (shown(read), coverage_of(&timeline, start(bucket), start(bucket + 1) - 1))).collect()))
    }

    fn hours(&mut self, from: i32, through: i32) -> Result<Walked, String> {
        let timeline = self.timeline(from, through)?;
        let (first, hours, state) = chart_read::walked_of(&timeline, from, through);
        Ok(Walked { first, hours, state, standing: recording::Standing::Complete })
    }
}

pub(crate) struct FromReader<'a> {
    pub on: &'a OnReader,
    pub cells: Cells,
    pub generation: &'a Generation,
    pub span: Span,
}

pub(crate) struct Cells {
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
        let row = self.row(key);
        if let Some(cells) = self.rows.get_mut(&row) {
            cells[field] = number(cell);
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
        let series = self.cells.series;
        for part in 0..series.parts.len() {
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

enum Change {
    Holder(u128, bool),
    Alive(u128, bool),
    Value(u128, usize, recording::Cell<'static>),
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
    fn timeline(&self, from: i32, through: i32) -> Result<Option<Vec<(i32, Vec<(u64, Held)>)>>, String> {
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
        let standings = {
            let mut batch = reader.batch(self.generation);
            let slots: Vec<_> = tables.iter().map(|&(table, _)| batch.standings(line, table, from..=through)).collect();
            let mut answers = batch.run(None);
            let mut out = Vec::with_capacity(slots.len());
            for (slot, &(_, table)) in slots.into_iter().zip(&tables) {
                match answers.take(slot) {
                    Ok(standings) => out.push(pieces_of(&standings, table)),
                    Err(why) => return refused(why),
                }
            }
            out
        };
        let sets: Vec<&[Piece]> = standings.iter().map(Vec::as_slice).collect();
        let pieces = joint(&sets);
        let column = |table: TableId, field: Field| ColumnId { table, field };
        let mut batch = reader.batch(self.generation);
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
        let mut slots: BTreeSet<u32> = BTreeSet::new();
        for ((first, _, kinds), asked) in pieces.iter().zip(planned) {
            let Some((alive, values, held, moves)) = asked else {
                if let Some(dark) = light_of(kinds, cells.series.holders_first) {
                    timeline.whole(*first, BTreeMap::from([(RECORDED, Held::Dark(dark))]));
                }
                continue;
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
                for (key, _) in held.keys.iter() {
                    state.holding.keyed(key, true, &mut slots);
                }
                slots.clear();
            }
            timeline.whole(*first, state.whole());
            let Some((asked, held)) = moves else { continue };
            changes.clear();
            for (at, slot) in asked.into_iter().enumerate() {
                match answers.take(slot) {
                    Ok(recording::Moves::Set(set)) => changes.extend(set.into_iter().map(|(hour, key, cell)| match at {
                        0 => (hour, Change::Alive(key, !matches!(cell, recording::Cell::Absent))),
                        _ => (hour, Change::Value(key, at - 1, cell)),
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
            changes.sort_by_key(|(hour, change)| {
                (*hour, match change {
                    Change::Holder(..) => 0,
                    Change::Alive(..) => 1,
                    Change::Value(..) => 2,
                })
            });
            let mut next = 0;
            while next < changes.len() {
                let hour = changes[next].0;
                moved.clear();
                slots.clear();
                let mut rows: Vec<u128> = Vec::new();
                while next < changes.len() && changes[next].0 == hour {
                    match &changes[next].1 {
                        Change::Holder(key, alive) => state.holding.keyed(*key, *alive, &mut slots),
                        Change::Alive(key, alive) => {
                            state.put(*key, *alive);
                            rows.push(state.row(*key));
                        }
                        Change::Value(key, field, cell) => {
                            state.set(*key, *field, cell);
                            rows.push(state.row(*key));
                        }
                    }
                    next += 1;
                }
                rows.sort_unstable();
                rows.dedup();
                match cells.series.key {
                    Key::Slot => {
                        for row in rows {
                            state.lines(row, Some(row), &mut moved);
                        }
                    }
                    Key::Object => {
                        for row in rows {
                            slots.extend(state.holding.slots_of_id(row as u32));
                        }
                        for slot in std::mem::take(&mut slots) {
                            state.slot(slot, &mut moved);
                        }
                    }
                }
                timeline.put(hour, std::mem::take(&mut moved));
            }
        }
        Ok(Some(timeline.finish()))
    }
}

impl Buckets for FromReader<'_> {
    fn span(&self) -> Span {
        self.span
    }

    fn closed(&mut self, shift: u32, buckets: Range<i64>, going: &dyn Fn() -> bool) -> Result<Option<Vec<Shut>>, String> {
        if buckets.is_empty() {
            return Ok(Some(Vec::new()));
        }
        let (span, instance) = (self.span, &self.cells.instance);
        let start = |bucket: i64| i32::try_from(bucket_start(bucket, shift)).unwrap_or(i32::MAX).max(span.first());
        let through = start(buckets.end) - 1;
        let from = chart_read::chunk_first(span, start(buckets.start)).ok_or_else(|| format!("{instance} asked a window outside its line"))?;
        let Some(timeline) = self.timeline(from, through)? else { return Ok(None) };
        self.on.counted(2, 0, 0);
        if !going() {
            return Ok(None);
        }
        let closed = chart_read::closed_of(span, from, &timeline, shift, buckets.clone()).map_err(|why| format!("{instance} could not be read: {why}"))?;
        Ok(Some(closed.into_iter().zip(buckets).map(|(read, bucket)| (shown(read), coverage_of(&timeline, start(bucket), start(bucket + 1) - 1))).collect()))
    }

    fn hours(&mut self, from: i32, through: i32) -> Result<Walked, String> {
        let Some(timeline) = self.timeline(from, through)? else { return Err(format!("{} was cancelled", self.cells.instance)) };
        self.on.counted(2, 0, 0);
        let (first, hours, state) = chart_read::walked_of(&timeline, from, through);
        Ok(Walked { first, hours, state, standing: recording::Standing::Complete })
    }
}

pub(crate) fn log(on: &OnReader, decl: &'static Decl, registration: Registration, instance: &Instance, scope: &Scope, hour: i32, generation: &Generation, span: Span) -> Result<Charted, Refusal> {
    let Some(ask) = scope.log.as_ref().map(views::LogAsk::ask) else {
        return Err(refused(NOT_LIVE, format!("{instance} is a log, read as a page of its occurrences, and the view asked for no page")));
    };
    let form = forms::log_form(on.reader(), decl, registration, instance, on.facts()).map_err(refusal)?;
    let page = forms::page(on.reader(), on.line(), generation, &form, hour, &ask).map_err(refusal)?;
    on.counted(4, 0, 0);
    let first = span.first();
    let window = Window::new(Base::Log(Box::new(page)), first, hour, Vec::new());
    Ok(Charted { first, last: hour, shift: 0, slice: Slice { window, through: hour }, coverage: Vec::new() })
}

pub(crate) fn history(on: &OnReader, registration: Registration, instance: &Instance, scope: &Scope, hour: i32, generation: &Generation, span: Span) -> Result<Charted, Refusal> {
    let (first, last, shift) = shape(span, scope, hour);
    let form = forms::span_form(on.reader(), registration, instance).map_err(refusal)?;
    let gains = forms::history(on.reader(), on.line(), generation, registration.name(), form, first, last).map_err(refusal)?;
    on.counted(2, 0, 0);
    let gains = gains.into_iter().map(|(hour, records)| (hour, Gain::History { hour, records })).collect();
    let window = Window::new(Base::History { from: first }, first, last, gains);
    Ok(Charted { first, last, shift, slice: Slice { window, through: last }, coverage: Vec::new() })
}

fn light_of(kinds: &[&PieceKind], holders_first: bool) -> Option<Dark> {
    let dark = |kind: &PieceKind| match kind {
        PieceKind::Dark(dark) => Some(dark.clone()),
        PieceKind::Read(_) => None,
    };
    let holders = |kind: &PieceKind| {
        dark(kind).map(|dark| match dark {
            Dark::Blind(why) => Dark::Blind(Arc::from(Holding::refusal(&why))),
            gap => gap,
        })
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

fn raw_page(on: &OnReader, registration: Registration, instance: &Instance, hour: i32, ask: &dataset::log_read::Ask, generation: &Generation) -> Result<dataset::log_read::Page, Refusal> {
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
    let standings = {
        let mut batch = reader.batch(generation);
        let slots: Vec<_> = tables.iter().map(|&(table, _)| batch.standings(line, table, head..=hour)).collect();
        let mut answers = batch.run(None);
        slots.into_iter().zip(&tables).map(|(slot, &(_, table))| taken(&name, answers.take(slot)).map(|standings| pieces_of(&standings, table))).collect::<Result<Vec<_>, _>>()?
    };
    let sets: Vec<&[Piece]> = standings.iter().map(Vec::as_slice).collect();
    let pieces = joint(&sets);
    let mut gaps: Vec<dataset::log::Run> = Vec::new();
    let mut lit: Vec<(i32, i32)> = Vec::new();
    for (first, last, kinds) in &pieces {
        match light_of(kinds, true) {
            Some(dark) => match gaps.last_mut() {
                Some(held) if held.last + 1 == *first && held.dark == dark => held.last = *last,
                _ => gaps.push(dataset::log::Run { first: *first, last: *last, dark }),
            },
            None => lit.push((*first, *last)),
        }
    }
    let lit: Vec<(recording::Stretch, Range<u64>)> = {
        let mut batch = reader.batch(generation);
        let slots: Vec<_> = lit.iter().map(|&(first, last)| batch.born(line, log, first..=last)).collect();
        let mut answers = batch.run(None);
        let mut out = Vec::new();
        for slot in slots {
            out.extend(taken(&name, answers.take(slot))?.stretches.into_iter().filter(|(_, rows)| rows.start < rows.end));
        }
        out
    };
    let bounded = !gaps.is_empty();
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
    gaps.retain(|run| run.last >= from);
    let light = gaps.last().filter(|run| run.last == hour).map(|run| run.dark.clone());
    let rows = found.into_iter().rev().map(|(position, occurrence)| dataset::log_read::Row { position, occurrence }).collect();
    on.counted(4, hours.len() as u64, hours.len() as u64);
    Ok(dataset::log_read::Page { hour, ask: ask.clone(), total, bounded, rows, gaps, light, cost: dataset::log_read::Cost::default() })
}

pub(crate) fn raw_log(on: &OnReader, registration: Registration, instance: &Instance, scope: &Scope, hour: i32, generation: &Generation, span: Span) -> Result<Charted, Refusal> {
    let Some(ask) = scope.log.as_ref().map(views::LogAsk::ask) else {
        return Err(refused(NOT_LIVE, format!("{instance} is a log, read as a page of its occurrences, and the view asked for no page")));
    };
    let page = raw_page(on, registration, instance, hour, &ask, generation)?;
    let first = span.first();
    let window = Window::new(Base::Log(Box::new(page)), first, hour, Vec::new());
    Ok(Charted { first, last: hour, shift: 0, slice: Slice { window, through: hour }, coverage: Vec::new() })
}
