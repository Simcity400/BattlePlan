use std::collections::BTreeMap;
use std::io;
use std::ops::Range;
use std::sync::Arc;

use dataset::chart_read::{self, Read};
use dataset::country_series::{CountrySeries, Scale};
use dataset::fold::refusal_of;
use dataset::level::{Bucket, Held, RECORDED, Sum, bucket_of, bucket_start};
use dataset::live::{GAP, Walked};
use dataset::stream::{Dark, StreamDataset};
use dataset::{Facts, Instance};
use replay_columnar::manifest::Status;
use replay_columnar::summary::{MAX_LEVEL, bucket_hours};
use replay_data::rows::TableId;
use replay_lanes::lanes::{self, Chart, WALKED};
use replay_recording::columnar_frames::Recording;
use timeline::Span;
use views::series::Kept;
use views::{Base, Gain, Scope, Slice, Window};
use widget_core::model::series::flag;

use crate::store::{reach, window_at};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Coverage {
    pub hours: u32,
    pub recorded: u32,
    pub unrecorded: u32,
    pub gap: u32,
}

pub type Shut = (BTreeMap<u64, Bucket>, Coverage);

pub trait Buckets {
    fn span(&self) -> Span;

    fn closed(&mut self, shift: u32, buckets: Range<i64>, going: &dyn Fn() -> bool) -> Result<Option<Vec<Shut>>, String>;

    fn hours(&mut self, from: i32, through: i32) -> Result<Walked, String>;
}

#[derive(Default)]
pub(crate) struct Stock {
    shut: BTreeMap<i64, (Arc<BTreeMap<u64, Bucket>>, Coverage)>,
    open: Option<Open>,
    kept: Arc<Kept>,
    pub(crate) form_cursor: Option<recorder_forms::windows::SeriesCursor>,
    pub(crate) reader_cursor: Option<crate::reader_windows::ReaderCursor>,
}

impl Stock {
    #[cfg(test)]
    pub(crate) fn kept_held(&self) -> usize {
        self.kept.held()
    }
}

struct Open {
    bucket: i64,
    first: i32,
    edge: i32,
    entered: BTreeMap<u64, Held>,
    changes: Vec<(i32, Vec<(u64, Held)>)>,
    window: Arc<Window>,
}

fn coverage_of_timeline(timeline: &[(i32, Vec<(u64, Held)>)], first: i32, last: i32) -> Coverage {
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

pub(crate) struct Line<'a> {
    pub recording: &'a Recording,
    pub stretches: &'a [(u32, i32, i32)],
    pub span: Span,
    pub facts: &'a Facts,
}

pub(crate) struct Series {
    pub stream: &'static StreamDataset,
    pub instance: Instance,
    pub table: TableId,
    pub source: u32,
    pub skip: &'static [u64],
    pub unrecorded: Arc<str>,
    pub scale: Scale,
}

impl Series {
    pub fn of(stream: &'static StreamDataset, series: &CountrySeries, instance: &Instance) -> Self {
        let (table, column) = series.source();
        Self { stream, instance: instance.clone(), table, source: u32::try_from(column).unwrap_or(u32::MAX), skip: series.skip, unrecorded: Arc::from(series.parts[0].unrecorded()), scale: series.parts[0].scale().unwrap_or(Scale::ONE) }
    }
}

pub(crate) struct Charted {
    pub first: i32,
    pub last: i32,
    pub shift: u32,
    pub slice: Slice,
    pub coverage: Vec<Coverage>,
}

pub(crate) fn shape(span: Span, scope: &Scope, hour: i32) -> (i32, i32, u32) {
    let (first, last) = reach(span, scope, hour);
    (first, last, window_at(span, scope, last).1)
}

#[derive(Clone, Debug)]
pub(crate) enum Kind {
    Read(u32),
    Dark(Dark),
}

#[derive(Clone, Debug)]
pub(crate) struct Piece {
    pub first: i32,
    pub last: i32,
    pub kind: Kind,
}

pub(crate) type Entries = Vec<(u64, Sum, Held)>;

pub(crate) type Part<'a> = dyn FnMut(u32, i32, i32, bool) -> io::Result<Entries> + 'a;

