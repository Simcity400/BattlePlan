use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use rayon::iter::{IndexedParallelIterator, IntoParallelIterator, ParallelIterator};

static ONLY_THE_CALLER: AtomicBool = AtomicBool::new(false);

thread_local! {
    static INLINE_DEPTH: Cell<usize> = const { Cell::new(0) };
}

pub fn read_on_the_calling_thread() {
    ONLY_THE_CALLER.store(true, Relaxed);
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

pub fn broadcast(work: impl Fn() + Sync) {
    if !Threads::Global.inline() {
        rayon::broadcast(|_| work());
    }
}

pub fn spawn_broadcast(work: fn()) {
    if !Threads::Global.inline() {
        rayon::spawn_broadcast(move |_| work());
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Threads {
    #[default]
    Global,
    Inline,
}

impl Threads {
    pub fn bounded() -> Self {
        if job_priority::usable_processors() <= 1 { Threads::Inline } else { Threads::Global }
    }

    fn inline(self) -> bool {
        self == Threads::Inline || ONLY_THE_CALLER.load(Relaxed) || INLINE_DEPTH.with(|depth| depth.get() > 0)
    }

    pub fn run<R>(self, work: impl FnOnce() -> R) -> R {
        match self {
            Threads::Global => work(),
            Threads::Inline => run_inline(work),
        }
    }

    pub fn width(self) -> usize {
        if self.inline() { 1 } else { rayon::current_num_threads().max(1) }
    }

    pub fn spread(self, items: usize, inline: usize) -> bool {
        items > inline && !self.inline()
    }

    pub fn spread_within(self, work: usize, worth_nesting: usize) -> bool {
        !self.inline() && (rayon::current_thread_index().is_none() || work >= worth_nesting)
    }

    pub fn join<A: Send, B: Send>(self, a: impl FnOnce() -> A + Send, b: impl FnOnce() -> B + Send) -> (A, B) {
        if self.inline() { (self.run(a), self.run(b)) } else { rayon::join(a, b) }
    }

    pub fn map<I, T, R>(self, items: I, together: usize, work: impl Fn(T) -> R + Sync + Send) -> Vec<R>
    where
        I: IntoIterator<Item = T> + IntoParallelIterator<Item = T, Iter: IndexedParallelIterator>,
        T: Send,
        R: Send,
    {
        if self.inline() {
            return self.run(|| items.into_iter().map(work).collect());
        }
        let together = together.max(1);
        items.into_par_iter().with_min_len(together).with_max_len(together).map(work).collect()
    }

    pub fn map_apart<T: Sync, R: Send>(self, items: &[T], most: usize, work: impl Fn(&T) -> R + Sync) -> Vec<R> {
        let most = most.min(job_priority::usable_processors());
        if most <= 1 || !self.spread(items.len(), 1) {
            return self.run(|| items.iter().map(work).collect());
        }
        let work = &work;
        std::thread::scope(|scope| {
            let parts: Vec<_> = items.chunks(items.len().div_ceil(most)).map(|part| scope.spawn(move || part.iter().map(work).collect::<Vec<R>>())).collect();
            parts.into_iter().flat_map(|part| part.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))).collect()
        })
    }
}

pub struct Within<T: ?Sized> {
    threads: Threads,
    held: Arc<T>,
}

impl<T: ?Sized> Within<T> {
    pub fn new(threads: Threads, held: Arc<T>) -> Self {
        Self { threads, held }
    }

    pub fn with<'a, R>(&'a self, work: impl FnOnce(&'a T) -> R) -> R {
        self.threads.run(|| work(&self.held))
    }
}
