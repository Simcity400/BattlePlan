use std::cell::Cell;
use std::sync::{Arc, OnceLock};

thread_local! {
    static INLINE_DEPTH: Cell<usize> = const { Cell::new(0) };
}

pub fn run_inline<R>(work: impl FnOnce() -> R) -> R {
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            INLINE_DEPTH.with(|depth| depth.set(depth.get().saturating_sub(1)));
        }
    }
    INLINE_DEPTH.with(|depth| depth.set(depth.get() + 1));
    let _guard = Guard;
    work()
}

#[derive(Clone, Debug, Default)]
pub enum Threads {
    #[default]
    Global,
    Pool(Arc<rayon::ThreadPool>),
    Inline,
}

impl Threads {
    pub fn bounded() -> Self {
        static SHARED: OnceLock<Threads> = OnceLock::new();
        SHARED
            .get_or_init(|| {
                let cores = std::thread::available_parallelism().map(usize::from).unwrap_or(1);
                if cores <= 1 {
                    return Threads::Inline;
                }
                let workers = (cores / 2).clamp(2, 4);
                match rayon::ThreadPoolBuilder::new()
                    .num_threads(workers)
                    .thread_name(|i| format!("recording-{i}"))
                    .build()
                {
                    Ok(pool) => Threads::Pool(Arc::new(pool)),
                    Err(_) => Threads::Global,
                }
            })
            .clone()
    }

    pub(crate) fn spread(&self, items: usize, inline: usize) -> bool {
        items > inline && !matches!(self, Threads::Inline) && INLINE_DEPTH.with(|depth| depth.get() == 0)
    }

    pub(crate) fn run<R: Send>(&self, work: impl FnOnce() -> R + Send) -> R {
        match self {
            Threads::Pool(pool) => pool.install(work),
            Threads::Global | Threads::Inline => work(),
        }
    }
}

pub fn release_scratch() {
    crate::batch::release_scratch();
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Barrier, OnceLock};

    use rayon::prelude::*;

    use super::{Threads, run_inline};

    #[test]
    fn run_inline_suppresses_pool_spread_and_prevents_oncelock_rayon_deadlock() {
        assert!(Threads::Global.spread(4, 1));
        run_inline(|| {
            assert!(!Threads::Global.spread(4, 1));
            run_inline(|| assert!(!Threads::Global.spread(4, 1)));
            assert!(!Threads::Global.spread(4, 1));
        });
        assert!(Threads::Global.spread(4, 1));

        let _ = std::panic::catch_unwind(|| {
            run_inline(|| panic!("unwind restores inline depth"));
        });
        assert!(Threads::Global.spread(4, 1));

        let pool = Arc::new(rayon::ThreadPoolBuilder::new().num_threads(1).build().unwrap());
        let threads = Threads::Pool(Arc::clone(&pool));
        let cell: Arc<OnceLock<usize>> = Arc::new(OnceLock::new());
        let entered = Arc::new(Barrier::new(2));

        let worker_pool = Arc::clone(&pool);
        let worker_cell = Arc::clone(&cell);
        let worker_entered = Arc::clone(&entered);
        let contender = std::thread::spawn(move || {
            worker_pool.install(|| {
                worker_entered.wait();
                *worker_cell.get_or_init(|| unreachable!("initializer runs on main thread"))
            })
        });

        let value = *cell.get_or_init(|| {
            entered.wait();
            run_inline(|| {
                let items = [1usize, 2, 3, 4];
                if threads.spread(items.len(), 0) {
                    threads.run(|| items.par_iter().sum())
                } else {
                    items.iter().sum()
                }
            })
        });
        assert_eq!(value, 10);
        assert_eq!(contender.join().unwrap(), 10);
    }
}
