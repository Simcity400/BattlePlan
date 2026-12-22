
mod turn_profile;

pub fn name_shared_pool() {
    let threads = usable_processors().saturating_sub(1).clamp(1, 12);
    let _ = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .thread_name(|at| format!("shared rayon {at}"))
        .build_global();
}

use crate::builder_pool::Pool;
use std::sync::MutexGuard;
use std::{
    any::Any,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};
use turn_profile::{Batch, Counts};

pub fn map<T, R, F>(items: &[T], work: F) -> Vec<R>
where
    T: Sync,
    R: Send,
    F: Fn(&T) -> R + Sync,
{
    use rayon::prelude::*;
    if items.len() <= 1 || usable_processors() <= 1 {
        return items.iter().map(&work).collect();
    }
    let context = job_priority::context();
    items
        .par_iter()
        .map(|item| job_priority::with_context(context, || work(item)))
        .collect()
}

pub fn map_slice_mut<T, R, F>(slice: &mut [T], chunk_len: usize, work: F) -> Vec<R>
where
    T: Send,
    R: Send,
    F: Fn(usize, &mut [T]) -> R + Sync,
{
    use rayon::prelude::*;
    let len = slice.len();
    let chunk_len = chunk_len.max(1);
    if len <= chunk_len || usable_processors() <= 1 {
        return slice
            .chunks_mut(chunk_len)
            .enumerate()
            .map(|(chunk_idx, sub)| work(chunk_idx * chunk_len, sub))
            .collect();
    }
    let context = job_priority::context();
    slice
        .par_chunks_mut(chunk_len)
        .enumerate()
        .map(|(chunk_idx, sub)| {
            let start = chunk_idx * chunk_len;
            job_priority::with_context(context, || work(start, sub))
        })
        .collect()
}

pub fn map_chunks_mut<T, U, R, F>(a: &mut [T], b: &mut [U], chunk_len: usize, work: F) -> Vec<R>
where
    T: Send,
    U: Send,
    R: Send,
    F: Fn(usize, &mut [T], &mut [U]) -> R + Sync,
{
    use rayon::prelude::*;
    let len = a.len().min(b.len());
    let chunk_len = chunk_len.max(1);
    if len <= chunk_len || usable_processors() <= 1 {
        return a[..len]
            .chunks_mut(chunk_len)
            .zip(b[..len].chunks_mut(chunk_len))
            .enumerate()
            .map(|(chunk_idx, (sa, sb))| work(chunk_idx * chunk_len, sa, sb))
            .collect();
    }
    let context = job_priority::context();
    a[..len]
        .par_chunks_mut(chunk_len)
        .zip(b[..len].par_chunks_mut(chunk_len))
        .enumerate()
        .map(|(chunk_idx, (sa, sb))| {
            let start = chunk_idx * chunk_len;
            job_priority::with_context(context, || work(start, sa, sb))
        })
        .collect()
}

pub fn for_each_mut<T, F>(items: &mut [T], min_len: usize, work: F)
where
    T: Send,
    F: Fn(&mut T) + Sync,
{
    use rayon::prelude::*;
    if items.len() < min_len || usable_processors() <= 1 {
        items.iter_mut().for_each(&work);
        return;
    }
    let context = job_priority::context();
    items
        .par_iter_mut()
        .with_min_len((min_len / 2).max(1))
        .for_each(|item| job_priority::with_context(context, || work(item)));
}

pub fn join<A, B, RA, RB>(a: A, b: B) -> (RA, RB)
where
    A: FnOnce() -> RA + Send,
    B: FnOnce() -> RB + Send,
    RA: Send,
    RB: Send,
{
    if usable_processors() <= 1 {
        return (a(), b());
    }
    let context = job_priority::context();
    rayon::join(
        move || job_priority::with_context(context, a),
        move || job_priority::with_context(context, b),
    )
}

pub fn usable_processors() -> usize {
    job_priority::usable_processors()
}

pub type Beside<'a> = dyn Fn(&dyn Fn() -> bool) + Sync + 'a;

#[derive(Clone)]
pub struct Workers {
    pool: Option<Arc<Pool>>,
    threads: usize,
}