fn hours_in(first: i32, last: i32) -> u32 {
    u32::try_from(i64::from(last) - i64::from(first) + 1).unwrap_or(0)
}

fn unread(table: TableId) -> Kind {
    Kind::Dark(Dark::Blind(Arc::from(refusal_of(table, Status::NotRecorded, None))))
}

fn blind(table: TableId, status: Status, reason: Option<&str>) -> Kind {
    Kind::Dark(Dark::Blind(Arc::from(refusal_of(table, status, reason))))
}

pub(crate) fn pieces_of(standings: &recording::Standings, table: TableId) -> Vec<Piece> {
    standings
        .runs
        .iter()
        .map(|run| {
            let kind = match &run.stood {
                recording::Stood::Gap(_) => Kind::Dark(Dark::Gap(Arc::from(GAP))),
                recording::Stood::NotHeld { .. } => unread(table),
                recording::Stood::Held { run: held, standing } => match standing {
                    recording::Standing::Complete => Kind::Read(held.0),
                    recording::Standing::Truncated { missing } => blind(table, Status::Truncated { missing: *missing }, None),
                    recording::Standing::NotRecorded(_) => unread(table),
                    recording::Standing::Unavailable(reason) | recording::Standing::Withheld(reason) => blind(table, Status::Unavailable { reason: 0 }, Some(reason)),
                },
            };
            Piece { first: run.first, last: run.last, kind }
        })
        .collect()
}

