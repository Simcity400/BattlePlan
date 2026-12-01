mod drive;
mod meter;
mod open;
mod pictures;
mod plan;
mod streams;
mod verify;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[cfg(test)]
mod review_tests;

use dataset::{Instance, Recording, StateCodec};
use timeline::{Cache, Span};

pub use meter::{Cost, Report};
pub use open::{Content, Inputs, Opened, cli_inputs, facts_key, open, open_with};
pub use pictures::{Pictures, verify_pictures};
pub use plan::{Pass, Plan, Unit, chains, units, units_of};
pub use streams::{discard as discard_stream, stream_frontier, stream_keys};
pub use verify::{ReadOnly, Verified, compare, fresh, other_cache_root, read_only, sample_hours, sampled, verify};

pub(crate) const COMMIT_HOURS: i32 = dataset::CHUNK_HOURS / 4;

#[cfg(test)]
pub(crate) use drive::acquire;

#[cfg(test)]
mod test_fold;

#[cfg(test)]
mod resume_tests;

#[cfg(test)]
mod fold_property;

#[cfg(test)]
mod facts_tests;

#[cfg(test)]
mod stream_tests;

#[cfg(test)]
mod present_tests;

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
            Skip::Corrupt => "the timeline was found corrupt again after it was rebuilt in this run, and was removed",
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
    pub pass: Pass,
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

pub(crate) trait Work: Sync {
    fn pass(&self) -> Pass;
}

