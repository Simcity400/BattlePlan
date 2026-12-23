pub const FRAME_STACK: usize = 64 << 20;

use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;

thread_local! {
    static FRAME_THREAD: Cell<bool> = const { Cell::new(false) };
}

pub(crate) const ON_THE_FRAME_THREAD: &str = "a file or a store was touched on the frame thread; that work belongs on the pool";

pub struct InFrame(bool);

impl InFrame {
    pub fn enter() -> Self {
        Self(FRAME_THREAD.replace(true))
    }
}

impl Drop for InFrame {
    fn drop(&mut self) {
        FRAME_THREAD.set(self.0);
    }
}

pub(crate) fn is_frame_thread() -> bool {
    FRAME_THREAD.get()
}

static ON_FRAME: AtomicU64 = AtomicU64::new(0);

#[track_caller]
pub fn off_frame() {
    let on = is_frame_thread();
    ON_FRAME.fetch_add(u64::from(on), Ordering::Relaxed);
    debug_assert!(!on, "{ON_THE_FRAME_THREAD}");
}

pub fn touched_on_frame() -> u64 {
    ON_FRAME.load(Ordering::Relaxed)
}

pub(crate) const PANICKED: &str = "a background job failed unexpectedly";
pub(crate) const INJECTED: &str = "the script made this job fail";

pub fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    let said = payload.downcast_ref::<&str>().map(|text| (*text).to_owned()).or_else(|| payload.downcast_ref::<String>().cloned()).unwrap_or_default();
    format!("{PANICKED}: {said}")
}

struct Queue<D> {
    urgent: VecDeque<Task<D>>,
    tasks: VecDeque<Task<D>>,
    normal_running: usize,
    normal_limit: usize,
    closed: bool,
}

pub struct Pool<D: Send + 'static> {
    queue: Arc<(Mutex<Queue<D>>, Condvar)>,
    finished: Sender<Option<D>>,
    done: Receiver<Option<D>>,
    threads: Vec<JoinHandle<()>>,
    sent: Arc<AtomicU64>,
    active_lanes: Arc<AtomicU64>,
    received: u64,
    failing: u32,
    doing: Arc<Mutex<Vec<(u64, String)>>>,
    cpu: Arc<[AtomicU64]>,
    waiter: platform::wait::Waiter,
    ringer: platform::wait::Ringer,
    wake: Arc<dyn Fn() + Send + Sync>,
    clock: platform::wait::Monotonic,
}

pub type Afterwards<D> = Box<dyn FnOnce(&mut dyn FnMut(D)) + Send>;
type Task<D> = Box<dyn FnOnce() -> Option<D> + Send>;

pub const BACKGROUND: &str = "a background job";

