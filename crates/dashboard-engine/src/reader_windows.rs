use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use dataset::country_series::CountrySeries;
use dataset::chart_read::{self, Changes};
use dataset::level::{Held, RECORDED, bucket_start};
use dataset::live::Walked;
use dataset::stream::{Dark, Kind, StreamDataset};
use dataset::{Instance, Registration};
use recorder_forms::back::{self, Route};
use recorder_forms::decl::Decl;
use recorder_forms::windows::{self as forms, Timeline};
use recording::{ColumnId, Field, FormId, Keys, TableId};
use timeline::Span;
use views::{Base, Gain, Scope, Slice, Window};

use crate::live::{Generation, NOT_LIVE, Refusal, SeriesOf};
use crate::on_reader::{OnReader, refusal};
use crate::windows::{Buckets, Charted, Coverage, Kind as PieceKind, Series, Shut, pieces_of, shape, shown};

pub const OUTPUT_NOT_STORED: &str = "stream output not stored";

fn refused(name: &'static str, detail: String) -> Refusal {
    Refusal::Refused { name, detail: Arc::from(detail) }
}

pub(crate) enum Windowed {
    Chart(&'static StreamDataset, CountrySeries),
    Form(Registration),
    Log(&'static Decl, Registration),
    Spans(Registration),
}

pub(crate) fn windowed(registered: fn(&str) -> Option<Registration>, series: SeriesOf, instance: &Instance, scope: &Scope) -> Result<Windowed, Refusal> {
    let name = instance.name();
    let Some(registration) = registered(name) else {
        return Err(refused(NOT_LIVE, format!("{instance} is not read live as a window")));
    };
    let stream = registration.streams().filter(|_| !registration.chain());
    match back::route(registration) {
        Route::Unwritten(why) => Err(refusal(back::unwritten(registration, why))),
        Route::Form(decl) => match (stream, &scope.log) {
            (Some(Kind::Log), Some(ask)) => {
                back::names_resolve(decl, registration).map_err(refusal)?;
                match ask.filter {
                    Some(_) => Err(refused(forms::FILTER_NOT_STORED, format!("{instance} is read through a filter, and the recording keeps no count of a log's occurrences by the value filtered on"))),
                    None => Ok(Windowed::Log(decl, registration)),
                }
            }
            (Some(Kind::Log), None) => Err(refused(NOT_LIVE, format!("{instance} is a log, read as a page of its occurrences, and the view asked for no page"))),
            (Some(Kind::History), None) => Ok(Windowed::Spans(registration)),
            (Some(Kind::Series), None) => Ok(Windowed::Form(registration)),
            (Some(Kind::History | Kind::Series), Some(_)) => Err(refused(NOT_LIVE, format!("{instance} is not a log, and the view asked for a page of one"))),
            (None, _) => Err(refused(NOT_LIVE, format!("{instance} is read at an hour, not as a window"))),
        },
        Route::Rows => match dataset::live::charted(registration, series(instance)).filter(|_| scope.log.is_none()) {
            Some((stream, series)) => Ok(Windowed::Chart(stream, series)),
            None => match (stream, recorder_forms::decl::written_of(name), &scope.log) {
                (Some(Kind::Series), Some(_), None) => Ok(Windowed::Form(registration)),
                (Some(Kind::History), Some(_), None) => Ok(Windowed::Spans(registration)),
                (Some(Kind::Log), Some(decl), Some(ask)) => {
                    back::names_resolve(decl, registration).map_err(refusal)?;
                    match ask.filter {
                        Some(_) => Err(refused(forms::FILTER_NOT_STORED, format!("{instance} is read through a filter, and the recording keeps no count of a log's occurrences by the value filtered on"))),
                        None => Ok(Windowed::Log(decl, registration)),
                    }
                }
                (Some(Kind::Log), _, None) => Err(refused(NOT_LIVE, format!("{instance} is a log, read as a page of its occurrences, and the view asked for no page"))),
                (Some(Kind::History | Kind::Series), Some(_), Some(_)) => Err(refused(NOT_LIVE, format!("{instance} is not a log, and the view asked for a page of one"))),
                (Some(_), _, _) => Err(refused(
                    OUTPUT_NOT_STORED,
                    format!("{instance} is charted from its stream's output, which the recording does not store, so its windows are not read from this recording format"),
                )),
                (None, _, _) => Err(refused(NOT_LIVE, format!("{instance} is not read live as a window"))),
            },
        },
    }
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
            Err(recording::Refusal::Cancelled | recording::Refusal::Late) => Ok(None),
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

pub(crate) struct FromReader<'a> {
    pub on: &'a OnReader,
    pub series: &'a Series,
    pub generation: &'a Generation,
    pub span: Span,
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

impl FromReader<'_> {
    fn column(&self) -> Result<ColumnId, String> {
        let field = u16::try_from(self.series.source).map_err(|_| format!("{} charts a column this format cannot name", self.series.instance))?;
        Ok(ColumnId { table: TableId::from(self.series.table), field: Field::Value(field) })
    }

    fn held(&self, cell: &recording::Cell<'_>) -> Held {
        match number(cell) {
            Some(value) => Held::Value(value),
            None => Held::Missing(Arc::clone(&self.series.unrecorded)),
        }
    }

    fn timeline(&self, from: i32, through: i32) -> Result<Option<Vec<(i32, Vec<(u64, Held)>)>>, String> {
        let (on, series) = (self.on, self.series);
        let unreadable = |why: &recording::Refusal| format!("{} could not be read: {}", series.instance, told(why));
        let (reader, line) = (on.reader(), on.line());
        let column = self.column()?;
        let at = |hour: i32| recording::At { revision: reader.revision(), line: line.id, hour };
        let standings = {
            let mut batch = reader.batch(self.generation);
            let slot = batch.standings(line, column.table, from..=through);
            batch.run(None).take(slot)
        };
        let standings = match standings {
            Ok(standings) => standings,
            Err(recording::Refusal::Cancelled | recording::Refusal::Late) => return Ok(None),
            Err(other) => return Err(unreadable(&other)),
        };
        let pieces = pieces_of(&standings, series.table);
        let alive = ColumnId { table: column.table, field: Field::Alive };
        let mut batch = reader.batch(self.generation);
        let planned: Vec<_> = pieces
            .iter()
            .map(|piece| {
                matches!(piece.kind, PieceKind::Read(_)).then(|| {
                    let (first, last) = (at(piece.first), at(piece.last));
                    let moves = (piece.last > piece.first).then(|| [batch.moves(&first, &last, alive), batch.moves(&first, &last, column)]);
                    (batch.alive(&first, column.table, Keys::All), batch.column(&first, column, Keys::All), moves)
                })
            })
            .collect();
        let mut answers = batch.run(None);
        let mut timeline = Timeline::default();
        let refused = |why: recording::Refusal| match why {
            recording::Refusal::Cancelled | recording::Refusal::Late => Ok(None),
            other => Err(unreadable(&other)),
        };
        let mut cells: BTreeMap<u64, Held> = BTreeMap::new();
        for (piece, asked) in pieces.iter().zip(planned) {
            let Some((alive, values, moves)) = asked else {
                if let PieceKind::Dark(dark) = &piece.kind {
                    timeline.whole(piece.first, BTreeMap::from([(RECORDED, Held::Dark(dark.clone()))]));
                }
                continue;
            };
            let alive = match answers.take(alive) {
                Ok(alive) => alive,
                Err(why) => return refused(why),
            };
            let values = match answers.take(values) {
                Ok(values) => values,
                Err(why) => return refused(why),
            };
            cells.clear();
            for (key, _) in alive.keys.iter() {
                let line = key as u64;
                if !series.skip.contains(&line) {
                    cells.insert(line, self.held(&values.values.get(key)));
                }
            }
            let mut now = cells.clone();
            now.insert(RECORDED, Held::Value(1));
            timeline.whole(piece.first, now);
            let Some([lives, moved]) = moves else { continue };
            let mut changes: Vec<(i32, usize, u64, recording::Cell<'static>)> = Vec::new();
            for (at, slot) in [lives, moved].into_iter().enumerate() {
                match answers.take(slot) {
                    Ok(recording::Moves::Set(set)) => changes.extend(set.into_iter().map(|(hour, key, cell)| (hour, at, key as u64, cell))),
                    Ok(recording::Moves::Whole(why)) => return Err(format!("{} moved as a whole ({why:?}) inside hours of one standing", series.instance)),
                    Err(why) => return refused(why),
                }
            }
            changes.retain(|(_, _, line, _)| !series.skip.contains(line));
            changes.sort_by_key(|&(hour, at, ..)| (hour, at));
            let mut next = 0;
            while next < changes.len() {
                let hour = changes[next].0;
                let mut moved: Vec<(u64, Held)> = Vec::new();
                while next < changes.len() && changes[next].0 == hour {
                    let (_, at, line, cell) = &changes[next];
                    match (*at, cell) {
                        (0, recording::Cell::Absent) => {
                            cells.remove(line);
                        }
                        (0, _) => {
                            cells.entry(*line).or_insert_with(|| Held::Missing(Arc::clone(&series.unrecorded)));
                        }
                        (_, cell) => {
                            if let Some(held) = cells.get_mut(line) {
                                *held = self.held(cell);
                            }
                        }
                    }
                    moved.push((*line, cells.get(line).cloned().unwrap_or(Held::Absent)));
                    next += 1;
                }
                timeline.put(hour, moved);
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
        let (span, instance) = (self.span, &self.series.instance);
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
        let Some(timeline) = self.timeline(from, through)? else { return Err(format!("{} was cancelled", self.series.instance)) };
        self.on.counted(2, 0, 0);
        let (first, hours, state) = chart_read::walked_of(&timeline, from, through);
        Ok(Walked { first, hours, state, standing: recording::Standing::Complete })
    }
}

pub(crate) fn log(on: &OnReader, decl: &'static Decl, registration: Registration, instance: &Instance, scope: &Scope, hour: i32, generation: &Generation, span: Span) -> Result<Charted, Refusal> {
    let Some(ask) = scope.log.as_ref().map(views::LogAsk::ask) else {
        return Err(refused(NOT_LIVE, format!("{instance} is a log, read as a page of its occurrences, and the view asked for no page")));
    };
    let form = forms::log_form(on.reader(), decl, registration, instance, &on.facts().identities).map_err(refusal)?;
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
