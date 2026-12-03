pub mod commands;
mod drive;
mod meter;
mod opened;
mod plan;
mod streams;
mod verify;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

#[cfg(test)]
mod review_tests;

use dataset::{Instance, Recording, StateCodec};
use timeline::{Cache, Span};

pub use meter::{Cost, Report};
pub use opened::{Opened, extent, facts_key, recording, snapshot_identity, snapshot_identity_of};
pub use plan::{Plan, Unit, instances_of, requested, units, units_of};
pub use dataset::{stream_frontier, stream_keys};
pub use verify::{ReadOnly, Verified, compare, fresh, other_cache_root, read_only, sample_hours, sampled, verify};

#[cfg(any(test, feature = "test-support"))]
pub mod testing;

#[cfg(any(test, feature = "test-support"))]
pub mod carried;

#[cfg(any(test, feature = "test-support"))]
pub mod shapes;

#[cfg(any(test, feature = "test-support"))]
pub mod shapes_cost;

#[cfg(any(test, feature = "test-support"))]
pub mod test_fold;

pub(crate) const COMMIT_HOURS: i32 = dataset::CHUNK_HOURS / 4;

#[cfg(test)]
pub(crate) use drive::acquire;

#[cfg(test)]
mod resume_tests;

#[cfg(test)]
mod fold_property;

#[cfg(test)]
mod shape_tests;

#[cfg(test)]
mod shapes_cost_tests;

#[cfg(test)]
mod stream_tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skip {
    WriterBusy,
    InUse,
    ReadersPresent,
    Corrupt,
    Unsettled(Option<dataset::Level>),
}

