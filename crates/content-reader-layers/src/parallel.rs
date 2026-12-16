
use std::sync::atomic::{AtomicUsize, Ordering};

pub mod cpu;
pub mod dag;

pub fn map<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let caller = job_priority::Caller::current();
    map_entering(items, || caller.clone().enter(), work)
}

pub(crate) fn map_with_limit<T: Sync, R: Send>(
    items: &[T],
    max_workers: usize,
    work: impl Fn(&T) -> R + Sync,
) -> Vec<R> {
    let caller = job_priority::Caller::current();
    map_entering_with_limit(items, max_workers, || caller.clone().enter(), work)
}

pub fn map_entering<T: Sync, R: Send>(
    items: &[T],
    enter: impl Fn() + Sync,
    work: impl Fn(&T) -> R + Sync,
) -> Vec<R> {
    map_entering_with_limit(items, 12, enter, work)
}

struct HelperJob {
    id: u64,
    run: *const (dyn Fn() + Sync),
    tickets: usize,
    active: *const AtomicUsize,
}

// SAFETY: `HelperJob::run` and `HelperJob::active` point to stack-pinned locals on the caller's
// thread; the caller's `WaitGuard::drop` removes the job from `HelperQueue` under `pool.mu`
// before waiting until `active` drops to 0, guaranteeing every helper that claimed a ticket has
// finished calling `run` before the stack frame exits.
unsafe impl Send for HelperJob {}

struct HelperQueue {
    next_id: u64,
    jobs: std::collections::VecDeque<HelperJob>,
}

struct HelperPool {
    mu: std::sync::Mutex<HelperQueue>,
    cv: std::sync::Condvar,
}

