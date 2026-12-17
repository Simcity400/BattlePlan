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
