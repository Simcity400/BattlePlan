mod drive;
mod meter;
mod open;
mod pictures;
mod plan;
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
pub use plan::{Pass, Plan, Unit, units, units_of};
pub use verify::{ReadOnly, Verified, compare, fresh, other_cache_root, read_only, sample_hours, sampled, verify};

pub(crate) const COMMIT_HOURS: i32 = 168;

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

pub(crate) fn run_units<T: Work, W: Default>(
    items: &[T],
    workers: usize,
    stop: &AtomicBool,
    progress: &(dyn Fn(Progress) + Sync),
    run: impl Fn(&T, &mut W) -> Vec<Outcome> + Sync,
    through: impl Fn(&Unit) -> Option<i32> + Sync,
) -> (Report, Ended) {
    let report = Mutex::new(Report::new());
    let ended = dispatch(items, workers, stop, |item, held: &mut W| {
        let mut finished = true;
        let mut failed = None;
        for (unit, cost, done) in run(item, held) {
            let mut kept = report.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            kept.add(&unit, cost);
            let done = match done {
                Ok(done) => done,
                Err(error) => {
                    failed.get_or_insert(error);
                    continue;
                }
            };
            if let Done::Skipped(skip) = done {
                kept.skip(&unit, skip);
            }
            drop(kept);
            progress(Progress { instance: unit.instance, chunk: unit.chunk, pass: unit.pass, through: through(&unit), done });
            finished &= done != Done::Stopped;
        }
        failed.map_or(Ok(finished), Err)
    });
    (report.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner), ended)
}

fn io(error: timeline::Error) -> io::Error {
    io::Error::other(error.to_string())
}

fn fold_of(instance: &Instance) -> io::Result<&'static dataset::Dataset> {
    dataset::dataset(instance.name()).ok_or_else(|| io::Error::other(format!("no fold is registered for {}", instance.name())))
}

fn run_job(opened: &Opened, cache: &Cache, plan: &Plan, job: &Job, trusted: bool, stop: &AtomicBool) -> Vec<Outcome> {
    let made: io::Result<Vec<&'static dataset::Dataset>> = job.units.iter().map(|u| fold_of(&plan.instances[u.instance])).collect();
    let datasets = match made {
        Ok(datasets) => datasets,
        Err(error) => return job.units.iter().map(|u| (u.clone(), Cost::default(), Err(io::Error::other(error.to_string())))).collect(),
    };
    let mut folds: Vec<Box<dyn dataset::Fold>> = job.units.iter().zip(&datasets).map(|(u, d)| (d.open)(&plan.instances[u.instance], &opened.facts)).collect();
    let recording = opened.source.replay_ref().recording();
    let mut feed = drive::Readers::new(recording, &opened.recording.segments, &datasets);
    let mut lanes: Vec<drive::Lane> = job
        .units
        .iter()
        .map(|u| {
            let mut lane = drive::Lane::new(dataset::cache_key(&opened.recording, &plan.instances[u.instance], job.chunk));
            lane.trusted = trusted;
            lane
        })
        .collect();
    drive::produce(cache, job.chunk, job.pass, &mut lanes, &mut folds, &mut feed, stop);
    job.units
        .iter()
        .zip(lanes.iter_mut())
        .map(|(unit, lane)| match drive::finish(cache, job.chunk, lane) {
            drive::Finished::Done(done) => (unit.clone(), lane.cost, done),
            drive::Finished::Rebuild => {
                let (mut cost, done) = rebuild_unit(opened, cache, &plan.instances[unit.instance], job.chunk, &drive::passes(job.pass, plan.coarse), stop);
                drive::add(&mut cost, &lane.cost);
                (unit.clone(), cost, done)
            }
        })
        .collect()
}

fn rebuild_unit(opened: &Opened, cache: &Cache, instance: &Instance, chunk: Span, passes: &[Pass], stop: &AtomicBool) -> (Cost, io::Result<Done>) {
    let key = dataset::cache_key(&opened.recording, instance, chunk);
    let dataset = match fold_of(instance) {
        Ok(dataset) => dataset,
        Err(error) => return (Cost::default(), Err(error)),
    };
    let recording = opened.source.replay_ref().recording();
    drive::rebuild(cache, &key, chunk, passes, stop, || {
        let feed: Box<dyn drive::Feed> = Box::new(drive::Readers::new(recording, &opened.recording.segments, &[dataset]));
        Ok(((dataset.open)(instance, &opened.facts), feed))
    })
}