impl HelperPool {
    fn global() -> &'static Self {
        static POOL: std::sync::OnceLock<&'static HelperPool> = std::sync::OnceLock::new();
        *POOL.get_or_init(|| {
            let pool: &'static HelperPool = Box::leak(Box::new(HelperPool {
                mu: std::sync::Mutex::new(HelperQueue {
                    next_id: 1,
                    jobs: std::collections::VecDeque::new(),
                }),
                cv: std::sync::Condvar::new(),
            }));
            let helpers = job_priority::usable_processors().clamp(2, 16) - 1;
            let spawn_helper = move |pool_ref: &'static HelperPool, idx: usize| {
                let _ = std::thread::Builder::new()
                    .name(format!("content-helper-{idx}"))
                    .spawn(move || {
                        loop {
                            let run_ptr = {
                                let mut q = pool_ref.mu.lock().unwrap_or_else(|e| e.into_inner());
                                loop {
                                    if let Some(mut front) = q.jobs.pop_front() {
                                        let ptr = front.run;
                                        // Increment `active` while holding `pool.mu` so `WaitGuard::drop`
                                        // always observes every helper that claimed a ticket.
                                        unsafe { (*front.active).fetch_add(1, Ordering::AcqRel) };
                                        front.tickets -= 1;
                                        if front.tickets > 0 {
                                            q.jobs.push_back(front);
                                        }
                                        break ptr;
                                    }
                                    q = pool_ref.cv.wait(q).unwrap_or_else(|e| e.into_inner());
                                }
                            };
                            // SAFETY: caller keeps `run_ptr` alive until `active` returns to 0.
                            unsafe { (&*run_ptr)() };
                        }
                    });
            };
            // Spawn the rest of the helper pool asynchronously so the very first caller
            // never blocks for 10+ ms on 15+ CreateThread calls inside OnceLock.
            let pool_ref = pool;
            let _ = std::thread::Builder::new()
                .name("content-helper-boot".to_owned())
                .spawn(move || {
                    for idx in 0..helpers {
                        spawn_helper(pool_ref, idx);
                    }
                });
            pool
        })
    }

    fn run_scoped(&self, max_helpers: usize, work: &(dyn Fn() + Sync)) {
        if max_helpers == 0 {
            work();
            return;
        }
        let active = AtomicUsize::new(0);
        let done_mu = std::sync::Mutex::new(());
        let done_cv = std::sync::Condvar::new();
        let helper_panic: std::sync::Mutex<Option<Box<dyn std::any::Any + Send>>> =
            std::sync::Mutex::new(None);

        let helper_fn = || {
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
            if let Err(payload) = res {
                let mut guard = helper_panic.lock().unwrap_or_else(|e| e.into_inner());
                if guard.is_none() {
                    *guard = Some(payload);
                }
            }
            let _g = done_mu.lock().unwrap_or_else(|e| e.into_inner());
            if active.fetch_sub(1, Ordering::AcqRel) == 1 {
                done_cv.notify_all();
            }
        };
        let helper_dyn: &(dyn Fn() + Sync) = &helper_fn;
        // Erase lifetime for transport to helper threads; WaitGuard::drop below removes the job
        // under `self.mu` and waits for `active == 0` before `helper_dyn` or `work` leave scope.
        let run_ptr: *const (dyn Fn() + Sync + 'static) = unsafe {
            std::mem::transmute::<*const (dyn Fn() + Sync + '_), *const (dyn Fn() + Sync + 'static)>(
                helper_dyn,
            )
        };
        let active_ptr: *const AtomicUsize = &raw const active;

        let job_id = {
            let mut q = self.mu.lock().unwrap_or_else(|e| e.into_inner());
            let id = q.next_id;
            q.next_id = q.next_id.wrapping_add(1);
            q.jobs.push_back(HelperJob {
                id,
                run: run_ptr,
                tickets: max_helpers,
                active: active_ptr,
            });
            self.cv.notify_all();
            id
        };

        struct WaitGuard<'a> {
            pool: &'a HelperPool,
            job_id: u64,
            active: &'a AtomicUsize,
            mu: &'a std::sync::Mutex<()>,
            cv: &'a std::sync::Condvar,
        }
        impl Drop for WaitGuard<'_> {
            fn drop(&mut self) {
                {
                    let mut q = self.pool.mu.lock().unwrap_or_else(|e| e.into_inner());
                    q.jobs.retain(|job| job.id != self.job_id);
                }
                let mut g = self.mu.lock().unwrap_or_else(|e| e.into_inner());
                while self.active.load(Ordering::Acquire) != 0 {
                    g = self.cv.wait(g).unwrap_or_else(|e| e.into_inner());
                }
            }
        }

        let _wait = WaitGuard {
            pool: self,
            job_id,
            active: &active,
            mu: &done_mu,
            cv: &done_cv,
        };

        let caller_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
        drop(_wait);

        if let Err(payload) = caller_res {
            std::panic::resume_unwind(payload);
        }
        if let Some(payload) = helper_panic.into_inner().unwrap_or_else(|e| e.into_inner()) {
            std::panic::resume_unwind(payload);
        }
    }
}

