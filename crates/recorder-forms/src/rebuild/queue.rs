use std::collections::BTreeSet;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use super::{BucketTask, ProgressTracker};

const RECHECK_MEMORY: Duration = Duration::from_millis(50);

#[derive(Clone, Default)]
struct Wanted(Option<Arc<BTreeSet<String>>>);

impl Wanted {
    fn holds(&self, name: &str) -> bool {
        self.0.as_ref().is_none_or(|names| names.contains(name))
    }
}

#[derive(Default)]
pub struct Demand {
    wanted: Mutex<Wanted>,
    changed: Condvar,
}

impl Demand {
    pub fn of(names: BTreeSet<String>) -> Self {
        Self { wanted: Mutex::new(Wanted(Some(Arc::new(names)))), changed: Condvar::new() }
    }

    pub fn set(&self, names: BTreeSet<String>) {
        let mut wanted = self.wanted.lock().unwrap_or_else(PoisonError::into_inner);
        if wanted.0.as_deref() != Some(&names) {
            *wanted = Wanted(Some(Arc::new(names)));
            self.changed.notify_all();
        }
    }

    fn now(&self) -> Wanted {
        self.wanted.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

struct Running {
    task: Arc<BucketTask>,
    paused: bool,
}

struct QueueState {
    pending: Vec<BucketTask>,
    running: Vec<Running>,
    alone: BTreeSet<String>,
    next_id: usize,
    error: Option<io::Error>,
}

impl QueueState {
    fn awaited(&self, task: &BucketTask, wanted: &Wanted) -> bool {
        task.names().any(|name| wanted.holds(name) && (task.forms.len() <= 1 || !self.alone.contains(name)))
    }

    fn reserved(&self) -> u64 {
        self.running.iter().map(|running| running.task.memory).sum()
    }

    fn single_out_running(&mut self, wanted: &Wanted, room: u64) -> Option<BucketTask> {
        let chosen = self.running.iter().filter(|running| running.task.forms.len() > 1).find_map(|running| {
            let form = running.task.forms.iter().find(|form| wanted.holds(&form.name) && !self.alone.contains(&form.name))?;
            Some(running.task.only(form.clone())).filter(|task| task.memory <= room)
        })?;
        self.alone.extend(chosen.names().map(str::to_owned));
        Some(chosen)
    }
}

pub(super) struct TaskQueue {
    demand: Arc<Demand>,
    lanes: usize,
    held_before: u64,
    shared_memory: u64,
    one_file: bool,
    state: Mutex<QueueState>,
    aborted: AtomicBool,
}

impl TaskQueue {
    pub(super) fn new(pending: Vec<BucketTask>, shared_memory: u64, demand: Arc<Demand>, one_file: bool) -> Self {
        let next_id = pending.len();
        Self {
            demand,
            lanes: job_priority::usable_processors(),
            held_before: occupied_memory(),
            shared_memory,
            one_file,
            state: Mutex::new(QueueState { pending, running: Vec::new(), alone: BTreeSet::new(), next_id, error: None }),
            aborted: AtomicBool::new(false),
        }
    }

    fn state(&self) -> MutexGuard<'_, QueueState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait<'a>(&self, state: MutexGuard<'a, QueueState>) -> MutexGuard<'a, QueueState> {
        self.demand.changed.wait_timeout(state, RECHECK_MEMORY).unwrap_or_else(PoisonError::into_inner).0
    }

    fn stopping(&self, tracker: &ProgressTracker) -> bool {
        self.aborted.load(Ordering::Acquire) || tracker.cancel_flag().is_some_and(|flag| flag.load(Ordering::Acquire))
    }

    fn grown(&self) -> u64 {
        occupied_memory().saturating_sub(self.held_before)
    }

    fn share(&self, grown: u64) -> u64 {
        platform::meter::available_physical_memory().map_or(u64::MAX, |free| free.saturating_add(grown) / 2)
    }

    fn room(&self, state: &QueueState) -> u64 {
        if state.running.is_empty() {
            return u64::MAX;
        }
        let grown = self.grown();
        self.share(grown).saturating_sub(grown.max(self.shared_memory + state.reserved()))
    }

    fn choose(&self, state: &mut QueueState) -> Option<BucketTask> {
        let wanted = self.demand.now();
        let for_page = state.pending.iter().any(|task| state.awaited(task, &wanted))
            || wanted.0.is_some() && state.running.iter().any(|running| running.task.forms.len() > 1 && state.awaited(&running.task, &wanted));
        let at_work = state.running.iter().filter(|running| !for_page || state.awaited(&running.task, &wanted)).count();
        if at_work >= self.lanes {
            return None;
        }
        let room = self.room(state);
        let next = state.pending.iter().position(|task| (!for_page || state.awaited(task, &wanted)) && task.memory <= room);
        match next {
            Some(at) if for_page && wanted.0.is_some() && state.pending[at].forms.len() > 1 => Some(state.pending[at].split_off(|name| wanted.holds(name))),
            Some(at) => Some(state.pending.remove(at)),
            None if for_page && wanted.0.is_some() => state.single_out_running(&wanted, room),
            None => None,
        }
    }

    fn take_next(&self, tracker: &ProgressTracker) -> Option<Arc<BucketTask>> {
        let mut state = self.state();
        loop {
            if self.stopping(tracker) || state.pending.is_empty() && state.running.iter().all(|running| running.task.forms.len() <= 1) {
                return None;
            }
            let planned = state.pending.len();
            if let Some(mut task) = self.choose(&mut state) {
                if state.pending.len() == planned {
                    task.id = state.next_id;
                    state.next_id += 1;
                    tracker.work_total.fetch_add(tracker.hours_total, Ordering::Relaxed);
                }
                let task = Arc::new(task);
                state.running.push(Running { task: Arc::clone(&task), paused: false });
                return Some(task);
            }
            state = self.wait(state);
        }
    }

    pub(super) fn release(&self, task: &BucketTask, error: Option<io::Error>) {
        let mut state = self.state();
        state.running.retain(|running| running.task.id != task.id);
        if let Some(error) = error {
            state.error.get_or_insert(error);
            if self.one_file {
                self.aborted.store(true, Ordering::Release);
            }
        }
        self.demand.changed.notify_all();
    }

    pub(super) fn follow_demand(&self, task: &BucketTask) {
        let awaited = self.state().awaited(task, &self.demand.now());
        let _ = job_priority::worker(!awaited);
    }

    pub(super) fn between_runs(&self, task: &BucketTask, tracker: &ProgressTracker) {
        let mut state = self.state();
        loop {
            let wanted = self.demand.now();
            let first = state.awaited(task, &wanted);
            let others_go_on = state.running.iter().any(|running| running.task.id != task.id && !running.paused && (!first || state.awaited(&running.task, &wanted)));
            let grown = self.grown();
            let pause = others_go_on && grown > self.share(grown) && !self.stopping(tracker);
            if let Some(running) = state.running.iter_mut().find(|running| running.task.id == task.id) {
                running.paused = pause;
            }
            if !pause {
                return;
            }
            state = self.wait(state);
        }
    }

    pub(super) fn check_aborted(&self) -> io::Result<()> {
        if self.aborted.load(Ordering::Acquire) {
            return Err(io::Error::other("another rebuild worker failed"));
        }
        Ok(())
    }

    pub(super) fn take_error(&self) -> io::Result<()> {
        self.state().error.take().map_or(Ok(()), Err)
    }

    pub(super) fn drain(&self, name: &str, tracker: &ProgressTracker, run: impl Fn(&BucketTask) -> io::Result<()> + Sync) {
        let caller = job_priority::Caller::current();
        let work = |task: &BucketTask| {
            self.follow_demand(task);
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(task))).unwrap_or_else(|payload| Err(stopped(task, payload.as_ref())));
            recording_format::codec::release_thread_scratch();
            self.release(task, result.err());
        };
        std::thread::scope(|scope| {
            while let Some(task) = self.take_next(tracker) {
                let (work, caller, own) = (&work, caller.clone(), Arc::clone(&task));
                let spawned = std::thread::Builder::new().name(format!("{name}-{}", task.id)).spawn_scoped(scope, move || {
                    caller.enter();
                    work(&own);
                });
                if spawned.is_err() {
                    work(&task);
                    let _ = job_priority::worker(false);
                }
            }
        });
    }
}

fn occupied_memory() -> u64 {
    let memory = platform::meter::memory();
    if memory.private_working_set > 0 { memory.private_working_set } else { memory.private.max(memory.working_set) }
}

fn stopped(task: &BucketTask, payload: &(dyn std::any::Any + Send)) -> io::Error {
    let why = payload.downcast_ref::<&str>().copied().or_else(|| payload.downcast_ref::<String>().map(String::as_str)).unwrap_or("it gave no reason");
    io::Error::other(format!("Rebuilding {} stopped: {why}", task.names().collect::<Vec<_>>().join(", ")))
}