fn summed(series: &Series, line: u64, held: Option<(i64, i64, i64, i64)>, valued: u64, lived: u64, hours: u64, single: bool) -> Option<(u64, Sum, Held)> {
    if held.is_none() && lived == 0 {
        return None;
    }
    let scaled = held.map(|(first, last, min, max)| Ok::<_, &'static str>((series.scale.of(first)?, series.scale.of(last)?, series.scale.of(min)?, series.scale.of(max)?)));
    let (held, valued, refused) = match scaled {
        Some(Err(why)) => (None, 0, Some(why)),
        Some(Ok(held)) => (Some(held), valued, None),
        None => (None, valued, None),
    };
    let mut flags = 0u8;
    if lived > valued {
        flags |= flag::MISSING;
    }
    if hours > lived {
        flags |= flag::ABSENT;
    }
    let sum = match held {
        Some((first, last, min, max)) => Sum { first, last, min, max, partial_min: 0, partial_max: 0, flags: flags | flag::VALUE | flag::EXACT },
        None => Sum { flags: flags | flag::BREAK_BEFORE | flag::BREAK_AFTER, ..Sum::EMPTY },
    };
    let end = match held {
        _ if !single => Held::Absent,
        Some((_, last, ..)) => Held::Value(last),
        None => Held::Missing(refused.map_or_else(|| Arc::clone(&series.unrecorded), Arc::from)),
    };
    Some((line, sum, end))
}

fn pieces(line: &Line<'_>, table: TableId, from: i32, through: i32) -> io::Result<Vec<Piece>> {
    let mut out = Vec::new();
    let mut hour = from;
    while hour <= through {
        let at = line.stretches.partition_point(|&(_, _, last)| last < hour);
        match line.stretches.get(at).copied().filter(|&(_, first, _)| first <= hour) {
            None => {
                let end = line.stretches.get(at).map_or(through, |&(_, first, _)| first.saturating_sub(1)).min(through);
                out.push(Piece { first: hour, last: end, kind: Kind::Dark(Dark::Gap(Arc::from(GAP))) });
                hour = end.saturating_add(1);
            }
            Some((run, _, last)) => {
                let end = last.min(through);
                let runs = lanes::statuses(line.recording, run, table, hour, end)?;
                let reasons = lanes::status_reasons(line.recording, run, table, &runs)?;
                let mut next = hour;
                for held in &runs {
                    if held.first > next {
                        out.push(Piece { first: next, last: held.first - 1, kind: unread(table) });
                    }
                    let kind = match held.status {
                        Status::Complete => Kind::Read(run),
                        status => {
                            let reason = match status {
                                Status::Unavailable { reason } => reasons.get(&reason).map(String::as_str),
                                Status::Complete | Status::Truncated { .. } | Status::NotRecorded => None,
                            };
                            Kind::Dark(Dark::Blind(Arc::from(refusal_of(table, status, reason))))
                        }
                    };
                    out.push(Piece { first: held.first, last: held.last, kind });
                    next = held.last.saturating_add(1);
                }
                if next <= end {
                    out.push(Piece { first: next, last: end, kind: unread(table) });
                }
                hour = end.saturating_add(1);
            }
        }
    }
    Ok(out)
}

struct Acc {
    sum: Sum,
    seen: usize,
    end: Held,
}

fn put(keys: &mut BTreeMap<u64, Acc>, part: usize, entries: Vec<(u64, Sum, Held)>) {
    let absent = Sum::held(&Held::Absent);
    for (key, sum, end) in entries {
        match keys.get_mut(&key) {
            Some(acc) => {
                if acc.seen + 1 < part {
                    acc.sum = acc.sum.then(absent);
                }
                acc.sum = acc.sum.then(sum);
                acc.seen = part;
                acc.end = end;
            }
            None => {
                let lead = if part > 0 { absent } else { Sum::EMPTY };
                keys.insert(key, Acc { sum: lead.then(sum), seen: part, end });
            }
        }
    }
}

fn entries(chart: &Chart, series: &Series, hours: i64, single: bool) -> Entries {
    let hours = u64::try_from(hours).unwrap_or(0);
    chart
        .keys
        .iter()
        .enumerate()
        .filter_map(|(at, &key)| {
            let line = key as u64;
            if series.skip.contains(&line) {
                return None;
            }
            let (mut valued, mut lived) = (0u64, 0u64);
            let mut held: Option<(i64, i64, i64, i64)> = None;
            for (bin, life) in chart.values(at).iter().zip(chart.life(at)) {
                lived += u64::from(*life);
                if bin.hours == 0 {
                    continue;
                }
                valued += u64::from(bin.hours);
                held = Some(match held {
                    None => (bin.first, bin.last, bin.min, bin.max),
                    Some((first, _, min, max)) => (first, bin.last, min.min(bin.min), max.max(bin.max)),
                });
            }
            summed(series, line, held, valued, lived, hours, single)
        })
        .collect()
}

fn walked(line: &Line<'_>, series: &Series, run: u32, hour: i32) -> io::Result<Vec<(u64, Sum, Held)>> {
    let chart = lanes::chart_at(line.recording, run, series.table, series.source, None, hour, hour, WALKED, 1)?;
    Ok(entries(&chart, series, 1, true))
}

fn ranged(line: &Line<'_>, series: &Series, run: u32, first: i32, last: i32) -> io::Result<Vec<(u64, Sum, Held)>> {
    let hours = i64::from(last) - i64::from(first) + 1;
    let (level, bin_hours) = match (0..=MAX_LEVEL).rev().find(|&level| bucket_hours(level).saturating_mul(4) <= hours) {
        Some(level) => {
            let size = bucket_hours(level);
            (level, (hours + size - 1) / size * size)
        }
        None => (WALKED, hours),
    };
    let chart = lanes::chart_at(line.recording, run, series.table, series.source, None, first, last, level, bin_hours)?;
    Ok(entries(&chart, series, hours, false))
}

fn content(sum: &Sum) -> bool {
    sum.flags & !(flag::ABSENT | flag::BREAK_BEFORE | flag::BREAK_AFTER) != 0
}

pub(crate) fn shown(mut buckets: BTreeMap<u64, Bucket>) -> BTreeMap<u64, Bucket> {
    buckets.retain(|_, bucket| content(&bucket.sum));
    buckets
}

pub(crate) fn one(series: &Series, pieces: &[Piece], first: i32, last: i32, read: &mut Part<'_>) -> io::Result<(BTreeMap<u64, Bucket>, Coverage)> {
    let mut keys: BTreeMap<u64, Acc> = BTreeMap::new();
    let mut part = 0usize;
    let mut coverage = Coverage { hours: hours_in(first, last), ..Coverage::default() };
    let mut recorded = Sum::EMPTY;
    let mut recorded_end = Held::Absent;
    let mut first_dark: Option<Dark> = None;
    let mut varied = false;
    for piece in pieces.iter().filter(|piece| piece.last >= first && piece.first <= last) {
        let (lo, hi) = (piece.first.max(first), piece.last.min(last));
        match &piece.kind {
            Kind::Dark(dark) => {
                match dark {
                    Dark::Gap(_) => coverage.gap += hours_in(lo, hi),
                    Dark::Blind(_) => coverage.unrecorded += hours_in(lo, hi),
                }
                let held = Held::Dark(dark.clone());
                recorded = recorded.then(Sum::held(&held));
                varied |= first_dark.as_ref().is_some_and(|was| was != dark);
                first_dark.get_or_insert_with(|| dark.clone());
                recorded_end = held;
                part += 1;
            }
            Kind::Read(run) => {
                coverage.recorded += hours_in(lo, hi);
                let held = Held::Value(1);
                recorded = recorded.then(Sum::held(&held));
                recorded_end = held;
                let mut from = lo;
                if lo == first {
                    put(&mut keys, part, read(*run, lo, lo, true)?);
                    part += 1;
                    from = lo + 1;
                }
                let tail = hi == last && hi >= from;
                let to = if tail { hi - 1 } else { hi };
                if from <= to {
                    put(&mut keys, part, read(*run, from, to, false)?);
                    part += 1;
                }
                if tail {
                    put(&mut keys, part, read(*run, hi, hi, true)?);
                    part += 1;
                }
            }
        }
    }
    let absent = Sum::held(&Held::Absent);
    let mut out: BTreeMap<u64, Bucket> = keys
        .into_iter()
        .filter_map(|(key, mut acc)| {
            if acc.seen + 1 < part {
                acc.sum = acc.sum.then(absent);
                acc.end = Held::Absent;
            }
            let reason = (acc.sum.flags & flag::MISSING != 0).then(|| Arc::clone(&series.unrecorded));
            content(&acc.sum).then_some((key, Bucket { sum: acc.sum, end: acc.end, reason, dark: None }))
        })
        .collect();
    let reason = first_dark.as_ref().map(|dark| Arc::clone(dark.reason()));
    out.insert(RECORDED, Bucket { sum: recorded.vary(varied), end: recorded_end, reason, dark: first_dark });
    Ok((out, coverage))
}

pub(crate) struct FromRecording<'a> {
    pub line: Line<'a>,
    pub series: &'a Series,
}

