use std::cell::Cell;
use std::sync::Arc;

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
        if job_priority::usable_processors() <= 1 {
            Threads::Inline
        } else {
            Threads::Global
        }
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
