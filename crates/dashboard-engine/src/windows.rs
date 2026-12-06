use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use dataset::chart_read::{self, Read};
use dataset::fold::refusal_of;
use dataset::level::{Bucket, Held, RECORDED, Sum, bucket_of, bucket_start};
use dataset::live::GAP;
use dataset::stream::Dark;
use dataset::Instance;
use replay_columnar::manifest::Status;
use replay_data::rows::TableId;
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

pub struct Walked {
    pub first: BTreeMap<u64, Held>,
    pub hours: Vec<(i32, Vec<(u64, Held)>)>,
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

fn content(sum: &Sum) -> bool {
    sum.flags & !(flag::ABSENT | flag::BREAK_BEFORE | flag::BREAK_AFTER) != 0
}

pub(crate) fn shown(mut buckets: BTreeMap<u64, Bucket>) -> BTreeMap<u64, Bucket> {
    buckets.retain(|_, bucket| content(&bucket.sum));
    buckets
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
