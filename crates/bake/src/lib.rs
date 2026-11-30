mod fine;
mod meter;
mod open;
mod pictures;
mod plan;
mod verify;

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[cfg(test)]
mod review_tests;
use std::sync::{Arc, Mutex};

use dashboard_base::datasets::{Context, Evaluate};
use dashboard_land as _;
use dashboard_world as _;
use dataset::{Instance, Recording, State, StateCodec};
use timeline::{Cache, Error, Span, Writer};

pub use meter::{Cost, Report};
pub use open::{Content, Opened, open};
pub use pictures::{Pictures, verify_pictures};
pub use plan::{Pass, Plan, Unit, units, units_of};
pub use verify::{ReadOnly, Verified, compare, other_cache_root, read_only, verify};

pub(crate) const COMMIT_HOURS: i32 = 168;

#[cfg(test)]
mod resume_tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skip {
    WriterBusy,
    InUse,
    ReadersPresent,
    Corrupt,
}

impl Skip {
    pub fn reason(self) -> &'static str {
        match self {
            Skip::WriterBusy => "another writer holds this timeline",
            Skip::InUse => "the timeline stayed in use or under eviction by another process and never settled",
            Skip::ReadersPresent => "the timeline must be rebuilt but a reader holds it open",
            Skip::Corrupt => "the timeline was found corrupt and removed; the next run rebuilds it",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Done {
    Baked,
    Skipped(Skip),
    Stopped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub instance: usize,
    pub chunk: Span,
    pub pass: Pass,
    pub through: Option<i32>,
    pub done: Done,
}

#[derive(Debug)]
pub enum Ended {
    Complete,
    Interrupted,
    Failed(io::Error),
}

#[derive(Debug)]
pub struct Baked {
    pub report: Report,
    pub ended: Ended,
}

pub(crate) fn acquire(cache: &Cache, key: &timeline::CacheKey, chunk: Span, initial: impl FnOnce() -> Arc<State>) -> Result<Result<Writer<StateCodec>, Skip>, Error> {
    match cache.writer(key, chunk, || StateCodec, initial) {
        Ok(writer) => Ok(Ok(writer)),
        Err(Error::WriterBusy) => Ok(Err(Skip::WriterBusy)),
        Err(Error::InUse) => Ok(Err(Skip::InUse)),
        Err(Error::ReadersPresent) => Ok(Err(Skip::ReadersPresent)),
        Err(error) => Err(error),
    }
}

pub(crate) fn writer(cache: &Cache, opened: &Opened, instance: &Instance, chunk: Span, initial: impl FnOnce() -> Arc<State>) -> Result<Result<Writer<StateCodec>, Skip>, Error> {
    acquire(cache, &dataset::cache_key(&opened.recording, instance, chunk), chunk, initial)
}

pub(crate) fn removed(writer: Writer<StateCodec>) -> io::Result<Done> {
    match writer.remove_file() {
        Ok(()) => Ok(Done::Skipped(Skip::Corrupt)),
        Err(Error::ReadersPresent) => Ok(Done::Skipped(Skip::ReadersPresent)),
        Err(error) => Err(io(error)),
    }
}

pub(crate) fn dispatch<W: Default>(units: &[Unit], workers: usize, stop: &AtomicBool, run: impl Fn(&Unit, &mut W) -> io::Result<bool> + Sync) -> Ended {
    for pass in [Pass::Coarse, Pass::Fine] {
        let phase: Vec<Unit> = units.iter().filter(|u| u.pass == pass).cloned().collect();
        match pool(&phase, workers, stop, &run) {
            Ended::Complete => {}
            ended => return ended,
        }
    }
    Ended::Complete
}

fn pool<W: Default>(units: &[Unit], workers: usize, stop: &AtomicBool, run: &(impl Fn(&Unit, &mut W) -> io::Result<bool> + Sync)) -> Ended {
    let next = AtomicUsize::new(0);
    let finished = AtomicUsize::new(0);
    let failure: Mutex<Option<io::Error>> = Mutex::new(None);
    std::thread::scope(|scope| {
        for worker in 0..workers.max(1) {
            let (next, finished, failure) = (&next, &finished, &failure);
            std::thread::Builder::new()
                .name(format!("bake worker {worker}"))
                .spawn_scoped(scope, move || {
                    let mut held = W::default();
                    loop {
                        if stop.load(Ordering::Relaxed) || failure.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some() {
                            return;
                        }
                        let Some(unit) = units.get(next.fetch_add(1, Ordering::Relaxed)) else { return };
                        match run(unit, &mut held) {
                            Ok(true) => {
                                finished.fetch_add(1, Ordering::Relaxed);
                            }
                            Ok(false) => {}
                            Err(error) => {
                                failure.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get_or_insert(error);
                                return;
                            }
                        }
                    }
                })
                .expect("bake worker thread");
        }
    });
    match failure.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner) {
        Some(error) => Ended::Failed(error),
        None if finished.into_inner() < units.len() => Ended::Interrupted,
        None => Ended::Complete,
    }
}

pub(crate) fn run_units<W: Default>(
    units: &[Unit],
    workers: usize,
    stop: &AtomicBool,
    progress: &(dyn Fn(Progress) + Sync),
    run: impl Fn(&Unit, &mut W) -> (Cost, io::Result<Done>) + Sync,
    through: impl Fn(&Unit) -> Option<i32> + Sync,
) -> (Report, Ended) {
    let report = Mutex::new(Report::new());
    let ended = dispatch(units, workers, stop, |unit, held: &mut W| {
        let (cost, done) = run(unit, held);
        let mut kept = report.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        kept.add(unit, cost);
        let done = done?;
        if let Done::Skipped(skip) = done {
            kept.skip(unit, skip);
        }
        drop(kept);
        progress(Progress { instance: unit.instance, chunk: unit.chunk, pass: unit.pass, through: through(unit), done });
        Ok(done != Done::Stopped)
    });
    (report.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner), ended)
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

fn coarse(opened: &Opened, cache: &Cache, instance: &Instance, chunk: Span, evaluator: &mut dyn Evaluate, stop: &AtomicBool, cost: &mut Cost) -> io::Result<Done> {
    let mut appender = match writer(cache, opened, instance, chunk, || settle(evaluator, chunk.first(), None)) {
        Ok(Ok(writer)) => Appender::new(writer),
        Ok(Err(skip)) => return Ok(Done::Skipped(skip)),
        Err(error) => return Err(io(error)),
    };
    match days(&mut appender, chunk, stop, cost, |hour| settle(evaluator, hour, None)) {
        Err(Error::Corrupt(_)) => return removed(appender.writer),
        Err(error) => return Err(io(error)),
        Ok(()) => {}
    }
    let complete = appender.writer.next_day().is_none();
    close(appender, cost).map_err(io)?;
    Ok(if complete { Done::Baked } else { Done::Stopped })
}

pub(crate) fn publish(cache: &Cache, manifest: &dataset::Manifest, key: &timeline::CacheKey, chunk: Span, published: &AtomicBool, done: Done) -> io::Result<()> {
    if done != Done::Baked || published.load(Ordering::Acquire) || cache.open(key, chunk, StateCodec).map_err(io)?.is_none() || published.swap(true, Ordering::AcqRel) {
        return Ok(());
    }
    dataset::write_manifest(cache, manifest).inspect_err(|_| published.store(false, Ordering::Release))
}

pub fn outputs(cache: &Cache, recording: &Recording, span: Span, plan: &Plan) -> Vec<PathBuf> {
    let mut timelines: Vec<PathBuf> = units_of(span, plan).iter().map(|u| cache.path(&dataset::cache_key(recording, &plan.instances[u.instance], u.chunk))).collect();
    timelines.sort_unstable();
    timelines.dedup();
    let mut out = vec![dataset::manifest_path(cache, recording)];
    out.extend(timelines);
    out
}

pub fn refuse_overwriting(input: &Path, cache: &Cache, recording: &Recording, span: Span, plan: &Plan) -> io::Result<()> {
    outputs(cache, recording, span, plan).iter().try_for_each(|output| platform::refuse_overwriting(input, output))
}

pub fn bake(opened: &Opened, cache: &Cache, plan: &Plan, progress: &(dyn Fn(Progress) + Sync), stop: &AtomicBool) -> Baked {
    let manifest = dataset::Manifest { recording: opened.recording.clone(), span: opened.span };
    let published = AtomicBool::new(false);
    let units = units(opened, plan);
    let run = |unit: &Unit, evaluators: &mut HashMap<usize, Box<dyn Evaluate>>| {
        let instance = &plan.instances[unit.instance];
        let made = match evaluators.remove(&unit.instance) {
            Some(held) => Ok(held),
            None => opened.source.in_scope(|| evaluator(opened, instance)),
        };
        let mut cost = Cost::default();
        let done = opened.source.in_scope(|| {
            made.and_then(|mut evaluator| {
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
            })
        });
        let key = dataset::cache_key(&opened.recording, instance, unit.chunk);
        (cost, done.and_then(|done| publish(cache, &manifest, &key, unit.chunk, &published, done).map(|()| done)))
    };
    let through = |unit: &Unit| frontier(cache, opened, &plan.instances[unit.instance], unit.chunk, unit.pass);
    let (mut report, ended) = run_units(&units, plan.workers, stop, progress, run, through);
    report.finish(cache, opened, plan);
    Baked { report, ended }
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