impl Work for Unit {
    fn pass(&self) -> Pass {
        self.pass
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Job {
    pub chunk: Span,
    pub pass: Pass,
    pub units: Vec<Unit>,
}

impl Work for Job {
    fn pass(&self) -> Pass {
        self.pass
    }
}

pub(crate) enum Planned {
    Fold(Job),
    Decided(Unit, Done),
}

impl Work for Planned {
    fn pass(&self) -> Pass {
        match self {
            Planned::Fold(job) => job.pass,
            Planned::Decided(unit, _) => unit.pass,
        }
    }
}

fn passes(plan: &Plan) -> impl Iterator<Item = Pass> {
    [(plan.fine, Pass::Fine), (plan.coarse, Pass::Coarse)].into_iter().filter_map(|(wanted, pass)| wanted.then_some(pass))
}

pub(crate) fn plan_units(cache: &Cache, opened: &Opened, plan: &Plan, published: bool) -> Vec<Planned> {
    let mut decided = Vec::new();
    let mut folded = Vec::new();
    for unit in units(opened, plan) {
        let instance = &plan.instances[unit.instance];
        let Ok(registration) = registration_of(&plan.registered, instance) else {
            folded.push(unit);
            continue;
        };
        let (recording, chunk) = (&opened.recording, unit.chunk);
        if passes(plan).all(|pass| frontier(cache, recording, registration, instance, chunk, pass) == Some(chunk.last())) {
            if published {
                decided.push(Planned::Decided(unit, Done::Present));
            } else if scanned(cache, recording, registration, instance, chunk, plan) {
                decided.push(Planned::Decided(unit, Done::Baked));
            } else {
                folded.push(unit);
            }
            continue;
        }
        folded.push(unit);
    }
    decided.into_iter().chain(jobs(&folded).into_iter().map(Planned::Fold)).collect()
}

fn through(frontier: timeline::Frontier, chunk: Span, pass: Pass) -> Option<i32> {
    match pass {
        Pass::Coarse => frontier.coarse_through,
        Pass::Fine => (frontier.fine_through >= chunk.first()).then_some(frontier.fine_through),
    }
}

fn scanned(cache: &Cache, recording: &Recording, registration: dataset::Registration, instance: &Instance, chunk: Span, plan: &Plan) -> bool {
    let chain = !registration.chain()
        || cache.open(&dataset::cache_key(recording, instance, chunk), chunk, StateCodec).ok().flatten().is_some_and(|mut cursor| cursor.scan_chain().is_ok_and(|f| passes(plan).all(|pass| through(f, chunk, pass) == Some(chunk.last()))));
    let stream = registration.streams().is_none() || streams::verify_unit(cache, &streams::stream_keys(recording, instance, chunk), chunk).is_ok_and(|whole| whole.into_iter().all(|ok| ok));
    chain && stream
}

pub(crate) fn jobs(units: &[Unit]) -> Vec<Job> {
    let mut out: Vec<Job> = Vec::new();
    for unit in units {
        match out.iter_mut().find(|job| job.chunk == unit.chunk && job.pass == unit.pass) {
            Some(job) => job.units.push(unit.clone()),
            None => out.push(Job { chunk: unit.chunk, pass: unit.pass, units: vec![unit.clone()] }),
        }
    }
    out
}

pub(crate) fn dispatch<T: Work, W: Default>(items: &[T], workers: usize, stop: &AtomicBool, run: impl Fn(&T, &mut W) -> io::Result<bool> + Sync) -> Ended {
    for pass in [Pass::Coarse, Pass::Fine] {
        let phase: Vec<&T> = items.iter().filter(|u| u.pass() == pass).collect();
        match pool(&phase, workers, stop, &run) {
            Ended::Complete => {}
            ended => return ended,
        }
    }
    Ended::Complete
}

fn pool<T: Work, W: Default>(items: &[&T], workers: usize, stop: &AtomicBool, run: &(impl Fn(&T, &mut W) -> io::Result<bool> + Sync)) -> Ended {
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
    pub(crate) fn holds(&self, instance: usize) -> bool {
        self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().any(|(held, ..)| *held == instance)
    }

    fn add(&self, unit: &Unit, why: String) {
        let mut held = self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !held.iter().any(|(at, ..)| *at == unit.instance) {
            held.push((unit.instance, unit.label.clone(), why));
        }
    }

    fn named(&self) -> Vec<(String, String)> {
        self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().map(|(_, label, why)| (label.clone(), why.clone())).collect()
    }
}

pub(crate) fn run_units<T: Work, W: Default>(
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
    let ended = dispatch(items, workers, stop, |item, held: &mut W| {
        let mut finished = true;
        let mut failed = None;
        for (unit, cost, done) in run(item, held) {
            let mut kept = report.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            kept.add(&unit, cost);
            let done = match done {
                Ok(done) => done,
                Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                    withheld.add(&unit, error.to_string());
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
            progress(Progress { instance: unit.instance, chunk: unit.chunk, pass: unit.pass, through: through(&unit), done });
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

pub(crate) fn registration_of(registered: &[dataset::Registration], instance: &Instance) -> io::Result<dataset::Registration> {
    registered.iter().copied().find(|r| r.name() == instance.name()).ok_or_else(|| io::Error::other(format!("no fold is registered for {}", instance.name())))
}

fn fold_of(instance: &Instance) -> io::Result<&'static dataset::Dataset> {
    dataset::dataset(instance.name()).ok_or_else(|| io::Error::other(format!("no fold is registered for {}", instance.name())))
}

pub(crate) fn combine(a: io::Result<Done>, b: io::Result<Done>) -> io::Result<Done> {
    let rank = |d: &io::Result<Done>| match d {
        Err(_) => 3,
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

pub(crate) fn unit_lanes(recording: &Recording, registration: dataset::Registration, instance: &Instance, chunk: Span, fold: usize, plan: Option<&Plan>) -> UnitLanes {
    let chain = registration.chain().then(|| {
        let mut lane = drive::Lane::new(dataset::cache_key(recording, instance, chunk));
        lane.fold = Some(fold);
        if let Some(plan) = plan {
            lane.days = plan.coarse;
            lane.hours = plan.fine;
        }
        lane
    });
    let stream = registration.streams().map(|_| streams::StreamLane::new(fold, streams::stream_keys(recording, instance, chunk), chunk));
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
    if rebuild && done.as_ref().is_ok_and(|d| *d == Done::Baked) { Settles::Rebuild(cost) } else { Settles::Done(cost, done) }
}

fn run_job(opened: &Opened, cache: &Cache, plan: &Plan, job: &Job, stop: &AtomicBool) -> Vec<Outcome> {
    let made: io::Result<Vec<dataset::Registration>> = job.units.iter().map(|u| registration_of(&plan.registered, &plan.instances[u.instance])).collect();
    let registered = match made {
        Ok(registered) => registered,
        Err(error) => return job.units.iter().map(|u| (u.clone(), Cost::default(), Err(io::Error::other(error.to_string())))).collect(),
    };
    let mut folds: Vec<drive::Folding> = job.units.iter().zip(&registered).map(|(u, r)| drive::Folding::open(*r, &plan.instances[u.instance], &opened.facts)).collect();
    let recording = opened.source.replay_ref().recording();
    let mut feed = drive::Readers::new(recording, &opened.recording.segments, &registered, &opened.facts);
    let mut units: Vec<UnitLanes> = job.units.iter().zip(&registered).enumerate().map(|(i, (u, r))| unit_lanes(&opened.recording, *r, &plan.instances[u.instance], job.chunk, i, Some(plan))).collect();
    let mut lanes: Vec<drive::Lane> = units.iter_mut().filter_map(|u| u.chain.take()).collect();
    let mut stream_lanes: Vec<streams::StreamLane> = units.iter_mut().filter_map(|u| u.stream.take()).collect();
    drive::produce(cache, job.chunk, &mut lanes, &mut stream_lanes, &mut folds, &mut feed, stop);
    let mut lanes = lanes.into_iter().peekable();
    let mut stream_lanes = stream_lanes.into_iter().peekable();
    job.units
        .iter()
        .zip(&registered)
        .enumerate()
        .map(|(i, (unit, registration))| {
            let mut held = UnitLanes { chain: lanes.next_if(|l| l.fold == Some(i)), stream: stream_lanes.next_if(|l| l.fold == i) };
            match finish_unit(cache, job.chunk, &mut held) {
                Settles::Done(cost, done) => (unit.clone(), cost, done),
                Settles::Rebuild(spent) => {
                    let (mut cost, done) = rebuild_unit(opened, cache, *registration, &plan.instances[unit.instance], job.chunk, stop);
                    drive::add(&mut cost, &spent);
                    (unit.clone(), cost, done)
                }
            }
        })
        .collect()
}

#[expect(clippy::too_many_arguments, reason = "one unit is folded from its recording, its registration, its instance and chunk, the stop flag, a fresh fold and its feed")]
pub(crate) fn fold_unit<'a>(cache: &Cache, recording: &Recording, registration: dataset::Registration, instance: &Instance, chunk: Span, stop: &AtomicBool, fold: drive::Folding, feed: &mut (dyn drive::Feed + 'a)) -> (Cost, io::Result<Done>) {
    let mut lanes = unit_lanes(recording, registration, instance, chunk, 0, None);
    let mut folds = [fold];
    let mut chain: Vec<drive::Lane> = lanes.chain.take().into_iter().collect();
    let mut stream: Vec<streams::StreamLane> = lanes.stream.take().into_iter().collect();
    drive::produce(cache, chunk, &mut chain, &mut stream, &mut folds, feed, stop);
    let mut held = UnitLanes { chain: chain.pop(), stream: stream.pop() };
    match finish_unit(cache, chunk, &mut held) {
        Settles::Done(mut cost, done) => {
            cost.rebuilt += u64::from(matches!(done, Ok(Done::Baked)));
            (cost, done)
        }
        Settles::Rebuild(cost) => (cost, Ok(Done::Skipped(Skip::Corrupt))),
    }
}

fn rebuild_unit(opened: &Opened, cache: &Cache, registration: dataset::Registration, instance: &Instance, chunk: Span, stop: &AtomicBool) -> (Cost, io::Result<Done>) {
    let recording = opened.source.replay_ref().recording();
    let mut feed = drive::Readers::new(recording, &opened.recording.segments, &[registration], &opened.facts);
    fold_unit(cache, &opened.recording, registration, instance, chunk, stop, drive::Folding::open(registration, instance, &opened.facts), &mut feed)
}

pub fn rebake(opened: &Opened, cache: &Cache, instance: &Instance, chunk: Span, stop: &AtomicBool) -> io::Result<Done> {
    rebake_unit(opened, cache, dataset::Registration::Chain(fold_of(instance)?), instance, chunk, stop)
}

pub fn rebake_unit(opened: &Opened, cache: &Cache, registration: dataset::Registration, instance: &Instance, chunk: Span, stop: &AtomicBool) -> io::Result<Done> {
    let keys = registration.streams().map(|_| streams::stream_keys(&opened.recording, instance, chunk));
    let key = match (&keys, registration.chain()) {
        (_, true) => dataset::cache_key(&opened.recording, instance, chunk),
        (Some(keys), false) => keys[0].1.clone(),
        (None, false) => return Err(io::Error::other(format!("{instance} stores nothing"))),
    };
    let done = opened.source.in_scope(|| -> io::Result<Done> {
        if registration.chain() {
            platform::refuse_overwriting(&opened.path, &cache.path(&key))?;
            timeline_unit(cache, &key, chunk)?;
        }
        let chain_damaged = registration.chain() && chain_damaged(cache, &key, chunk);
        let mut stream_damaged = Vec::new();
        if let Some(keys) = &keys {
            for (level, k) in keys {
                platform::refuse_overwriting(&opened.path, &cache.stream_path(k))?;
                stream_damaged.push(stream_damaged_at(cache, k, level.span(chunk)));
            }
            if !chain_damaged && !stream_damaged[0] && stream_damaged.iter().any(|&damaged| damaged) {
                match streams::rebuild_levels(cache, keys, chunk)? {
                    streams::Levels::Rebuilt => return Ok(Done::Baked),
                    streams::Levels::Held => return Ok(Done::Skipped(Skip::ReadersPresent)),
                    streams::Levels::Unusable => {}
                }
            }
        }
        if chain_damaged && !cache.discard(&key)? {
            return Ok(Done::Skipped(Skip::ReadersPresent));
        }
        for ((_, k), _) in keys.iter().flatten().zip(&stream_damaged).filter(|(_, damaged)| **damaged) {
            if !cache.discard_stream(k)? {
                return Ok(Done::Skipped(Skip::ReadersPresent));
            }
        }
        rebuild_unit(opened, cache, registration, instance, chunk, stop).1
    })?;
    let manifest = dataset::Manifest { recording: opened.recording.clone(), span: opened.span };
    let held = done == Done::Skipped(Skip::ReadersPresent);
    Publication::default().settle(cache, &manifest, &[Settled { key: &key, chunk, done: Some(done), damaged: held, stream: !registration.chain() }])?;
    Ok(done)
}

#[cfg(test)]
pub(crate) fn rebake_with<'a>(input: &Path, cache: &Cache, key: &timeline::CacheKey, chunk: Span, stop: &AtomicBool, make: impl FnMut() -> io::Result<(Box<dyn dataset::Fold>, Box<dyn drive::Feed + 'a>)>) -> io::Result<Done> {
    platform::refuse_overwriting(input, &cache.path(key))?;
    timeline_unit(cache, key, chunk)?;
    if !cache.discard(key)? {
        return Ok(Done::Skipped(Skip::ReadersPresent));
    }
    drive::rebuild(cache, key, chunk, stop, make).1
}

fn chain_damaged(cache: &Cache, key: &timeline::CacheKey, chunk: Span) -> bool {
    let damage = |error: &timeline::Error| matches!(error, timeline::Error::Corrupt(_) | timeline::Error::Codec(_) | timeline::Error::WrongDelta { .. });
    match timeline::Cursor::open(&cache.path(key), key, chunk, StateCodec) {
        Ok(mut cursor) => cursor.scan_chain().is_err_and(|error| damage(&error)),
        Err(error) => damage(&error),
    }
}

fn stream_damaged_at(cache: &Cache, key: &timeline::CacheKey, span: Span) -> bool {
    let damage = |error: &timeline::Error| matches!(error, timeline::Error::Corrupt(_) | timeline::Error::Codec(_));
    match timeline::StreamCursor::open(&cache.stream_path(key), key, span) {
        Ok(mut cursor) => match cursor.verify() {
            Ok(found) => found.is_some(),
            Err(error) => damage(&error),
        },
        Err(error) => damage(&error),
    }
}

fn timeline_unit(cache: &Cache, key: &timeline::CacheKey, chunk: Span) -> io::Result<()> {
    let path = cache.path(key);
    match timeline::Cursor::open(&path, key, chunk, StateCodec) {
        Ok(_) | Err(timeline::Error::Corrupt(_) | timeline::Error::Codec(_) | timeline::Error::InUse) => Ok(()),
        Err(timeline::Error::Io(error)) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(timeline::Error::Mismatch(why)) => Err(io::Error::new(io::ErrorKind::InvalidData, format!("{} is not removed for a rebake: {why}", path.display()))),
        Err(timeline::Error::ForeignKey) => Err(io::Error::new(io::ErrorKind::InvalidData, format!("{} is not removed for a rebake: it is another unit's timeline", path.display()))),
        Err(error) => Err(io(error)),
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
    written: bool,
    bad: bool,
}

impl Publication {
    pub(crate) fn settle(&self, cache: &Cache, manifest: &dataset::Manifest, units: &[Settled<'_>]) -> io::Result<()> {
        let mut variant = self.variant.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if units.iter().any(|unit| unit.damaged && unit.done != Some(Done::Baked)) {
            variant.bad = true;
            variant.written = false;
            dataset::take_back_manifest(cache, manifest)?;
        }
        if variant.bad || variant.written {
            return Ok(());
        }
        for unit in units.iter().filter(|unit| unit.done == Some(Done::Baked)) {
            let held = if unit.stream { cache.open_stream(unit.key, unit.chunk).map_err(io)?.is_some() } else { cache.open(unit.key, unit.chunk, StateCodec).map_err(io)?.is_some() };
            if held {
                dataset::write_manifest(cache, manifest)?;
                variant.written = true;
                break;
            }
        }
        Ok(())
    }
}

pub(crate) fn settled(outcomes: &[(timeline::CacheKey, bool, Outcome)]) -> Vec<Settled<'_>> {
    outcomes.iter().map(|(key, stream, (unit, cost, done))| Settled { key, chunk: unit.chunk, done: done.as_ref().ok().copied(), damaged: cost.damaged > 0, stream: *stream }).collect()
}

pub(crate) fn publish_job(cache: &Cache, manifest: &dataset::Manifest, outcomes: Vec<(timeline::CacheKey, bool, Outcome)>, publication: &Publication) -> Vec<Outcome> {
    let refused = publication.settle(cache, manifest, &settled(&outcomes)).err().map(|error| error.to_string());
    outcomes
        .into_iter()
        .map(|(_, _, (unit, cost, done))| {
            let done = match (&refused, done) {
                (Some(why), Ok(Done::Baked)) => Err(io::Error::other(why.clone())),
                (_, done) => done,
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

pub fn outputs(cache: &Cache, recording: &Recording, span: Span, plan: &Plan) -> Vec<PathBuf> {
    let mut timelines: Vec<PathBuf> = Vec::new();
    for u in units_of(span, plan) {
        let instance = &plan.instances[u.instance];
        let registration = registration_of(&plan.registered, instance).ok();
        if registration.is_none_or(|r| r.chain()) {
            timelines.push(cache.path(&dataset::cache_key(recording, instance, u.chunk)));
        }
        if registration.and_then(|r| r.streams()).is_some() {
            timelines.extend(streams::stream_keys(recording, instance, u.chunk).iter().map(|(_, k)| cache.stream_path(k)));
        }
    }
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
    if let Err(error) = refuse_overwriting(&opened.path, cache, &opened.recording, opened.span, plan) {
        return Baked { report: Report::new(), ended: Ended::Failed(error) };
    }
    let manifest = dataset::Manifest { recording: opened.recording.clone(), span: opened.span };
    let publication = Publication::default();
    let published = dataset::manifest_for(cache, &opened.recording).is_ok_and(|held| held.as_ref() == Some(&manifest));
    let planned = plan_units(cache, opened, plan, published);
    let withheld = Withheld::default();
    let run = |work: &Planned, _: &mut ()| {
        let outcomes = match work {
            Planned::Fold(job) => {
                let job = Job { units: job.units.iter().filter(|u| !withheld.holds(u.instance)).cloned().collect(), ..job.clone() };
                if job.units.is_empty() { Vec::new() } else { opened.source.in_scope(|| run_job(opened, cache, plan, &job, stop)) }
            }
            Planned::Decided(unit, _) if withheld.holds(unit.instance) => Vec::new(),
            Planned::Decided(unit, done) => vec![(unit.clone(), Cost::default(), Ok(*done))],
        };
        let keyed = outcomes
            .into_iter()
            .map(|outcome| {
                let (key, stream) = unit_key(&opened.recording, plan, &plan.instances[outcome.0.instance], outcome.0.chunk);
                (key, stream, outcome)
            })
            .collect();
        publish_job(cache, &manifest, keyed, &publication)
    };
    let through = |unit: &Unit| {
        let instance = &plan.instances[unit.instance];
        registration_of(&plan.registered, instance).ok().and_then(|r| frontier(cache, &opened.recording, r, instance, unit.chunk, unit.pass))
    };
    let (mut report, ended) = run_units(&planned, plan.workers, stop, progress, &withheld, run, through);
    report.finish(cache, opened, plan);
    Baked { report, ended }
}

pub fn frontier(cache: &Cache, recording: &Recording, registration: dataset::Registration, instance: &Instance, chunk: Span, pass: Pass) -> Option<i32> {
    let chain = match registration.chain() {
        true => through(cache.open(&dataset::cache_key(recording, instance, chunk), chunk, StateCodec).ok().flatten()?.frontier(), chunk, pass)?,
        false => chunk.last(),
    };
    let stream = match registration.streams() {
        Some(_) => streams::stream_frontier(cache, &streams::stream_keys(recording, instance, chunk), chunk)?,
        None => chunk.last(),
    };
    Some(chain.min(stream))
}