pub fn par_sort_unstable_by<T: Send + Sync + Copy>(
    slice: &mut [T],
    compare: impl Fn(&T, &T) -> std::cmp::Ordering + Sync,
) {
    let n = slice.len();
    let workers = job_priority::usable_processors().clamp(1, 12);
    if n < 4096 || workers <= 1 {
        slice.sort_unstable_by(compare);
        return;
    }
    let chunks = workers.min(n / 1024).max(1);
    if chunks <= 1 {
        slice.sort_unstable_by(compare);
        return;
    }
    let chunk_len = n.div_ceil(chunks);
    let mut parts: Vec<Vec<T>> = slice.chunks(chunk_len).map(|c| c.to_vec()).collect();
    let next = AtomicUsize::new(0);
    let parts_cells: Vec<std::cell::UnsafeCell<Vec<T>>> =
        parts.drain(..).map(std::cell::UnsafeCell::new).collect();
    struct SyncCells<'a, T>(&'a [std::cell::UnsafeCell<Vec<T>>]);
    // SAFETY: each chunk index is claimed at most once via `next.fetch_add(1)`.
    unsafe impl<T: Send> Sync for SyncCells<'_, T> {}
    impl<T> SyncCells<'_, T> {
        #[expect(clippy::mut_from_ref, reason = "each chunk index is uniquely claimed via next.fetch_add(1) before get_mut")]
        unsafe fn get_mut(&self, idx: usize) -> &mut Vec<T> {
            unsafe { &mut *self.0[idx].get() }
        }
        fn len(&self) -> usize {
            self.0.len()
        }
    }
    let sync_cells = SyncCells(&parts_cells);
    HelperPool::global().run_scoped(chunks - 1, &|| {
        let cells = &sync_cells;
        loop {
            let idx = next.fetch_add(1, Ordering::Relaxed);
            if idx >= cells.len() {
                return;
            }
            // SAFETY: unique index `idx` claimed via atomic fetch_add.
            let vec = unsafe { cells.get_mut(idx) };
            vec.sort_unstable_by(&compare);
        }
    });
    let mut sorted_parts: Vec<Vec<T>> = parts_cells
        .into_iter()
        .map(std::cell::UnsafeCell::into_inner)
        .collect();
    // Pairwise bottom-up merge into `slice` using a scratch buffer.
    while sorted_parts.len() > 2 {
        let pairs = sorted_parts.len() / 2;
        let mut next_level: Vec<Vec<T>> = Vec::with_capacity(pairs + (sorted_parts.len() & 1));
        let mut iter = sorted_parts.into_iter();
        let mut pair_inputs: Vec<(Vec<T>, Vec<T>)> = Vec::with_capacity(pairs);
        for _ in 0..pairs {
            let a = iter.next().expect("pair left");
            let b = iter.next().expect("pair right");
            pair_inputs.push((a, b));
        }
        let leftover = iter.next();
        let merged = map(&pair_inputs, |(a, b)| {
            let mut out = Vec::with_capacity(a.len() + b.len());
            let (mut i, mut j) = (0, 0);
            while i < a.len() && j < b.len() {
                if compare(&a[i], &b[j]) != std::cmp::Ordering::Greater {
                    out.push(a[i]);
                    i += 1;
                } else {
                    out.push(b[j]);
                    j += 1;
                }
            }
            out.extend_from_slice(&a[i..]);
            out.extend_from_slice(&b[j..]);
            out
        });
        next_level.extend(merged);
        if let Some(rem) = leftover {
            next_level.push(rem);
        }
        sorted_parts = next_level;
    }
    if sorted_parts.len() == 2 {
        let a = &sorted_parts[0];
        let b = &sorted_parts[1];
        let (mut i, mut j, mut k) = (0, 0, 0);
        while i < a.len() && j < b.len() {
            if compare(&a[i], &b[j]) != std::cmp::Ordering::Greater {
                slice[k] = a[i];
                i += 1;
            } else {
                slice[k] = b[j];
                j += 1;
            }
            k += 1;
        }
        if i < a.len() {
            slice[k..k + (a.len() - i)].copy_from_slice(&a[i..]);
        } else if j < b.len() {
            slice[k..k + (b.len() - j)].copy_from_slice(&b[j..]);
        }
    } else if let Some(only) = sorted_parts.into_iter().next() {
        slice.copy_from_slice(&only);
    }
}

