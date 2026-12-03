use std::fmt;
use std::sync::{Mutex, OnceLock, PoisonError};

type Make<T> = Box<dyn FnOnce() -> T + Send>;

pub struct Later<T> {
    held: OnceLock<T>,
    make: Mutex<Option<Make<T>>>,
    fallback: fn() -> T,
}

impl<T> Later<T> {
    pub fn new(make: impl FnOnce() -> T + Send + 'static, fallback: fn() -> T) -> Self {
        Self { held: OnceLock::new(), make: Mutex::new(Some(Box::new(make))), fallback }
    }

    pub fn get(&self) -> &T {
        self.held.get_or_init(|| {
            let make = self.make.lock().unwrap_or_else(PoisonError::into_inner).take();
            make.map_or_else(self.fallback, |make| make())
        })
    }

    pub fn made(&self) -> bool {
        self.held.get().is_some()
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
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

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
}