impl Buckets for FromRecording<'_> {
    fn span(&self) -> Span {
        self.line.span
    }

    fn closed(&mut self, shift: u32, buckets: Range<i64>, going: &dyn Fn() -> bool) -> Result<Option<Vec<Shut>>, String> {
        let (line, series) = (&self.line, self.series);
        let unreadable = |why: io::Error| format!("{} could not be read: {why}", series.instance);
        let start = |bucket: i64| i32::try_from(bucket_start(bucket, shift)).unwrap_or(i32::MAX).max(line.span.first());
        if buckets.is_empty() {
            return Ok(Some(Vec::new()));
        }
        let pieces = pieces(line, series.table, start(buckets.start), start(buckets.end) - 1).map_err(unreadable)?;
        let mut read = |run: u32, lo: i32, hi: i32, single: bool| -> io::Result<Entries> { if single { walked(line, series, run, lo) } else { ranged(line, series, run, lo, hi) } };
        let mut out = Vec::new();
        for bucket in buckets {
            if !going() {
                return Ok(None);
            }
            out.push(one(series, &pieces, start(bucket), start(bucket + 1) - 1, &mut read).map_err(unreadable)?);
        }
        Ok(Some(out))
    }

    fn hours(&mut self, from: i32, through: i32) -> Result<Walked, String> {
        dataset::live::walk(self.line.recording, self.line.stretches, self.line.facts, self.series.stream, &self.series.instance, from, through).map_err(|why| format!("{} could not be read: {why}", self.series.instance))
    }
}

