use std::io;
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
use recorder_forms::windows::{self as forms, Walk};
use recording::{ColumnId, Field, FormId, Keys, TableId};
use timeline::Span;
use views::{Base, Gain, Scope, Slice, Window};

use crate::live::{Generation, NOT_LIVE, Place, Refusal, SeriesOf};
use crate::on_reader::{OnReader, refusal};
use crate::windows::{Buckets, Charted, Coverage, Entries, Series, Shut, entries_of, one, pieces_of, shape};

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
        Ok(Some(closed.into_iter().zip(buckets).map(|(read, bucket)| (read, coverage_of(&timeline, start(bucket), start(bucket + 1) - 1))).collect()))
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

impl FromReader<'_> {
    fn column(&self) -> Result<ColumnId, String> {
        let field = u16::try_from(self.series.source).map_err(|_| format!("{} charts a column this format cannot name", self.series.instance))?;
        Ok(ColumnId { table: TableId::from(self.series.table), field: Field::Value(field) })
    }
}

impl Buckets for FromReader<'_> {
    fn span(&self) -> Span {
        self.span
    }

    fn closed(&mut self, shift: u32, buckets: Range<i64>, going: &dyn Fn() -> bool) -> Result<Option<Vec<Shut>>, String> {
        let (on, series) = (self.on, self.series);
        let unreadable = |why: String| format!("{} could not be read: {why}", series.instance);
        let first = self.span.first();
        let start = |bucket: i64| i32::try_from(bucket_start(bucket, shift)).unwrap_or(i32::MAX).max(first);
        if buckets.is_empty() {
            return Ok(Some(Vec::new()));
        }
        let (reader, line) = (on.reader(), on.line());
        let column = self.column()?;
        let standings = {
            let mut batch = reader.batch(self.generation);
            let slot = batch.standings(line, column.table, start(buckets.start)..=start(buckets.end) - 1);
            batch.run(None).take(slot)
        };
        let standings = match standings {
            Ok(standings) => standings,
            Err(recording::Refusal::Cancelled | recording::Refusal::Late) => return Ok(None),
            Err(other) => return Err(unreadable(told(&other))),
        };
        let pieces = pieces_of(&standings, series.table);
        let mut asked: Vec<(i32, i32, bool)> = Vec::new();
        for bucket in buckets.clone() {
            one(series, &pieces, start(bucket), start(bucket + 1) - 1, &mut |_: u32, lo: i32, hi: i32, single: bool| -> io::Result<Entries> {
                asked.push((lo, hi, single));
                Ok(Vec::new())
            })
            .map_err(|why| unreadable(why.to_string()))?;
        }
        if !going() {
            return Ok(None);
        }
        let answered: Vec<Entries> = {
            let mut batch = reader.batch(self.generation);
            let slots: Vec<_> = asked.iter().map(|&(lo, hi, _)| batch.window(line, column, Keys::All, lo..=hi, 1)).collect();
            let mut answers = batch.run(None);
            let mut out = Vec::with_capacity(asked.len());
            for (slot, &(lo, hi, single)) in slots.into_iter().zip(&asked) {
                match answers.take(slot) {
                    Ok(read) => out.push(entries_of(&read, series, i64::from(hi) - i64::from(lo) + 1, single)),
                    Err(recording::Refusal::Cancelled | recording::Refusal::Late) => return Ok(None),
                    Err(other) => return Err(unreadable(told(&other))),
                }
            }
            out
        };
        on.counted(2, 0, 0);
        let mut read = answered.into_iter();
        let mut out = Vec::new();
        for bucket in buckets {
            if !going() {
                return Ok(None);
            }
            let mut next = |_: u32, _: i32, _: i32, _: bool| -> io::Result<Entries> { read.next().ok_or_else(|| io::Error::other("a part of the window was not read")) };
            out.push(one(series, &pieces, start(bucket), start(bucket + 1) - 1, &mut next).map_err(|why| unreadable(why.to_string()))?);
        }
        Ok(Some(out))
    }

    fn hours(&mut self, from: i32, through: i32) -> Result<Walked, String> {
        let (on, series) = (self.on, self.series);
        let unreadable = |why: String| format!("{} could not be read: {why}", series.instance);
        let registration = Registration::Stream(series.stream);
        on.declare(&[registration]);
        let mut walk = Walk::new(registration, &series.instance, on.facts(), on.reader());
        for hour in from..=through {
            let walked = match on.place(hour) {
                Place::Recorded { .. } => {
                    let mut batch = on.reader().batch(self.generation);
                    let asks = walk.plan(&mut batch, &on.at(hour));
                    let mut answers = batch.run(None);
                    on.counted(1, 1, 1);
                    walk.hour(&mut answers, asks, hour)
                }
                Place::Gap(_) => {
                    on.counted(0, 0, 1);
                    walk.gap(hour)
                }
                Place::Outside { .. } | Place::Beyond { .. } => return Err(unreadable(format!("hour {hour} of its open bucket is not on the line"))),
            };
            walked.map_err(|why| unreadable(told(&why)))?;
        }
        Ok(walk.walked())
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
