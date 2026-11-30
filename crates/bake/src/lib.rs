mod fine;
mod meter;
mod open;
mod pictures;
mod plan;
mod verify;

use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[cfg(test)]
mod review_tests;
use std::sync::{Arc, Mutex};

use dashboard_base::datasets::{Context, Evaluate};
use dashboard_land as _;
use dashboard_world as _;
use dataset::{Instance, State, StateCodec};
use timeline::{Cache, Error, Span, Writer};

pub use meter::{Cost, Report};
pub use open::{Content, Opened, open};
pub use pictures::{Pictures, verify_pictures};
pub use plan::{Pass, Plan, Unit, units};
pub use verify::{ReadOnly, Verified, compare, other_cache_root, read_only, verify};

pub(crate) const COMMIT_HOURS: i32 = 168;

#[cfg(test)]
mod resume_tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub instance: usize,
    pub chunk: Span,
    pub pass: Pass,
    pub through: Option<i32>,
}

pub(crate) enum Acquired {
    Writer(Writer<StateCodec>),
    Held,
    ReadersPresent,
}

impl Acquired {
    pub(crate) fn skip(cost: &mut Cost, acquired: Result<Self, Error>) -> Result<Option<Writer<StateCodec>>, Error> {
        match acquired? {
            Acquired::Writer(writer) => Ok(Some(writer)),
            Acquired::Held => {
                cost.skipped += 1;
                Ok(None)
            }
            Acquired::ReadersPresent => {
                cost.readers_present += 1;
                Ok(None)
            }
        }
    }
}

pub(crate) fn acquire(cache: &Cache, key: &timeline::CacheKey, chunk: Span, initial: impl FnOnce() -> Arc<State>) -> Result<Acquired, Error> {
    let mut initial = Some(initial);
    let mut make = || initial.take().map_or_else(|| Arc::new(State::default()), |f| f());
    let first = cache.writer(key, chunk, || StateCodec, &mut make);
    let result = match first {
        Err(Error::Exists) => cache.writer(key, chunk, || StateCodec, make),
        other => other,
    };
    match result {
        Ok(writer) => Ok(Acquired::Writer(writer)),
        Err(Error::WriterBusy | Error::Exists) => Ok(Acquired::Held),
        Err(Error::ReadersPresent) => Ok(Acquired::ReadersPresent),
        Err(error) => Err(error),
    }
}

pub(crate) fn writer(cache: &Cache, opened: &Opened, instance: &Instance, chunk: Span, initial: impl FnOnce() -> Arc<State>) -> Result<Acquired, Error> {
    acquire(cache, &dataset::cache_key(&opened.recording, instance, chunk), chunk, initial)
}

pub(crate) fn dispatch<W: Default>(units: &[Unit], workers: usize, stop: &AtomicBool, run: impl Fn(&Unit, &mut W) -> io::Result<()> + Sync) -> Option<io::Error> {
    for pass in [Pass::Coarse, Pass::Fine] {
        let phase: Vec<Unit> = units.iter().filter(|u| u.pass == pass).cloned().collect();
        if let Some(error) = pool(&phase, workers, stop, &run) {
            return Some(error);
        }
    }
    None
}