pub fn rebake(opened: &Opened, cache: &Cache, instance: &Instance, chunk: Span, stop: &AtomicBool) -> io::Result<Done> {
    let dataset = fold_of(instance)?;
    let recording = opened.source.replay_ref().recording();
    let key = dataset::cache_key(&opened.recording, instance, chunk);
    let done = opened.source.in_scope(|| {
        rebake_with(&opened.path, cache, &key, chunk, stop, || {
            let feed: Box<dyn drive::Feed> = Box::new(drive::Readers::new(recording, &opened.recording.segments, &[dataset]));
            Ok(((dataset.open)(instance, &opened.facts), feed))
        })
    })?;
    let manifest = dataset::Manifest { recording: opened.recording.clone(), span: opened.span };
    let held = done == Done::Skipped(Skip::ReadersPresent);
    Publication::default().settle(cache, &manifest, &[Settled { key: &key, chunk, done: Some(done), damaged: held }])?;
    Ok(done)
}

pub(crate) fn rebake_with<'a>(input: &Path, cache: &Cache, key: &timeline::CacheKey, chunk: Span, stop: &AtomicBool, make: impl FnMut() -> io::Result<(Box<dyn dataset::Fold>, Box<dyn drive::Feed + 'a>)>) -> io::Result<Done> {
    platform::refuse_overwriting(input, &cache.path(key))?;
    timeline_unit(cache, key, chunk)?;
    if !cache.discard(key)? {
        return Ok(Done::Skipped(Skip::ReadersPresent));
    }
    drive::rebuild(cache, key, chunk, &[Pass::Coarse, Pass::Fine], stop, make).1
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
            if cache.open(unit.key, unit.chunk, StateCodec).map_err(io)?.is_some() {
                dataset::displace_manifest(cache, manifest)?;
                dataset::write_manifest(cache, manifest)?;
                variant.written = true;
                break;
            }
        }
        Ok(())
    }
}

impl Publication {
    pub(crate) fn finish(&self, cache: &Cache, manifest: &dataset::Manifest, ended: &Ended) -> io::Result<()> {
        let variant = self.variant.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if matches!(ended, Ended::Complete) && variant.written && !variant.bad {
            dataset::settle_manifest(cache, &manifest.recording)?;
        }
        Ok(())
    }
}

pub(crate) fn settled(outcomes: &[(timeline::CacheKey, Outcome)]) -> Vec<Settled<'_>> {
    outcomes.iter().map(|(key, (unit, cost, done))| Settled { key, chunk: unit.chunk, done: done.as_ref().ok().copied(), damaged: cost.damaged > 0 }).collect()
}

pub(crate) fn publish_job(cache: &Cache, manifest: &dataset::Manifest, outcomes: Vec<(timeline::CacheKey, Outcome)>, publication: &Publication) -> Vec<Outcome> {
    let refused = publication.settle(cache, manifest, &settled(&outcomes)).err().map(|error| error.to_string());
    outcomes
        .into_iter()
        .map(|(_, (unit, cost, done))| {
            let done = match (&refused, done) {
                (Some(why), Ok(Done::Baked)) => Err(io::Error::other(why.clone())),
                (_, done) => done,
            };
            (unit, cost, done)
        })
        .collect()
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
    if let Err(error) = refuse_overwriting(&opened.path, cache, &opened.recording, opened.span, plan) {
        return Baked { report: Report::new(), ended: Ended::Failed(error) };
    }
    let manifest = dataset::Manifest { recording: opened.recording.clone(), span: opened.span };
    let publication = Publication::default();
    let trusted = dataset::read_manifests(cache, &opened.recording.identity).is_ok_and(|held| held.contains(&manifest));
    let jobs = jobs(&units(opened, plan));
    let run = |job: &Job, _: &mut ()| {
        let outcomes = opened.source.in_scope(|| run_job(opened, cache, plan, job, trusted, stop));
        let keyed = outcomes.into_iter().map(|outcome| (dataset::cache_key(&opened.recording, &plan.instances[outcome.0.instance], outcome.0.chunk), outcome)).collect();
        publish_job(cache, &manifest, keyed, &publication)
    };
    let through = |unit: &Unit| frontier(cache, opened, &plan.instances[unit.instance], unit.chunk, unit.pass);
    let (mut report, mut ended) = run_units(&jobs, plan.workers, stop, progress, run, through);
    if let Err(error) = publication.finish(cache, &manifest, &ended) {
        ended = Ended::Failed(error);
    }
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
