mod ahead;
pub mod at_hour;
pub mod combat;
pub(crate) mod shown_vision;
pub mod details;
pub mod engaged_form;
pub mod feed;
pub mod fixed_turn;
pub mod mirror;
pub mod piece;
pub mod standing;
mod script_values;
pub mod timeline;
pub mod views;
#[cfg(any(test, feature = "test-support"))]
pub mod shared_maps_tests;
#[cfg(test)]
mod tests;
pub mod units;

use crate::layers::{Read, Upstream, Settling, Gpu, Inputs, Installs, Layer, View};
use mirror::{Mirror, Mirrors};
use playhead::{Consumer, Declared, Lanes, Playhead, Reader, Settings, Step, pages::Pages};
use replay_columnar::state::Kind;
use replay_data::{Hour, rows::TableId};
use viewer_counter_kit::Kinds;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    io,
    ops::RangeBounds,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering},
        mpsc::{self, Receiver, Sender, TryRecvError},
    },
    time::{Duration, Instant},
};
use units::Units;

pub type Hook = Box<dyn FnMut(&Step, &Lanes<'_>) + Send>;

type HookList = Vec<(u64, Arc<Mutex<Hook>>)>;

#[derive(Default)]
pub struct Hooks {
    held: Mutex<Arc<HookList>>,
    next: AtomicU64,
}

impl Hooks {
    pub fn add(&self, hook: Hook) -> u64 {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        Arc::make_mut(&mut lock(&self.held)).push((id, Arc::new(Mutex::new(hook))));
        id
    }

    pub fn remove(&self, id: u64) {
        let removed = {
            let mut hooks = lock(&self.held);
            hooks.iter().position(|(held, _)| *held == id).map(|at| Arc::make_mut(&mut hooks).remove(at))
        };
        drop(removed);
    }

    fn run(&self, step: &Step, lanes: &Lanes<'_>) {
        let hooks = Arc::clone(&lock(&self.held));
        for (_, hook) in hooks.iter() {
            lock(hook)(step, lanes);
        }
    }
}

pub fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub trait Clocks {
    fn step_hours(&self) -> Hour;
    fn holding(&self) -> Option<u64>;
    fn head(&self, now: Instant) -> Hour;
    fn play(&self, speed: f64);
    fn pace(&self, speed: f64);
    fn pause(&self);
    fn seek(&self, hour: Hour);
    fn place(&self, hour: Hour);
    fn clamp(&self, hour: Hour) -> Hour;
    fn anchor(&self, position: f64, playing: bool, speed: f64, at: Instant, sought: bool);
    fn epoch(&self) -> u64;
    fn frame_rate(&self, rate: f64);
    fn clock_position_at(&self, now: Instant) -> (f64, Option<f64>);
}

impl Clocks for Playhead {
    fn step_hours(&self) -> Hour {
        Playhead::step_hours(self)
    }

    fn holding(&self) -> Option<u64> {
        Playhead::holding(self)
    }

    fn head(&self, now: Instant) -> Hour {
        Playhead::head(self, now)
    }

    fn play(&self, speed: f64) {
        Playhead::play(self, speed);
    }

    fn pace(&self, speed: f64) {
        Playhead::pace(self, speed);
    }

    fn pause(&self) {
        Playhead::pause(self);
    }

    fn seek(&self, hour: Hour) {
        Playhead::seek(self, hour);
    }

    fn place(&self, hour: Hour) {
        Playhead::place(self, hour);
    }

    fn clamp(&self, hour: Hour) -> Hour {
        self.timeline().clamp(hour)
    }

    fn anchor(&self, position: f64, playing: bool, speed: f64, at: Instant, sought: bool) {
        Playhead::anchor(self, position, playing, speed, at, sought);
    }

    fn epoch(&self) -> u64 {
        Playhead::epoch(self)
    }

    fn frame_rate(&self, rate: f64) {
        Playhead::frame_rate(self, rate);
    }

    fn clock_position_at(&self, now: Instant) -> (f64, Option<f64>) {
        Playhead::clock_position_at(self, now)
    }
}

#[derive(Default)]
pub struct Anchors(Mutex<(Option<Hour>, Option<(bool, u64)>)>);

impl Anchors {
    pub fn anchor(&self, clock: &impl Clocks, hour: Hour, playing: bool, speed: f64, sought: bool) {
        clock.frame_rate(step_rate());
        let mut held = lock(&self.0);
        let pace = (playing && speed > 0.0, speed.to_bits());
        let old_step = clock.step_hours();
        let at = held.0 == Some(hour) && (clock.holding().is_some() || (clock.head(Instant::now()) == hour && held.1.is_none_or(|(moving, _)| !moving)));
        if held.1 != Some(pace) {
            if pace.0 {
                clock.play(speed);
            } else {
                clock.pace(speed);
                clock.pause();
            }
            held.1 = Some(pace);
        }
        if (sought && !at) || clock.step_hours() < old_step {
            clock.seek(hour);
            held.0 = Some(hour);
        } else if !pace.0 && clock.head(Instant::now()) != clock.clamp(hour) {
            clock.place(hour);
            held.0 = Some(hour);
        }
    }

    pub fn follow(&self, clock: &impl Clocks, position: f64, playing: bool, speed: f64, at: Instant, sought: bool) -> u64 {
        clock.frame_rate(step_rate());
        let mut held = lock(&self.0);
        let pace = (playing && speed > 0.0, speed.to_bits());
        let previous_step = clock.step_hours();
        if held.1.is_none_or(|(_, previous)| previous != pace.1) {
            clock.pace(speed);
        }
        let seek = sought || clock.step_hours() < previous_step;
        held.1 = Some(pace);
        if seek {
            held.0 = Some(position.floor() as Hour);
        }
        clock.anchor(position, pace.0, speed, at, seek);
        clock.epoch()
    }

    pub fn resume_after_seek(&self, clock: &impl Clocks, hour: Hour, fraction: f64, join_running: bool, speed: f64, now: Instant) -> (Hour, f64) {
        clock.frame_rate(step_rate());
        let mut held = lock(&self.0);
        let (position, moving) = clock.clock_position_at(now);
        if join_running && moving == Some(speed) {
            let hour = position.floor();
            return (hour as Hour, position - hour);
        }
        if held.1.is_none_or(|(_, previous)| previous != speed.to_bits()) {
            clock.pace(speed);
        }
        clock.anchor(f64::from(hour) + fraction, true, speed, now, false);
        held.1 = Some((true, speed.to_bits()));
        (hour, fraction)
    }

    pub fn paused(&self) -> bool {
        matches!(lock(&self.0).1, Some((false, _)))
    }

    fn exact(&self, clock: &impl Clocks, hour: Hour, decided: u64) -> bool {
        let mut held = lock(&self.0);
        if clock.epoch() != decided {
            return false;
        }
        clock.seek(hour);
        held.0 = Some(hour);
        true
    }

    pub fn anchored(&self) -> bool {
        lock(&self.0).0.is_some()
    }

    pub fn sought(&self) -> Option<Hour> {
        lock(&self.0).0
    }
}

pub trait MapClock: Send + Sync {
    fn head(&self, now: Instant) -> Hour;
    fn head_from(&self, at: Hour, ahead: std::time::Duration) -> Option<Hour>;
    fn epoch(&self) -> u64;
    fn playing(&self) -> bool;
    fn error(&self) -> Option<String>;
    fn anchor(&self, hour: Hour, playing: bool, speed: f64, sought: bool);
    fn follow(&self, position: f64, playing: bool, speed: f64, at: Instant, sought: bool) -> u64;
    fn follow_rate(&self);
}

impl MapClock for Entry {
    fn head(&self, now: Instant) -> Hour {
        self.playhead.head(now)
    }

    fn head_from(&self, at: Hour, ahead: std::time::Duration) -> Option<Hour> {
        self.playhead.head_from(at, ahead)
    }

    fn epoch(&self) -> u64 {
        self.playhead.epoch()
    }

    fn playing(&self) -> bool {
        self.playhead.playing()
    }

    fn error(&self) -> Option<String> {
        self.playhead.error()
    }

    fn anchor(&self, hour: Hour, playing: bool, speed: f64, sought: bool) {
        Entry::anchor(self, hour, playing, speed, sought);
    }

    fn follow(&self, position: f64, playing: bool, speed: f64, at: Instant, sought: bool) -> u64 {
        Entry::follow(self, position, playing, speed, at, sought)
    }

    fn follow_rate(&self) {
        Entry::follow_rate(self);
    }
}

pub struct Entry {
    playhead: Playhead,
    pages: Arc<dyn Pages>,
    kinds: Arc<Vec<Vec<Kind>>>,
    hooks: Arc<Hooks>,
    anchors: Anchors,
    capture: std::sync::OnceLock<replay_data::scope::CaptureMode>,
    maps: std::sync::atomic::AtomicUsize,
}

impl Entry {
    pub fn anchor(&self, hour: Hour, playing: bool, speed: f64, sought: bool) {
        self.anchors.anchor(&self.playhead, hour, playing, speed, sought);
    }

    pub fn follow(&self, position: f64, playing: bool, speed: f64, at: Instant, sought: bool) -> u64 {
        self.anchors.follow(&self.playhead, position, playing, speed, at, sought)
    }

    pub fn resume_after_seek(&self, hour: Hour, fraction: f64, join_running: bool, speed: f64, now: Instant) -> (Hour, f64) {
        self.anchors.resume_after_seek(&self.playhead, hour, fraction, join_running, speed, now)
    }

    pub fn follow_rate(&self) {
        self.playhead.frame_rate(step_rate());
    }

    pub fn paused(&self) -> bool {
        self.anchors.paused()
    }

    fn exact(&self, hour: Hour, decided: u64) -> bool {
        self.anchors.exact(&self.playhead, hour, decided)
    }

    pub fn anchored(&self) -> bool {
        self.anchors.anchored()
    }

    pub fn set_capture(&self, capture: replay_data::scope::CaptureMode) {
        let _ = self.capture.set(capture);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn drawn(&self) -> bool {
        self.maps.load(Ordering::Acquire) > 0
    }

    pub fn playhead(&self) -> &Playhead {
        &self.playhead
    }

    pub fn hooks(&self) -> &Hooks {
        &self.hooks
    }

    pub fn kinds(&self) -> &[Vec<Kind>] {
        &self.kinds
    }

    pub fn pages(&self) -> &Arc<dyn Pages> {
        &self.pages
    }


}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Map,
    Follow,
}

type Key = (Side, String, Vec<(usize, Hour, Hour)>, Hour);

static ENTRIES: Mutex<Vec<(Key, Weak<Entry>)>> = Mutex::new(Vec::new());

pub fn open(units: Units, settings: Settings) -> io::Result<Arc<Entry>> {
    open_clocked(units, settings, 0, Side::Map)
}

pub fn open_private(units: Units, settings: Settings, side: Side) -> io::Result<Arc<Entry>> {
    let settings = Settings { entering: Some(if side == Side::Follow { entered } else { entered_map }), ..settings };
    let hooks = Arc::new(Hooks::default());
    let stepper_hooks = Arc::clone(&hooks);
    let hook: playhead::Hook = Box::new(move |step: &Step, lanes: &Lanes<'_>| stepper_hooks.run(step, lanes));
    let playhead = Playhead::new(Arc::clone(&units.pages), units.timeline, settings, Some(hook))?;
    Ok(Arc::new(Entry { playhead, pages: units.pages, kinds: units.kinds, hooks, anchors: Anchors::default(), capture: Default::default(), maps: Default::default() }))
}

pub fn open_clocked(units: Units, settings: Settings, clock: Hour, side: Side) -> io::Result<Arc<Entry>> {
    let key: Key = (side, units.name.clone(), units.timeline.pieces().iter().map(|piece| (piece.run, piece.first, piece.last)).collect(), clock);
    let mut entries = lock(&ENTRIES);
    entries.retain(|(_, entry)| entry.strong_count() > 0);
    if let Some(entry) = entries.iter().find(|(held, _)| *held == key).and_then(|(_, entry)| entry.upgrade()) {
        return Ok(entry);
    }
    let settings = Settings { entering: Some(if side == Side::Follow { entered } else { entered_map }), ..settings };
    let hooks = Arc::new(Hooks::default());
    let stepper_hooks = Arc::clone(&hooks);
    let hook: playhead::Hook = Box::new(move |step: &Step, lanes: &Lanes<'_>| stepper_hooks.run(step, lanes));
    let playhead = Playhead::new(Arc::clone(&units.pages), units.timeline, settings, Some(hook))?;
    let entry = Arc::new(Entry { playhead, pages: units.pages, kinds: units.kinds, hooks, anchors: Anchors::default(), capture: Default::default(), maps: Default::default() });
    entries.push((key, Arc::downgrade(&entry)));
    Ok(entry)
}

const HANDS_BACK: std::time::Duration = std::time::Duration::from_secs(2);

const HURRY: std::time::Duration = std::time::Duration::from_secs(1);

const CATCHING_UP: std::time::Duration = std::time::Duration::from_secs(60);

fn step_rate() -> f64 {
    viewer_runtime::simulation_rate::rate()
}

pub fn settings() -> Settings {
    Settings { step_threads: 2, fetch_threads: 1, ring: 8, ahead: 4, rate: step_rate(), entering: Some(entered), ..Settings::default() }
}

fn entered_map(thread: playhead::Thread) {
    use viewer_runtime::worker_priority::{Class, enter};
    enter(match thread {
        playhead::Thread::Stepper | playhead::Thread::Step | playhead::Thread::Seeking => Class::Kept,
        playhead::Thread::Fetch => Class::Worker,
    });
}

fn entered(thread: playhead::Thread) {
    use viewer_runtime::worker_priority::{Class, enter};
    enter(match thread {
        playhead::Thread::Stepper => Class::Playback,
        playhead::Thread::Step | playhead::Thread::Seeking => Class::Kept,
        playhead::Thread::Fetch => Class::Worker,
    });
}

static REGISTERED: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();

pub fn register_only(names: Vec<String>) {
    let _ = REGISTERED.set(names);
}

pub fn keep_registered(layers: &mut Vec<Box<dyn Layer>>) {
    if let Some(names) = REGISTERED.get() {
        layers.retain(|layer| names.iter().any(|name| name == layer.name()));
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct At {
    pub branch: replay_data::BranchId,
    pub hour: Hour,
    pub fraction: f64,
    pub playing: bool,
    pub speed: f64,
}

pub struct Opening<P: PlaybackProducts = NoProducts> {
    made: Receiver<io::Result<MapSide<P>>>,
}

impl<P: PlaybackProducts> Opening<P> {
    pub fn spawn(make: impl FnOnce() -> io::Result<MapSide<P>> + Send + 'static) -> io::Result<Self> {
        let (send, made) = mpsc::channel();
        std::thread::Builder::new()
            .name(OPENING.into())
            .spawn(move || {
                viewer_runtime::worker_priority::enter(viewer_runtime::worker_priority::Class::Kept);
                let _ = send.send(make());
            })
            .map_err(|error| io::Error::other(format!("no thread to open it: {error}")))?;
        Ok(Self { made })
    }

    pub fn poll(&self) -> Option<io::Result<MapSide<P>>> {
        match self.made.try_recv() {
            Ok(side) => Some(side),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(io::Error::other("its opening thread stopped before it was made"))),
        }
    }
}

pub const OPENING: &str = "map reader opening";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OrdersPolicy {
    #[default]
    Bounded,
    MayLag,
}

impl OrdersPolicy {
    pub fn may_lag(self) -> bool {
        self == Self::MayLag
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Head {
    Clock,
    Sample(Hour, bool),
    Paced(Hour),
    Still(Hour),
    Stepped(Hour),
}

enum Job {
    Compose(Box<Away>),
    Drop(Box<dyn Send>),
}

struct Away {
    mirrors: Arc<Mirrors>,
    layers: Vec<Box<dyn Layer>>,
    compose: Vec<bool>,
    upstream: Vec<Vec<usize>>,
    cost: Vec<u64>,
    cancel: Arc<AtomicBool>,
    results: Vec<(io::Result<()>, u64, bool)>,
}

const COMPOSING: &str = "playhead host compose";

const COMPOSE_CLASS: viewer_runtime::worker_priority::Class = viewer_runtime::worker_priority::Class::Kept;

struct DagReady {
    queue: Vec<usize>,
    remaining: usize,
}

struct ComposeBatch {
    todo: Vec<Mutex<Option<Box<dyn Layer>>>>,
    done: Vec<Mutex<Option<Box<dyn Layer>>>>,
    shared_vision: std::sync::OnceLock<(usize, crate::vision::Vision)>,
    results: Vec<std::sync::OnceLock<(io::Result<()>, u64, bool)>>,
    ancestors: Vec<Vec<usize>>,
    dependents: Vec<Vec<usize>>,
    deps_left: Vec<AtomicUsize>,
    priority: Vec<u64>,
    ready: Mutex<DagReady>,
    ready_wake: std::sync::Condvar,
    mirrors: Arc<Mirrors>,
    compose: Arc<[bool]>,
    cancel: Arc<AtomicBool>,
}

impl ComposeBatch {
    fn drain(&self) {
        loop {
            let next = {
                let mut ready = lock(&self.ready);
                loop {
                    if let Some(at) = ready.queue.pop() {
                        break Some(at);
                    }
                    if ready.remaining == 0 {
                        break None;
                    }
                    ready = self.ready_wake.wait(ready).unwrap_or_else(std::sync::PoisonError::into_inner);
                }
            };
            let Some(at) = next else { break };
            let mut layer = lock(&self.todo[at]).take().expect("ready layer is still pending");
            let wanted = self.compose[at] && !self.cancel.load(Ordering::Acquire);
            let started = Instant::now();
            let result = if wanted {
                if self.ancestors[at].is_empty() {
                    layer.compose_with(&self.mirrors, &Upstream::from_refs(&[]))
                } else {
                    let shared_vision = self.shared_vision.get();
                    let vision_match = shared_vision.and_then(|(idx, v)| self.ancestors[at].contains(idx).then_some((*idx, v)));
                    let guards: Vec<_> = self.ancestors[at]
                        .iter()
                        .copied()
                        .filter(|&u| vision_match.is_none_or(|(idx, _)| u != idx))
                        .map(|u| lock(&self.done[u]))
                        .collect();
                    let refs: Vec<&dyn Layer> = guards
                        .iter()
                        .map(|guard| guard.as_ref().expect("ancestor finished before dependent").as_ref())
                        .collect();
                    layer.compose_with(&self.mirrors, &Upstream::from_refs_with_vision(&refs, vision_match.map(|(_, v)| v)))
                }
            } else {
                Ok(())
            };
            let elapsed = started.elapsed().as_nanos() as u64;
            if !self.dependents[at].is_empty()
                && let Some(vision) = layer.any_mut().and_then(|any| any.downcast_mut::<crate::vision::Vision>())
            {
                let empty = vision.empty_placeholder();
                let moved = std::mem::replace(vision, empty);
                let _ = self.shared_vision.set((at, moved));
            }
            *lock(&self.done[at]) = Some(layer);
            let _ = self.results[at].set((result, elapsed, wanted));

            let mut unlocked = Vec::new();
            for &dep in &self.dependents[at] {
                if self.deps_left[dep].fetch_sub(1, Ordering::AcqRel) == 1 {
                    unlocked.push(dep);
                }
            }
            let mut ready = lock(&self.ready);
            ready.remaining -= 1;
            if !unlocked.is_empty() {
                for dep in unlocked {
                    ready.queue.push(dep);
                }
                ready.queue.sort_unstable_by_key(|&idx| self.priority[idx]);
                self.ready_wake.notify_all();
            } else if ready.remaining == 0 {
                self.ready_wake.notify_all();
            }
        }
    }
}

struct ComposeJob {
    batch: Arc<ComposeBatch>,
    remaining: Mutex<usize>,
    finished: std::sync::Condvar,
}

struct ComposePool {
    pending: Mutex<VecDeque<Arc<ComposeJob>>>,
    wake: std::sync::Condvar,
    workers: usize,
}

impl ComposePool {
    fn global() -> &'static Self {
        static POOL: std::sync::OnceLock<ComposePool> = std::sync::OnceLock::new();
        POOL.get_or_init(|| {
            let workers = std::thread::available_parallelism().map_or(1, std::num::NonZero::get).saturating_sub(1);
            ComposePool { pending: Mutex::new(VecDeque::new()), wake: std::sync::Condvar::new(), workers }
        })
    }

    fn ensure_started(&'static self) -> usize {
        static STARTED: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        *STARTED.get_or_init(|| {
            let mut count = 0usize;
            for _ in 0..self.workers {
                if std::thread::Builder::new()
                    .name(COMPOSING.into())
                    .spawn(move || {
                        viewer_runtime::worker_priority::enter(COMPOSE_CLASS);
                        loop {
                            let job = {
                                let mut pending = lock(&self.pending);
                                while pending.is_empty() {
                                    pending = self.wake.wait(pending).unwrap_or_else(std::sync::PoisonError::into_inner);
                                }
                                pending.pop_front()
                            };
                            if let Some(job) = job {
                                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job.batch.drain()));
                                let mut left = lock(&job.remaining);
                                *left -= 1;
                                if *left == 0 {
                                    job.finished.notify_one();
                                }
                            }
                        }
                    })
                    .is_ok()
                {
                    count += 1;
                } else {
                    break;
                }
            }
            count
        })
    }

    fn run(&'static self, threads: usize, batch: Arc<ComposeBatch>) {
        let helpers = if threads <= 1 { 0 } else { (threads - 1).min(self.ensure_started()) };
        if helpers == 0 {
            batch.drain();
            return;
        }
        let job = Arc::new(ComposeJob {
            batch: Arc::clone(&batch),
            remaining: Mutex::new(helpers),
            finished: std::sync::Condvar::new(),
        });
        {
            let mut pending = lock(&self.pending);
            for _ in 0..helpers {
                pending.push_back(Arc::clone(&job));
            }
            self.wake.notify_all();
        }
        batch.drain();
        let mut left = lock(&job.remaining);
        while *left > 0 {
            left = job.finished.wait(left).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }
}

fn compose_away(away: &mut Away) {
    let _stage = viewer_runtime::load_record::stage("side.compose_away");
    let count = away.layers.len();
    let active_count = away.compose.iter().filter(|&&c| c).count();
    if active_count == 0 {
        away.results = (0..count).map(|_| (Ok(()), 0, false)).collect();
        return;
    }
    let mut dependents: Vec<Vec<usize>> = vec![Vec::new(); count];
    let mut deps_left: Vec<AtomicUsize> = Vec::with_capacity(count);
    for (at, uppers) in away.upstream.iter().enumerate() {
        deps_left.push(AtomicUsize::new(uppers.len()));
        for &upper in uppers {
            dependents[upper].push(at);
        }
    }
    // Transitive ancestors for each node so `Upstream` exposes all upstream layers (direct and transitive).
    let mut ancestors: Vec<Vec<usize>> = vec![Vec::new(); count];
    for at in 0..count {
        let mut seen = vec![false; count];
        let mut stack = away.upstream[at].clone();
        while let Some(u) = stack.pop() {
            if !seen[u] {
                seen[u] = true;
                ancestors[at].push(u);
                stack.extend_from_slice(&away.upstream[u]);
            }
        }
        ancestors[at].sort_unstable();
    }
    // Critical-path priority: own cost + max dependent priority (computed in reverse topological order since upper < at).
    // Async worker-kickoff layers (`scripts at the head`, `orders`) take microseconds locally to enqueue work
    // onto their own background threads, so `away.cost` understates their true wall time (`join()`). Give them
    // top priority so they launch at t = 0 and overlap with `compose_away`.
    let mut priority: Vec<u64> = vec![0; count];
    for at in (0..count).rev() {
        let own = if away.compose[at] { away.cost.get(at).copied().unwrap_or(0).max(1) } else { 0 };
        let child_max = dependents[at].iter().map(|&d| priority[d]).max().unwrap_or(0);
        let async_kickoff = away.compose[at]
            && matches!(away.layers[at].name(), "scripts at the head" | "orders");
        priority[at] = if async_kickoff { u64::MAX } else { own.saturating_add(child_max) };
    }
    let mut initial_ready: Vec<usize> = (0..count).filter(|&at| away.upstream[at].is_empty()).collect();
    initial_ready.sort_unstable_by_key(|&at| priority[at]);
    let todo: Vec<Mutex<Option<Box<dyn Layer>>>> = std::mem::take(&mut away.layers)
        .into_iter()
        .map(|layer| Mutex::new(Some(layer)))
        .collect();
    let done: Vec<Mutex<Option<Box<dyn Layer>>>> = (0..count).map(|_| Mutex::new(None)).collect();
    let results: Vec<std::sync::OnceLock<(io::Result<()>, u64, bool)>> = (0..count).map(|_| std::sync::OnceLock::new()).collect();
    let threads = active_count.min(std::thread::available_parallelism().map_or(1, std::num::NonZero::get));
    let batch = Arc::new(ComposeBatch {
        todo,
        done,
        shared_vision: std::sync::OnceLock::new(),
        results,
        ancestors,
        dependents,
        deps_left,
        priority,
        ready: Mutex::new(DagReady { queue: initial_ready, remaining: count }),
        ready_wake: std::sync::Condvar::new(),
        mirrors: Arc::clone(&away.mirrors),
        compose: Arc::from(away.compose.as_slice()),
        cancel: Arc::clone(&away.cancel),
    });
    let prof_t0 = std::env::var_os("BATTLEPLAN_PROFILE_LIVE").map(|_| Instant::now());
    ComposePool::global().run(threads, Arc::clone(&batch));
    let batch = Arc::try_unwrap(batch).ok().expect("all compose workers finished");
    let mut layers: Vec<Box<dyn Layer>> = batch
        .done
        .into_iter()
        .map(|cell| cell.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner).expect("every layer finished"))
        .collect();
    if let Some((vision_idx, vision)) = batch.shared_vision.into_inner()
        && let Some(slot) = layers[vision_idx].any_mut().and_then(|any| any.downcast_mut::<crate::vision::Vision>())
    {
        *slot = vision;
    }
    away.layers = layers;
    away.results = batch.results.into_iter().map(|cell| cell.into_inner().expect("every layer has a result")).collect();
    if let Some(t0) = prof_t0 {
        let wall_ms = t0.elapsed().as_secs_f64() * 1000.0;
        if wall_ms >= 15.0 {
            let mut top: Vec<(&'static str, f64)> = away
                .layers
                .iter()
                .zip(&away.results)
                .filter(|(_, (_, ns, wanted))| *wanted && *ns >= 1_000_000)
                .map(|(l, (_, ns, _))| (l.name(), *ns as f64 / 1_000_000.0))
                .collect();
            top.sort_by(|a, b| b.1.total_cmp(&a.1));
            top.truncate(6);
            eprintln!("[PROF map-compose] {:.1}ms threads={} top={:?}", wall_ms, threads, top);
        }
    }
}

struct Worker {
    jobs: Sender<Job>,
    done: viewer_runtime::landed::Receiver<Box<Away>>,
    compose_ready: Arc<AtomicBool>,
}

impl Worker {
    fn new(notify_progress: Arc<dyn Fn() + Send + Sync>) -> io::Result<Self> {
        let (jobs, receive) = mpsc::channel::<Job>();
        let (send, done) = viewer_runtime::landed::channel();
        let compose_ready = Arc::new(AtomicBool::new(false));
        let worker_ready = Arc::clone(&compose_ready);
        std::thread::Builder::new().name("playhead host worker".into()).spawn(move || {
            viewer_runtime::worker_priority::enter(COMPOSE_CLASS);
            for job in receive {
                match job {
                    Job::Compose(mut away) => {
                        compose_away(&mut away);
                        if send.send(away).is_err() {
                            return;
                        }
                        worker_ready.store(true, Ordering::Release);
                        notify_progress();
                    }
                    Job::Drop(held) => drop(held),
                }
            }
        })?;
        Ok(Self { jobs, done, compose_ready })
    }

    fn drop_later(&self, held: impl Send + 'static) {
        let _ = self.jobs.send(Job::Drop(Box::new(held)));
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct LayerFrame {
    pub apply_ns: u64,
    pub settle_ns: u64,
    pub apply_cycles: u64,
    pub settle_cycles: u64,
    pub dirty: usize,
    pub stage_ns: u64,
    pub stage_cycles: u64,
    pub upload_ns: u64,
    pub upload_cycles: u64,
    pub uploads: u64,
    pub upload_bytes: u64,
    pub write_ns: u64,
    pub create_ns: u64,
    pub upload_carried: bool,
    pub published: u8,
    pub ready: bool,
    pub shown: Option<Hour>,
    pub reset_shown: bool,
    pub ready_at_hour: Option<bool>,
    pub ahead_ns: u64,
    pub scope: Option<crate::layers::Scope>,
}

#[cfg(any(test, feature = "test-support"))]
#[must_use = "the settles are released as soon as this is dropped"]
pub struct SettlesHeld(Arc<AtomicBool>);

#[cfg(any(test, feature = "test-support"))]
impl Drop for SettlesHeld {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Stages {
    pub ns: [u64; Stages::NAMES.len()],
    pub cycles: [u64; Stages::NAMES.len()],
}

impl Stages {
    pub const NAMES: [&str; 8] = ["views", "take", "apply", "settles", "joins", "in_view", "stage", "shown"];
}

pub struct Doing(AtomicU8);

impl Doing {
    const IDLE: u8 = 0;
    const WHOLE: u8 = Stages::NAMES.len() as u8 + 1;

    pub fn name(&self) -> &'static str {
        match self.0.load(Ordering::Relaxed) {
            Self::IDLE => "between publications",
            Self::WHOLE => "a whole settle",
            stage => Stages::NAMES.get(stage as usize - 1).copied().unwrap_or("a stage of its own"),
        }
    }

    fn set(&self, doing: u8) {
        self.0.store(doing, Ordering::Relaxed);
    }
}

impl Default for Doing {
    fn default() -> Self {
        Self(AtomicU8::new(Self::IDLE))
    }
}

struct Watch<'a> {
    at: Instant,
    cycles: Option<u64>,
    doing: &'a Doing,
}

impl<'a> Watch<'a> {
    fn new(doing: &'a Doing) -> Self {
        doing.set(1);
        Self { at: Instant::now(), cycles: replay_frame::cpu::thread_cycles(), doing }
    }

    fn lap(&mut self, stages: &mut Stages, stage: usize) {
        let (at, cycles) = (Instant::now(), replay_frame::cpu::thread_cycles());
        stages.ns[stage] = at.saturating_duration_since(self.at).as_nanos() as u64;
        stages.cycles[stage] = replay_frame::cpu::cycles_between(self.cycles, cycles);
        (self.at, self.cycles) = (at, cycles);
        self.doing.set(stage as u8 + 2);
    }
}

impl Drop for Watch<'_> {
    fn drop(&mut self) {
        self.doing.set(Doing::IDLE);
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Waited {
    pub late_ns: u64,
    pub for_an_hour_ns: u64,
    pub for_the_frame_ns: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub made: u64,
    pub head: Hour,
    pub steps: u32,
    pub first: Option<Hour>,
    pub applied: Option<Hour>,
    pub mirror_ns: u64,
    pub mirror_cycles: u64,
    pub take_ns: u64,
    pub take_cycles: u64,
    pub mirror_tables: Vec<(u64, u64)>,
    pub mirror_split: mirror::Split,
    pub cells: u64,
    pub rows: u64,
    pub layers: Vec<LayerFrame>,
    pub voided: u32,
    pub composing: bool,
    pub exact: bool,
    pub swapped: Option<Vec<u64>>,
    pub resets: u32,
    pub sought: Option<playhead::Seeking>,
    pub drawn: Option<Hour>,
    pub oldest: Option<Hour>,
    pub step_ns: u64,
    pub step_most_ns: u64,
    pub step_cycles: u64,
    pub side_ns: u64,
    pub side_cycles: u64,
    pub stages: Stages,
    pub waited: Waited,
    pub renumbers: Vec<(usize, u32, u32)>,
    pub reset_tables: Vec<usize>,
    pub reset_step: bool,
    pub reached_ns: u64,
    pub superseded: bool,
    pub reset_shown: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Held {
    pub mirrors: Vec<(TableId, usize)>,
    pub views: Vec<(TableId, usize)>,
    pub layers: Vec<(&'static str, usize)>,
    pub pending: usize,
    pub states: (usize, usize),
    pub playhead: usize,
}

impl Held {
    pub fn total(&self) -> usize {
        self.mirrors.iter().map(|(_, bytes)| bytes).sum::<usize>() + self.views.iter().map(|(_, bytes)| bytes).sum::<usize>() + self.layers.iter().map(|(_, bytes)| bytes).sum::<usize>() + self.states.1
    }
}

pub trait PlaybackProducts: 'static {
    type Sight: Send + Sync;
    type Combat: combat::Asking;
    type OverlayAsk;
    type OverlayMade;

    fn sight(content: &Self::Sight) -> crate::layers::SightInputs<'_>;
    fn overlay_viewer(made: &Self::OverlayMade) -> u32;
    fn overlay_matches(_made: &Self::OverlayMade, _layers: LayerParts<'_>, _branch: Option<replay_data::BranchId>, _seek: u64) -> bool { true }
}

pub struct NoProducts;

impl PlaybackProducts for NoProducts {
    type Sight = crate::scene_content::SceneContent;
    type Combat = combat::NoCombat;
    type OverlayAsk = std::convert::Infallible;
    type OverlayMade = std::convert::Infallible;

    fn sight(content: &Self::Sight) -> crate::layers::SightInputs<'_> {
        crate::layers::SightInputs { scene: content, state_provinces: &content.products.triggers.state_provinces }
    }

    fn overlay_viewer(made: &Self::OverlayMade) -> u32 {
        match *made {}
    }
}

pub const COUNTER_LAYERS: [(&str, Kinds); 6] = [
    ("counters", Kinds::LAND),
    ("land_markers", Kinds::LAND_MARKERS),
    ("naval_markers", Kinds::NAVAL_MARKERS),
    ("base_counters", Kinds::BASES),
    ("gun_counters", Kinds::GUNS),
    ("air_mission_counters", Kinds::AIR_MISSIONS),
];

fn counters_at(names: &[&'static str]) -> Option<usize> {
    names.iter().position(|name| COUNTER_LAYERS.iter().any(|(held, _)| held == name))
}

pub trait Overlaying<P: PlaybackProducts>: Send {
    fn attach(&mut self, _store: &views::Store) {}
    fn ask(&mut self, ask: P::OverlayAsk);
    fn asked(&self) -> bool { true }
    fn ask_step(&mut self, side: OverlayStep<'_>, whole: bool, lay: bool, moved: Arc<viewer_unit_reads::counter_move::MovedHours>) -> bool;
    fn join(&mut self, layers: &[Box<dyn Layer>], perspective: &viewer_foundation::perspective::Choice, branch: Option<replay_data::BranchId>, settling: Settling) -> bool;
    fn stepped(&mut self);
    fn stands_at(&self, hour: Hour) -> bool;
    fn take(&mut self) -> Option<viewer_runtime::landed::Landed<P::OverlayMade>>;
    fn reset(&mut self);
    fn generation(&self) -> u64;
    fn hour(&self) -> Option<Hour>;
    fn loading(&self) -> &[String];
    fn missed(&self) -> &[TableId];
    fn refused(&self) -> bool;
    fn needs_reask(&self) -> bool;
    fn offered_stale(&self, layers: LayerParts<'_>, branch: Option<replay_data::BranchId>) -> bool;
    fn exact_products_match(&self, _layers: LayerParts<'_>, _branch: Option<replay_data::BranchId>) -> bool { true }
    fn fixed_turn_step(&mut self, _step: OverlayStep<'_>, _build_allowance: u32, _install_allowance: u32) -> fixed_turn::OverlayTurnOutcome {
        fixed_turn::OverlayTurnOutcome::not_supported()
    }
}

#[derive(Clone, Copy)]
pub struct LayerParts<'a> {
    names: &'a [&'static str],
    reads: &'a [Result<BTreeSet<usize>, String>],
    ready: &'a [bool],
    mirrors: Option<&'a Mirrors>,
    layers: &'a [Box<dyn Layer>],
    composing: bool,
    superseded: bool,
}

impl<'a> LayerParts<'a> {
    pub fn registered<T: 'static>(&self) -> Option<&'a T> {
        self.layers.iter().find_map(|layer| layer.any().downcast_ref::<T>())
    }

    pub fn draws(&self, name: &str) -> bool {
        self.names.iter().enumerate().any(|(at, held)| *held == name && self.reads[at].is_ok() && self.ready[at])
    }

    pub fn parts(&self) -> Option<(&'a Mirrors, &'a [Box<dyn Layer>])> {
        self.mirrors.filter(|_| !self.superseded).map(|mirrors| (mirrors, self.layers))
    }

    pub fn drawn<T: 'static>(&self, name: &str) -> Option<&'a T> {
        if !self.draws(name) {
            return None;
        }
        self.parts()?.1.iter().find_map(|layer| layer.any().downcast_ref::<T>())
    }

    pub fn viewer(&self) -> Option<u32> {
        self.vision_layer()?.ours()
    }

    fn vision_layer(&self) -> Option<&'a crate::vision::Vision> {
        vision_of(self.names, self.reads, self.ready, self.layers, self.composing || self.superseded)
    }

    fn engaged(&self) -> Option<Arc<viewer_engagements::engagement_history::History>> {
        self.layers.iter().find_map(|layer| layer.any().downcast_ref::<crate::engagements::Engagements>()).and_then(crate::engagements::Engagements::history).map(Arc::clone)
    }
}

pub struct OverlayStep<'a> {
    pub layers: LayerParts<'a>,
    pub views: &'a views::Store,
    pub applied: Option<Hour>,
    pub branch: Option<replay_data::BranchId>,
    pub seek: u64,
    pub playing: bool,
    pub may_lag_target: bool,
    pub perspective: &'a viewer_foundation::perspective::Choice,
    vision: &'a mut shown_vision::ShownVision,
}

impl OverlayStep<'_> {
    pub fn engaged(&self) -> Option<Arc<viewer_engagements::engagement_history::History>> {
        self.layers.engaged()
    }

    pub fn vision(&mut self, whole: bool) -> Result<viewer_runtime::landed::Landed<Arc<viewer_foundation::perspective::Vision>>, String> {
        if whole {
            let home = self.layers.mirrors.is_some() && !self.layers.composing && !self.layers.superseded;
            let layer = self.layers.vision_layer();
            self.vision.shown(layer, self.applied, home, true)
        } else {
            self.vision.kept_for(self.perspective)
        }
    }
}

enum Feed {
    Playhead { entry: Arc<Entry>, reader: Reader, consumer: Consumer },
    Reader(Box<feed::ReaderFeed>),
}

pub const NO_PLAYHEAD: &str = "this measure runs only over the older recording format's playhead";

pub const NO_FIXED_TURN: &str = "The fixed-turn measure runs only over the older recording format's playhead";

impl Feed {
    fn entry(&self) -> Option<&Arc<Entry>> {
        match self {
            Self::Playhead { entry, .. } => Some(entry),
            Self::Reader(_) => None,
        }
    }

    fn kinds(&self) -> &[Vec<Kind>] {
        match self {
            Self::Playhead { entry, .. } => entry.kinds(),
            Self::Reader(feed) => feed.tables().kinds(),
        }
    }

    fn holding(&self) -> Option<u64> {
        match self {
            Self::Playhead { entry, .. } => entry.playhead.holding(),
            Self::Reader(feed) => Clocks::holding(&**feed.clock()),
        }
    }

    fn sought(&self) -> Option<Hour> {
        match self {
            Self::Playhead { entry, .. } => entry.anchors.sought(),
            Self::Reader(feed) => feed.clock().sought(),
        }
    }

    fn late_run(&self) -> u32 {
        match self {
            Self::Playhead { .. } => 0,
            Self::Reader(feed) => feed.late_run(),
        }
    }

    fn set_blocking(&mut self, blocking: bool) -> bool {
        match self {
            Self::Playhead { consumer, .. } => consumer.set_blocking(blocking),
            Self::Reader(feed) => feed.set_blocking(blocking),
        }
    }

    fn reaches(&self, head: Hour) -> Option<bool> {
        match self {
            Self::Playhead { consumer, .. } => consumer.reaches(head),
            Self::Reader(_) => None,
        }
    }

    fn next_hour(&self) -> Option<Hour> {
        match self {
            Self::Playhead { consumer, .. } => consumer.next_hour(),
            Self::Reader(_) => None,
        }
    }

    fn newest(&self) -> Option<Hour> {
        match self {
            Self::Playhead { entry, .. } => entry.playhead.newest(),
            Self::Reader(feed) => feed.tables().hour(),
        }
    }

    fn waits_on_its_source(&self) -> bool {
        match self {
            Self::Playhead { entry, .. } => entry.playhead.published().is_none(),
            Self::Reader(_) => false,
        }
    }
}

pub struct MapSide<P: PlaybackProducts = NoProducts> {
    feed: Feed,
    clock: Arc<dyn MapClock>,
    orders_policy: OrdersPolicy,
    view: View,
    declared: BTreeMap<usize, Read>,
    reads: Vec<Result<BTreeSet<usize>, String>>,
    ready: Vec<bool>,
    upstream: Vec<Vec<usize>>,
    recompose: Vec<bool>,
    parked: Vec<bool>,
    layer_hours: Vec<Option<Hour>>,
    names: Vec<&'static str>,
    counter_at: Option<usize>,
    mirrors: Option<Arc<Mirrors>>,
    views: views::Store,
    declared_layers: BTreeMap<usize, Read>,
    layers_awake: Vec<bool>,
    layers: Vec<Box<dyn Layer>>,
    worker: Worker,
    progress: Option<(Receiver<()>, Option<playhead::Watcher>)>,
    retired: Arc<AtomicBool>,
    #[cfg(test)]
    pub(crate) before_whole_wait: Option<Box<dyn FnOnce() + Send>>,
    composing: bool,
    pending: VecDeque<Arc<Step>>,
    taken: Vec<Arc<Step>>,
    view_later: Option<View>,
    sizes: (Vec<(TableId, usize)>, Vec<(&'static str, usize)>),
    clear: Vec<bool>,
    shown: Vec<Option<Hour>>,
    applied: Option<Hour>,
    drawn: Option<Hour>,
    drawn_epoch: u64,
    oldest: Option<Hour>,
    untimed: (Option<Hour>, Option<Hour>),
    last: Frame,
    frame: u64,
    failure: Option<String>,
    branch: Option<replay_data::BranchId>,
    resets_taken: u64,
    resets_shown: u64,
    short: BTreeSet<usize>,
    mode: Option<viewer_map_modes::map_mode::MapMode>,
    mode_settled: Vec<bool>,
    view_shown: View,
    handed_viewer: Option<(viewer_foundation::perspective::Choice, u32)>,
    switched: Option<Instant>,
    stepped: bool,
    allow_lag: bool,
    at_playing_end: bool,
    rebuilt_rows: Option<(Hour, u64)>,
    #[cfg(any(test, feature = "test-support"))]
    settles_held: Arc<AtomicBool>,
    declared_each: Vec<LayerDeclared>,
    placed: Vec<Option<u64>>,
    sight: Option<Arc<P::Sight>>,
    overlay: Option<Box<dyn Overlaying<P>>>,
    vision: shown_vision::ShownVision,
    combat: combat::Combat<P::Combat>,
    combat_whole: Option<Result<(), String>>,
    compose_ns: Vec<u64>,
    epoch: u64,
    cancel: Arc<AtomicBool>,
    superseded: bool,
    demand: u64,
    landed: u64,
    whole: bool,
    fresh: Vec<bool>,
    reset_shown: bool,
    judged_shown: Vec<Option<Hour>>,
    judged_resets: u64,
    offered: Vec<Option<Hour>>,
    resteps: Vec<u64>,
    standing: standing::Standings,
    waited: Waited,
    doing: Arc<Doing>,
    composed: Arc<AtomicU64>,
    fixed_turn: fixed_turn::FixedTurnState,
    export: fixed_turn::Exporting,
    export_overlay_preasked: bool,
    upload_cursor: usize,
}

fn offer(applied: &[Arc<Step>], later: &[Arc<Step>], epoch: u64, reads: &BTreeSet<usize>, offered: &mut Option<Hour>, out: &mut Vec<Arc<Step>>) {
    out.clear();
    for step in applied {
        if step.first() > step.last() {
            out.push(Arc::clone(step));
        } else if offered.is_none_or(|offered| step.last() > offered) {
            *offered = Some(step.last());
            out.push(Arc::clone(step));
        }
    }
    for step in later {
        if step.first() > step.last() || step.epoch() != epoch || step.reset() || step.tables().iter().any(|changes| (changes.reset() || changes.renumber().is_some()) && reads.contains(&changes.table())) {
            break;
        }
        if offered.is_none_or(|offered| step.last() > offered) {
            *offered = Some(step.last());
            out.push(Arc::clone(step));
        }
    }
}

impl MapSide<NoProducts> {
    pub fn new(entry: Arc<Entry>, layers: Vec<Box<dyn Layer>>, view: View) -> io::Result<Self> {
        Self::with_products(entry, layers, view)
    }
}

impl<P: PlaybackProducts> MapSide<P> {
    pub fn lay_overlay_again(&mut self) -> Result<viewer_runtime::landed::Landed<P::OverlayMade>, String> {
        let until = Instant::now() + HANDS_BACK;
        let epoch = self.epoch;
        loop {
            let _ = self.whole_progress().try_recv();
            self.continuing().map_err(|error| error.to_string())?;
            if self.clock.epoch() != epoch {
                return Err("The overlay request was superseded by a seek".into());
            }
            if let Some(error) = self.clock.error() {
                return Err(format!("The playhead stopped: {error}"));
            }
            self.step_makers(false).map_err(|error| error.to_string())?;
            if self.applied.is_some_and(|hour| !self.head_products_reached(hour)) {
                self.settle_makers().map_err(|error| error.to_string())?;
            }
            let asked = self.ask_overlay_step(true, true, Arc::default());
            self.post_makers();
            let ready = |side: &Self| side.applied.is_some_and(|hour| side.exact_for_request(hour));
            let answered = asked && ready(self) && self.join_overlay(Settling::Whole) && ready(self);
            if answered && self.overlay_answers_request() {
                break;
            }
            let local = answered || self.applied.is_some_and(|hour| self.makers_can_step(hour));
            if Instant::now() >= until || (!local && !self.wait_whole_progress(until).map_err(|error| error.to_string())?) {
                let loading = self.overlay.as_deref().map(Overlaying::loading).unwrap_or_default().join("; ");
                return Err(format!(
                    "the overlay's maker was not asked for hour {:?}: composing {}, superseded {}, branch {:?}, an overlay {}{}",
                    self.applied,
                    self.composing,
                    self.superseded,
                    self.branch,
                    self.overlay.is_some(),
                    if loading.is_empty() { String::new() } else { format!("; {loading}") },
                ));
            }
        }
        let hour = self.applied;
        self.take_overlay().ok_or_else(|| {
            let overlay = self.overlay.as_deref().expect("asked above");
            format!(
                "the overlay's maker laid nothing out for hour {hour:?}: it stands at {:?}, missing {:?}{}",
                overlay.hour(),
                overlay.missed(),
                match overlay.loading().join("; ") {
                    loading if loading.is_empty() => String::new(),
                    loading => format!("; {loading}"),
                },
            )
        })
    }

    pub fn with_products(entry: Arc<Entry>, layers: Vec<Box<dyn Layer>>, view: View) -> io::Result<Self> {
        Self::with_orders_policy(entry, layers, view, OrdersPolicy::Bounded)
    }

    pub fn with_orders_policy(entry: Arc<Entry>, layers: Vec<Box<dyn Layer>>, view: View, policy: OrdersPolicy) -> io::Result<Self> {
        Self::with_policy_and_readers(entry, layers, view, policy, |_| ()).map(|(side, ())| side)
    }

    pub fn enable_ahead(&mut self) {
        if let Feed::Reader(reader) = &mut self.feed {
            reader.enable_ahead();
        }
    }

    pub fn orders_policy(&self) -> OrdersPolicy {
        self.orders_policy
    }

    pub fn with_readers<R>(entry: Arc<Entry>, layers: Vec<Box<dyn Layer>>, view: View, readers: impl FnOnce(&views::Store) -> R) -> io::Result<(Self, R)> {
        Self::with_policy_and_readers(entry, layers, view, OrdersPolicy::Bounded, readers)
    }

    fn with_policy_and_readers<R>(entry: Arc<Entry>, mut layers: Vec<Box<dyn Layer>>, view: View, orders_policy: OrdersPolicy, readers: impl FnOnce(&views::Store) -> R) -> io::Result<(Self, R)> {
        let views = views::Store::new(&entry);
        for layer in &mut layers {
            layer.views(&views)?;
        }
        let readers = readers(&views);
        let kinds = Arc::clone(&entry.kinds);
        let clock: Arc<dyn MapClock> = Arc::clone(&entry) as Arc<dyn MapClock>;
        let side = Self::assembled(views, &kinds, layers, view, orders_policy, clock, |declared| {
            let (tables, projections) = to_declared(declared);
            let reader = entry.playhead.declare_projected(tables, Some(mirror::rebuild(Arc::clone(&entry.pages))), projections)?;
            let consumer = entry.playhead.consumer(reader);
            entry.maps.fetch_add(1, Ordering::AcqRel);
            Ok((Feed::Playhead { entry, reader, consumer }, Arc::default()))
        })?;
        Ok((side, readers))
    }

    pub fn on_reader(clock: Arc<feed::ReaderClock>, tables: at_hour::HourTables, branch: replay_data::BranchId, engaged: Option<engaged_form::EngagedForm>, mut layers: Vec<Box<dyn Layer>>, view: View, orders_policy: OrdersPolicy) -> io::Result<Self> {
        let views = views::Store::reading(tables.reading());
        for layer in &mut layers {
            let before = views.reader_count();
            layer.views(&views)?;
            if layer.lags_while_playing() {
                views.mark_lagging_since(before);
            }
        }
        let kinds: Arc<Vec<Vec<Kind>>> = Arc::new(tables.kinds().to_vec());
        let shared: Arc<dyn MapClock> = Arc::clone(&clock) as Arc<dyn MapClock>;
        let mut side = Self::assembled(views, &kinds, layers, view, orders_policy, shared, |declared| {
            let mut tables = tables;
            let mut mirrors = Arc::default();
            tables.lend(&mut mirrors);
            let mut feed = feed::ReaderFeed::new(clock, tables, branch, engaged);
            feed.declare(&mut mirrors, declared);
            Ok((Feed::Reader(Box::new(feed)), mirrors))
        })?;
        side.set_branch(branch);
        Ok(side)
    }

    fn assembled(views: views::Store, kinds: &[Vec<Kind>], mut layers: Vec<Box<dyn Layer>>, view: View, orders_policy: OrdersPolicy, clock: Arc<dyn MapClock>, feed: impl FnOnce(&BTreeMap<usize, Read>) -> io::Result<(Feed, Arc<Mirrors>)>) -> io::Result<Self> {
        let names: Vec<_> = layers.iter().map(|layer| layer.name()).collect();
        let counter_at = counters_at(&names);
        let Declaring { union: declared, reads, upstream, each } = declare(kinds, &mut layers, &view);
        let placed = layers.iter_mut().map(|layer| layer.placed(&view)).collect();
        let declared_layers = declared;
        let demand = views.demand();
        views.accept_asks();
        let declared = merged(&declared_layers, views.declarations());
        let reads_len = reads.len();
        let timed = layers.iter().any(|layer| layer.timed());
        if timed {
            for (at, layer) in layers.iter().enumerate() {
                let read_by_others = upstream.iter().enumerate().any(|(other, uppers)| other != at && uppers.contains(&at));
                if layer.timed() && (!upstream[at].is_empty() || read_by_others) {
                    return Err(io::Error::other(format!("The map's layer {} is timed and reads or is read by another layer", layer.name())));
                }
            }
        }
        let (feed, mirrors) = feed(&declared)?;
        let progress = views.handle().progress_notifier();
        let worker = Worker::new(Arc::clone(&progress))?;
        let vision = shown_vision::ShownVision::with_progress(progress);
        let side = Self {
            feed,
            clock,
            orders_policy,
            view,
            declared,
            declared_each: each,
            placed,
            ready: vec![false; reads.len()],
            recompose: vec![false; reads.len()],
            parked: vec![false; reads.len()],
            layer_hours: vec![None; reads.len()],
            upstream,
            reads,
            names,
            counter_at,
            mirrors: Some(mirrors),
            views,
            layers_awake: awake_mask(&declared_layers),
            declared_layers,
            layers,
            worker,
            progress: None,
            retired: Arc::default(),
            #[cfg(test)]
            before_whole_wait: None,
            composing: false,
            pending: VecDeque::new(),
            taken: Vec::new(),
            view_later: None,
            sizes: Default::default(),
            clear: Vec::new(),
            shown: Vec::new(),
            applied: None,
            drawn: None,
            drawn_epoch: 0,
            oldest: None,
            untimed: (None, None),
            last: Frame::default(),
            frame: 0,
            failure: None,
            branch: None,
            resets_taken: 0,
            resets_shown: 0,
            short: BTreeSet::new(),
            mode: None,
            mode_settled: Vec::new(),
            view_shown: View::default(),
            handed_viewer: None,
            switched: None,
            stepped: false,
            allow_lag: false,
            at_playing_end: false,
            rebuilt_rows: None,
            #[cfg(any(test, feature = "test-support"))]
            settles_held: Arc::default(),
            sight: None,
            overlay: None,
            vision,
            combat: combat::Combat::default(),
            combat_whole: None,
            compose_ns: Vec::new(),
            epoch: 0,
            cancel: Arc::default(),
            superseded: false,
            demand,
            landed: 0,
            whole: false,
            fresh: Vec::new(),
            reset_shown: false,
            judged_shown: Vec::new(),
            judged_resets: 0,
            offered: Vec::new(),
            resteps: Vec::new(),
            standing: standing::Standings::new(reads_len),
            waited: Waited::default(),
            doing: Arc::default(),
            composed: Arc::default(),
            fixed_turn: fixed_turn::FixedTurnState::default(),
            export: fixed_turn::Exporting::default(),
            export_overlay_preasked: false,
            upload_cursor: 0,
        };
        Ok(side)
    }

    pub fn take_installs(&mut self) -> Vec<Box<dyn Installs>> {
        self.layers.iter_mut().filter_map(|layer| layer.installs()).collect()
    }

    pub fn doing(&self) -> &Arc<Doing> {
        &self.doing
    }

    pub fn composed(&self) -> &Arc<AtomicU64> {
        &self.composed
    }

    pub fn names(&self) -> &[&'static str] {
        &self.names
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn entry(&self) -> &Arc<Entry> {
        self.feed.entry().expect("a map side over the older format's playhead")
    }

    pub fn playhead_entry(&self) -> Option<&Arc<Entry>> {
        self.feed.entry()
    }

    pub fn older_playhead(&self) -> io::Result<&Arc<Entry>> {
        self.feed.entry().ok_or_else(|| io::Error::new(io::ErrorKind::Unsupported, NO_PLAYHEAD))
    }

    pub fn clock(&self) -> &Arc<dyn MapClock> {
        &self.clock
    }

    pub fn reader_feed(&self) -> Option<&feed::ReaderFeed> {
        match &self.feed {
            Feed::Reader(feed) => Some(feed),
            Feed::Playhead { .. } => None,
        }
    }

    #[cfg(test)]
    pub fn reader_feed_mut(&mut self) -> Option<&mut feed::ReaderFeed> {
        match &mut self.feed {
            Feed::Reader(feed) => Some(feed),
            Feed::Playhead { .. } => None,
        }
    }

    pub fn set_sight(&mut self, content: Arc<P::Sight>) {
        self.sight = Some(content);
    }

    pub fn sight(&self) -> Option<&Arc<P::Sight>> {
        self.sight.as_ref()
    }

    pub fn set_overlay(&mut self, mut overlay: Box<dyn Overlaying<P>>) {
        overlay.attach(&self.views);
        self.overlay = Some(overlay);
        if !self.composing && self.demand != self.views.demand() {
            let _ = self.remirror();
        }
    }

    pub fn overlay(&self) -> Option<&dyn Overlaying<P>> {
        self.overlay.as_deref()
    }

    pub fn vision(&self) -> Result<viewer_runtime::landed::Landed<Arc<viewer_foundation::perspective::Vision>>, String> {
        self.vision.kept_for(&self.view_shown.perspective)
    }

    pub fn view_shown(&self) -> &View {
        &self.view_shown
    }

    pub fn first_picture_shown(&mut self) -> bool {
        if self.composing() {
            return false;
        }
        for (at, layer) in self.layers.iter_mut().enumerate() {
            if layer.first_picture_shown(&self.view) && self.reads[at].is_ok() {
                (self.ready[at], self.recompose[at]) = (false, true);
            }
        }
        true
    }

    pub fn ask_overlay(&mut self, ask: P::OverlayAsk) {
        if let Some(overlay) = self.overlay.as_deref_mut() {
            overlay.ask(ask);
        }
    }

    pub fn take_overlay(&mut self) -> Option<viewer_runtime::landed::Landed<P::OverlayMade>> {
        let made = self.overlay.as_deref_mut().and_then(Overlaying::take);
        let made = made.filter(|made| self.vision_refused().is_none()
            && (!self.orders_policy.may_lag() || P::overlay_matches(made, self.layer_parts(), self.branch, self.clock.epoch())));
        if let Some(made) = &made {
            self.handed_viewer = Some((self.view_shown.perspective.clone(), P::overlay_viewer(made)));
        }
        made
    }

    pub fn ask_combat(&mut self, asking: Option<P::Combat>) {
        self.combat.ask(asking);
    }

    pub fn take_combat(&mut self) -> Option<viewer_runtime::landed::Landed<<P::Combat as combat::Asking>::Made>> {
        self.combat.take()
    }

    pub fn combat_loading(&self) -> &[String] {
        self.combat.loading()
    }

    fn engaged(&self) -> Option<Arc<viewer_engagements::engagement_history::History>> {
        self.layer_parts().engaged()
    }

    fn ask_overlay_step(&mut self, whole: bool, lay: bool, moved: Arc<viewer_unit_reads::counter_move::MovedHours>) -> bool {
        if self.overlay.is_none() || self.composing || self.superseded {
            return false;
        }
        let layers = LayerParts {
            names: &self.names,
            reads: &self.reads,
            ready: &self.ready,
            mirrors: self.mirrors.as_deref(),
            layers: &self.layers,
            composing: self.composing,
            superseded: self.superseded,
        };
        let step = OverlayStep {
            layers,
            views: &self.views,
            applied: self.applied,
            branch: self.branch,
            seek: self.epoch,
            playing: self.allow_lag && !self.at_playing_end && !whole,
            may_lag_target: self.orders_policy.may_lag(),
            perspective: &self.view.perspective,
            vision: &mut self.vision,
        };
        self.overlay.as_deref_mut().expect("held above").ask_step(step, whole, lay, moved)
    }

    fn moved_before(&self, step: &Step, into: &mut viewer_unit_reads::counter_move::MovedHours) {
        if let Some(mirrors) = self.mirrors.as_deref() {
            for (at, layer) in self.layers.iter().enumerate() {
                if self.reads[at].is_ok() && self.ready[at] {
                    layer.moved_at(step, mirrors, into);
                }
            }
        }
    }

    fn join_overlay(&mut self, settling: Settling) -> bool {
        let at = self.counter_at.unwrap_or(0);
        self.overlay.as_deref_mut().is_some_and(|overlay| overlay.join(&self.layers[at..], &self.view.perspective, self.branch, settling))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn hand_viewer(&mut self, choice: viewer_foundation::perspective::Choice, ours: u32) {
        self.handed_viewer = Some((choice, ours));
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn hold_settles(&self) -> SettlesHeld {
        self.settles_held.store(true, Ordering::Release);
        SettlesHeld(Arc::clone(&self.settles_held))
    }

    pub fn anchor(&self, hour: Hour, playing: bool, speed: f64, sought: bool) {
        self.clock.anchor(hour, playing, speed, sought);
    }

    pub fn head(&self, now: Instant) -> Hour {
        self.clock.head(now)
    }

    pub fn head_from(&self, at: Hour, ahead: std::time::Duration) -> Option<Hour> {
        self.clock.head_from(at, ahead)
    }

    pub fn reaches(&self, head: Hour) -> bool {
        self.pending.iter().any(|step| step.last() <= head) || self.feed.reaches(head) != Some(false)
    }

    pub fn readers(&self) -> Vec<(TableId, usize, bool, Vec<&'static str>)> {
        self.declared
            .iter()
            .map(|(&table, read)| {
                let layers = self.names.iter().zip(&self.reads).filter(|(_, reads)| reads.as_ref().is_ok_and(|tables| tables.contains(&table))).map(|(name, _)| *name).collect();
                (TableId::ALL[table], read.columns.len(), read.keyed, layers)
            })
            .collect()
    }

    pub fn refusals(&self) -> impl Iterator<Item = (&'static str, &str)> + '_ {
        self.names.iter().zip(&self.reads).filter_map(|(name, reads)| reads.as_ref().err().map(|why| (*name, why.as_str())))
    }

    pub fn set_view(&mut self, view: View) -> io::Result<()> {
        if view == self.view {
            return Ok(());
        }
        if self.composing || self.superseded {
            self.view_later = Some(view);
            return Ok(());
        }
        if view.same_declaration(&self.view) && {
            let _lap = replay_frame::cpu::scope("side.placed", Some("other"));
            self.place(&view)
        } {
            return Ok(());
        }
        self.declare_view(view)
    }

    pub fn inputs_changed(&self) -> bool {
        self.layers.iter().any(|layer| layer.inputs_changed())
    }

    fn declare_view(&mut self, view: View) -> io::Result<()> {
        let _lap = replay_frame::cpu::scope("side.declare", Some("other"));
        let Declaring { union: declared, reads, upstream, each } = declare(self.feed.kinds(), &mut self.layers, &view);
        if view.map_mode != self.view.map_mode {
            self.mode_settled.clear();
        }
        if view.perspective != self.view.perspective {
            if let Some(at) = self.names.iter().position(|name| *name == "vision").filter(|&at| self.reads[at].is_ok()) {
                (self.ready[at], self.recompose[at]) = (false, true);
            }
            if let Some(overlay) = self.overlay.as_deref_mut() {
                overlay.reset();
            }
            self.switched = Some(Instant::now());
        }
        self.view = view;
        for (at, asked) in each.iter().enumerate() {
            if asked.is_some() && *asked != self.declared_each[at] {
                (self.ready[at], self.recompose[at]) = (false, true);
            }
        }
        self.reads = reads;
        self.upstream = upstream;
        self.declared_each = each;
        let placed_at = &self.view;
        self.placed = self.layers.iter_mut().map(|layer| layer.placed(placed_at)).collect();
        if let Some(mirrors) = self.mirrors.as_deref() {
            for (at, layer) in self.layers.iter_mut().enumerate() {
                if self.reads[at].is_ok() && self.ready[at] {
                    layer.viewed(&self.view, mirrors);
                }
            }
        }
        self.declared_layers = declared;
        self.layers_awake = awake_mask(&self.declared_layers);
        self.remirror()
    }

    fn remirror(&mut self) -> io::Result<()> {
        let demand = self.views.demand();
        self.views.accept_asks();
        let declared = merged(&self.declared_layers, self.views.declarations());
        if declared == self.declared {
            self.demand = demand;
            return Ok(());
        }
        match &mut self.feed {
            Feed::Playhead { entry, reader, .. } => {
                let (tables, projections) = to_declared(&declared);
                entry.playhead.redeclare_projected(*reader, tables, projections, false)?;
                self.views.settled();
                if let Some(mirrors) = self.mirrors.as_mut().and_then(Arc::get_mut) {
                    for table in self.declared.keys().filter(|table| !declared.contains_key(table)) {
                        if let Some(old) = mirrors.drop_table(*table) {
                            self.worker.drop_later(old);
                        }
                    }
                }
            }
            Feed::Reader(feed) => {
                self.views.settled();
                let mirrors = self.mirrors.as_mut().expect("the mirrors are home while not composing");
                feed.declare(mirrors, &declared);
            }
        }
        self.declared = declared;
        self.demand = demand;
        Ok(())
    }

    fn place(&mut self, view: &View) -> bool {
        let kinds = self.feed.kinds();
        for (at, layer) in self.layers.iter_mut().enumerate() {
            match layer.placed(view) {
                Some(key) => {
                    if self.placed.get(at) != Some(&Some(key)) {
                        return false;
                    }
                }
                None => {
                    let mut inputs = Inputs::new(kinds, layer.name());
                    if layer.inputs(view, &mut inputs).is_err() {
                        return false;
                    }
                    let after = inputs.upstream().to_vec();
                    if self.declared_each.get(at) != Some(&Some((inputs.into_tables(), after))) {
                        return false;
                    }
                }
            }
        }
        self.view = view.clone();
        if let Some(mirrors) = self.mirrors.as_deref() {
            for (at, layer) in self.layers.iter_mut().enumerate() {
                if self.reads[at].is_ok() && self.ready[at] {
                    layer.viewed(&self.view, mirrors);
                }
            }
        }
        true
    }

    pub fn frame(&mut self, head: Hour) -> io::Result<Frame> {
        self.stepped &= !self.orders_policy.may_lag();
        self.frame_step(head, Settling::step(), true, false, self.clock.playing())
    }

    pub fn frame_playing(&mut self, head: Hour) -> io::Result<Frame> {
        self.stepped &= !self.orders_policy.may_lag();
        self.frame_step(head, Settling::step(), true, false, true)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn frame_waiting(&mut self, head: Hour) -> io::Result<Frame> {
        self.stepped &= !self.orders_policy.may_lag();
        let was = self.feed.set_blocking(true);
        let result = self.frame_step(head, Settling::step(), true, true, self.clock.playing());
        self.feed.set_blocking(was);
        result
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn frame_synced(&mut self, head: Hour) -> io::Result<Frame> {
        let was = self.feed.set_blocking(true);
        let result = self.frame(head);
        self.feed.set_blocking(was);
        result
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn wait_step_after(&self, before: (Option<Hour>, u64), cap: Hour) -> Result<bool, String> {
        if self.pending.iter().any(|step| step.last() <= cap) {
            return Ok(true);
        }
        match &self.feed {
            Feed::Playhead { consumer, .. } => consumer.wait_step_after(before, cap),
            Feed::Reader(_) => Ok(true),
        }
    }

    pub fn frame_still(&mut self, head: Hour) -> io::Result<Frame> {
        self.stepped &= !self.orders_policy.may_lag();
        self.frame_step(head, Settling::still(), true, false, false)
    }

    pub fn frame_at_playing_end(&mut self, head: Hour) -> io::Result<Frame> {
        self.stepped &= !self.orders_policy.may_lag();
        self.frame_step(head, Settling::still(), true, false, self.feed.holding().is_none())
    }

    fn frame_step(&mut self, head: Hour, settling: Settling, lay: bool, wait_compose: bool, allow_lag: bool) -> io::Result<Frame> {
        self.export_overlay_preasked = false;
        self.allow_lag = allow_lag && self.orders_policy.may_lag();
        self.at_playing_end = self.allow_lag && settling.waits();
        self.frame += 1;
        self.landed = viewer_runtime::landed::count();
        self.vision.take_made();
        let stepping = Instant::now();
        let doing = Arc::clone(&self.doing);
        let mut watch = Watch::new(&doing);
        timeline::step();
        self.views.settled();
        timeline::views_settled();
        let mut frame = Frame { made: self.frame, head, waited: self.waited, layers: vec![LayerFrame::default(); self.names.len()], ..Frame::default() };
        watch.lap(&mut frame.stages, 0);
        let take_lap = replay_frame::cpu::scope("side.take", Some("other"));
        if let Feed::Playhead { consumer, .. } = &self.feed {
            consumer.advance(head);
        }
        if self.composing {
            let superseded = match &self.feed {
                Feed::Playhead { .. } => self.clock.epoch() != self.epoch,
                Feed::Reader(reader) => reader.composing_superseded(self.applied, self.epoch),
            };
            if superseded {
                self.cancel.store(true, Ordering::Release);
            }
            let received = if wait_compose {
                self.worker.done.recv().map_err(|_| TryRecvError::Disconnected)
            } else {
                self.worker.done.try_recv()
            };
            match received {
                Ok(away) if away.cancel.load(Ordering::Acquire) => {
                    self.worker.compose_ready.store(false, Ordering::Release);
                    frame.superseded = true;
                    self.take_home(*away.into_inner());
                }
                Ok(away) => {
                    self.worker.compose_ready.store(false, Ordering::Release);
                    frame.swapped = Some(away.results.iter().map(|(_, ns, _)| *ns).collect());
                    self.swap_in(*away.into_inner())?;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => return Err(io::Error::other("The playhead host's worker stopped")),
            }
        }
        if !self.composing() && self.inputs_changed() {
            self.declare_view(self.view.clone())?;
        }
        if !self.composing && self.demand != self.views.demand() {
            self.remirror()?;
        }
        let swapped = frame.swapped.is_some();
        let _swapped_stage = (swapped && self.drawn.is_none())
            .then(|| viewer_runtime::load_record::stage("side.swapped_step"));
        if let Feed::Playhead { entry, consumer, .. } = &mut self.feed
            && !swapped
            && (!self.composing || entry.maps.load(Ordering::Acquire) > 1)
        {
            let (started, cycles) = (Instant::now(), replay_frame::cpu::thread_cycles());
            consumer.take(head, &mut self.taken);
            frame.take_ns += started.elapsed().as_nanos() as u64;
            frame.take_cycles += replay_frame::cpu::cycles_since(cycles);
        }
        let mut steps: VecDeque<Arc<Step>> = VecDeque::new();
        if !swapped && matches!(self.feed, Feed::Playhead { .. }) {
            let epoch = self.clock.epoch();
            self.pending.retain(|step| step.epoch() == epoch);
            steps = std::mem::take(&mut self.pending);
            steps.extend(self.taken.drain(..));
        }
        let mut fed = feed::Fed::Nothing;
        let interactive_lag = self.orders_policy.may_lag() && !settling.waits() && !self.at_playing_end && self.applied.is_some();
        let play_scope = if matches!(self.feed, Feed::Reader(_)) && !swapped && !self.composing && (allow_lag || interactive_lag) && !self.at_playing_end && self.applied.is_some() {
            let mut essential_layer = vec![false; self.layers.len()];
            for at in (0..self.layers.len()).rev() {
                if self.reads[at].is_ok() && !(self.layers[at].lags_while_playing() && (self.can_lag(self.layers[at].as_ref()) || interactive_lag)) {
                    essential_layer[at] = true;
                }
                if essential_layer[at] {
                    for &upper in &self.upstream[at] {
                        essential_layer[upper] = true;
                    }
                }
            }
            let (mut essential, mut deferred) = self.views.tables_by_urgency(Instant::now(), self.epoch, false);
            for (at, read) in self.reads.iter().enumerate() {
                let Ok(tables) = read else { continue };
                if essential_layer[at] {
                    essential.extend(tables.iter().copied());
                } else {
                    deferred.extend(tables.iter().copied());
                }
            }
            for table in &essential {
                deferred.remove(table);
            }
            Some((essential, deferred))
        } else {
            None
        };
        if let Feed::Reader(reader) = &mut self.feed
            && !swapped
            && !self.composing
        {
            let (started, cycles) = (Instant::now(), replay_frame::cpu::thread_cycles());
            let mirrors = self.mirrors.as_mut().expect("the mirrors are home while not composing");
            let moving = self.overlay.is_some().then_some((&self.layers[..], &self.reads[..], &self.ready[..]));
            let scope = play_scope.as_ref().map(|(essential, deferred)| feed::Scope { essential, deferred });
            fed = reader.read(head, (self.applied, self.epoch), mirrors, &mut self.views.noting(&self.layers_awake), moving, scope).map_err(io::Error::other)?;
            frame.take_ns += started.elapsed().as_nanos() as u64;
            frame.take_cycles += replay_frame::cpu::cycles_since(cycles);
            if matches!(fed, feed::Fed::Late) {
                viewer_runtime::view_record::add("map reads", "late", 1);
            }
        }
        drop(take_lap);
        watch.lap(&mut frame.stages, 1);
        let apply_lap = replay_frame::cpu::scope("side.apply", Some("other"));
        let mut compose = vec![false; self.layers.len()];
        let mut applied = Vec::with_capacity(steps.len());
        let (resets_before, applied_before) = (self.resets_taken, self.applied);
        let (mut waiting, mut after_reset) = (self.composing, false);
        let mut moved = viewer_unit_reads::counter_move::MovedHours::default();
        while let Some(step) = steps.pop_front() {
            waiting |= step.last() > head;
            if waiting {
                self.pending.push_back(step);
                continue;
            }
            if self.overlay.is_some() {
                self.moved_before(&step, &mut moved);
            }
            let handed = self.take_step(&step, &mut frame, &mut compose);
            let reset = step.reset() && handed;
            if handed {
                applied.push(step);
            }
            (waiting, after_reset) = (waiting || reset, after_reset || reset);
        }
        let mut sought_now = false;
        let mut essential_behind_now = false;
        let fed_late = matches!(fed, feed::Fed::Late);
        if let feed::Fed::Took { steps: taken_steps, epoch, reset, widened, moved: glide, behind, essential_behind, sought } = fed {
            moved = glide;
            sought_now = sought;
            essential_behind_now = essential_behind;
            let backward = taken_steps.last().is_some_and(|step| self.applied.is_some_and(|prev| step.last() < prev));
            after_reset |= taken_steps.iter().any(|step| step.reset())
                || backward
                || (sought && reset.as_ref().is_none_or(|tables| !tables.is_empty()));
            self.took_read(&taken_steps, epoch, reset.as_deref(), &widened, &behind, essential_behind, sought, &mut frame, &mut compose);
            applied.extend(taken_steps);
        }
        if self.superseded && !applied.is_empty() {
            for (at, again) in self.recompose.iter_mut().enumerate() {
                if self.reads[at].is_ok() {
                    *again = true;
                }
            }
        }
        let reader_ready = matches!(
            &self.feed,
            Feed::Reader(reader)
                if !fed_late
                    && !essential_behind_now
                    && !reader.composing_superseded(self.applied, self.epoch)
        );
        if self.superseded && self.resets_taken == resets_before && !reader_ready {
            compose.fill(false);
        } else if !self.composing {
            for (wanted, &again) in compose.iter_mut().zip(&self.recompose) {
                *wanted |= again;
            }
            if self.applied.is_some() {
                for (at, wanted) in compose.iter_mut().enumerate() {
                    *wanted |= !self.ready[at] && self.reads[at].as_ref().is_ok_and(BTreeSet::is_empty);
                }
            }
        }
        let home = |compose: &mut [bool], mirrors: Option<&Mirrors>| {
            if let Some(mirrors) = mirrors {
                for (wanted, declared) in compose.iter_mut().zip(&self.declared_each) {
                    *wanted &= declared.as_ref().is_some_and(|(tables, _)| reads_held(mirrors, tables));
                }
            }
        };
        home(&mut compose[..], self.mirrors.as_deref());
        for at in 0..compose.len() {
            if self.reads[at].is_ok() && self.upstream[at].iter().any(|&before| compose[before]) {
                compose[at] = true;
            }
        }
        home(&mut compose[..], self.mirrors.as_deref());
        for (wanted, parked) in compose.iter_mut().zip(&self.parked) {
            if *parked {
                *wanted = false;
            }
        }
        for (wanted, again) in compose.iter().zip(&mut self.recompose) {
            if *wanted {
                *again = false;
            }
        }
        let composed_here = (!after_reset || matches!(self.feed, Feed::Reader(_)))
            && self.drawn.is_some()
            && !self.composing
            && !self.superseded
            && compose.contains(&true);
        if self.superseded && !self.composing && reader_ready && !compose.contains(&true) && self.applied.is_some() {
            self.superseded = false;
        }
        let mut views_posted = false;
        let skipped_apply = if composed_here {
            if let Some(hour) = self.applied {
                let post_branch = self.branch.unwrap_or_default();
                let post_epoch = self.epoch;
                self.compose_here_with_views(&compose, &mut frame, (hour, post_branch, post_epoch, sought_now));
                views_posted = true;
            } else {
                self.compose_here(&compose, &mut frame);
            }
            std::mem::replace(&mut compose, vec![false; self.layers.len()])
        } else {
            vec![false; self.layers.len()]
        };
        drop(apply_lap);
        watch.lap(&mut frame.stages, 2);
        timeline::applied();
        timeline::settling();
        if self.composing || self.superseded || self.resets_taken != resets_before {
            self.standing.reset();
        } else {
            self.standing.step(self.applied, Instant::now());
        }
        let settles_lap = replay_frame::cpu::scope("side.settles", Some("other"));
        if !self.composing {
            let composing = compose.iter().any(|&wanted| wanted) && !composed_here;
            if !composing && self.overlay.is_some() && !lay && !settling.strict() {
                let layer = self.layers.iter().zip(&self.ready).zip(&self.reads).find_map(|((layer, &ready), reads)| {
                    (ready && reads.is_ok()).then(|| layer.any().downcast_ref::<crate::vision::Vision>()).flatten()
                });
                self.vision.kick(layer, self.applied);
            }
            let overlay_at = (!composing && (lay || settling.strict()) && self.overlay.is_some()).then(|| self.counter_at.unwrap_or(0));
            if overlay_at.is_some() {
                if viewer_runtime::view_record::on() {
                    let (movers, hours) = moved.counts();
                    viewer_runtime::view_record::add("moved", "movers", movers as u64);
                    viewer_runtime::view_record::add("moved", "hours", hours as u64);
                }
                self.ask_overlay_step(settling.strict(), lay, Arc::new(std::mem::take(&mut moved)));
            }
            if !composing && let Some(hour) = self.applied {
                if !views_posted {
                    let _views = replay_frame::cpu::scope("side.views", Some("other"));
                    let (store, held) = (&mut self.views, self.mirrors.as_ref().expect("the mirrors are home"));
                    store.post(held, hour, self.branch.unwrap_or_default(), self.epoch, sought_now);
                }
                if lay {
                    let engaged = self.engaged();
                    self.combat.ask_step(&self.views, Some(hour), self.branch, self.epoch, engaged);
                }
            }
            let mirrors = self.mirrors.as_deref().expect("the mirrors are home while not composing");
            self.clear.resize(self.layers.len(), false);
            for (layer, clear) in self.layers.iter_mut().zip(&mut self.clear) {
                if std::mem::take(clear) {
                    layer.clear_changed();
                }
            }
            let mut settled = vec![false; self.layers.len()];
            self.offered.resize(self.layers.len(), None);
            self.resteps.resize(self.layers.len(), 0);
            let (mut lent, mut handed): (Option<Vec<Arc<Step>>>, Vec<Arc<Step>>) = (None, Vec::new());
            let mut counted: Vec<(usize, usize)> = Vec::with_capacity(self.layers.len());
            let mut mark = replay_frame::cpu::thread_cycles();
            let applied_now = self.applied;
            let composed = self.composed.load(Ordering::Acquire);
            let mut joins = vec![false; self.layers.len()];
            let mut dated = vec![false; self.layers.len()];
            for at in 0..self.layers.len() {
            if overlay_at == Some(at) {
                if let Some(overlay) = self.overlay.as_deref_mut() {
                    overlay.join(&self.layers[at..], &self.view.perspective, self.branch, settling);
                }
            }
            if !(self.reads[at].is_ok() && self.ready[at]) || compose[at] || self.superseded || self.parked[at] {
                if self.reads[at].is_ok() && (!self.ready[at] || compose[at]) {
                    viewer_runtime::view_record::add("layers", "frames_not_ready", 1);
                }
                continue;
            }
            let (settling, bound) = self.layer_settling(at, settling);
            let (before, rest) = self.layers.split_at_mut(at);
            let (layer, upstream) = (&mut rest[0], Upstream::new(before));
            let part = &mut frame.layers[at];
            let timed = layer.timed();
            let started = Instant::now();
            if !skipped_apply[at] {
                for step in &applied {
                    layer.apply_with(step, mirrors, &upstream);
                }
            }
            part.apply_ns += started.elapsed().as_nanos() as u64;
            if !applied.is_empty() {
                let now = replay_frame::cpu::thread_cycles();
                part.apply_cycles += replay_frame::cpu::cycles_between(std::mem::replace(&mut mark, now), now);
            }
            let fed = !skipped_apply[at] && layer.wants_ahead();
            if skipped_apply[at] {
                self.offered[at] = self.applied;
            }
            if fed && (self.applied.is_some() || !applied.is_empty()) {
                let started = Instant::now();
                let lent = lent.get_or_insert_with(|| {
                    let mut steps: Vec<Arc<Step>> = self.pending.iter().cloned().collect();
                    if let Feed::Playhead { consumer, .. } = &self.feed {
                        consumer.ahead(&mut steps);
                    }
                    steps
                });
                let restep = applied.iter().chain(lent.iter()).map(|step| step.restep()).max().unwrap_or(0);
                if restep > self.resteps[at] {
                    if self.offered[at].is_some_and(|offered| self.applied.is_none_or(|applied| offered > applied)) {
                        layer.void_ahead(mirrors, applied_before);
                        frame.voided += 1;
                        self.offered[at] = applied_before;
                    }
                    self.resteps[at] = restep;
                }
                let reads = self.reads[at].as_ref().expect("a drawn layer reads its tables");
                if matches!(self.feed, Feed::Reader(_)) {
                    handed.clear();
                    for step in &applied {
                        if step.first() <= step.last() {
                            self.offered[at] = self.offered[at].max(Some(step.last()));
                        }
                        handed.push(Arc::clone(step));
                    }
                } else {
                    offer(&applied, lent, self.epoch, reads, &mut self.offered[at], &mut handed);
                }
                if !handed.is_empty() {
                    layer.ahead(&handed);
                    handed.clear();
                }
                part.ahead_ns = started.elapsed().as_nanos() as u64;
            }
                let held = self.upstream[at].iter().any(|&upper| !self.ready[upper]);
                part.dirty = layer.carried().entities;
                #[cfg(any(test, feature = "test-support"))]
                let held = held || self.settles_held.load(Ordering::Acquire);
                if timed {
                    settled[at] = true;
                    let started = Instant::now();
                    layer.settle_with(mirrors, &upstream, settling)?;
                    dated[at] = applied_now.is_some();
                    part.settle_ns += started.elapsed().as_nanos() as u64;
                    let now = replay_frame::cpu::thread_cycles();
                    part.settle_cycles = replay_frame::cpu::cycles_between(std::mem::replace(&mut mark, now), now);
                } else if !composing && !held {
                    joins[at] = layer.ask_settling(mirrors, &upstream, settling)? || self.upstream[at].iter().any(|&upper| joins[upper]);
                    if !joins[at] {
                        settled[at] = true;
                        let started = Instant::now();
                        layer.settle_with(mirrors, &upstream, settling)?;
                        part.settle_ns = started.elapsed().as_nanos() as u64;
                        let now = replay_frame::cpu::thread_cycles();
                        part.settle_cycles = replay_frame::cpu::cycles_between(std::mem::replace(&mut mark, now), now);
                    }
                }
                if self.names[at] == "vision" {
                    let shown = layer.any().downcast_ref::<crate::vision::Vision>();
                    drop(self.vision.shown(shown, applied_now, true, false));
                }
                part.ready = true;
                if !joins[at] {
                    counted.push((at, layer.carried().entities));
                    if fed && !applied.is_empty() {
                        part.ready_at_hour = Some(layer.published() == crate::layers::Published::Current);
                    }
                    let published = layer.published();
                    self.standing.settled(at, self.names[at], published, Instant::now(), bound)?;
                }
            }
            if let Some(hour) = applied_now.filter(|_| dated.contains(&true)) {
                hand_naval(&self.names, &mut self.layers, &self.reads, &self.ready);
                for at in (0..self.layers.len()).filter(|&at| dated[at]) {
                    let started = Instant::now();
                    self.layers[at].timed_at(hour, composed)?;
                    frame.layers[at].settle_ns += started.elapsed().as_nanos() as u64;
                }
            }
            let preask_export_overlay = overlay_at.is_none()
                && matches!(&self.feed, Feed::Reader(reader) if reader.strict())
                && !composing
                && !self.superseded
                && self.overlay.as_deref().is_some_and(|overlay| overlay.asked())
                && self.vision_refused().is_none();
            if preask_export_overlay {
                self.export_overlay_preasked =
                    self.ask_overlay_step(true, false, self.export.moved().unwrap_or_default());
            }
            let mirrors = self.mirrors.as_deref().expect("the mirrors are home while not composing");
            timeline::joining();
            watch.lap(&mut frame.stages, 3);
            for at in 0..self.layers.len() {
                if !joins[at] {
                    continue;
                }
                let (settling, bound) = self.layer_settling(at, settling);
                let (before, rest) = self.layers.split_at_mut(at);
                let (layer, upstream) = (&mut rest[0], Upstream::new(before));
                let part = &mut frame.layers[at];
                settled[at] = true;
                let started = Instant::now();
                layer.join(mirrors, &upstream, settling)?;
                part.settle_ns = started.elapsed().as_nanos() as u64;
                let now = replay_frame::cpu::thread_cycles();
                part.settle_cycles = replay_frame::cpu::cycles_between(std::mem::replace(&mut mark, now), now);
                counted.push((at, layer.carried().entities));
                if layer.wants_ahead() && !applied.is_empty() {
                    part.ready_at_hour = Some(layer.published() == crate::layers::Published::Current);
                }
                let published = layer.published();
                self.standing.settled(at, self.names[at], published, Instant::now(), bound)?;
            }
            if preask_export_overlay {
                self.post_makers();
            } else if overlay_at.is_some()
                && self.overlay.as_deref().is_some_and(|overlay| {
                    overlay.offered_stale(self.layer_parts(), self.branch)
                })
            {
                self.ask_overlay_step(settling.strict(), lay, Arc::default());
            }
            if !self.stepped && self.standing.hours_stopped() {
                let drawn: Vec<(usize, &'static str)> = (0..self.layers.len())
                    .filter(|&at| self.reads[at].is_ok() && self.ready[at] && !compose[at] && !self.layers[at].lags_while_playing())
                    .map(|at| (at, self.names[at])).collect();
                self.standing.stopped_whole(&drawn)?;
            }
            watch.lap(&mut frame.stages, 4);
            {
                let _in_view = replay_frame::cpu::scope("side.in-view", Some("other"));
                let content = self.sight.clone();
                let sight = crate::layers::Sight::of(content.as_deref().map(P::sight), &self.view);
                for (at, left) in counted {
                    let part = &mut frame.layers[at];
                    part.scope = self.layers[at].scope(&sight).or_else(|| settled[at].then(|| crate::layers::Scope { settled: part.dirty.saturating_sub(left) as u64, in_view: None }));
                }
            }
            watch.lap(&mut frame.stages, 5);
            {
                let _staging = replay_frame::cpu::scope("side.stage", Some("other"));
                for at in 0..self.layers.len() {
                    if !(self.reads[at].is_ok() && self.ready[at]) || compose[at] || self.superseded || self.parked[at] {
                        continue;
                    }
                    let started = Instant::now();
                    self.layers[at].stage()?;
                    frame.layers[at].stage_ns = started.elapsed().as_nanos() as u64;
                    let now = replay_frame::cpu::thread_cycles();
                    frame.layers[at].stage_cycles = replay_frame::cpu::cycles_between(std::mem::replace(&mut mark, now), now);
                }
            }
            watch.lap(&mut frame.stages, 6);
            for upper in 0..self.layers.len() {
                let drawn = |at: usize| self.reads[at].is_ok() && self.ready[at];
                self.clear[upper] = (0..self.layers.len()).filter(|&at| drawn(at) && self.upstream[at].contains(&upper)).all(|at| settled[at]);
            }
            if composing {
                frame.resets += 1;
                self.send_away_with(compose, sought_now)?;
            }
        }
        drop(settles_lap);
        let _shown_lap = replay_frame::cpu::scope("side.shown", Some("other"));
        if let Feed::Playhead { entry, consumer, .. } = &self.feed
            && !self.composing
            && !self.superseded
            && !swapped
            && !self.pending.iter().any(|step| step.last() <= head)
            && ((self.stepped && self.applied.is_some()) || entry.paused())
            && entry.playhead.holding().is_none()
        {
            let (playhead, decided) = (&entry.playhead, entry.playhead.epoch());
            let passed = || playhead.newest().is_some_and(|newest| newest > head) && consumer.reaches(head) == Some(false);
            if self.applied.is_some_and(|applied| applied > head)
                || (self.applied.is_none_or(|applied| applied < head) && passed())
            {
                frame.exact = entry.exact(head, decided);
            } else if self.applied == Some(head) && !self.allow_lag && self.orders_policy.may_lag()
                && passed() && let Some(layer) = self.mirrors.as_deref().and_then(|mirrors| {
                    self.layers.iter().enumerate().find(|&(at, layer)| self.reads[at].is_ok() && self.ready[at] && !layer.rows_reach(head, mirrors))
                        .map(|(_, layer)| layer.name())
                })
            {
                if self.rebuilt_rows == Some((head, self.epoch)) {
                    return Err(io::Error::other(format!("The map's {layer} tables could not be rebuilt at hour {head}")));
                }
                frame.exact = entry.exact(head, decided);
                if frame.exact {
                    self.rebuilt_rows = Some((head, playhead.epoch()));
                }
            }
        }
        frame.composing = self.composing || self.superseded;
        if !frame.composing {
            self.resets_shown = self.resets_taken;
            self.view_shown.clone_from(&self.view);
            self.update_shown();
        }
        for ((part, shown), fresh) in frame.layers.iter_mut().zip(&self.shown).zip(&self.fresh) {
            (part.shown, part.reset_shown) = (*shown, *fresh);
        }
        frame.reset_shown = self.reset_shown;
        (frame.drawn, frame.oldest) = (self.drawn, self.oldest);
        frame.side_ns = stepping.elapsed().as_nanos() as u64;
        watch.lap(&mut frame.stages, 7);
        frame.side_cycles = frame.stages.cycles.iter().sum();
        if let Some(overlay) = self.overlay.as_deref_mut() {
            overlay.stepped();
        }
        self.combat.join(settling, viewer_runtime::simulation_rate::interval());
        if frame.side_ns >= 30_000_000 && std::env::var_os("BATTLEPLAN_PROFILE_LIVE").is_some() {
            let s = &frame.stages.ns;
            let mut slow_settle: Vec<(&'static str, f64)> = frame
                .layers
                .iter()
                .enumerate()
                .filter_map(|(i, l)| {
                    let ms = (l.apply_ns + l.settle_ns + l.stage_ns) as f64 / 1e6;
                    (ms >= 2.0).then_some((self.names[i], (ms * 10.0).round() / 10.0))
                })
                .collect();
            slow_settle.sort_by(|a, b| b.1.total_cmp(&a.1));
            slow_settle.truncate(6);
            eprintln!(
                "[PROF frame-step] {:.1}ms (s0={:.1} take={:.1} apply/comp={:.1} settles={:.1} joins={:.1} inview={:.1} stage={:.1} end={:.1}) top_layers={:?}",
                frame.side_ns as f64 / 1e6,
                s[0] as f64 / 1e6,
                s[1] as f64 / 1e6,
                s[2] as f64 / 1e6,
                s[3] as f64 / 1e6,
                s[4] as f64 / 1e6,
                s[5] as f64 / 1e6,
                s[6] as f64 / 1e6,
                s[7] as f64 / 1e6,
                slow_settle,
            );
        }
        timeline::close(frame.composing);
        self.last = frame.clone();
        Ok(frame)
    }

    fn layer_settling(&self, at: usize, settling: Settling) -> (Settling, Option<u32>) {
        let layer = &self.layers[at];
        if layer.lags_while_playing() {
            return (if self.can_lag(layer.as_ref()) { Settling::step() } else { Settling::still() }, None);
        }
        let bound = layer.behind_bound();
        (settling.behind_bound(self.standing.behind(at), bound), Some(bound))
    }

    fn can_lag(&self, layer: &dyn Layer) -> bool {
        self.allow_lag && (!self.at_playing_end || layer.lags_at_playing_end())
    }

    pub fn playing_frame(&self) -> bool {
        self.allow_lag && !self.at_playing_end
    }

    fn update_shown(&mut self) {
        use crate::layers::Published;
        self.shown.resize(self.layers.len(), None);
        self.fresh.resize(self.layers.len(), false);
        self.mode_settled.resize(self.layers.len(), false);
        let ready = |at: usize| self.ready[at] || self.reads[at].is_err();
        let mut whole = (0..self.layers.len()).all(|at| ready(at) || (self.layers[at].lags_while_playing() && self.can_lag(self.layers[at].as_ref())));
        let mut untimed_whole = whole;
        let mut mode_settled = true;
        let (mut oldest, mut untimed_oldest): (Option<Hour>, Option<Hour>) = (None, None);
        let (mut every, mut untimed_every): (Option<Hour>, Option<Hour>) = (None, None);
        let (mut drawn, mut untimed_drawn) = (0, 0);
        let mut fresh = (0..self.layers.len()).all(ready);
        for (at, layer) in self.layers.iter().enumerate() {
            if !(self.reads[at].is_ok() && self.ready[at]) {
                if layer.lags_while_playing() {
                    (self.shown[at], self.fresh[at]) = (None, false);
                }
                continue;
            }
            let published = layer.published();
            if layer.uploaded() {
                (self.shown[at], self.fresh[at]) = match published {
                    Published::Current => (layer.shown_through().or(self.layer_hours[at]).or(self.applied), true),
                    Published::At(hour) | Published::Cadence(hour) => (Some(hour), true),
                    Published::Nothing => (None, false),
                };
            }
            if layer.lags_while_playing() && self.can_lag(layer.as_ref()) {
                fresh &= self.fresh[at];
                continue;
            }
            let timed = layer.timed();
            if let Some(hour) = self.shown[at] {
                every = Some(every.map_or(hour, |held| held.min(hour)));
                if !timed {
                    untimed_every = Some(untimed_every.map_or(hour, |held| held.min(hour)));
                }
            }
            if matches!(published, Published::Cadence(_)) && !layer.lags_while_playing() {
                continue;
            }
            self.mode_settled[at] |= layer.mode_ready() && layer.uploaded() && layer.carried().entities == 0 && !matches!(published, Published::Nothing);
            mode_settled &= self.mode_settled[at];
            fresh &= self.fresh[at];
            drawn += 1;
            untimed_drawn += u32::from(!timed);
            match (self.shown[at], timed) {
                (Some(hour), false) => untimed_oldest = Some(untimed_oldest.map_or(hour, |held| held.min(hour))),
                (None, false) => untimed_whole = false,
                (Some(_), true) => {}
                (None, true) => {}
            }
            match self.shown[at] {
                Some(hour) => oldest = Some(oldest.map_or(hour, |held| held.min(hour))),
                None => whole = false,
            }
        }
        self.whole = whole;
        if whole {
            self.drawn = if drawn == 0 { self.applied } else { oldest };
            self.drawn_epoch = self.epoch;
            self.oldest = match (self.drawn, every) {
                (Some(drawn), Some(every)) => Some(drawn.min(every)),
                (drawn, every) => drawn.or(every),
            };
            if whole_picture_drawn(mode_settled, self.drawn, ..) {
                self.mode = Some(self.view.map_mode.clone());
            }
        }
        if untimed_whole {
            let shown = if untimed_drawn == 0 { self.applied } else { untimed_oldest };
            self.untimed = (
                shown,
                match (shown, untimed_every) {
                    (Some(shown), Some(every)) => Some(shown.min(every)),
                    (shown, every) => shown.or(every),
                },
            );
        }
        self.reset_shown = fresh;
    }

    pub fn untimed_hours(&self) -> (Option<Hour>, Option<Hour>) {
        self.untimed
    }

    pub fn reached(&mut self, took: Option<std::time::Duration>) {
        self.last.reached_ns = took.map_or(0, |took| took.as_nanos() as u64);
    }

    pub fn waited(&mut self, waited: Waited) {
        self.waited = waited;
    }


    pub fn last_frame(&self) -> &Frame {
        &self.last
    }

    pub fn layer_states(&self) -> Vec<(&'static str, bool, bool)> {
        self.names.iter().enumerate().map(|(at, &name)| (name, self.reads[at].is_ok() && self.ready[at], self.last.layers.get(at).is_some_and(|part| part.upload_carried))).collect()
    }

    pub fn caught_up(&self) -> Vec<CaughtUp> {
        use crate::layers::Published;
        (0..self.layers.len())
            .filter(|&at| self.reads[at].is_ok() && self.ready[at])
            .map(|at| {
                let layer = &self.layers[at];
                let published = layer.published();
                let current = match published {
                    Published::Current => true,
                    Published::At(hour) | Published::Cadence(hour) => self.applied.is_some_and(|applied| hour >= applied),
                    Published::Nothing => false,
                };
                CaughtUp {
                    name: self.names[at],
                    caught: current && layer.uploaded() && layer.carried().entities == 0,
                    withheld: matches!(published, Published::Nothing),
                    viewer: layer.held_viewer(),
                }
            })
            .collect()
    }

    pub fn shown_states(&self) -> String {
        let layers: Vec<String> = (0..self.layers.len())
            .filter(|&at| self.reads[at].is_ok())
            .map(|at| {
                let layer = &self.layers[at];
                format!("{} ready {} shown {:?} {:?} carried {} uploaded {}", self.names[at], self.ready[at], self.shown.get(at).copied().flatten(), layer.published(), layer.carried().entities, layer.uploaded())
            })
            .collect();
        format!("applied {:?}, drawn {:?}, composing {}, superseded {}, last head {}, exact {}; {}", self.applied, self.drawn, self.composing, self.superseded, self.last.head, self.last.exact, layers.join("; "))
    }

    pub fn draws(&self, name: &str) -> bool {
        self.layer_parts().draws(name)
    }

    fn whole_progress(&mut self) -> &Receiver<()> {
        let (ready, _) = self.progress.get_or_insert_with(|| {
            let (send, ready) = mpsc::sync_channel(1);
            let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || { let _ = send.try_send(()); });
            self.views.set_whole_wake(Arc::clone(&wake));
            (ready, self.feed.entry().map(|entry| entry.playhead.watch(wake)))
        });
        ready
    }

    fn frame_whole_step(&mut self, head: Hour, lay: bool) -> io::Result<Frame> {
        let was = self.feed.set_blocking(true);
        let result = self.frame_step(head, Settling::step(), lay, false, false);
        self.feed.set_blocking(was);
        result
    }

    fn wait_whole_progress(&mut self, until: Instant) -> io::Result<bool> {
        #[cfg(test)]
        if let Some(before_wait) = self.before_whole_wait.take() {
            before_wait();
        }
        self.continuing()?;
        let woke = self.whole_progress().recv_timeout(until.saturating_duration_since(Instant::now())).is_ok();
        self.continuing()?;
        Ok(woke)
    }

    fn continuing(&self) -> io::Result<()> {
        if self.retired.load(Ordering::Acquire) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "The map side is retiring"));
        }
        Ok(())
    }

    fn next_step(&self) -> Option<Hour> {
        let epoch = self.clock.epoch();
        self.pending.iter().find(|step| step.epoch() == epoch).map(|step| step.last()).or_else(|| self.feed.next_hour())
    }

    fn makers_can_step(&self, hour: Hour) -> bool {
        !self.composing && !self.makers_home() && self.next_step().is_some_and(|next| next <= hour)
    }

    pub fn catch_up(&mut self, head: Hour) -> io::Result<()> {
        self.stepped = true;
        self.combat_whole = None;
        let until = Instant::now() + CATCHING_UP;
        loop {
            let _ = self.whole_progress().try_recv();
            self.continuing()?;
            let frame = self.frame_whole_step(head, false)?;
            if !self.composing && !self.superseded && self.applied == Some(head) && self.makers_home() && self.ready.iter().zip(&self.reads).all(|(&ready, reads)| ready || reads.is_err()) {
                if self.settle_makers()? && self.overlay_whole(head, false)? {
                    self.combat_whole = self.combat_whole();
                    if self.exact_for_request(head) {
                        if !self.overlay_answers_request() {
                            if Instant::now() < until {
                                continue;
                            }
                            return Err(io::Error::new(io::ErrorKind::TimedOut, self.waiting_state(head)));
                        }
                        self.update_shown();
                        return Ok(());
                    }
                }
            }
            if let Some(error) = self.clock.error() {
                return Err(io::Error::other(format!("The playhead stopped: {error}")));
            }
            let local = !self.composing && (frame.steps > 0 || frame.swapped.is_some() || frame.exact || self.next_step().is_some_and(|next| next <= head));
            if Instant::now() < until && (local || self.wait_whole_progress(until)?) {
                continue;
            }
            return Err(io::Error::new(io::ErrorKind::TimedOut, self.waiting_state(head)));
        }
    }

    pub fn waiting_state(&self, head: Hour) -> String {
        let waiting: Vec<String> = self
            .names
            .iter()
            .enumerate()
            .filter(|(at, _)| !self.ready[*at] && self.reads[*at].is_ok())
            .map(|(at, name)| {
                let missing: Vec<String> = self.reads[at]
                    .iter()
                    .flatten()
                    .filter(|&&table| self.mirrors.as_deref().is_none_or(|mirrors| mirrors.get(TableId::ALL[table]).is_none()))
                    .map(|&table| format!("{:?}", TableId::ALL[table]))
                    .collect();
                match missing.is_empty() {
                    true => (*name).to_owned(),
                    false => format!("{name} (no mirror of {})", missing.join(", ")),
                }
            })
            .collect();
        let overlay = self.overlay.as_deref().map_or_else(String::new, |overlay| format!("the overlay stands at {:?}, missing {:?}, {}; ", overlay.hour(), overlay.missed(), overlay.loading().join("; ")));
        let products: Vec<_> = self.layers.iter().enumerate().filter_map(|(at, layer)| {
            (self.ready[at] && self.reads[at].is_ok() && !layer.made_at(head)).then(|| {
                (layer.name(), layer.published(), self.mirrors.as_deref().is_some_and(|mirrors| layer.rows_reach(head, mirrors)))
            })
        }).collect();
        let held = match &self.feed {
            Feed::Playhead { entry, .. } => {
                let (report, _, counters) = entry.playhead.held();
                format!("ring steps {}, fetches queued {}, jobs running {}, preparing {}, {counters:?}", report.ring_steps, report.fetches_queued, report.jobs_running, report.preparing)
            }
            Feed::Reader(feed) => feed.waiting(),
        };
        format!(
            "Hour {head} was not reached by the map's layers in a minute: {overlay}applied {:?}, newest decoded {:?}, composing {}, not composed {waiting:?}, outstanding products (layer, publication, rows reach) {products:?}, steps held here {}, {held}",
            self.applied,
            self.feed.newest(),
            self.composing,
            self.pending.len() + self.taken.len(),
        )
    }

    fn overlay_whole(&mut self, head: Hour, preasked_tables: bool) -> io::Result<bool> {
        if self.overlay.as_deref().is_none_or(|overlay| !overlay.asked()) {
            return Ok(true);
        }
        let mut reuse_preasked = preasked_tables;
        for lay in [false, true] {
            let mut settled = false;
            for _ in 0..4 {
                if self.vision_refused().is_some() {
                    return Ok(true);
                }
                self.post_makers();
                let asked = if !lay && std::mem::take(&mut reuse_preasked) {
                    true
                } else {
                    let moved = self.export.moved().unwrap_or_default();
                    self.ask_overlay_step(true, lay, moved)
                };
                self.post_makers();
                self.views.made();
                if !self.makers_home() && !self.settle_makers()? {
                    return Ok(false);
                }
                if !asked {
                    if self.makers_home() {
                        continue;
                    }
                    return Ok(false);
                }
                let joined = self.join_overlay(Settling::Whole);
                self.post_makers();
                if (!self.makers_home() || !self.head_products_reached(head)) && !self.settle_makers()? {
                    return Ok(false);
                }
                if joined {
                    settled = true;
                    break;
                }
            }
            if !settled {
                return Ok(false);
            }
        }
        Ok(self.overlay.as_deref().expect("held above").stands_at(head))
    }

    fn combat_whole(&mut self) -> Option<Result<(), String>> {
        loop {
            let (engaged, learned) = (self.engaged(), self.combat.learned());
            if !self.combat.ask_step(&self.views, self.applied, self.branch, self.epoch, engaged) {
                return self.combat.open().then_some(Ok(()));
            }
            self.post_makers();
            if !self.makers_home() {
                return None;
            }
            self.views.made();
            let joined = self.combat.join(Settling::Whole, std::time::Duration::ZERO);
            if joined.made {
                return Some(Ok(()));
            }
            if joined.answered || self.combat.learned() == learned {
                return Some(Err(self.combat.loading().join("; ")));
            }
        }
    }

    pub fn combat_whole_state(&self) -> Option<&Result<(), String>> {
        self.combat_whole.as_ref()
    }

    fn head_products_reached(&self, head: Hour) -> bool {
        (0..self.layers.len()).filter(|&at| self.reads[at].is_ok() && self.ready[at]).all(|at| self.layers[at].made_at(head))
    }

    pub fn exact_for_request(&self, head: Hour) -> bool {
        self.applied == Some(head) && !self.composing && !self.superseded && self.makers_home()
            && self.epoch == self.clock.epoch() && self.short.is_empty()
            && self.ready.iter().zip(&self.reads).all(|(&ready, reads)| ready || reads.is_err()) && self.head_products_reached(head)
    }

    pub fn overlay_answers_request(&self) -> bool {
        !self.orders_policy.may_lag() || self.overlay.as_deref().is_none_or(|overlay| {
            !overlay.asked() || self.vision_refused().is_some() || overlay.exact_products_match(self.layer_parts(), self.branch)
        })
    }

    fn makers_home(&self) -> bool {
        self.demand == self.views.demand()
            && self.mirrors.as_deref().is_some_and(|mirrors| {
                reads_held(mirrors, &self.declared)
            })
    }

    fn step_makers(&mut self, lay: bool) -> io::Result<()> {
        self.applied.filter(|_| self.epoch == self.clock.epoch() && !self.makers_home())
            .map_or(Ok(()), |hour| self.frame_whole_step(hour, lay).map(|_| ()))
    }

    fn post_makers(&mut self) {
        if self.composing || self.superseded {
            return;
        }
        let Some(hour) = self.applied else { return };
        let (store, held) = (&mut self.views, self.mirrors.as_ref().expect("the mirrors are home while not composing"));
        store.post(held, hour, self.branch.unwrap_or_default(), self.epoch, true);
    }

    fn vision_layer(&self) -> Option<&crate::vision::Vision> {
        self.layer_parts().vision_layer()
    }

    pub fn viewer(&self) -> Option<u32> {
        self.vision_layer()?.ours()
    }

    pub fn take_overlay_withdrawal(&mut self) -> bool {
        if self.composing || self.superseded {
            return false;
        }
        let viewer = self.viewer();
        let refused = self.vision_refused().is_some();
        let other = self.handed_viewer.as_ref().is_some_and(|(choice, ours)| refused || *choice != self.view_shown.perspective || viewer.is_some_and(|viewer| viewer != *ours));
        if other {
            self.handed_viewer = None;
        }
        other
    }

    pub fn vision_refused(&self) -> Option<String> {
        if self.orders_policy.may_lag()
            && let Some(at) = self.names.iter().position(|&name| name == "vision")
            && let Err(why) = &self.reads[at]
        {
            return Some(why.clone());
        }
        let vision = self.vision_layer()?;
        vision.made().then(|| vision.refused()).flatten()
    }

    pub fn hurrying(&self) -> bool {
        self.switched.is_some_and(|at| at.elapsed() < HURRY)
    }

    pub fn compose_ready(&self) -> bool {
        self.worker.compose_ready.load(Ordering::Acquire)
    }

    pub fn settle_all(&mut self) -> io::Result<()> {
        let until = Instant::now() + CATCHING_UP;
        let epoch = self.epoch;
        loop {
            let _ = self.whole_progress().try_recv();
            self.continuing()?;
            if epoch != self.clock.epoch() {
                return Ok(());
            }
            if self.settle_makers()? || epoch != self.clock.epoch() {
                return Ok(());
            }
            if let Some(error) = self.clock.error() {
                return Err(io::Error::other(format!("The playhead stopped: {error}")));
            }
            let Some(hour) = self.applied else { return Ok(()) };
            if Instant::now() >= until || (!self.makers_can_step(hour) && !self.wait_whole_progress(until)?) {
                return Err(io::Error::new(io::ErrorKind::TimedOut, self.waiting_state(hour)));
            }
        }
    }

    fn settle_makers(&mut self) -> io::Result<bool> {
        let prof_t0 = std::env::var_os("BATTLEPLAN_PROFILE_LIVE").map(|_| Instant::now());
        let mut ok = false;
        let mut step_ms = 0.0_f64;
        let mut post_ms = 0.0_f64;
        let mut layers_ms = 0.0_f64;
        let mut slow_layers: Vec<(&'static str, f64)> = Vec::new();
        for _ in 0..3 {
            let t_s = prof_t0.map(|_| Instant::now());
            self.step_makers(false)?;
            if let Some(t) = t_s {
                step_ms += t.elapsed().as_secs_f64() * 1000.0;
            }
            let t_p = prof_t0.map(|_| Instant::now());
            self.doing.set(Doing::WHOLE);
            self.post_makers();
            self.views.made();
            if let Some(t) = t_p {
                post_ms += t.elapsed().as_secs_f64() * 1000.0;
            }
            let t_l_all = prof_t0.map(|_| Instant::now());
            if let Some(mirrors) = self.mirrors.as_deref().filter(|_| !self.superseded) {
                let mut joins = vec![false; self.layers.len()];
                for at in 0..self.layers.len() {
                    if self.reads[at].is_ok() && self.ready[at] {
                        let t_l = prof_t0.map(|_| Instant::now());
                        let (before, rest) = self.layers.split_at_mut(at);
                        let upstream = Upstream::new(before);
                        joins[at] = rest[0].ask_settling(mirrors, &upstream, Settling::Whole)? || self.upstream[at].iter().any(|&upper| joins[upper]);
                        if !joins[at] {
                            rest[0].settle_with(mirrors, &upstream, Settling::Whole)?;
                            self.standing.settled_whole(at, rest[0].published());
                        }
                        if let Some(t) = t_l {
                            let ms = t.elapsed().as_secs_f64() * 1000.0;
                            if ms >= 1.5 {
                                slow_layers.push((self.names[at], ms));
                            }
                        }
                    }
                }
                for at in 0..self.layers.len() {
                    if joins[at] {
                        let t_l = prof_t0.map(|_| Instant::now());
                        let (before, rest) = self.layers.split_at_mut(at);
                        rest[0].join(mirrors, &Upstream::new(before), Settling::Whole)?;
                        self.standing.settled_whole(at, rest[0].published());
                        if let Some(t) = t_l {
                            let ms = t.elapsed().as_secs_f64() * 1000.0;
                            if ms >= 1.5 {
                                slow_layers.push((self.names[at], ms));
                            }
                        }
                    }
                }
                let applied = self.applied;
                hand_naval(&self.names, &mut self.layers, &self.reads, &self.ready);
                for at in 0..self.layers.len() {
                    if self.reads[at].is_ok() && self.ready[at] {
                        self.layers[at].stage()?;
                        if let (true, Some(hour)) = (self.layers[at].timed(), applied) {
                            let composed = self.composed.load(Ordering::Acquire);
                            self.layers[at].timed_at(hour, composed)?;
                        }
                    }
                }
            }
            if let Some(t) = t_l_all {
                layers_ms += t.elapsed().as_secs_f64() * 1000.0;
            }
            self.doing.set(Doing::IDLE);
            ok = self.applied.is_none_or(|hour| self.exact_for_request(hour));
            if !ok && prof_t0.is_some() && self.makers_home() {
                let unready: Vec<&'static str> = (0..self.layers.len())
                    .filter(|&at| self.reads[at].is_ok() && (!self.ready[at] || self.applied.is_some_and(|h| !self.layers[at].made_at(h))))
                    .map(|at| self.names[at])
                    .collect();
                eprintln!(
                    "[PROF makers-unready] applied={:?} composing={} superseded={} short={} epoch_eq={} unready={:?}",
                    self.applied,
                    self.composing,
                    self.superseded,
                    self.short.len(),
                    self.epoch == self.clock.epoch(),
                    unready,
                );
            }
            if ok || self.superseded || self.composing || self.epoch != self.clock.epoch() || self.makers_home() {
                break;
            }
        }
        if let Some(t0) = prof_t0 {
            let total = t0.elapsed().as_secs_f64() * 1000.0;
            if total >= 4.0 {
                slow_layers.sort_by(|a, b| b.1.total_cmp(&a.1));
                eprintln!(
                    "[PROF settle-makers] {:.1}ms (step={:.1} post={:.1} layers={:.1}) ok={} top={:?}",
                    total,
                    step_ms,
                    post_ms,
                    layers_ms,
                    ok,
                    slow_layers,
                );
            }
        }
        Ok(ok)
    }

    pub fn upload(&mut self, gpu: &mut Gpu<'_>) -> io::Result<()> {
        if self.composing || self.superseded {
            return Ok(());
        }
        let _lap = replay_frame::cpu::scope("frame.refresh.uploads", Some("other"));
        let budget = (!gpu.whole && self.clock.playing() && !viewer_runtime::publication_check::on())
            .then_some(Duration::from_millis(8));
        self.upload_with(budget, |layer| layer.upload(gpu))
    }

    pub fn has_carried_uploads(&self) -> bool {
        self.last.layers.iter().any(|part| part.upload_carried)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn upload_each(&mut self, each: impl FnMut(&mut dyn Layer) -> io::Result<()>) -> io::Result<()> {
        self.upload_with(None, each)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn upload_each_budgeted(
        &mut self,
        budget: Duration,
        each: impl FnMut(&mut dyn Layer) -> io::Result<()>,
    ) -> io::Result<()> {
        self.upload_with(Some(budget), each)
    }

    fn upload_with(
        &mut self,
        budget: Option<Duration>,
        mut each: impl FnMut(&mut dyn Layer) -> io::Result<()>,
    ) -> io::Result<()> {
        let count = self.layers.len();
        let start = if count == 0 || budget.is_none() { 0 } else { self.upload_cursor % count };
        let mut next_cursor = 0usize;
        let mut carried = false;
        let batch_started = Instant::now();
        let mut ran_dirty = false;
        let mut mark = replay_frame::cpu::thread_cycles();
        for step in 0..count {
            let at = (start + step) % count;
            if !(self.reads[at].is_ok() && self.ready[at]) {
                continue;
            }
            let layer = &mut self.layers[at];
            let dirty_before = !layer.uploaded();
            if let Some(limit) = budget
                && ran_dirty
                && batch_started.elapsed() >= limit
            {
                if !carried {
                    next_cursor = at;
                    carried = true;
                }
                if let Some(part) = self.last.layers.get_mut(at) {
                    part.upload_ns = 0;
                    part.upload_cycles = 0;
                    part.upload_carried = dirty_before;
                    (part.uploads, part.upload_bytes, part.write_ns, part.create_ns) = (0, 0, 0, 0);
                }
                continue;
            }
            let started = Instant::now();
            let counted = shader_pipeline::gpu::stats::peek();
            if let Err(error) = each(&mut **layer) {
                self.reads[at] = Err(format!("not drawn: {error}"));
                continue;
            }
            let spent = started.elapsed();
            if spent >= Duration::from_millis(2) && std::env::var_os("BATTLEPLAN_PROFILE_LIVE").is_some() {
                eprintln!("[PROF upload-layer] {:.1}ms layer={} dirty={}", spent.as_secs_f64() * 1000.0, layer.name(), dirty_before);
            }
            let now = replay_frame::cpu::thread_cycles();
            let cycles = replay_frame::cpu::cycles_between(std::mem::replace(&mut mark, now), now);
            let written = |count: shader_pipeline::gpu::stats::Count| shader_pipeline::gpu::stats::peek()[count as usize].saturating_sub(counted[count as usize]);
            let uploads = written(shader_pipeline::gpu::stats::Count::Uploads);
            if dirty_before || uploads > 0 || spent >= Duration::from_micros(150) {
                ran_dirty = true;
            }
            if let Some(part) = self.last.layers.get_mut(at) {
                part.upload_ns = spent.as_nanos() as u64;
                part.upload_cycles = cycles;
                part.upload_carried = !layer.uploaded();
                (part.uploads, part.upload_bytes) = (uploads, written(shader_pipeline::gpu::stats::Count::UploadBytes));
                (part.write_ns, part.create_ns) = (written(shader_pipeline::gpu::stats::Count::WriteNs), written(shader_pipeline::gpu::stats::Count::CreateNs));
            }
        }
        self.upload_cursor = if carried { next_cursor } else { 0 };
        self.update_shown();
        self.judge_installs();
        let published: Vec<u8> = self
            .layers
            .iter()
            .map(|layer| match layer.published() {
                crate::layers::Published::Current => 0,
                crate::layers::Published::At(_) => 1,
                crate::layers::Published::Cadence(_) => 2,
                crate::layers::Published::Nothing => 3,
            })
            .collect();
        for (((part, shown), fresh), published) in self.last.layers.iter_mut().zip(&self.shown).zip(&self.fresh).zip(published) {
            (part.shown, part.reset_shown, part.published) = (*shown, *fresh, published);
        }
        (self.last.drawn, self.last.oldest, self.last.reset_shown) = (self.drawn, self.oldest, self.reset_shown);
        Ok(())
    }

    fn judge_installs(&mut self) {
        use viewer_runtime::publication_check as check;
        if !check::on() {
            return;
        }
        for at in 0..self.layers.len() {
            if !(self.reads[at].is_ok() && self.ready[at]) {
                continue;
            }
            check::judged();
            if !self.layers[at].uploaded() {
                check::found(self.names[at], "its install was left for a later frame");
            }
        }
        self.judged_shown.resize(self.layers.len(), None);
        let sought = std::mem::replace(&mut self.judged_resets, self.resets_taken) != self.resets_taken;
        for at in 0..self.layers.len() {
            if !matches!(self.layers[at].published(), crate::layers::Published::Current) {
                continue;
            }
            check::judged();
            let shown = self.shown.get(at).copied().flatten();
            let before = self.judged_shown[at];
            if !sought
                && let (Some(before), Some(shown)) = (before, shown)
                && shown < before
            {
                check::backwards(self.names[at], before, shown);
            }
            self.judged_shown[at] = shown.or(before);
        }
    }

    fn take_step(&mut self, step: &Arc<Step>, frame: &mut Frame, compose: &mut [bool]) -> bool {
        let still = step.reset() && !self.superseded && self.applied == Some(step.last());
        let mut reset_tables = BTreeSet::new();
        let mut unmoved = Vec::new();
        let mut judged: Vec<(usize, Box<Mirror>)> = Vec::new();
        if piece::on() && !step.reset() {
            for changes in step.tables().iter().filter(|changes| !changes.reset()) {
                if let Feed::Playhead { consumer, .. } = &self.feed
                    && let Some(state) = consumer.state(step, changes.table())
                    && let Ok(rebuilt) = state.downcast::<Mirror>()
                {
                    judged.push((changes.table(), rebuilt));
                }
            }
        }
        let mirrors = self.mirrors.as_mut().and_then(Arc::get_mut).expect("the mirrors are home and the step's views made");
        for changes in step.tables() {
            if changes.reset()
                && self.declared.contains_key(&changes.table())
                && let Feed::Playhead { entry, consumer, .. } = &self.feed
                && let Some(state) = consumer.state(step, changes.table())
                && let Ok(mut rebuilt) = state.downcast::<Mirror>()
            {
                rebuilt.set_capture(entry.capture.get().copied());
                let (moved, gone) = mirrors.reseat(rebuilt);
                if let Some(gone) = gone {
                    self.worker.drop_later(gone);
                }
                if moved {
                    reset_tables.insert(changes.table());
                } else {
                    unmoved.push(changes.table());
                }
            } else if still && changes.reset() && self.declared.contains_key(&changes.table()) {
                reset_tables.insert(changes.table());
            }
            if let Some(old) = changes.renumber() {
                let moved = old.iter().enumerate().filter(|&(new, &from)| from as usize != new).count();
                frame.renumbers.push((changes.table(), old.len() as u32, moved as u32));
                reset_tables.insert(changes.table());
            }
        }
        frame.reset_tables.extend(reset_tables.iter().copied());
        frame.reset_step |= step.reset() && !still;
        let (started, cycles) = (Instant::now(), replay_frame::cpu::thread_cycles());
        mirrors.apply_timed(step, &unmoved, &mut frame.mirror_tables, &mut frame.mirror_split, &mut self.views.noting(&self.layers_awake));
        frame.mirror_ns += started.elapsed().as_nanos() as u64;
        for (table, mut rebuilt) in judged {
            piece::judged();
            rebuilt.set_capture(self.feed.entry().and_then(|entry| entry.capture.get().copied()));
            let id = TableId::ALL[table];
            match mirrors.get(id) {
                None => piece::found(id, step.last(), "the crossing left no mirror of it"),
                Some(mirror) => {
                    if let Some(why) = mirror.differs(&rebuilt, self.feed.kinds().get(table).map_or(&[][..], |kinds| &kinds[..])) {
                        piece::found(id, step.last(), &why);
                    }
                }
            }
        }
        frame.mirror_cycles += replay_frame::cpu::cycles_since(cycles);
        frame.steps += 1;
        frame.step_ns += step.built().ns;
        frame.step_most_ns = frame.step_most_ns.max(step.built().ns);
        frame.step_cycles += step.built().cycles;
        frame.cells += step.built().cells;
        frame.rows += step.built().rows;
        if step.first() <= step.last() {
            frame.first = frame.first.filter(|first| *first <= step.first()).or_else(|| Some(step.first()));
        }
        frame.applied = Some(step.last());
        self.applied = Some(step.last());
        self.epoch = step.epoch();
        if step.reset() && !still {
            self.short.clear();
        }
        for changes in step.tables() {
            if changes.short_of(step.last()) {
                self.short.insert(changes.table());
            } else {
                self.short.remove(&changes.table());
            }
        }
        if step.reset() {
            frame.sought = frame.sought.or(step.built().sought);
        }
        if step.reset() && !still {
            self.resets_taken += 1;
            self.vision.forget();
        }
        for (wanted, reads) in compose.iter_mut().zip(&self.reads) {
            *wanted |= reads.as_ref().is_ok_and(|tables| (step.reset() && !still) || tables.iter().any(|table| reset_tables.contains(table)));
        }
        if still {
            let mirrors = self.mirrors.as_deref().expect("the mirrors are home");
            for (layer, offered) in self.layers.iter_mut().zip(&mut self.offered) {
                if offered.is_some_and(|offered| offered > step.last()) {
                    layer.void_ahead(mirrors, Some(step.last()));
                    *offered = Some(step.last());
                }
            }
        }
        !still
    }

    #[expect(clippy::too_many_arguments, reason = "the read's steps, epoch, reset, widened and behind sets, urgency and seek flags, frame metrics and compose mask are one read handoff")]
    fn took_read(&mut self, steps: &[Arc<Step>], epoch: u64, reset: Option<&[usize]>, widened: &[usize], behind: &[usize], essential_behind: bool, sought: bool, frame: &mut Frame, compose: &mut [bool]) {
        let Some(last_step) = steps.last() else { return };
        let any_reset = steps.iter().any(|step| step.reset());
        match reset {
            None => self.views.read_anew(),
            Some(tables) => {
                let mut anew: BTreeSet<usize> = tables.iter().copied().collect();
                anew.extend(widened.iter().copied());
                self.views.read_anew_of(&anew);
                frame.reset_tables.extend_from_slice(tables);
            }
        }
        frame.reset_step |= any_reset;
        frame.steps += steps.len() as u32;
        for step in steps {
            if step.first() <= step.last() {
                frame.first = frame.first.filter(|first| *first <= step.first()).or_else(|| Some(step.first()));
            }
        }
        let backward = self.applied.is_some_and(|prev| last_step.last() < prev);
        if !essential_behind {
            frame.applied = Some(last_step.last());
            self.applied = Some(last_step.last());
        }
        self.epoch = epoch;
        if any_reset || sought || backward {
            self.resets_taken += 1;
            self.vision.forget();
            if let Some(overlay) = self.overlay.as_deref_mut() {
                overlay.reset();
            }
            self.combat.reset();
        }
        let mut held = vec![false; self.layers.len()];
        for at in 0..self.layers.len() {
            held[at] = self.reads[at].as_ref().is_ok_and(|tables| tables.iter().any(|table| behind.contains(table))) || self.upstream[at].iter().any(|&upper| held[upper]);
        }
        for (at, wanted) in compose.iter_mut().enumerate() {
            let resets = self.reads[at].as_ref().is_ok_and(|tables| {
                any_reset
                    || (backward && self.layers[at].timed())
                    || reset.is_some_and(|reset| tables.iter().any(|table| reset.contains(table)))
                    || (!self.ready[at] && tables.iter().any(|table| widened.contains(table)))
            });
            let was_parked = std::mem::replace(&mut self.parked[at], held[at]);
            if !held[at] {
                self.layer_hours[at] = Some(last_step.last());
                *wanted |= resets || was_parked;
                if backward
                    && !*wanted
                    && self.offered.get(at).and_then(|&o| o).is_some_and(|o| o > last_step.last())
                    && let Some(mirrors) = self.mirrors.as_deref()
                {
                    self.layers[at].void_ahead(mirrors, Some(last_step.last()));
                    self.offered[at] = Some(last_step.last());
                }
            }
        }
    }

    fn compose_here(&mut self, compose: &[bool], frame: &mut Frame) {
        self.compose_here_inner(compose, frame, None);
    }

    fn compose_here_with_views(&mut self, compose: &[bool], frame: &mut Frame, post: (Hour, replay_data::BranchId, u64, bool)) {
        self.compose_here_inner(compose, frame, Some(post));
    }

    fn compose_here_inner(&mut self, compose: &[bool], frame: &mut Frame, post: Option<(Hour, replay_data::BranchId, u64, bool)>) {
        self.composed.fetch_add(1, Ordering::AcqRel);
        self.compose_ns.resize(self.layers.len(), 0);
        self.fresh.resize(self.layers.len(), false);
        self.offered.resize(self.layers.len(), None);
        let mut spent = vec![0; self.layers.len()];
        let count = compose.iter().filter(|&&wanted| wanted).count();
        if count >= 2 {
            let mirrors = Arc::clone(self.mirrors.as_ref().expect("the mirrors are home while not composing"));
            let mut away = Away {
                mirrors: Arc::clone(&mirrors),
                layers: std::mem::take(&mut self.layers),
                compose: compose.to_vec(),
                upstream: self.upstream.clone(),
                cost: self.compose_ns.clone(),
                cancel: Arc::default(),
                results: Vec::new(),
            };
            let prof_ca = std::env::var_os("BATTLEPLAN_PROFILE_LIVE").is_some();
            let ca_t0 = prof_ca.then(Instant::now);
            let mut post_ms = 0.0f64;
            let mut away_ms = 0.0f64;
            if let Some((hour, branch, epoch, sought_now)) = post {
                let store = &mut self.views;
                store.set_posting(true);
                std::thread::scope(|scope| {
                    let post_handle = job_priority::spawn_in(scope, move || {
                        let pt0 = prof_ca.then(Instant::now);
                        let _views = replay_frame::cpu::scope("side.views", Some("other"));
                        store.post(&mirrors, hour, branch, epoch, sought_now);
                        store.set_posting(false);
                        pt0.map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0)
                    });
                    let at0 = prof_ca.then(Instant::now);
                    compose_away(&mut away);
                    away_ms = at0.map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0);
                    post_ms = post_handle.join().unwrap_or(0.0);
                });
            } else {
                let at0 = prof_ca.then(Instant::now);
                compose_away(&mut away);
                away_ms = at0.map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0);
            }
            if let Some(t0) = ca_t0 {
                let tot = t0.elapsed().as_secs_f64() * 1000.0;
                if tot >= 8.0 {
                    let mut top: Vec<(&'static str, f64)> = away
                        .results
                        .iter()
                        .enumerate()
                        .filter(|(_, (_, ns, did))| *did && *ns >= 500_000)
                        .map(|(i, (_, ns, _))| (self.names[i], (*ns as f64 / 1e5).round() / 10.0))
                        .collect();
                    top.sort_by(|a, b| b.1.total_cmp(&a.1));
                    top.truncate(6);
                    eprintln!(
                        "[PROF comp-away] {:.1}ms (away={:.1} views_post={:.1}) top={:?}",
                        tot, away_ms, post_ms, top
                    );
                }
            }
            self.layers = away.layers;
            for (at, (result, ns, did)) in away.results.into_iter().enumerate() {
                if !did {
                    continue;
                }
                (self.compose_ns[at], spent[at]) = (ns, ns);
                (self.fresh[at], self.offered[at]) = (false, None);
                match result {
                    Err(error) => self.reads[at] = Err(error.to_string()),
                    Ok(()) => self.ready[at] = true,
                }
            }
        } else {
            if let Some((hour, branch, epoch, sought_now)) = post {
                let _views = replay_frame::cpu::scope("side.views", Some("other"));
                let held = self.mirrors.as_ref().expect("the mirrors are home while not composing");
                self.views.post(held, hour, branch, epoch, sought_now);
            }
            for at in 0..self.layers.len() {
                if !compose[at] {
                    continue;
                }
                let mirrors = self.mirrors.as_deref().expect("the mirrors are home while not composing");
                let (before, rest) = self.layers.split_at_mut(at);
                let started = Instant::now();
                let result = rest[0].compose_with(mirrors, &Upstream::new(before));
                let ns = started.elapsed().as_nanos() as u64;
                (self.compose_ns[at], spent[at]) = (ns, ns);
                (self.fresh[at], self.offered[at]) = (false, None);
                match result {
                    Err(error) => self.reads[at] = Err(error.to_string()),
                    Ok(()) => self.ready[at] = true,
                }
            }
        }
        frame.resets += 1;
        frame.swapped = Some(spent);
    }

    #[cfg(test)]
    fn send_away(&mut self, compose: Vec<bool>) -> io::Result<()> {
        self.send_away_with(compose, false)
    }

    fn send_away_with(&mut self, compose: Vec<bool>, sought_now: bool) -> io::Result<()> {
        self.composed.fetch_add(1, Ordering::AcqRel);
        self.views.settled();
        let mirrors = self.mirrors.take().expect("the mirrors are home");
        if let Some(hour) = self.applied
            && self.demand == self.views.demand()
        {
            self.views.post(&mirrors, hour, self.branch.unwrap_or_default(), self.epoch, sought_now);
        }
        self.sizes = (mirrors.iter().map(|mirror| (mirror.table(), mirror.bytes())).collect(), self.layers.iter().map(|layer| (layer.name(), layer.held())).collect());
        let layers = std::mem::take(&mut self.layers);
        self.compose_ns.resize(layers.len(), 0);
        self.cancel = Arc::default();
        let away = Away { mirrors, layers, compose, upstream: self.upstream.clone(), cost: self.compose_ns.clone(), cancel: Arc::clone(&self.cancel), results: Vec::new() };
        self.worker.compose_ready.store(false, Ordering::Release);
        if let Err(error) = self.worker.jobs.send(Job::Compose(Box::new(away))) {
            let Job::Compose(away) = error.0 else { unreachable!() };
            self.mirrors = Some(away.mirrors);
            self.layers = away.layers;
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "Map compose worker stopped"));
        }
        self.composing = true;
        self.superseded = false;
        if let Some(overlay) = self.overlay.as_deref_mut() {
            overlay.reset();
        }
        self.combat.reset();
        Ok(())
    }

    fn swap_in(&mut self, away: Away) -> io::Result<()> {
        let Away { mirrors, layers, results, .. } = away;
        self.mirrors = Some(mirrors);
        self.layers = layers;
        self.composing = false;
        self.fresh.resize(self.layers.len(), false);
        self.offered.resize(self.layers.len(), None);
        for (at, (result, ns, composed)) in results.into_iter().enumerate() {
            if composed {
                self.compose_ns[at] = ns;
                self.fresh[at] = false;
                self.offered[at] = None;
            }
            match result {
                Err(error) => self.reads[at] = Err(error.to_string()),
                Ok(()) if composed => self.ready[at] = true,
                Ok(()) => {}
            }
        }
        if let Some(view) = self.view_later.take() {
            self.set_view(view)?;
        }
        Ok(())
    }

    fn take_home(&mut self, away: Away) {
        let Away { mirrors, layers, compose, results, .. } = away;
        self.mirrors = Some(mirrors);
        self.layers = layers;
        self.composing = false;
        self.superseded = true;
        for (at, &wanted) in compose.iter().enumerate() {
            if wanted && at < self.recompose.len() {
                self.recompose[at] = true;
            }
        }
        for (at, (result, _, _)) in results.into_iter().enumerate() {
            if let Err(error) = result {
                self.reads[at] = Err(error.to_string());
            }
        }
    }

    pub fn standing(&self) -> serde_json::Value {
        self.standing.report(&self.names)
    }

    pub fn views(&self) -> &views::Store {
        &self.views
    }

    pub fn layer_parts(&self) -> LayerParts<'_> {
        LayerParts {
            names: &self.names,
            reads: &self.reads,
            ready: &self.ready,
            mirrors: self.mirrors.as_deref(),
            layers: &self.layers,
            composing: self.composing,
            superseded: self.superseded,
        }
    }

    pub fn parts(&self) -> Option<(&Mirrors, &[Box<dyn Layer>])> {
        self.layer_parts().parts()
    }

    pub fn layer_retirements(&self) -> Vec<crate::layers::Retirement> {
        let retired = Arc::clone(&self.retired);
        let progress = self.views.handle().progress_notifier();
        let wake: crate::layers::Retirement = Box::new(move || { retired.store(true, Ordering::Release); progress(); });
        self.layers.iter().filter_map(|layer| layer.retirement()).chain([wake]).collect()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn layers_mut(&mut self) -> &mut [Box<dyn Layer>] {
        &mut self.layers
    }

    pub fn composing(&self) -> bool {
        self.composing || self.superseded
    }

    pub fn worker_composing(&self) -> bool {
        self.composing
    }

    pub fn view(&self) -> &View {
        &self.view
    }

    pub fn applied(&self) -> Option<Hour> {
        self.applied
    }

    pub fn held(&self) -> Held {
        let (states, playhead) = match &self.feed {
            Feed::Playhead { entry, .. } => {
                let (report, _, _) = entry.playhead.held();
                ((report.states, report.state_bytes), report.total)
            }
            Feed::Reader(feed) => ((0, 0), feed.bytes()),
        };
        let (mirrors, layers) = match &self.mirrors {
            Some(mirrors) => (mirrors.iter().map(|mirror| (mirror.table(), mirror.bytes())).collect(), self.layers.iter().map(|layer| (layer.name(), layer.held())).collect()),
            None => self.sizes.clone(),
        };
        Held { mirrors, views: self.views.held(), layers, pending: self.pending.len(), states, playhead }
    }

    pub fn on_screen(&self) -> Option<OnScreen> {
        use crate::layers::Published;
        if self.failure.is_some() {
            return None;
        }
        let drawn = (0..self.layers.len()).filter(|&at| self.reads[at].is_ok() && self.ready[at] && !matches!(self.layers[at].published(), Published::Cadence(_)));
        let whole = |at: usize| self.layers[at].carried().entities == 0 && self.layers[at].uploaded();
        let lagging = || self.layers.iter().enumerate().filter(|(at, layer)| layer.lags_while_playing() && self.reads[*at].is_ok());
        let lagging_layers_at = self.applied.filter(|&hour| lagging().all(|(at, layer)| self.ready[at] && layer.made_at(hour) && layer.uploaded()));
        Some(OnScreen {
            head: self.last.head,
            drawn: self.drawn,
            drawn_epoch: self.drawn_epoch,
            sought: self.feed.sought(),
            composing: self.composing(),
            settled: !self.composing() && (lagging().next().is_none() || lagging_layers_at == self.drawn) && drawn.clone().all(whole),
            epoch: self.epoch,
            lagging_layers_at,
            furthest: drawn.filter(|&at| !self.layers[at].lags_while_playing() || !self.can_lag(self.layers[at].as_ref()))
                .min_by_key(|&at| (self.shown.get(at).copied().flatten(), whole(at))).map(|at| self.names[at]),
            resets: self.resets_shown,
            late_frames: self.feed.late_run(),
        })
    }

    pub fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    pub fn fail(&mut self, failure: String) {
        eprintln!("{failure}");
        self.failure = Some(failure);
    }

    pub fn branch(&self) -> Option<replay_data::BranchId> {
        self.branch
    }

    pub fn set_branch(&mut self, branch: replay_data::BranchId) {
        self.branch = Some(branch);
    }

    pub fn mode_on_screen(&self) -> Option<&viewer_map_modes::map_mode::MapMode> {
        self.mode.as_ref()
    }

    pub fn unsettled(&self, view: &View, head: Hour) -> bool {
        #[cfg(any(test, feature = "test-support"))]
        if self.settles_held.load(Ordering::Acquire) {
            return true;
        }
        self.view_shown != *view
            || self.mode.as_ref() != Some(&view.map_mode)
            || !self.whole
            || !self.makers_home()
            || !self.on_screen().is_some_and(|on| on.layers_show_at(head, false))
            || self.overlay.as_deref().is_some_and(|overlay| overlay.offered_stale(self.layer_parts(), self.branch))
            || self.answers_waiting()
    }

    /// True while the side thread still has CPU-side settling work to finish for `head`
    /// before handing the frame to the UI thread for GPU upload. Unlike `unsettled`, this
    /// does not require `self.drawn == Some(head)` (which only updates after UI upload).
    pub fn cpu_unsettled(&self, view: &View, head: Hour) -> bool {
        if self.failure.is_some() || self.clock.error().is_some() {
            return false;
        }
        #[cfg(any(test, feature = "test-support"))]
        if self.settles_held.load(Ordering::Acquire) {
            return true;
        }
        self.view != *view
            || self.applied != Some(head)
            || !self.makers_home()
            || (self.vision_refused().is_none()
                && self.overlay.as_deref().is_some_and(|overlay| {
                    overlay.asked()
                        && !overlay.refused()
                        && (!overlay.stands_at(head)
                            || overlay.offered_stale(self.layer_parts(), self.branch))
                }))
            || self.answers_waiting()
    }

    pub fn answers_waiting(&self) -> bool {
        self.epoch != self.clock.epoch() || self.answers_beside_seek()
    }

    pub fn waits_only_for_seek(&self) -> bool {
        self.epoch != self.clock.epoch() && self.feed.waits_on_its_source() && !self.answers_beside_seek()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn landed_seen(&self) -> u64 {
        self.landed
    }

    fn answers_beside_seek(&self) -> bool {
        self.inputs_changed()
            || self.views.demand() != self.demand
            || viewer_runtime::landed::count() != self.landed
            || (self.failure.is_none() && self.clock.error().is_some())
            || self.overlay.as_deref().is_some_and(Overlaying::needs_reask)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OnScreen {
    pub head: Hour,
    pub drawn: Option<Hour>,
    pub drawn_epoch: u64,
    pub sought: Option<Hour>,
    pub composing: bool,
    pub settled: bool,
    pub epoch: u64,
    pub lagging_layers_at: Option<Hour>,
    pub furthest: Option<&'static str>,
    pub resets: u64,
    pub late_frames: u32,
}

pub const LATE_FRAMES_KEPT: u32 = 3;

pub fn whole_picture_drawn(whole: bool, drawn: Option<Hour>, hours: impl RangeBounds<Hour>) -> bool {
    whole && drawn.is_some_and(|hour| hours.contains(&hour))
}

impl OnScreen {
    pub fn loading(&self) -> bool {
        self.late_frames > LATE_FRAMES_KEPT
    }

    pub fn layers_show_at(&self, hour: Hour, playing: bool) -> bool {
        if playing {
            let first = self.sought.unwrap_or(Hour::MIN);
            whole_picture_drawn(!self.composing, self.drawn, first..=self.head.min(hour))
        } else {
            whole_picture_drawn(self.settled, self.drawn, hour..=hour)
        }
    }
}

impl<P: PlaybackProducts> Drop for MapSide<P> {
    fn drop(&mut self) {
        if let Feed::Playhead { entry, reader, .. } = &self.feed {
            entry.maps.fetch_sub(1, Ordering::AcqRel);
            entry.playhead.retire(*reader);
        }
    }
}

fn vision_of<'a>(names: &[&'static str], reads: &[Result<BTreeSet<usize>, String>], ready: &[bool], layers: &'a [Box<dyn Layer>], away: bool) -> Option<&'a crate::vision::Vision> {
    if away {
        return None;
    }
    let at = names.iter().position(|name| *name == "vision")?;
    if !(reads.get(at)?.is_ok() && *ready.get(at)?) {
        return None;
    }
    layers.get(at)?.any().downcast_ref()
}

#[derive(Clone, Copy, Debug)]
pub struct CaughtUp {
    pub name: &'static str,
    pub caught: bool,
    pub withheld: bool,
    pub viewer: Option<u32>,
}

fn declare(kinds: &[Vec<Kind>], layers: &mut [Box<dyn Layer>], view: &View) -> Declaring {
    let mut union: BTreeMap<usize, Read> = BTreeMap::new();
    let mut reads: Vec<Result<BTreeSet<usize>, String>> = Vec::with_capacity(layers.len());
    let mut upstream = Vec::with_capacity(layers.len());
    let mut each = Vec::with_capacity(layers.len());
    let names: Vec<&'static str> = layers.iter().map(|layer| layer.name()).collect();
    for (at, layer) in layers.iter_mut().enumerate() {
        let mut inputs = Inputs::new(kinds, layer.name());
        let declared = layer.inputs(view, &mut inputs).and_then(|()| {
            inputs
                .upstream()
                .iter()
                .map(|name| match names[..at].iter().position(|held| held == name) {
                    Some(before) if reads[before].is_ok() => Ok(before),
                    Some(_) => Err(io::Error::other(format!("The {} layer is refused: the {name} layer it reads is refused", names[at]))),
                    None => Err(io::Error::other(format!("The {} layer is refused: it reads the {name} layer, which is not registered before it", names[at]))),
                })
                .collect::<io::Result<Vec<usize>>>()
        });
        upstream.push(declared.as_ref().map_or_else(|_| Vec::new(), Clone::clone));
        match declared {
            Ok(_) => {
                let after = inputs.upstream().to_vec();
                let tables = inputs.into_tables();
                each.push(Some((tables.clone(), after)));
                reads.push(Ok(tables.keys().copied().collect()));
                for (table, read) in tables {
                    let held = union.entry(table).or_default();
                    held.columns.extend(read.columns);
                    held.columns.sort_unstable();
                    held.columns.dedup();
                    held.watched.extend(read.watched);
                    held.watched.sort_unstable();
                    held.watched.dedup();
                    held.keyed |= read.keyed;
                    held.hourly |= read.hourly;
                }
            }
            Err(error) => {
                each.push(None);
                reads.push(Err(error.to_string()));
            }
        }
    }
    Declaring { union, reads, upstream, each }
}

type LayerDeclared = Option<(BTreeMap<usize, Read>, Vec<&'static str>)>;

struct Declaring {
    union: BTreeMap<usize, Read>,
    reads: Vec<Result<BTreeSet<usize>, String>>,
    upstream: Vec<Vec<usize>>,
    each: Vec<LayerDeclared>,
}

pub(crate) fn timeline_runs(entry: &Entry) -> Vec<usize> {
    let mut runs = Vec::new();
    for piece in entry.playhead().timeline().pieces() {
        if !runs.contains(&piece.run) {
            runs.push(piece.run);
        }
    }
    runs
}

fn hand_naval(names: &[&'static str], layers: &mut [Box<dyn Layer>], reads: &[Result<BTreeSet<usize>, String>], ready: &[bool]) {
    let drawn = |at: usize| reads[at].is_ok() && ready[at];
    let draws = |name: &str| names.iter().enumerate().any(|(at, held)| *held == name && drawn(at));
    if !(draws("naval") && draws("political")) {
        return;
    }
    let Some(naval) = names
        .iter()
        .position(|&name| name == "naval")
        .and_then(|at| layers[at].take_naval_changed())
    else {
        return;
    };
    for (at, layer) in layers.iter_mut().enumerate() {
        if drawn(at) {
            layer.set_naval(&naval);
        }
    }
}

fn awake_mask(declared: &BTreeMap<usize, Read>) -> Vec<bool> {
    let mut mask = vec![false; declared.keys().next_back().map_or(0, |&table| table + 1)];
    for &table in declared.keys() {
        mask[table] = true;
    }
    mask
}

fn reads_held(mirrors: &Mirrors, reads: &BTreeMap<usize, Read>) -> bool {
    reads.iter().all(|(&table, read)| mirrors.get(TableId::ALL[table]).is_some_and(|mirror| mirror.covers(read)))
}

fn merged(layers: &BTreeMap<usize, Read>, makers: Vec<(Declared, bool)>) -> BTreeMap<usize, Read> {
    let mut union = layers.clone();
    for (read, exact) in makers {
        let held = union.entry(read.table).or_default();
        let columns = if exact { &mut held.watched } else { &mut held.columns };
        columns.extend(read.columns);
        columns.sort_unstable();
        columns.dedup();
        held.keyed |= read.keyed;
        held.hourly |= read.hourly;
    }
    union
}

fn to_declared(declared: &BTreeMap<usize, Read>) -> (Vec<Declared>, BTreeMap<usize, Vec<usize>>) {
    let mut projections = BTreeMap::new();
    let tables = declared.iter().map(|(&table, read)| {
        let mut columns = read.columns.clone();
        if !read.watched.is_empty() {
            columns.extend_from_slice(&read.watched);
            columns.sort_unstable();
            columns.dedup();
            if columns != read.columns {
                projections.insert(table, read.columns.clone());
            }
        }
        Declared { table, columns, keyed: read.keyed, passing: false, hourly: read.hourly }
    }).collect();
    (tables, projections)
}