fn map_entering_with_limit<T: Sync, R: Send>(
    items: &[T],
    max_workers: usize,
    enter: impl Fn() + Sync,
    work: impl Fn(&T) -> R + Sync,
) -> Vec<R> {
    let workers = job_priority::usable_processors()
        .min(max_workers)
        .min(items.len());
    if workers <= 1 {
        return items.iter().map(work).collect();
    }
    let next = AtomicUsize::new(0);
    let diagnostics = crate::content::diagnostics::Context::capture();
    let memory = engine_allocation::labels::current();
    let strict = crate::content::is_strict();
    let cpu_contexts: std::sync::Mutex<Vec<job_priority::accounting::Context>> =
        std::sync::Mutex::new(
            (0..workers.saturating_sub(1))
                .map(|_| job_priority::accounting::Context::capture())
                .collect(),
        );
    let results: Vec<std::cell::UnsafeCell<Option<R>>> =
        (0..items.len()).map(|_| std::cell::UnsafeCell::new(None)).collect();
    struct SyncResults<'a, R>(&'a [std::cell::UnsafeCell<Option<R>>]);
    // SAFETY: each slot `index` is written at most once via atomic `next.fetch_add(1)`.
    unsafe impl<R: Send> Sync for SyncResults<'_, R> {}
    impl<R> SyncResults<'_, R> {
        unsafe fn put(&self, idx: usize, val: R) {
            unsafe { *self.0[idx].get() = Some(val) };
        }
    }
    let sync_results = SyncResults(&results);
    let caller_id = std::thread::current().id();
    let generation_state = crate::content::generation::capture_for_parallel();
    let stop_state = crate::stop::capture_for_parallel();
    let cpu_state = cpu::capture_for_parallel();
    HelperPool::global().run_scoped(workers - 1, &|| {
        let out = &sync_results;
        let on_helper = std::thread::current().id() != caller_id;
        if on_helper {
            struct Restore(Option<job_priority::Caller>);
            impl Drop for Restore {
                fn drop(&mut self) {
                    if let Some(prev) = self.0.take() {
                        prev.enter();
                    }
                }
            }
            let _restore = Restore(Some(job_priority::Caller::current()));
            let _gen = generation_state.enter();
            let _stop = stop_state.enter();
            let _pcpu = cpu_state.enter();
            let _memory = engine_allocation::labels::resume(memory);
            let _strict = crate::content::enter_strict(strict);
            let helper_cpu = cpu_contexts
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .pop();
            diagnostics.enter(|| {
                let _cpu = helper_cpu.map(|c| c.enter("content parallel"));
                enter();
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(index) else {
                        engine_allocation::collect();
                        return;
                    };
                    let val = work(item);
                    // SAFETY: unique `index` claimed by atomic `fetch_add`.
                    unsafe { out.put(index, val) };
                }
            });
        } else {
            loop {
                let index = next.fetch_add(1, Ordering::Relaxed);
                let Some(item) = items.get(index) else {
                    return;
                };
                let val = work(item);
                // SAFETY: unique `index` claimed by atomic `fetch_add`.
                unsafe { out.put(index, val) };
            }
        }
    });
    results
        .into_iter()
        .map(|cell| cell.into_inner().expect("every item is worked"))
        .collect()
}

pub fn spawn<'scope, T: Send + 'scope>(
    scope: &'scope std::thread::Scope<'scope, '_>,
    work: impl FnOnce() -> T + Send + 'scope,
) -> std::thread::ScopedJoinHandle<'scope, T> {
    job_priority::spawn_in(scope, carried(work))
}

fn carried<T>(work: impl FnOnce() -> T + Send) -> impl FnOnce() -> T + Send {
    let caller = job_priority::Caller::current();
    let cpu = job_priority::accounting::Context::capture();
    let diagnostics = crate::content::diagnostics::Context::capture();
    let memory = engine_allocation::labels::current();
    let strict = crate::content::is_strict();
    crate::content::generation::carry(crate::stop::carry(cpu::carry(move || {
        let _memory = engine_allocation::labels::resume(memory);
        let _strict = crate::content::enter_strict(strict);
        diagnostics.enter(|| {
            let _cpu = cpu.enter("content helper");
            caller.enter();
            let out = work();
            engine_allocation::collect();
            out
        })
    })))
}

