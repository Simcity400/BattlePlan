use std::collections::BTreeMap;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use dashboard_base::datasets::Evaluate;
use dashboard_follow::panel::ProductStep;
use dataset::Instance;
use playhead::{Declared, Hook, Lead, Piece, Playhead, Settings, Timeline};
use timeline::{Cache, Error, Span};

use crate::meter::timed;
use crate::{Appender, Cost, Opened, settle, writer};


const SPEED: f64 = 60.0;

enum Message {
    Lanes(Vec<Declared>),
    Through(i32),
    Failed(String),
}

struct Shared {
    evaluator: Box<dyn Evaluate>,
    appender: Appender,
    declared: BTreeMap<usize, Declared>,
    cost: Cost,
    last: i32,
    failed: bool,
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
    fn direct(&mut self, through: i32) -> Result<(), Error> {
        let evaluator = self.evaluator.as_mut();
        crate::hours(&mut self.appender, through, &AtomicBool::new(false), &mut self.cost, |hour| settle(evaluator, hour, None))
    }
}

fn io(error: Error) -> io::Error {
    io::Error::other(error.to_string())
}

pub(crate) fn run(opened: &Opened, cache: &Cache, instance: &Instance, chunk: Span, evaluator: Box<dyn Evaluate>, stop: &AtomicBool, cost: &mut Cost) -> (Box<dyn Evaluate>, io::Result<()>) {
    let mut evaluator = evaluator;
    let writer = match writer(cache, opened, instance, chunk, || settle(evaluator.as_mut(), chunk.first(), None)) {
        Ok(writer) => writer,
        Err(Error::InUse | Error::WriterBusy) => {
            cost.skipped += 1;
            return (evaluator, Ok(()));
        }
        Err(error) => return (evaluator, Err(io(error))),
    };
    let Some(from) = writer.next_hour() else { return (evaluator, Ok(())) };
    let pieces = clip(&opened.pieces, from, chunk.last());
    let mut shared = Shared { evaluator, appender: Appender::new(writer), declared: BTreeMap::new(), cost: Cost::default(), last: chunk.last(), failed: false };
    let started = platform::meter::process_cpu_ns();
    let result = match pieces.first().map(|p| p.first) {
        None => shared.direct(chunk.last()).map_err(io),
        Some(first) => match shared.direct(first) {
            Err(error) => Err(io(error)),
            Ok(()) => {
                let lanes = shared.evaluator.lanes().to_vec();
                widen(&mut shared.declared, &lanes);
                let shared = Arc::new(Mutex::new(shared));
                let result = drive(opened, &pieces, first, &shared, stop);
                let mut held = Arc::try_unwrap(shared).ok().map(|m| m.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner)).expect("the playhead released the bake state");
                let result = result.and_then(|()| held.direct(chunk.last()).map_err(io));
                let elapsed = platform::meter::process_cpu_ns().saturating_sub(started);
                held.cost.advance_ns = elapsed.saturating_sub(held.cost.evaluate_ns + held.cost.encode_ns);
                return finish(held, result, cost);
            }
        },
    };
    finish(shared, result, cost)
}

fn finish(shared: Shared, result: io::Result<()>, cost: &mut Cost) -> (Box<dyn Evaluate>, io::Result<()>) {
    let Shared { evaluator, appender, cost: spent, .. } = shared;
    *cost = spent;
    let closed = crate::close(appender, cost);
    (evaluator, result.and(closed.map_err(io)))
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
        if shared.failed || shared.appender.writer.next_hour().is_none_or(|next| hour < next) {
            return;
        }
        let outcome = shared.direct(hour - 1).and_then(|()| {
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
            shared.failed = true;
            let _ = send.send(Message::Failed(error.to_string()));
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
    head.lead(Lead { seconds: f64::from(last - first + 1) / SPEED + 10.0, bytes: usize::MAX / 4 });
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
            Ok(Message::Failed(why)) => {
                result = Err(io::Error::other(why));
                break;
            }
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
