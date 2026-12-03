use std::collections::BTreeMap;
use std::io;
use std::sync::Arc;

use dataset::chart_read::{self, Read};
use dataset::country_series::CountrySeries;
use dataset::fold::refusal_of;
use dataset::level::{Bucket, Held, RECORDED, Sum, bucket_of, bucket_start};
use dataset::live::GAP;
use dataset::stream::{Dark, StreamDataset};
use dataset::{Facts, Instance};
use replay_columnar::manifest::Status;
use replay_columnar::summary::{MAX_LEVEL, bucket_hours};
use replay_data::rows::TableId;
use replay_lanes::lanes::{self, Chart, WALKED};
use replay_recording::columnar_frames::Recording;
use timeline::Span;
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

pub(crate) type Closed = BTreeMap<i64, (BTreeMap<u64, Bucket>, Coverage)>;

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
}

impl Series {
    pub fn of(stream: &'static StreamDataset, series: &CountrySeries, instance: &Instance) -> Self {
        let (table, column) = series.source();
        Self { stream, instance: instance.clone(), table, source: u32::try_from(column).unwrap_or(u32::MAX), skip: series.skip, unrecorded: Arc::from(series.unrecorded()) }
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
enum Kind {
    Read(u32),
    Dark(Dark),
}

#[derive(Clone, Debug)]
struct Piece {
    first: i32,
    last: i32,
    kind: Kind,
}

fn hours_in(first: i32, last: i32) -> u32 {
    u32::try_from(i64::from(last) - i64::from(first) + 1).unwrap_or(0)
}

fn unread(table: TableId) -> Kind {
    Kind::Dark(Dark::Blind(Arc::from(refusal_of(table, Status::NotRecorded, None))))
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

fn entries(chart: &Chart, series: &Series, hours: i64, single: bool) -> Vec<(u64, Sum, Held)> {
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
            if held.is_none() && lived == 0 {
                return None;
            }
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
                None => Held::Missing(Arc::clone(&series.unrecorded)),
            };
            Some((line, sum, end))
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

fn one(line: &Line<'_>, series: &Series, pieces: &[Piece], first: i32, last: i32) -> io::Result<(BTreeMap<u64, Bucket>, Coverage)> {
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
                    put(&mut keys, part, walked(line, series, *run, lo)?);
                    part += 1;
                    from = lo + 1;
                }
                let tail = hi == last && hi >= from;
                let to = if tail { hi - 1 } else { hi };
                if from <= to {
                    put(&mut keys, part, ranged(line, series, *run, from, to)?);
                    part += 1;
                }
                if tail {
                    put(&mut keys, part, walked(line, series, *run, hi)?);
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

pub(crate) fn chart(line: &Line<'_>, series: &Series, scope: &Scope, hour: i32, held: &mut Closed, going: &dyn Fn() -> bool) -> Result<Option<Charted>, String> {
    let (first, last, shift) = shape(line.span, scope, hour);
    let (a, b) = (bucket_of(first, shift), bucket_of(last, shift));
    let start = |bucket: i64| i32::try_from(bucket_start(bucket, shift)).unwrap_or(i32::MAX).max(line.span.first());
    let edge = start(b);
    held.retain(|bucket, _| (a..b).contains(bucket));
    let wanted: Vec<i64> = (a..b).filter(|bucket| !held.contains_key(bucket)).collect();
    if let (Some(&lo), Some(&hi)) = (wanted.first(), wanted.last()) {
        let pieces = pieces(line, series.table, start(lo), start(hi + 1) - 1).map_err(|why| format!("{} could not be read: {why}", series.instance))?;
        for bucket in wanted {
            if !going() {
                return Ok(None);
            }
            let read = one(line, series, &pieces, start(bucket), start(bucket + 1) - 1).map_err(|why| format!("{} could not be read: {why}", series.instance))?;
            held.insert(bucket, read);
        }
    }
    if !going() {
        return Ok(None);
    }
    let mut closed = Vec::new();
    let mut coverage = Vec::new();
    for bucket in a..b {
        let (buckets, covered) = held.get(&bucket).ok_or_else(|| format!("{} lost bucket {bucket} of its window", series.instance))?;
        closed.push(buckets.clone());
        coverage.push(*covered);
    }
    let opened = edge > line.span.first();
    let from = if opened { edge - 1 } else { edge };
    let walked = dataset::live::walk(line.recording, line.stretches, line.facts, series.stream, &series.instance, from, last).map_err(|why| format!("{} could not be read: {why}", series.instance))?;
    let (entered, hours) = if opened { (walked.first, walked.hours.into_iter().skip(1).collect::<Vec<_>>()) } else { (BTreeMap::new(), walked.hours) };
    let gains: Vec<(i32, Gain)> = hours.into_iter().map(|(hour, changes)| (hour, Gain::Series(chart_read::Gain::Hour { hour, changes }))).collect();
    let read = Read::assembled(shift, a, closed, entered, edge, last);
    let window = Window::new(Base::Series(Box::new(read)), first, last, gains);
    Ok(Some(Charted { first, last, shift, slice: Slice { window, through: last }, coverage }))
}
