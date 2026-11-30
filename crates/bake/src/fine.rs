use std::collections::BTreeMap;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use dashboard_base::datasets::Evaluate;
use dashboard_follow::panel::ProductStep;
use dataset::{Instance, StateCodec};
use playhead::{Declared, Hook, Lead, Piece, Playhead, Settings, Timeline};
use timeline::{Cache, Error, Span, Writer};

use crate::meter::timed;
use crate::{Appender, Cost, Done, Opened, settle, writer};

const SPEED: f64 = 60.0;

enum Message {
    Lanes(Vec<Declared>),
    Through(i32),
    Failed,
}

pub(crate) struct Shared {
    evaluator: Box<dyn Evaluate>,
    appender: Appender,
    declared: BTreeMap<usize, Declared>,
    cost: Cost,
    last: i32,
    failed: Option<Error>,
}

fn widen(declared: &mut BTreeMap<usize, Declared>, lanes: &[Declared]) -> bool {
    let mut widened = false;
    for lane in lanes {
        let held = declared.entry(lane.table).or_insert_with(|| {
            widened = true;
            lane.clone()
        });
        let before = (held.columns.len(), held.keyed, held.passing, held.hourly);
        held.columns.extend(&lane.columns);
        held.columns.sort_unstable();
        held.columns.dedup();
        held.keyed |= lane.keyed;
        held.passing |= lane.passing;
        held.hourly |= lane.hourly;
        widened |= before != (held.columns.len(), held.keyed, held.passing, held.hourly);
    }
    widened
}

fn clip(pieces: &[Piece], from: i32, to: i32) -> Vec<Piece> {
    pieces.iter().filter(|p| p.last >= from && p.first <= to).map(|p| Piece { run: p.run, first: p.first.max(from), last: p.last.min(to) }).collect()
}

impl Shared {
    pub(crate) fn new(evaluator: Box<dyn Evaluate>, writer: Writer<StateCodec>, last: i32) -> Self {
        Self { evaluator, appender: Appender::new(writer), declared: BTreeMap::new(), cost: Cost::default(), last, failed: None }
    }

    fn direct(&mut self, through: i32, stop: &AtomicBool) -> Result<(), Error> {
        let evaluator = self.evaluator.as_mut();
        crate::hours(&mut self.appender, through, stop, &mut self.cost, |hour| settle(evaluator, hour, None))
    }
}

fn io(error: Error) -> io::Error {
    io::Error::other(error.to_string())
}

pub(crate) fn run(opened: &Opened, cache: &Cache, instance: &Instance, chunk: Span, evaluator: Box<dyn Evaluate>, stop: &AtomicBool, cost: &mut Cost) -> (Box<dyn Evaluate>, io::Result<Done>) {
    let mut evaluator = evaluator;
    let acquired = writer(cache, opened, instance, chunk, || settle(evaluator.as_mut(), chunk.first(), None));
    let writer = match acquired {
        Ok(Ok(writer)) => writer,
        Ok(Err(skip)) => return (evaluator, Ok(Done::Skipped(skip))),
        Err(error) => return (evaluator, Err(io(error))),
    };
    let Some(from) = writer.next_hour() else { return (evaluator, Ok(Done::Baked)) };
    let pieces = clip(&opened.pieces, from, chunk.last());
    let (evaluator, spent, done) = produce(Shared::new(evaluator, writer, chunk.last()), &pieces, stop, |pieces, first, shared| drive(opened, pieces, first, shared, stop));
    *cost = spent;
    (evaluator, done)
}

