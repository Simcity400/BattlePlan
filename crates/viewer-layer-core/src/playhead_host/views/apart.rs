
use super::{Store, Views};
use crate::playhead_host::{Entry, mirror};
use playhead::{Declared, Step, Watcher};
use replay_data::{BranchId, Hour};
use std::{
    io,
    sync::{Arc, Condvar, Mutex},
    thread::JoinHandle,
    time::{Duration, Instant},
};

const MIN_TICK: Duration = Duration::from_millis(4);
const MAX_TICK: Duration = Duration::from_millis(50);
const MIN_LEAD: Duration = Duration::from_millis(32);
const MAX_LEAD: Duration = Duration::from_millis(64);

const THREAD: &str = "rows apart";

pub struct Apart {
    entry: Arc<Entry>,
    store: Store,
    reader: playhead::Reader,
    consumer: playhead::Consumer,
    mirrors: Arc<mirror::Mirrors>,
    branch: BranchId,
    applied: Option<(Hour, u64)>,
    mirror_gen: u64,
    posted: Option<(Hour, u64, u64, u64)>,
    declared: Vec<Declared>,
    declared_for: u64,
    dropped: Vec<usize>,
}

impl Apart {
    pub fn new(entry: &Arc<Entry>, branch: BranchId) -> io::Result<Self> {
        let store = Store::new(entry);
        let declared = store.declared();
        let declared_for = store.demand();
        let reader = entry.playhead().declare(declared.clone(), Some(mirror::rebuild(Arc::clone(&entry.pages))))?;
        let consumer = entry.playhead().consumer(reader);
        Ok(Self { entry: Arc::clone(entry), store, reader, consumer, mirrors: Arc::default(), branch, applied: None, mirror_gen: 0, posted: None, declared, declared_for, dropped: Vec::new() })
    }

    fn declare_demand(&mut self) {
        let wanted = self.store.declared();
        if wanted == self.declared || self.entry.playhead().redeclare(self.reader, wanted.clone()).is_err() {
            return;
        }
        self.dropped.extend(self.declared.iter().map(|held| held.table).filter(|&table| !wanted.iter().any(|kept| kept.table == table)));
        self.declared = wanted;
        self.store.settled();
        if let Some(mirrors) = Arc::get_mut(&mut self.mirrors) {
            release(&mut self.dropped, &self.declared, mirrors);
        }
    }

    pub fn store(&self) -> &Store {
        &self.store
    }



    fn take_to(&mut self, hour: Hour, blocking: bool) -> bool {
        let mut steps: Vec<Arc<Step>> = Vec::new();
        {
            let _ = blocking;
            if self.consumer.try_take(hour, &mut steps).is_none() {
                return true;
            }
        }
        if steps.is_empty() {
            return false;
        }
        self.store.settled();
        let Some(mirrors) = Arc::get_mut(&mut self.mirrors) else { return false };
        release(&mut self.dropped, &self.declared, mirrors);
        let mut tables = Vec::new();
        let mut unmoved = Vec::new();
        for step in &steps {
            if step.last() > hour {
                continue;
            }
            unmoved.clear();
            for changes in step.tables() {
                if changes.reset()
                    && self.declared.iter().any(|held| held.table == changes.table())
                    && let Some(state) = self.consumer.state(step, changes.table())
                    && let Ok(mut rebuilt) = state.downcast::<mirror::Mirror>()
                {
                    rebuilt.set_capture(self.entry.capture.get().copied());
                    if !mirrors.reseat(rebuilt).0 {
                        unmoved.push(changes.table());
                    }
                }
            }
            mirrors.apply_timed(step, &unmoved, &mut tables, &mut Default::default(), &mut self.store.noting(&[]));
            self.applied = Some((step.last(), step.epoch()));
            self.mirror_gen += 1;
        }
        false
    }

    fn stand_undeclared(&mut self, hour: Hour, epoch: Option<u64>) {
        if self.declared.is_empty()
            && let (Some(epoch), Some((published, at))) = (epoch, self.entry.playhead().published())
            && at == epoch
        {
            self.applied = Some((published.min(hour), epoch));
        }
    }

    fn step(&mut self, hour: Hour, epoch: Option<u64>, demand: u64) -> bool {
        if self.declared_for != demand {
            self.declared_for = demand;
            self.declare_demand();
        }
        let asking = self.store.asking();
        let advance_ok = self.consumer.try_advance(hour);
        let take_contended = self.take_to(hour, false);
        self.stand_undeclared(hour, epoch);
        if let Some((applied, epoch)) = self.applied
            && self.posted != Some((applied, epoch, demand, self.mirror_gen))
        {
            self.store.post(&self.mirrors, applied, self.branch, epoch, false);
            self.posted = Some((applied, epoch, demand, self.mirror_gen));
        }
        if asking {
            self.declare_demand();
        }
        !advance_ok || take_contended
    }
}