impl Default for Workers {
    fn default() -> Self {
        Self {
            pool: None,
            threads: 1,
        }
    }
}

impl std::fmt::Debug for Workers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Workers")
            .field("threads", &self.threads)
            .finish()
    }
}

impl Workers {
    pub fn new(pool: Arc<Pool>) -> Self {
        let threads = (1 + pool.threads()).min(usable_processors()).max(1);
        Self {
            pool: Some(pool),
            threads,
        }
    }


    pub fn threads(&self) -> usize {
        self.threads
    }

    pub fn join<A: Send, B: Send>(
        &self,
        left: impl FnOnce() -> A + Send,
        right: impl FnOnce() -> B + Send,
    ) -> (A, B) {
        if self.threads == 1 {
            return (left(), right());
        }
        let left = Mutex::new(Some(left));
        let right = Mutex::new(Some(right));
        let a = Mutex::new(None);
        let b = Mutex::new(None);
        fn take<T>(slot: &Mutex<Option<T>>) -> Option<T> {
            slot.lock().unwrap_or_else(|e| e.into_inner()).take()
        }
        self.run(2, &|at| match at {
            0 => *a.lock().unwrap_or_else(|e| e.into_inner()) = take(&left).map(|work| work()),
            _ => *b.lock().unwrap_or_else(|e| e.into_inner()) = take(&right).map(|work| work()),
        });
        (
            a.into_inner()
                .unwrap_or_else(|e| e.into_inner())
                .expect("ran above"),
            b.into_inner()
                .unwrap_or_else(|e| e.into_inner())
                .expect("ran above"),
        )
    }

    pub fn map_mut<T: Send, R: Send>(&self, items: &mut [T], work: impl Fn(&mut T) -> R + Sync) -> Vec<R> {
        let slots: Vec<Mutex<(&mut T, Option<R>)>> = items.iter_mut().map(|item| Mutex::new((item, None))).collect();
        self.run(slots.len(), &|at| {
            let mut slot = slots[at].lock().unwrap_or_else(|e| e.into_inner());
            let (item, made) = &mut *slot;
            *made = Some(work(item));
        });
        slots
            .into_iter()
            .map(|slot| slot.into_inner().unwrap_or_else(|e| e.into_inner()).1.expect("the run finished every item"))
            .collect()
    }

    pub fn run(&self, count: usize, task: &(dyn Fn(usize) + Sync)) {
        self.run_beside(count, task, None);
    }


    pub fn run_beside(
        &self,
        count: usize,
        task: &(dyn Fn(usize) + Sync),
        beside: Option<&Beside<'_>>,
    ) {
        let profile = Batch::new("run", count);
        let wanted = if beside.is_some() {
            count
        } else {
            count.saturating_sub(1)
        };
        let helpers = self.threads.saturating_sub(1).min(wanted);
        let pool = match &self.pool {
            Some(pool) if helpers > 0 && count > 0 => pool,
            _ => {
                if let Some(counts) = &profile.counts {
                    counts.caller.store(count, Ordering::Relaxed);
                }
                (0..count).for_each(task);
                return;
            }
        };
        let turns = Turns::new(count, task, beside, profile.counts.clone());
        let spawned = catch_unwind(AssertUnwindSafe(|| {
            for _ in 0..helpers {
                let turn = Arc::clone(&turns);
                match pool.try_submit(Box::new(job_priority::carry(move || turn.help()))) {
                    Ok(()) => profile.accepted(),
                    Err(_) => break,
                }
            }
        }));
        turns.finish(spawned.and_then(|()| catch_unwind(AssertUnwindSafe(|| turns.work(true)))));
    }
}

struct Turns {
    next: AtomicUsize,
    count: usize,
    task: *const (dyn Fn(usize) + Sync),
    beside: Option<*const Beside<'static>>,
    beside_taken: AtomicBool,
    completed: AtomicUsize,
    failed: AtomicBool,
    priority: Option<i32>,
    state: Mutex<TurnState>,
    idle: Condvar,
    profile: Option<Arc<Counts>>,
}