pub(crate) fn chart(source: &mut dyn Buckets, instance: &Instance, scope: &Scope, hour: i32, stock: &mut Stock, going: &dyn Fn() -> bool) -> Result<Option<Charted>, String> {
    let span = source.span();
    let (first, last, shift) = shape(span, scope, hour);
    let (a, b) = (bucket_of(first, shift), bucket_of(last, shift));
    let edge = i32::try_from(bucket_start(b, shift)).unwrap_or(i32::MAX).max(span.first());
    let ahead = b.saturating_add((b - a).max(1));
    stock.shut.retain(|bucket, _| (a..ahead).contains(bucket));
    stock.kept.keep(a..ahead);
    if let Some(open) = stock.open.take_if(|open| (a..b).contains(&open.bucket) && !stock.shut.contains_key(&open.bucket)) {
        let bucket_end = i32::try_from(bucket_start(open.bucket + 1, shift)).unwrap_or(i32::MAX) - 1;
        let through = open.window.through();
        let mut changes = open.changes;
        let mut ok = true;
        if bucket_end > through {
            match source.hours(through, bucket_end) {
                Ok(walked) => changes.extend(walked.hours.into_iter().skip(1)),
                Err(_) => ok = false,
            }
        }
        if ok {
            let mut timeline: Vec<(i32, Vec<(u64, Held)>)> = Vec::with_capacity(changes.len() + 1);
            if !open.entered.is_empty() {
                timeline.push((open.edge - 1, open.entered.into_iter().collect()));
            }
            timeline.extend(changes);
            if let Ok(mut closed) = chart_read::closed_of(span, open.edge, &timeline, shift, open.bucket..open.bucket + 1)
                && let Some(read) = closed.pop()
            {
                let buckets = shown(read);
                let covered = coverage_of_timeline(&timeline, open.edge, bucket_end);
                stock.kept.saw(open.bucket, &buckets);
                stock.shut.insert(open.bucket, (Arc::new(buckets), covered));
            }
        }
    }
    let mut at = a;
    while at < b {
        if stock.shut.contains_key(&at) {
            at += 1;
            continue;
        }
        let end = (at..b).find(|bucket| stock.shut.contains_key(bucket)).unwrap_or(b);
        let Some(read) = source.closed(shift, at..end, going)? else { return Ok(None) };
        for (bucket, (buckets, covered)) in (at..end).zip(read) {
            stock.kept.saw(bucket, &buckets);
            stock.shut.insert(bucket, (Arc::new(buckets), covered));
        }
        at = end;
    }
    if !going() {
        return Ok(None);
    }
    let lost = |bucket: i64| format!("{instance} lost bucket {bucket} of its window");
    let coverage = (a..b).map(|bucket| stock.shut.get(&bucket).map(|(_, covered)| *covered).ok_or_else(|| lost(bucket))).collect::<Result<Vec<Coverage>, String>>()?;
    let reused = stock.open.as_mut().filter(|open| open.bucket == b && open.first == first);
    let window = match reused {
        Some(open) => {
            let through = open.window.through();
            if last > through {
                let more: Vec<(i32, Vec<(u64, Held)>)> = source.hours(through, last)?.hours.into_iter().skip(1).collect();
                open.changes.extend(more.iter().cloned());
                if !open.window.extend(last, gains_of(more)) {
                    return Err(format!("{instance} could not carry its open bucket on from hour {through} to {last}"));
                }
            }
            Arc::clone(&open.window)
        }
        None => {
            let closed = (a..b).map(|bucket| stock.shut.get(&bucket).map(|(buckets, _)| Arc::clone(buckets)).ok_or_else(|| lost(bucket))).collect::<Result<Vec<_>, String>>()?;
            let opened = edge > span.first();
            let walked = source.hours(if opened { edge - 1 } else { edge }, last)?;
            let (entered, hours) = if opened { (walked.first, walked.hours.into_iter().skip(1).collect::<Vec<_>>()) } else { (BTreeMap::new(), walked.hours) };
            let saved_entered = entered.clone();
            let saved_hours = hours.clone();
            let read = Read::assembled(shift, a, closed, entered, edge, last);
            let window = Window::keeping(Base::Series(Box::new(read)), first, last, gains_of(hours), Arc::clone(&stock.kept));
            stock.open = Some(Open { bucket: b, first, edge, entered: saved_entered, changes: saved_hours, window: Arc::clone(&window) });
            window
        }
    };
    Ok(Some(Charted { first, last, shift, slice: Slice { window, through: last }, coverage }))
}

fn gains_of(hours: impl IntoIterator<Item = (i32, Vec<(u64, Held)>)>) -> Vec<(i32, Gain)> {
    hours.into_iter().map(|(hour, changes)| (hour, Gain::Series(chart_read::Gain::Hour { hour, changes }))).collect()
}