fn release(dropped: &mut Vec<usize>, declared: &[Declared], mirrors: &mut mirror::Mirrors) {
    for table in dropped.drain(..) {
        if !declared.iter().any(|held| held.table == table) {
            mirrors.remove(table);
        }
    }
}

fn pace_period(playhead: &playhead::Playhead) -> Duration {
    playhead.frame_period().clamp(MIN_TICK, MAX_TICK)
}

fn lead_duration(playhead: &playhead::Playhead) -> Duration {
    pace_period(playhead).saturating_mul(3).clamp(MIN_LEAD, MAX_LEAD)
}

fn target_hour(playhead: &playhead::Playhead, now: Instant) -> Hour {
    let head = playhead.head(now);
    playhead.head_from(head, lead_duration(playhead)).unwrap_or(head)
}

impl Drop for Apart {
    fn drop(&mut self) {
        self.entry.playhead().retire(self.reader);
    }
}

pub struct Following {
    views: Views,
    stop: Arc<(Mutex<bool>, Condvar)>,
    _watch: Watcher,
    thread: Option<JoinHandle<()>>,
}

impl Following {
    pub fn open(entry: &Arc<Entry>, branch: BranchId) -> io::Result<Self> {
        {
            Self::open_inner(entry, branch)
        }
    }

    fn open_inner(entry: &Arc<Entry>, branch: BranchId) -> io::Result<Self> {
        Self::spawn(entry, branch, ())
    }

    fn notify_before_wait(_: &(), _: Option<(Hour, u64)>, _: u64) {}

    fn spawn(
        entry: &Arc<Entry>,
        branch: BranchId,
        before_wait: (),
    ) -> io::Result<Self> {
        let mut apart = Apart::new(entry, branch)?;
        let views = apart.store().handle();
        let stop = Arc::new((Mutex::new(false), Condvar::new()));
        let wake: Arc<dyn Fn() + Send + Sync> = {
            let stop = Arc::clone(&stop);
            Arc::new(move || {
                let _guard = stop.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                drop(_guard);
                stop.1.notify_all();
            })
        };
        apart.store().set_wake(Arc::clone(&wake));
        let watch = entry.playhead().watch(wake);
        let entry = Arc::clone(entry);
        let thread = std::thread::Builder::new().name(THREAD.into()).spawn({
            let stop = Arc::clone(&stop);
            move || {
                let mut next_tick: Option<Instant> = None;
                let mut last_control: Option<u64> = None;
                let mut last_demand: Option<u64> = None;
                let mut contended = false;
                loop {
                    let playhead = entry.playhead();
                    let control = playhead.control_seq();
                    let activity = playhead.activity();
                    let demand = apart.store().demand();
                    let has_readers = apart.store().has_readers();
                    let playing = playhead.playing();
                    let tick = pace_period(playhead);
                    let now = Instant::now();
                    let control_changed = last_control != Some(control);
                    let demand_changed = last_demand != Some(demand);
                    if has_readers {
                        let due = !playing || contended || control_changed || demand_changed || next_tick.is_none_or(|deadline| now >= deadline);
                        if due {
                            let epoch = playhead.epoch();
                            let target = target_hour(playhead, now);
                            contended = apart.step(target, (playhead.epoch() == epoch).then_some(epoch), demand);
                            last_control = Some(control);
                            last_demand = Some(demand);
                            next_tick = if playing { Some(now + tick) } else { None };
                        } else if !playing {
                            next_tick = None;
                        }
                    } else {
                        contended = false;
                        last_control = Some(control);
                        last_demand = Some(demand);
                        next_tick = None;
                    }
                    Self::notify_before_wait(&before_wait, apart.applied, demand);
                    let mut stopping = stop.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if *stopping {
                        return;
                    }
                    if apart.store().demand() != demand
                        || playhead.control_seq() != control
                        || (!playing && playhead.activity() != activity)
                    {
                        continue;
                    }
                    if contended {
                        stopping = stop.1.wait_timeout(stopping, Duration::from_millis(2)).unwrap_or_else(std::sync::PoisonError::into_inner).0;
                    } else if let Some(deadline) = next_tick {
                        let wait = deadline.saturating_duration_since(Instant::now());
                        if !wait.is_zero() {
                            stopping = stop.1.wait_timeout(stopping, wait).unwrap_or_else(std::sync::PoisonError::into_inner).0;
                        }
                    } else {
                        stopping = stop.1.wait(stopping).unwrap_or_else(std::sync::PoisonError::into_inner);
                    }
                    if *stopping {
                        return;
                    }
                }
            }
        })?;
        Ok(Self { views, stop, _watch: watch, thread: Some(thread) })
    }

    pub fn views(&self) -> &Views {
        &self.views
    }
}

impl Drop for Following {
    fn drop(&mut self) {
        {
            let mut stopping = self.stop.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            *stopping = true;
        }
        self.stop.1.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