// SAFETY: `task` is `Sync`, and the borrowed callback it points at outlives every call: its
// entry point (`Workers::run_beside`) keeps it alive through
// `Turns::finish`, which closes admission and waits until no registered helper remains.
unsafe impl Send for Turns {}
unsafe impl Sync for Turns {}

#[derive(Default)]
struct TurnState {
    closed: bool,
    running: usize,
    panic: Option<Box<dyn Any + Send>>,
}

impl Turns {
    fn new(
        count: usize,
        task: &(dyn Fn(usize) + Sync),
        beside: Option<&Beside<'_>>,
        profile: Option<Arc<Counts>>,
    ) -> Arc<Self> {
        // SAFETY: the lifetime is erased only for the pool's jobs, which run
        // `task` only while registered in `Turns::state` before it is closed.
        // Both callers finish this run before the borrowed callbacks expire:
        // `finish` closes it and waits until no job is registered.
        let task: *const (dyn Fn(usize) + Sync + 'static) = unsafe {
            std::mem::transmute::<*const (dyn Fn(usize) + Sync + '_), *const (dyn Fn(usize) + Sync)>(
                task,
            )
        };
        let beside = beside.map(|beside| unsafe {
            std::mem::transmute::<*const Beside<'_>, *const Beside<'static>>(beside)
        });
        Arc::new(Self {
            next: AtomicUsize::new(0),
            count,
            task,
            beside,
            beside_taken: AtomicBool::new(false),
            completed: AtomicUsize::new(0),
            failed: AtomicBool::new(false),
            priority: crate::worker_priority::current_priority(),
            state: Mutex::default(),
            idle: Condvar::new(),
            profile,
        })
    }

    fn finish(&self, own: std::thread::Result<()>) {
        if own.is_err() {
            self.failed.store(true, Ordering::Release);
        }
        let mut state = self.lock();
        state.closed = true;
        while state.running > 0 {
            state = self
                .idle
                .wait(state)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        let helper = state.panic.take();
        drop(state);
        if let Err(panic) = own {
            resume_unwind(panic);
        }
        if let Some(panic) = helper {
            resume_unwind(panic);
        }
    }

    fn lock(&self) -> MutexGuard<'_, TurnState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn work(&self, caller: bool) {
        loop {
            let at = self.next.fetch_add(1, Ordering::Relaxed);
            if at >= self.count {
                return;
            }
            if caller && let Some(counts) = &self.profile {
                counts.caller.fetch_add(1, Ordering::Relaxed);
            }
            // SAFETY: the calling thread (`caller`) runs this synchronously inside
            // `Workers::run_beside`, which holds the borrowed callback
            // throughout. A helper registered before `Turns::finish` closed admission and may run
            // after the close, but `finish` waits until no helper is registered, and `run_beside`
            // keeps the callback alive through that wait.
            unsafe { (*self.task)(at) };
            self.completed.fetch_add(1, Ordering::Release);
        }
    }

    fn done(&self) -> bool {
        self.completed.load(Ordering::Acquire) >= self.count || self.failed.load(Ordering::Acquire)
    }

    fn help(&self) {
        {
            let mut state = self.lock();
            if state.closed {
                return;
            }
            state.running += 1;
        }
        if let Some(counts) = &self.profile {
            counts.started.fetch_add(1, Ordering::Relaxed);
        }
        let result = catch_unwind(AssertUnwindSafe(|| {
            crate::worker_priority::at_least(self.priority, || {
                if let Some(beside) = self.beside
                    && !self.beside_taken.swap(true, Ordering::AcqRel)
                {
                    if let Some(counts) = &self.profile {
                        counts.beside.fetch_add(1, Ordering::Relaxed);
                    }
                    unsafe { (*beside)(&|| self.done()) };
                }
                self.work(false);
            });
        }));
        let mut state = self.lock();
        if let Err(panic) = result {
            self.next.store(self.count, Ordering::Relaxed);
            self.failed.store(true, Ordering::Release);
            state.panic.get_or_insert(panic);
        }
        state.running -= 1;
        drop(state);
        self.idle.notify_all();
    }
}