impl Skip {
    pub fn reason(self) -> &'static str {
        match self {
            Skip::WriterBusy => "another writer holds this timeline",
            Skip::InUse => "the timeline stayed in use or under eviction by another process and never settled",
            Skip::ReadersPresent => "the timeline must be rebuilt but a reader holds it open",
            Skip::Corrupt => "the timeline was found corrupt again after it was rebuilt in this run, and was removed",
            Skip::Unsettled(_) => "a file of the unit was removed or cut short by another process before the unit could be read whole",
        }
    }

    pub fn described(self) -> String {
        match self {
            Skip::Unsettled(None) => format!("{}: its chain", self.reason()),
            Skip::Unsettled(Some(dataset::Level::Hour)) => format!("{}: its hour stream", self.reason()),
            Skip::Unsettled(Some(dataset::Level::Shift(shift))) => format!("{}: its level of {} hours", self.reason(), 1u64 << shift),
            _ => self.reason().to_owned(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Done {
    Baked,
    Present,
    Skipped(Skip),
    Stopped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub instance: usize,
    pub chunk: Span,
    pub through: Option<i32>,
    pub done: Done,
}

#[derive(Debug)]
pub enum Ended {
    Complete,
    Skipped,
    Withheld(Vec<(String, String)>),
    Interrupted,
    Failed(io::Error),
}

#[derive(Debug)]
pub struct Baked {
    pub report: Report,
    pub ended: Ended,
}

pub(crate) fn fault(why: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why.into())
}

pub(crate) fn is_fault(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::InvalidData
}

#[derive(Clone, Debug)]
pub(crate) struct Job {
    pub units: Vec<Unit>,
}

impl Job {
    fn chunks(&self) -> Vec<Span> {
        let mut out: Vec<Span> = Vec::new();
        for unit in &self.units {
            if !out.contains(&unit.chunk) {
                out.push(unit.chunk);
            }
        }
        out
    }
}

pub(crate) enum Planned {
    Fold(Job),
    Decided(Unit, Result<Done, String>),
}

fn whole(frontier: timeline::Frontier, chunk: Span) -> bool {
    frontier.fine_through == chunk.last() && frontier.coarse_through == Some(chunk.last())
}

pub(crate) fn plan_units(cache: &Cache, opened: &Opened, plan: &Plan, published: bool, written: &Written) -> (Vec<Planned>, Vec<(Unit, Cost)>) {
    let mut decided = Vec::new();
    let mut folded = Vec::new();
    let mut scans = Vec::new();
    for unit in units(opened, plan) {
        let instance = &plan.instances[unit.instance];
        let registration = match registration_of(&plan.registered, instance) {
            Ok(registration) => registration,
            Err(error) => {
                decided.push(Planned::Decided(unit, Err(error.to_string())));
                continue;
            }
        };
        let (recording, chunk) = (&opened.recording, unit.chunk);
        if unsettled(cache, &dataset::unit_keys(recording, registration, instance, chunk), chunk).is_some() {
            folded.push(unit);
        } else if published {
            decided.push(Planned::Decided(unit, Ok(Done::Present)));
        } else if written.holds(&unit) {
            decided.push(Planned::Decided(unit, Ok(Done::Baked)));
        } else {
            let (checks, spent) = meter::timed(|| scanned(cache, recording, registration, instance, chunk));
            scans.push((unit.clone(), Cost { verify_ns: spent, ..Cost::default() }));
            if checks {
                decided.push(Planned::Decided(unit, Ok(Done::Baked)));
            } else {
                folded.push(unit);
            }
        }
    }
    let running = |unit: &Unit| registration_of(&plan.registered, &plan.instances[unit.instance]).is_ok_and(|r| r.seed() != dataset::Seed::HourBefore);
    (decided.into_iter().chain(jobs(&folded, running).into_iter().map(Planned::Fold)).collect(), scans)
}

pub(crate) fn unsettled(cache: &Cache, keys: &dataset::UnitKeys, chunk: Span) -> Option<Option<dataset::Level>> {
    if let Some(key) = &keys.chain
        && !cache.open(key, chunk, StateCodec).ok().flatten().is_some_and(|cursor| whole(cursor.frontier(), chunk))
    {
        return Some(None);
    }
    keys.streams
        .iter()
        .find(|(level, key)| cache.open_stream(key, level.span(chunk)).ok().flatten().is_none_or(|cursor| cursor.frontier().fine_through != level.span(chunk).last()))
        .map(|(level, _)| Some(*level))
}

fn scanned(cache: &Cache, recording: &Recording, registration: dataset::Registration, instance: &Instance, chunk: Span) -> bool {
    let keys = dataset::unit_keys(recording, registration, instance, chunk);
    let chain = keys.chain.as_ref().is_none_or(|key| cache.open(key, chunk, StateCodec).ok().flatten().is_some_and(|mut cursor| cursor.scan_chain().is_ok_and(|f| whole(f, chunk))));
    let stream = keys.streams.is_empty() || streams::verify_unit(cache, &keys.streams, chunk).is_ok_and(|checked| checked.into_iter().all(|ok| ok));
    chain && stream
}

pub(crate) fn jobs(units: &[Unit], running: impl Fn(&Unit) -> bool) -> Vec<Job> {
    let mut out: Vec<Job> = Vec::new();
    let mut carried: Vec<Unit> = Vec::new();
    for unit in units {
        if running(unit) {
            carried.push(unit.clone());
            continue;
        }
        match out.iter_mut().find(|job| job.units[0].chunk == unit.chunk) {
            Some(job) => job.units.push(unit.clone()),
            None => out.push(Job { units: vec![unit.clone()] }),
        }
    }
    if !carried.is_empty() {
        carried.sort_by_key(|unit| unit.chunk.first());
        out.insert(out.len().min(1), Job { units: carried });
    }
    out
}

pub(crate) fn pool<T: Sync, W: Default>(items: &[T], workers: usize, stop: &AtomicBool, run: impl Fn(&T, &mut W) -> io::Result<bool> + Sync) -> Ended {
    let next = AtomicUsize::new(0);
    let finished = AtomicUsize::new(0);
    let failure: Mutex<Option<io::Error>> = Mutex::new(None);
    std::thread::scope(|scope| {
        for worker in 0..workers.max(1) {
            let (next, finished, failure, run) = (&next, &finished, &failure, &run);
            std::thread::Builder::new()
                .name(format!("bake worker {worker}"))
                .spawn_scoped(scope, move || {
                    let mut held = W::default();
                    loop {
                        if stop.load(Ordering::Relaxed) || failure.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some() {
                            return;
                        }
                        let Some(item) = items.get(next.fetch_add(1, Ordering::Relaxed)) else { return };
                        match run(item, &mut held) {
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
        None if finished.into_inner() < items.len() => Ended::Interrupted,
        None => Ended::Complete,
    }
}

pub(crate) type Outcome = (Unit, Cost, io::Result<Done>);

#[derive(Default)]
pub(crate) struct Withheld {
    held: Mutex<Vec<(usize, String, String)>>,
}

impl Withheld {
    fn lock(&self) -> MutexGuard<'_, Vec<(usize, String, String)>> {
        self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn holds(&self, instance: usize) -> bool {
        self.lock().iter().any(|(held, ..)| *held == instance)
    }

    pub(crate) fn add(&self, unit: &Unit, why: &str) {
        hold(&mut self.lock(), unit, why);
    }

    fn named(&self) -> Vec<(String, String)> {
        self.lock().iter().map(|(_, label, why)| (label.clone(), why.clone())).collect()
    }

    fn why(&self, instance: usize) -> Option<String> {
        self.lock().iter().find(|(held, ..)| *held == instance).map(|(.., why)| why.clone())
    }
}

fn hold(held: &mut Vec<(usize, String, String)>, unit: &Unit, why: &str) {
    if !held.iter().any(|(at, ..)| *at == unit.instance) {
        held.push((unit.instance, unit.label.clone(), why.to_owned()));
    }
}

pub(crate) fn run_units<T: Sync, W: Default>(
    items: &[T],
    workers: usize,
    stop: &AtomicBool,
    progress: &(dyn Fn(Progress) + Sync),
    withheld: &Withheld,
    run: impl Fn(&T, &mut W) -> Vec<Outcome> + Sync,
    through: impl Fn(&Unit) -> Option<i32> + Sync,
) -> (Report, Ended) {
    let report = Mutex::new(Report::new());
    let skipped = AtomicBool::new(false);
    let ended = pool(items, workers, stop, |item, held: &mut W| {
        let mut finished = true;
        let mut failed = None;
        for (unit, cost, done) in run(item, held) {
            let mut kept = report.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            kept.add(&unit, cost);
            let done = match done {
                Ok(done) => done,
                Err(error) if is_fault(&error) => {
                    withheld.add(&unit, &error.to_string());
                    continue;
                }
                Err(error) => {
                    failed.get_or_insert(error);
                    continue;
                }
            };
            if let Done::Skipped(skip) = done {
                kept.skip(&unit, skip);
                skipped.store(true, Ordering::Relaxed);
            }
            drop(kept);
            let decided = matches!(done, Done::Baked | Done::Present).then(|| withheld.lock());
            if decided.as_ref().is_some_and(|held| held.iter().any(|(at, ..)| *at == unit.instance)) {
                continue;
            }
            progress(Progress { instance: unit.instance, chunk: unit.chunk, through: through(&unit), done });
            drop(decided);
            finished &= done != Done::Stopped;
        }
        failed.map_or(Ok(finished), Err)
    });
    let named = withheld.named();
    let ended = match ended {
        Ended::Complete | Ended::Skipped if !named.is_empty() => Ended::Withheld(named),
        Ended::Complete if skipped.into_inner() => Ended::Skipped,
        ended => ended,
    };
    (report.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner), ended)
}

fn io(error: timeline::Error) -> io::Error {
    io::Error::other(error.to_string())
}

pub fn registration_of(registered: &[dataset::Registration], instance: &Instance) -> io::Result<dataset::Registration> {
    registered.iter().copied().find(|r| r.name() == instance.name()).ok_or_else(|| fault(format!("no fold is registered for {}", instance.name())))
}

pub fn chain_of(registered: &[dataset::Registration], instance: &Instance) -> io::Result<&'static dataset::Dataset> {
    match registered.iter().copied().find(|r| r.name() == instance.name()) {
        Some(dataset::Registration::Chain(dataset)) => Ok(dataset),
        Some(dataset::Registration::Stream(_)) => Err(io::Error::other(format!("{} is a stream dataset, not a table chain", instance.name()))),
        None => Err(io::Error::other(format!("no fold is registered for {}", instance.name()))),
    }
}

pub(crate) fn combine(a: io::Result<Done>, b: io::Result<Done>) -> io::Result<Done> {
    let rank = |d: &io::Result<Done>| match d {
        Err(error) if is_fault(error) => 3,
        Err(_) => 4,
        Ok(Done::Skipped(_)) => 2,
        Ok(Done::Stopped) => 1,
        Ok(Done::Baked | Done::Present) => 0,
    };
    if rank(&a) >= rank(&b) { a } else { b }
}

pub(crate) struct UnitLanes {
    pub chain: Option<drive::Lane>,
    pub stream: Option<streams::StreamLane>,
}

pub(crate) fn unit_lanes(recording: &Recording, registration: dataset::Registration, instance: &Instance, chunk: Span, fold: usize) -> UnitLanes {
    let keys = dataset::unit_keys(recording, registration, instance, chunk);
    let chain = keys.chain.map(|key| {
        let mut lane = drive::Lane::new(key);
        lane.fold = Some(fold);
        lane
    });
    let stream = (!keys.streams.is_empty()).then(|| streams::StreamLane::of(registration, fold, keys.streams, chunk));
    UnitLanes { chain, stream }
}

pub(crate) enum Settles {
    Done(Cost, io::Result<Done>),
    Rebuild(Cost),
}

pub(crate) fn finish_unit(cache: &Cache, chunk: Span, lanes: &mut UnitLanes) -> Settles {
    let mut cost = Cost::default();
    let mut done: io::Result<Done> = Ok(Done::Baked);
    let mut rebuild = false;
    if let Some(lane) = lanes.chain.as_mut() {
        match drive::finish(cache, chunk, lane) {
            drive::Finished::Done(d) => done = combine(done, d),
            drive::Finished::Rebuild => rebuild = true,
        }
        drive::add(&mut cost, &lane.cost);
    }
    if let Some(lane) = lanes.stream.as_mut() {
        match streams::finish(cache, chunk, lane) {
            streams::Finished::Done(d) => done = combine(done, d),
            streams::Finished::Rebuild => rebuild = true,
        }
        drive::add(&mut cost, &lane.cost);
    }
    if rebuild && done.as_ref().is_ok_and(|d| *d == Done::Baked) {
        return Settles::Rebuild(cost);
    }
    let keys = dataset::UnitKeys { chain: lanes.chain.as_ref().map(|lane| lane.key.clone()), streams: lanes.stream.as_ref().map(|lane| lane.keys.clone()).unwrap_or_default() };
    if matches!(done, Ok(Done::Baked))
        && let Some(file) = unsettled(cache, &keys, chunk)
    {
        done = Ok(Done::Skipped(Skip::Unsettled(file)));
    }
    Settles::Done(cost, done)
}

fn run_job(opened: &Opened, cache: &Cache, plan: &Plan, job: &Job, stop: &AtomicBool, withheld: &Withheld) -> Vec<Outcome> {
    let mut held: Vec<usize> = Vec::new();
    for unit in &job.units {
        if !held.contains(&unit.instance) {
            held.push(unit.instance);
        }
    }
    let made: io::Result<Vec<dataset::Registration>> = held.iter().map(|&at| registration_of(&plan.registered, &plan.instances[at])).collect();
    let registered = match made {
        Ok(registered) => registered,
        Err(error) => return job.units.iter().map(|u| (u.clone(), Cost::default(), Err(fault(error.to_string())))).collect(),
    };
    let fold_of = |unit: &Unit| held.iter().position(|&at| at == unit.instance).unwrap_or(0);
    let mut folds: Vec<drive::Folding> = held.iter().zip(&registered).map(|(&at, r)| drive::Folding::open(*r, &plan.instances[at], &opened.facts)).collect();
    let recording = opened.replay_ref().recording();
    let mut feed = drive::Readers::new(recording, &opened.recording.segments, &registered, &opened.facts);
    let chunks = job.chunks();
    let mut out = Vec::with_capacity(job.units.len());
    let mut carried = vec![drive::Carry::default(); folds.len()];
    for (at, &chunk) in chunks.iter().enumerate() {
        let here: Vec<&Unit> = job.units.iter().filter(|u| u.chunk == chunk).collect();
        for (fold, carry) in carried.iter_mut().enumerate() {
            carry.keep = job.units.iter().any(|u| fold_of(u) == fold && chunks[at + 1..].contains(&u.chunk));
        }
        let mut units: Vec<UnitLanes> = here.iter().map(|u| unit_lanes(&opened.recording, registered[fold_of(u)], &plan.instances[u.instance], chunk, fold_of(u))).collect();
        let mut lanes: Vec<drive::Lane> = units.iter_mut().filter_map(|u| u.chain.take()).collect();
        let mut stream_lanes: Vec<streams::StreamLane> = units.iter_mut().filter_map(|u| u.stream.take()).collect();
        let faulted = |fold: usize, why: &str| {
            if let Some(unit) = here.iter().find(|u| fold_of(u) == fold) {
                withheld.add(unit, why);
            }
        };
        drive::run_lanes(cache, chunk, (&mut lanes, &mut stream_lanes), &mut folds, &mut feed, stop, &faulted, &mut carried);
        let mut lanes = lanes.into_iter().peekable();
        let mut stream_lanes = stream_lanes.into_iter().peekable();
        for unit in here {
            let (fold, registration) = (fold_of(unit), registered[fold_of(unit)]);
            let mut lanes_of = UnitLanes { chain: lanes.next_if(|l| l.fold == Some(fold)), stream: stream_lanes.next_if(|l| l.fold == fold) };
            out.push(match finish_unit(cache, chunk, &mut lanes_of) {
                Settles::Done(cost, done) => (unit.clone(), cost, done),
                Settles::Rebuild(spent) => {
                    let (mut cost, done) = rebuild_unit(opened, cache, (unit, registration, &plan.instances[unit.instance]), chunk, stop, withheld);
                    drive::add(&mut cost, &spent);
                    (unit.clone(), cost, done)
                }
            });
        }
    }
    out
}

fn rebuild_unit(opened: &Opened, cache: &Cache, (unit, registration, instance): (&Unit, dataset::Registration, &Instance), chunk: Span, stop: &AtomicBool, withheld: &Withheld) -> (Cost, io::Result<Done>) {
    let mut feed = drive::Readers::new(opened.replay_ref().recording(), &opened.recording.segments, &[registration], &opened.facts);
    let mut lanes = unit_lanes(&opened.recording, registration, instance, chunk, 0);
    let mut folds = [drive::Folding::open(registration, instance, &opened.facts)];
    let mut chain: Vec<drive::Lane> = lanes.chain.take().into_iter().collect();
    let mut stream: Vec<streams::StreamLane> = lanes.stream.take().into_iter().collect();
    drive::run_lanes(cache, chunk, (&mut chain, &mut stream), &mut folds, &mut feed, stop, &|_, why| withheld.add(unit, why), &mut []);
    let mut held = UnitLanes { chain: chain.pop(), stream: stream.pop() };
    match finish_unit(cache, chunk, &mut held) {
        Settles::Done(mut cost, done) => {
            cost.rebuilt += u64::from(matches!(done, Ok(Done::Baked)));
            (cost, done)
        }
        Settles::Rebuild(cost) => (cost, Ok(Done::Skipped(Skip::Corrupt))),
    }
}

pub(crate) struct Settled<'a> {
    pub key: &'a timeline::CacheKey,
    pub chunk: Span,
    pub done: Option<Done>,
    pub damaged: bool,
    pub stream: bool,
}

#[derive(Default)]
pub(crate) struct Publication {
    variant: Mutex<Variant>,
}

#[derive(Default)]
struct Variant {
    verified: bool,
    bad: bool,
}

impl Publication {
    pub(crate) fn settle(&self, cache: &Cache, manifest: &dataset::Manifest, units: &[Settled<'_>]) -> io::Result<()> {
        let mut variant = self.variant.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if units.iter().any(|unit| unit.damaged && unit.done != Some(Done::Baked)) {
            variant.bad = true;
            dataset::take_back_manifest(cache, manifest)?;
        }
        if variant.bad || variant.verified {
            return Ok(());
        }
        for unit in units.iter().filter(|unit| matches!(unit.done, Some(Done::Baked | Done::Present))) {
            let held = if unit.stream { cache.open_stream(unit.key, unit.chunk).map_err(io)?.is_some() } else { cache.open(unit.key, unit.chunk, StateCodec).map_err(io)?.is_some() };
            if held {
                variant.verified = true;
                break;
            }
        }
        Ok(())
    }

    pub(crate) fn finish(&self, cache: &Cache, manifest: &dataset::Manifest) -> io::Result<()> {
        let variant = self.variant.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if variant.verified && !variant.bad { dataset::write_manifest(cache, manifest) } else { Ok(()) }
    }
}

fn full(plan: &Plan) -> bool {
    plan.through.is_none()
        && plan.registered.iter().all(|registration| {
            let descriptor = registration.descriptor();
            plan.instances.contains(&descriptor.instance(descriptor.defaults()))
        })
}

pub(crate) fn settled(outcomes: &[(timeline::CacheKey, bool, Outcome)]) -> Vec<Settled<'_>> {
    outcomes.iter().map(|(key, stream, (unit, cost, done))| Settled { key, chunk: unit.chunk, done: done.as_ref().ok().copied(), damaged: cost.damaged > 0, stream: *stream }).collect()
}

pub(crate) fn publish_job(cache: &Cache, manifest: &dataset::Manifest, outcomes: Vec<(timeline::CacheKey, bool, Outcome)>, publication: &Publication, withheld: &Withheld) -> Vec<Outcome> {
    let mut held = withheld.lock();
    for (_, _, (unit, _, done)) in &outcomes {
        if let Err(error) = done
            && is_fault(error)
        {
            hold(&mut held, unit, &error.to_string());
        }
    }
    let outcomes: Vec<(timeline::CacheKey, bool, Outcome)> = outcomes
        .into_iter()
        .map(|(key, stream, (unit, cost, done))| {
            let done = match held.iter().find(|(at, ..)| *at == unit.instance) {
                Some((.., why)) if matches!(done, Ok(Done::Baked | Done::Present)) => Err(fault(why.clone())),
                _ => done,
            };
            (key, stream, (unit, cost, done))
        })
        .collect();
    let refused = publication.settle(cache, manifest, &settled(&outcomes)).err().map(|error| error.to_string());
    drop(held);
    outcomes
        .into_iter()
        .map(|(_, _, (unit, cost, done))| {
            let done = match &refused {
                Some(why) => Err(io::Error::other(why.clone())),
                None => done,
            };
            (unit, cost, done)
        })
        .collect()
}

pub(crate) fn unit_key(recording: &Recording, plan: &Plan, instance: &Instance, chunk: Span) -> (timeline::CacheKey, bool) {
    match registration_of(&plan.registered, instance) {
        Ok(r) if !r.chain() => (dataset::stream_key(recording, instance, chunk, dataset::Level::Hour), true),
        _ => (dataset::cache_key(recording, instance, chunk), false),
    }
}

pub fn outputs(cache: &Cache, manifest: &dataset::Manifest, plan: &Plan) -> Vec<PathBuf> {
    let mut timelines: Vec<PathBuf> = Vec::new();
    for u in units_of(manifest.span, plan) {
        let instance = &plan.instances[u.instance];
        match registration_of(&plan.registered, instance) {
            Ok(registration) => timelines.extend(dataset::unit_keys(&manifest.recording, registration, instance, u.chunk).paths(cache)),
            Err(_) => timelines.push(cache.path(&dataset::cache_key(&manifest.recording, instance, u.chunk))),
        }
    }
    timelines.sort_unstable();
    timelines.dedup();
    let mut out = vec![dataset::manifest_path(cache, manifest), dataset::report_path(cache, manifest), dataset::discovery_path(cache, manifest)];
    out.extend(timelines);
    out
}

pub fn refuse_overwriting(input: &Path, cache: &Cache, manifest: &dataset::Manifest, plan: &Plan) -> io::Result<()> {
    outputs(cache, manifest, plan).iter().try_for_each(|output| platform::refuse_overwriting(input, output))
}

#[derive(Debug, Default)]
pub struct Written(Mutex<std::collections::HashSet<(String, i32, i32)>>);

impl Written {
    pub fn wrote(&self, label: String, chunk: Span) {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert((label, chunk.first(), chunk.last()));
    }

    fn holds(&self, unit: &Unit) -> bool {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(&(unit.label.clone(), unit.chunk.first(), unit.chunk.last()))
    }
}

pub fn bake(opened: &Opened, cache: &Cache, plan: &Plan, progress: &(dyn Fn(Progress) + Sync), stop: &AtomicBool) -> Baked {
    bake_after(opened, cache, plan, &Written::default(), progress, stop)
}

pub fn bake_after(opened: &Opened, cache: &Cache, plan: &Plan, written: &Written, progress: &(dyn Fn(Progress) + Sync), stop: &AtomicBool) -> Baked {
    let mut report = Report::new();
    let manifest = dataset::Manifest { recording: opened.recording.clone(), span: opened.span };
    if let Err(error) = refuse_overwriting(&opened.path, cache, &manifest, plan) {
        return Baked { report, ended: Ended::Failed(error) };
    }
    let publication = Publication::default();
    let withheld = Withheld::default();
    let published = dataset::published(cache, &manifest).unwrap_or(false);
    let (planned, scans) = plan_units(cache, opened, plan, published, written);
    for (unit, cost) in scans {
        report.add(&unit, cost);
    }
    let through = |unit: &Unit| {
        let instance = &plan.instances[unit.instance];
        registration_of(&plan.registered, instance).ok().and_then(|r| frontier(cache, &opened.recording, r, instance, unit.chunk))
    };
    let gone = |unit: &Unit| {
        let instance = &plan.instances[unit.instance];
        registration_of(&plan.registered, instance).is_ok_and(|r| unsettled(cache, &dataset::unit_keys(&opened.recording, r, instance, unit.chunk), unit.chunk).is_some())
    };
    let started = std::sync::OnceLock::new();
    let fold = |job: &Job| {
        let job = Job { units: job.units.iter().filter(|u| !withheld.holds(u.instance)).cloned().collect() };
        if job.units.is_empty() {
            return Vec::new();
        }
        match started.get_or_init(|| dataset::write_discovery(cache, &manifest).map_err(|error| format!("the bake could not record that it started: {error}"))) {
            Ok(()) => opened.in_scope(|| run_job(opened, cache, plan, &job, stop, &withheld)),
            Err(why) => job.units.iter().map(|unit| (unit.clone(), Cost::default(), Err(io::Error::other(why.clone())))).collect(),
        }
    };
    let run = |work: &Planned, _: &mut ()| {
        let outcomes = match work {
            Planned::Fold(job) => fold(job),
            Planned::Decided(unit, Ok(Done::Present | Done::Baked)) if gone(unit) => fold(&Job { units: vec![unit.clone()] }),
            Planned::Decided(unit, done) => vec![(unit.clone(), Cost::default(), done.clone().map_err(fault))],
        };
        let keyed = outcomes
            .into_iter()
            .map(|outcome| {
                let (key, stream) = unit_key(&opened.recording, plan, &plan.instances[outcome.0.instance], outcome.0.chunk);
                (key, stream, outcome)
            })
            .collect();
        publish_job(cache, &manifest, keyed, &publication, &withheld)
    };
    let whole_units = Mutex::new(vec![0usize; plan.instances.len()]);
    let why_not = Mutex::new(vec![None::<String>; plan.instances.len()]);
    let counted = |p: Progress| {
        match p.done {
            Done::Baked | Done::Present => whole_units.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[p.instance] += 1,
            Done::Skipped(skip) => {
                why_not.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[p.instance].get_or_insert_with(|| skip.described());
            }
            Done::Stopped => {}
        }
        progress(p);
    };
    let (ran, ended) = run_units(&planned, plan.workers, stop, &counted, &withheld, run, through);
    report.absorb(ran);
    let ended = if full(plan) && matches!(ended, Ended::Complete | Ended::Skipped | Ended::Withheld(_)) {
        let whole_units = whole_units.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner);
        let why_not = why_not.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner);
        let expected = units_of(opened.span, plan);
        let reported: Vec<(String, u32, dataset::Reported)> = plan
            .instances
            .iter()
            .enumerate()
            .filter(|(at, instance)| !plan.instances[..*at].contains(instance))
            .map(|(at, instance)| {
                let outcome = match withheld.why(at) {
                    Some(why) => dataset::Reported::Withheld(why),
                    None if whole_units[at] == expected.iter().filter(|u| u.instance == at).count() => dataset::Reported::Whole,
                    None => dataset::Reported::Incomplete(why_not[at].clone().unwrap_or_else(|| "not every unit of it was baked in this run".to_owned())),
                };
                (instance.to_string(), instance.descriptor.version, outcome)
            })
            .collect();
        match publication.finish(cache, &manifest).and_then(|()| dataset::write_report(cache, &manifest, &reported)) {
            Ok(()) => ended,
            Err(error) => Ended::Failed(error),
        }
    } else {
        ended
    };
    report.finish(cache, opened, plan);
    Baked { report, ended }
}

pub fn frontier(cache: &Cache, recording: &Recording, registration: dataset::Registration, instance: &Instance, chunk: Span) -> Option<i32> {
    let held = dataset::frontier(cache, recording, registration, instance, chunk).ok().flatten()?;
    let through = held.fine_through.min(held.coarse_through?);
    (through >= chunk.first()).then_some(through)
}