fn pool<W: Default>(units: &[Unit], workers: usize, stop: &AtomicBool, run: &(impl Fn(&Unit, &mut W) -> io::Result<()> + Sync)) -> Option<io::Error> {
    let next = AtomicUsize::new(0);
    let failure: Mutex<Option<io::Error>> = Mutex::new(None);
    std::thread::scope(|scope| {
        for worker in 0..workers.max(1) {
            let (next, failure) = (&next, &failure);
            std::thread::Builder::new()
                .name(format!("bake worker {worker}"))
                .spawn_scoped(scope, move || {
                    let mut held = W::default();
                    loop {
                        if stop.load(Ordering::Relaxed) || failure.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some() {
                            return;
                        }
                        let Some(unit) = units.get(next.fetch_add(1, Ordering::Relaxed)) else { return };
                        if let Err(error) = run(unit, &mut held) {
                            failure.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get_or_insert(error);
                            return;
                        }
                    }
                })
                .expect("bake worker thread");
        }
    });
    failure.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(crate) fn evaluator(opened: &Opened, instance: &Instance) -> io::Result<Box<dyn Evaluate>> {
    let entry = dashboard_base::datasets::evaluator(instance.name()).ok_or_else(|| io::Error::other(format!("no evaluator is registered for {}", instance.name())))?;
    let context = Context { source: Arc::clone(&opened.source), load: opened.load(), branch: opened.branch, identities: Arc::clone(&opened.identities) };
    (entry.open)(&context, &instance.params).map_err(io::Error::other)
}

pub(crate) fn settle(evaluator: &mut dyn Evaluate, hour: i32, step: Option<dashboard_follow::panel::ProductStep<'_>>) -> Arc<State> {
    if let Some(state) = evaluator.step(hour, step) {
        return state;
    }
    loop {
        if let Some(state) = evaluator.step(hour, None) {
            return state;
        }
        std::thread::yield_now();
    }
}

pub(crate) struct Appender {
    pub writer: Writer<StateCodec>,
    pub last: Option<Arc<State>>,
    pub since_commit: i32,
}

impl Appender {
    pub fn new(writer: Writer<StateCodec>) -> Self {
        Self { writer, last: None, since_commit: 0 }
    }

    fn changed(&mut self, state: &Arc<State>) -> Option<Arc<State>> {
        let same = self.last.as_ref().is_some_and(|last| Arc::ptr_eq(last, state));
        if same {
            return None;
        }
        self.last = Some(Arc::clone(state));
        Some(Arc::clone(state))
    }

    pub fn hour(&mut self, hour: i32, state: &Arc<State>) -> Result<(), Error> {
        let changed = self.changed(state);
        self.writer.append_hour(hour, changed.as_ref())?;
        self.tick()
    }

    pub fn day(&mut self, day: u32, state: &Arc<State>) -> Result<(), Error> {
        let changed = self.changed(state);
        self.writer.append_day(day, changed.as_ref())?;
        self.since_commit += 23;
        self.tick()
    }

    fn tick(&mut self) -> Result<(), Error> {
        self.since_commit += 1;
        if self.since_commit >= COMMIT_HOURS {
            self.since_commit = 0;
            self.writer.commit()?;
        }
        Ok(())
    }
}

fn io(error: Error) -> io::Error {
    io::Error::other(error.to_string())
}

pub(crate) fn days(appender: &mut Appender, chunk: Span, stop: &AtomicBool, cost: &mut Cost, mut at: impl FnMut(i32) -> Arc<State>) -> Result<(), Error> {
    while let Some(day) = appender.writer.next_day() {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let (state, eval) = meter::timed(|| at(chunk.day_end(day)));
        let (result, encode) = meter::timed(|| appender.day(day, &state));
        result?;
        cost.add(1, eval, encode, 0);
    }
    Ok(())
}

pub(crate) fn hours(appender: &mut Appender, through: i32, stop: &AtomicBool, cost: &mut Cost, mut at: impl FnMut(i32) -> Arc<State>) -> Result<(), Error> {
    while let Some(hour) = appender.writer.next_hour().filter(|&h| h <= through) {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let (state, eval) = meter::timed(|| at(hour));
        let (result, encode) = meter::timed(|| appender.hour(hour, &state));
        result?;
        cost.add(1, eval, encode, 0);
    }
    Ok(())
}

pub(crate) fn close(appender: Appender, cost: &mut Cost) -> Result<(), Error> {
    cost.readings(&appender.writer.stats());
    let (frontier, encode) = meter::timed(|| appender.writer.close());
    cost.add(0, 0, encode, 0);
    frontier.map(drop)
}

fn coarse(opened: &Opened, cache: &Cache, instance: &Instance, chunk: Span, evaluator: &mut dyn Evaluate, stop: &AtomicBool, cost: &mut Cost) -> io::Result<()> {
    let mut appender = match Acquired::skip(cost, writer(cache, opened, instance, chunk, || settle(evaluator, chunk.first(), None))) {
        Ok(Some(writer)) => Appender::new(writer),
        Ok(None) => return Ok(()),
        Err(error) => return Err(io(error)),
    };
    days(&mut appender, chunk, stop, cost, |hour| settle(evaluator, hour, None)).map_err(io)?;
    close(appender, cost).map_err(io)
}

pub fn bake(opened: &Opened, cache: &Cache, plan: &Plan, progress: &(dyn Fn(Progress) + Sync), stop: &AtomicBool) -> io::Result<Report> {
    dataset::write_manifest(cache, &dataset::Manifest { recording: opened.recording.clone(), span: opened.span })?;
    let units = units(opened, plan);
    let report = Mutex::new(Report::new(plan));
    let failure = dispatch(&units, plan.workers, stop, |unit, evaluators: &mut HashMap<usize, Box<dyn Evaluate>>| {
        let instance = &plan.instances[unit.instance];
        let made = match evaluators.remove(&unit.instance) {
            Some(held) => Ok(held),
            None => opened.source.in_scope(|| evaluator(opened, instance)),
        };
        let mut cost = Cost::default();
        opened.source.in_scope(|| made.and_then(|mut evaluator| {
            let before = evaluator.counts();
            let done = match unit.pass {
                Pass::Coarse => coarse(opened, cache, instance, unit.chunk, evaluator.as_mut(), stop, &mut cost),
                Pass::Fine => {
                    let (back, done) = fine::run(opened, cache, instance, unit.chunk, evaluator, stop, &mut cost);
                    evaluator = back;
                    done
                }
            };
            cost.counted(before, evaluator.counts());
            evaluators.insert(unit.instance, evaluator);
            done
        }))?;
        report.lock().unwrap_or_else(std::sync::PoisonError::into_inner).add(unit, cost);
        let through = frontier(cache, opened, instance, unit.chunk, unit.pass);
        progress(Progress { instance: unit.instance, chunk: unit.chunk, pass: unit.pass, through });
        Ok(())
    });
    if let Some(error) = failure {
        return Err(error);
    }
    let mut report = report.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner);
    report.finish(cache, opened, plan);
    Ok(report)
}

pub fn frontier(cache: &Cache, opened: &Opened, instance: &Instance, chunk: Span, pass: Pass) -> Option<i32> {
    let key = dataset::cache_key(&opened.recording, instance, chunk);
    let cursor = cache.open(&key, chunk, StateCodec).ok()??;
    let frontier = cursor.frontier();
    match pass {
        Pass::Coarse => frontier.coarse_through,
        Pass::Fine => (frontier.fine_through >= chunk.first()).then_some(frontier.fine_through),
    }
}