pub(crate) fn produce(shared: Shared, pieces: &[Piece], stop: &AtomicBool, drive: impl FnOnce(&[Piece], i32, &Arc<Mutex<Shared>>) -> io::Result<()>) -> (Box<dyn Evaluate>, Cost, io::Result<Done>) {
    let started = platform::meter::process_cpu_ns();
    let mut shared = shared;
    let mut written = pieces.first().map_or(Ok(()), |p| shared.direct(p.first, stop));
    let mut driven = Ok(());
    let playable = |shared: &Shared| shared.appender.writer.next_hour().is_some_and(|next| pieces.last().is_some_and(|p| next <= p.last));
    if let (Ok(()), Some(first)) = (&written, pieces.first().map(|p| p.first))
        && playable(&shared)
        && !stop.load(Ordering::Relaxed)
    {
        let lanes = shared.evaluator.lanes().to_vec();
        widen(&mut shared.declared, &lanes);
        let held = Arc::new(Mutex::new(shared));
        driven = drive(pieces, first, &held);
        shared = Arc::try_unwrap(held).ok().map(|m| m.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner)).expect("the playhead released the bake state");
        let elapsed = platform::meter::process_cpu_ns().saturating_sub(started);
        shared.cost.advance_ns = elapsed.saturating_sub(shared.cost.evaluate_ns + shared.cost.encode_ns);
    }
    if let Some(failed) = shared.failed.take() {
        written = Err(failed);
    }
    if written.is_ok() && driven.is_ok() {
        written = shared.direct(shared.last, stop);
    }
    let Shared { evaluator, appender, cost: mut spent, .. } = shared;
    let done = match (written, driven) {
        (Err(Error::Corrupt(_)), _) => {
            spent.readings(&appender.writer.stats());
            crate::removed(appender.writer)
        }
        (Err(error), _) => crate::close(appender, &mut spent).map_err(io).and(Err(io(error))),
        (Ok(()), Err(error)) => crate::close(appender, &mut spent).map_err(io).and(Err(error)),
        (Ok(()), Ok(())) => {
            let complete = appender.writer.next_hour().is_none();
            crate::close(appender, &mut spent).map_err(io).and_then(|()| match (complete, stop.load(Ordering::Relaxed)) {
                (true, _) => Ok(Done::Baked),
                (false, true) => Ok(Done::Stopped),
                (false, false) => Err(io::Error::other("the hourly pass ended before the chunk's last hour")),
            })
        }
    };
    (evaluator, spent, done)
}

fn drive(opened: &Opened, pieces: &[Piece], first: i32, shared: &Arc<Mutex<Shared>>, stop: &AtomicBool) -> io::Result<()> {
    let last = pieces.last().map_or(first, |p| p.last);
    let (send, receive) = mpsc::channel::<Message>();
    let hooked = Arc::clone(shared);
    let source = Arc::clone(&opened.source);
    let hook: Hook = Box::new(move |step, lanes| source.in_scope(|| {
        let mut held = hooked.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let shared = &mut *held;
        let hour = step.last();
        if shared.failed.is_some() || shared.appender.writer.next_hour().is_none_or(|next| hour < next) {
            return;
        }
        let outcome = shared.direct(hour - 1, &AtomicBool::new(false)).and_then(|()| {
            let product = ProductStep { step, lanes, held: None, wake: None };
            let before = shared.evaluator.counts().replies;
            let (state, eval) = timed(|| settle(shared.evaluator.as_mut(), hour, Some(product)));
            let (result, encode) = timed(|| shared.appender.hour(hour, &state));
            shared.cost.add(1, eval, encode, 0);
            if shared.evaluator.counts().replies == before {
                shared.cost.quiet_ns += eval;
            }
            result
        });
        if let Err(error) = outcome {
            shared.failed = Some(error);
            let _ = send.send(Message::Failed);
            return;
        }
        let lanes = shared.evaluator.lanes().to_vec();
        if widen(&mut shared.declared, &lanes) {
            let _ = send.send(Message::Lanes(shared.declared.values().cloned().collect()));
        }
        let _ = send.send(Message::Through(hour.min(shared.last)));
    }));
    let settings = Settings { step_threads: 1, fetch_threads: 1, ring: 8, ahead: 4, speed: SPEED, rate: 60.0, entering: None };
    let pages = Arc::clone(&opened.pages);
    let timeline = Timeline::new(&*pages, pieces.to_vec())?;
    let head = Playhead::new(pages as Arc<dyn playhead::pages::Pages>, timeline, settings, Some(hook))?;
    head.lead(Lead { seconds: (f64::from(last) - f64::from(first) + 1.0) / SPEED + 10.0, bytes: usize::MAX / 4 });
    let declared = shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner).declared.values().cloned().collect();
    let reader = head.declare(declared, None)?;
    let mut seat = head.consumer(reader);
    head.anchor(f64::from(first), false, SPEED, Instant::now(), false);
    head.seek(first);
    let mut taken = Vec::new();
    let mut result = Ok(());
    loop {
        if let Some(why) = head.error() {
            result = Err(io::Error::other(why));
            break;
        }
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let newest = head.newest().unwrap_or(first);
        seat.advance(newest);
        seat.take(newest, &mut taken);
        taken.clear();
        match receive.recv_timeout(Duration::from_millis(5)) {
            Ok(Message::Through(hour)) if hour >= last => break,
            Ok(Message::Through(_)) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Ok(Message::Lanes(declared)) => {
                if let Err(error) = head.redeclare(reader, declared) {
                    result = Err(error);
                    break;
                }
            }
            Ok(Message::Failed) => break,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                result = Err(io::Error::other("the playhead stopped"));
                break;
            }
        }
    }
    drop(seat);
    drop(head.finish());
    result
}