impl<D: Send + 'static> Pool<D> {
    pub fn new(threads: usize, wake: Arc<dyn Fn() + Send + Sync>) -> std::io::Result<Self> {
        let count = threads.max(1);
        let normal_limit = if count >= 3 { count - 2 } else { count };
        let queue = Arc::new((
            Mutex::new(Queue {
                urgent: VecDeque::new(),
                tasks: VecDeque::new(),
                normal_running: 0,
                normal_limit,
                closed: false,
            }),
            Condvar::new(),
        ));
        let (finished, done) = mpsc::channel();
        let (waiter, ringer) = platform::wait::Waiter::new()?;
        let mut spawned = Vec::with_capacity(count);
        let cpu: Arc<[AtomicU64]> = (0..count).map(|_| AtomicU64::new(0)).collect();
        for at in 0..count {
            let (queue, finished, wake, cpu, ringer) = (Arc::clone(&queue), finished.clone(), Arc::clone(&wake), Arc::clone(&cpu), ringer.clone());
            spawned.push(std::thread::Builder::new().name(format!("battleplan work {at}")).stack_size(FRAME_STACK).spawn(move || {
                let mut trimmed = std::time::Instant::now();
                let mut dirty = false;
                loop {
                    let (task, is_normal) = {
                        let mut guard = queue.0.lock().unwrap_or_else(PoisonError::into_inner);
                        let pop_next = |guard: &mut Queue<D>| -> Option<(Task<D>, bool)> {
                            if let Some(task) = guard.urgent.pop_front() {
                                return Some((task, false));
                            }
                            if guard.normal_running < guard.normal_limit
                                && let Some(task) = guard.tasks.pop_front()
                            {
                                guard.normal_running += 1;
                                return Some((task, true));
                            }
                            None
                        };
                        if let Some(pair) = pop_next(&mut guard) {
                            pair
                        } else if guard.closed {
                            return;
                        } else {
                            drop(guard);
                            if dirty {
                                recording_query::release_scratch();
                                engine_heap::return_freed();
                                trimmed = std::time::Instant::now();
                            }
                            let mut guard = queue.0.lock().unwrap_or_else(PoisonError::into_inner);
                            loop {
                                if let Some(pair) = pop_next(&mut guard) {
                                    break pair;
                                }
                                if guard.closed {
                                    return;
                                }
                                guard = queue.1.wait(guard).unwrap_or_else(PoisonError::into_inner);
                            }
                        }
                    };
                    let done = task();
                    if is_normal {
                        let mut guard = queue.0.lock().unwrap_or_else(PoisonError::into_inner);
                        guard.normal_running = guard.normal_running.saturating_sub(1);
                        let has_more = !guard.tasks.is_empty();
                        drop(guard);
                        if has_more {
                            queue.1.notify_one();
                        }
                    }
                    dirty = true;
                    if trimmed.elapsed() >= std::time::Duration::from_millis(500) {
                        engine_heap::return_freed();
                        trimmed = std::time::Instant::now();
                        dirty = false;
                    }
                    cpu[at].store(platform::meter::thread_cpu_ns(), Ordering::Relaxed);
                    if let Some(done) = done {
                        if finished.send(Some(done)).is_err() {
                            return;
                        }
                        ringer.ring();
                        wake();
                    }
                }
            })?);
        }
        Ok(Self { queue, finished, done, threads: spawned, sent: Arc::new(AtomicU64::new(0)), active_lanes: Arc::new(AtomicU64::new(0)), received: 0, failing: 0, doing: Arc::default(), cpu, waiter, ringer, wake, clock: platform::wait::Monotonic::new() })
    }

    fn push_task(&self, task: Task<D>, urgent: bool) -> bool {
        let mut guard = self.queue.0.lock().unwrap_or_else(PoisonError::into_inner);
        if guard.closed {
            return false;
        }
        if urgent {
            guard.urgent.push_back(task);
        } else {
            guard.tasks.push_back(task);
        }
        drop(guard);
        self.queue.1.notify_one();
        true
    }

    pub fn run(&mut self, task: impl FnOnce() -> D + Send + 'static, failed: impl FnOnce(String) -> D + Send + 'static) {
        self.run_named(BACKGROUND.to_owned(), task, failed);
    }

    pub fn run_named(&mut self, name: String, task: impl FnOnce() -> D + Send + 'static, failed: impl FnOnce(String) -> D + Send + 'static) {
        let injected = self.failing > 0;
        self.failing = self.failing.saturating_sub(1);
        let (doing, id) = (Arc::clone(&self.doing), self.sent.load(Ordering::Relaxed));
        self.doing.lock().unwrap_or_else(PoisonError::into_inner).push((id, name));
        let guarded = move || {
            let done = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || if injected { Err(INJECTED.to_owned()) } else { Ok(task()) })) {
                Ok(Ok(done)) => done,
                Ok(Err(why)) => failed(why),
                Err(payload) => failed(panic_text(payload.as_ref())),
            };
            doing.lock().unwrap_or_else(PoisonError::into_inner).retain(|(running, _)| *running != id);
            Some(done)
        };
        if self.push_task(Box::new(guarded), false) {
            self.sent.fetch_add(1, Ordering::Relaxed);
        } else {
            self.doing.lock().unwrap_or_else(PoisonError::into_inner).retain(|(queued, _)| *queued != id);
        }
    }

    pub fn run_apart(&self, name: &str, task: impl FnOnce() -> Option<D> + Send + 'static) {
        let (finished, ringer, wake, sent) = (self.finished.clone(), self.ringer.clone(), Arc::clone(&self.wake), Arc::clone(&self.sent));
        let _ = std::thread::Builder::new().name(name.to_owned()).stack_size(FRAME_STACK).spawn(move || {
            let Some(done) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(task)).ok().flatten() else { return };
            sent.fetch_add(1, Ordering::Release);
            if finished.send(Some(done)).is_ok() {
                ringer.ring();
                wake();
            }
        });
    }

    pub fn run_each(&mut self, name: String, task: impl FnOnce(&mut dyn FnMut(D)) + Send + 'static) {
        self.each(name, true, |emit| { task(emit); None }, |pool, task| pool.push_task(task, true));
    }

    pub fn run_each_apart(&mut self, name: &str, counted: bool, task: impl FnOnce(&mut dyn FnMut(D)) -> Option<Afterwards<D>> + Send + 'static) {
        self.each(name.to_owned(), counted, task, |_, task| std::thread::Builder::new().name(name.to_owned()).stack_size(FRAME_STACK).spawn(move || drop(task())).is_ok());
    }

    fn each(&mut self, name: String, counted: bool, task: impl FnOnce(&mut dyn FnMut(D)) -> Option<Afterwards<D>> + Send + 'static, start: impl FnOnce(&Self, Task<D>) -> bool) {
        let (doing, id) = (Arc::clone(&self.doing), self.sent.load(Ordering::Relaxed) ^ (1 << 63));
        if counted {
            self.doing.lock().unwrap_or_else(PoisonError::into_inner).push((id, name));
        }
        let (finished, ringer, wake, sent, active) = (self.finished.clone(), self.ringer.clone(), Arc::clone(&self.wake), Arc::clone(&self.sent), Arc::clone(&self.active_lanes));
        active.fetch_add(u64::from(counted), Ordering::Relaxed);
        let guarded = move || {
            let mut emit = |done: D| {
                sent.fetch_add(1, Ordering::Release);
                if finished.send(Some(done)).is_ok() {
                    ringer.ring();
                    wake();
                } else {
                    sent.fetch_sub(1, Ordering::Release);
                }
            };
            let afterwards = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| task(&mut emit))).ok().flatten();
            doing.lock().unwrap_or_else(PoisonError::into_inner).retain(|(running, _)| *running != id);
            active.fetch_sub(u64::from(counted), Ordering::AcqRel);
            let _ = finished.send(None);
            ringer.ring();
            wake();
            if let Some(afterwards) = afterwards {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| afterwards(&mut emit)));
            }
            None
        };
        if !start(self, Box::new(guarded)) {
            self.active_lanes.fetch_sub(u64::from(counted), Ordering::Relaxed);
            self.doing.lock().unwrap_or_else(PoisonError::into_inner).retain(|(queued, _)| *queued != id);
        }
    }

    pub fn fail_next(&mut self, jobs: u32) {
        self.failing = jobs;
    }

    pub fn finished(&mut self) -> Vec<D> {
        let out: Vec<D> = self.done.try_iter().flatten().collect();
        self.received += out.len() as u64;
        out
    }

    pub fn threads(&self) -> usize {
        self.threads.len()
    }

    pub fn cpu_ns(&self) -> u64 {
        self.cpu.iter().map(|thread| thread.load(Ordering::Relaxed)).sum()
    }

    pub fn in_flight(&self) -> u64 {
        let active = self.active_lanes.load(Ordering::Acquire);
        let sent = self.sent.load(Ordering::Acquire);
        sent.saturating_sub(self.received) + active
    }

    pub fn doing(&self) -> Vec<String> {
        self.doing.lock().unwrap_or_else(PoisonError::into_inner).iter().map(|(_, name)| name.clone()).collect()
    }

    pub fn wait_until(&mut self, deadline: std::time::Instant) -> Option<D> {
        let done = &self.done;
        let active = &self.active_lanes;
        let sent = &self.sent;
        let received = self.received;
        let one = platform::wait::until(self.clock.at(deadline), &self.clock, &mut self.waiter, || loop {
            match done.try_recv() {
                Ok(Some(item)) => return Some(Some(item)),
                Ok(None) => continue,
                Err(_) => {
                    let live = active.load(Ordering::Acquire);
                    let total = sent.load(Ordering::Acquire);
                    return (live == 0 && total <= received).then_some(None);
                }
            }
        });
        let item = one.flatten();
        self.received += u64::from(item.is_some());
        item
    }

    pub fn wait_one(&mut self) -> Option<D> {
        off_frame();
        loop {
            if let Ok(item) = self.done.try_recv() {
                if let Some(done) = item {
                    self.received += 1;
                    return Some(done);
                }
                continue;
            }
            if self.in_flight() == 0 {
                return None;
            }
            match self.done.recv() {
                Ok(Some(done)) => {
                    self.received += 1;
                    return Some(done);
                }
                Ok(None) => {
                    if self.in_flight() == 0 {
                        return None;
                    }
                }
                Err(_) => return None,
            }
        }
    }
}

impl<D: Send + 'static> Drop for Pool<D> {
    fn drop(&mut self) {
        {
            let mut guard = self.queue.0.lock().unwrap_or_else(PoisonError::into_inner);
            guard.closed = true;
        }
        self.queue.1.notify_all();
        self.threads.clear();
    }
}
