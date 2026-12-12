use std::fmt;
use std::sync::{Mutex, OnceLock, PoisonError};

type Make<T> = Box<dyn FnOnce() -> T + Send>;

pub struct Later<T> {
    held: OnceLock<T>,
    make: Mutex<Option<Make<T>>>,
    fallback: fn() -> T,
}

impl<T: Send> Later<T> {
    pub fn new(make: impl FnOnce() -> T + Send + 'static, fallback: fn() -> T) -> Self {
        Self { held: OnceLock::new(), make: Mutex::new(Some(Box::new(make))), fallback }
    }

    pub fn get(&self) -> &T {
        self.held.get_or_init(|| {
            let make = self.make.lock().unwrap_or_else(PoisonError::into_inner).take();
            make.and_then(apart).unwrap_or_else(self.fallback)
        })
    }

    pub fn made(&self) -> bool {
        self.held.get().is_some()
    }
}

fn apart<T: Send>(make: Make<T>) -> Option<T> {
    let threads = rayon::current_num_threads().min(2);
    let made = std::thread::scope(|scope| {
        let maker = std::thread::Builder::new().name("later".into()).spawn_scoped(scope, move || {
            let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).thread_name(|at| format!("later {at}")).build().ok()?;
            Some(pool.install(make))
        });
        maker.ok().map(std::thread::ScopedJoinHandle::join)
    });
    match made {
        Some(Ok(made)) => made,
        Some(Err(panicked)) => std::panic::resume_unwind(panicked),
        None => None,
    }
}

impl<T: fmt::Debug> fmt::Debug for Later<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.held.get() {
            Some(held) => f.debug_tuple("Later").field(held).finish(),
            None => f.write_str("Later(not yet made)"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Barrier, mpsc};
    use std::time::Duration;

    use super::Later;

    #[test]
    fn a_later_value_is_made_once_on_first_use_and_never_before() {
        let made = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&made);
        let later = Arc::new(Later::new(move || counted.fetch_add(1, Ordering::SeqCst) + 7, || 0));
        assert_eq!(made.load(Ordering::SeqCst), 0, "nothing is made until it is read");
        assert!(!later.made());
        let readers: Vec<_> = (0..4).map(|_| { let later = Arc::clone(&later); std::thread::spawn(move || *later.get()) }).collect();
        assert!(readers.into_iter().all(|reader| reader.join().unwrap() == 7));
        assert_eq!(made.load(Ordering::SeqCst), 1, "readers at once share one making");
        assert!(later.made());
    }

    #[test]
    fn a_making_that_needs_the_pool_finishes_while_every_worker_of_that_pool_waits_for_it() {
        let started = Arc::new(AtomicBool::new(false));
        let making = Arc::clone(&started);
        let later = Arc::new(Later::new(
            move || {
                making.store(true, Ordering::SeqCst);
                let both = Barrier::new(2);
                rayon::join(|| both.wait(), || both.wait());
                7
            },
            || 0,
        ));
        let pool = rayon::ThreadPoolBuilder::new().num_threads(2).build().unwrap();
        let (sent, read) = mpsc::channel();
        std::thread::spawn(move || {
            let after = Arc::clone(&later);
            let reads = pool.install(|| {
                rayon::join(
                    || *later.get(),
                    || {
                        while !started.load(Ordering::SeqCst) {
                            std::thread::yield_now();
                        }
                        *after.get()
                    },
                )
            });
            let _ = sent.send(reads);
        });
        assert_eq!(read.recv_timeout(Duration::from_secs(30)), Ok((7, 7)), "the making finished and both readers of the pool share it");
    }
}