pub fn join<T>(task: std::thread::ScopedJoinHandle<'_, T>) -> T {
    task.join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    #[test]
    fn results_keep_their_items_places() {
        let items: Vec<usize> = (0..1000).collect();
        assert_eq!(
            super::map(&items, |item| item * 2),
            items.iter().map(|item| item * 2).collect::<Vec<_>>()
        );
        assert!(super::map(&[] as &[u8], |_| 0).is_empty());
    }

    #[test]
    fn a_stopped_load_starts_no_further_task_and_its_helpers_see_the_stop() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let stop = crate::stop::Stop::default();
        let _entered = stop.enter();
        let ran = AtomicUsize::new(0);
        let mut dag = super::dag::Dag::default();
        let first = dag.add(&[], || {
            ran.fetch_add(1, Ordering::SeqCst);
            stop.request();
            Ok(())
        });
        let second = dag.add(&[first.id()], || {
            ran.fetch_add(1, Ordering::SeqCst);
            Ok(())
        });
        dag.add(&[second.id()], || {
            ran.fetch_add(1, Ordering::SeqCst);
            Ok(())
        });
        assert_eq!(dag.run().map_err(|error| error.kind()), Err(std::io::ErrorKind::Interrupted));
        assert_eq!(ran.load(Ordering::SeqCst), 1, "only the task in flight finishes");
        assert!(crate::stop::requested());
        let seen = std::thread::scope(|scope| super::join(super::spawn(scope, crate::stop::requested)));
        assert!(seen, "a helper thread sees its load's stop");
        assert!(super::map(&[0, 1, 2, 3], |_| crate::stop::requested()).into_iter().all(|seen| seen));
    }

    #[test]
    fn strict_setting_reaches_workers_and_restores_on_return_and_panic() {
        let items = [0usize, 1, 2, 3];

        let non_strict_map = super::map(&items, |_| crate::content::is_strict());
        assert!(non_strict_map.iter().all(|&strict| !strict));

        let strict_map =
            crate::content::strict(|| super::map(&items, |_| crate::content::is_strict()));
        assert!(strict_map.iter().all(|&strict| strict));
        assert!(!crate::content::is_strict());

        let (spawn_non_strict, spawn_strict) = std::thread::scope(|scope| {
            let ordinary = super::join(super::spawn(scope, crate::content::is_strict));
            let strict = crate::content::strict(|| {
                super::join(super::spawn(scope, crate::content::is_strict))
            });
            (ordinary, strict)
        });
        assert!(!spawn_non_strict);
        assert!(spawn_strict);

        let dag_strict = crate::content::strict(|| {
            let mut dag = super::dag::Dag::default();
            let first = dag.add(&[], || Ok(crate::content::is_strict()));
            let second = dag.add(&[], || Ok(crate::content::is_strict()));
            dag.run().expect("no stop was requested");
            (
                first.take().expect("first dag task succeeded"),
                second.take().expect("second dag task succeeded"),
            )
        });
        assert!(dag_strict.0 && dag_strict.1);

        let carried_false = super::carried(crate::content::is_strict);
        crate::content::strict(|| {
            assert!(!carried_false());
            assert!(crate::content::is_strict());
        });
        assert!(!crate::content::is_strict());

        let carried_true = crate::content::strict(|| super::carried(crate::content::is_strict));
        assert!(carried_true());
        assert!(!crate::content::is_strict());

        let panic_false = super::carried(|| {
            assert!(!crate::content::is_strict());
            panic!("worker panic under non-strict");
        });
        crate::content::strict(|| {
            assert!(catch_unwind(AssertUnwindSafe(panic_false)).is_err());
            assert!(crate::content::is_strict());
        });
        assert!(!crate::content::is_strict());

        let panic_true = crate::content::strict(|| {
            super::carried(|| {
                assert!(crate::content::is_strict());
                panic!("worker panic under strict");
            })
        });
        assert!(catch_unwind(AssertUnwindSafe(panic_true)).is_err());
        assert!(!crate::content::is_strict());
    }
}
