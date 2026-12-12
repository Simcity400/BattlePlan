use std::fmt;
use std::ops::Deref;
use std::sync::{Arc, Mutex, OnceLock};

type Init<T> = Box<dyn FnOnce() -> T + Send>;

struct Inner<T> {
    value: OnceLock<T>,
    init: Mutex<Option<Init<T>>>,
}

pub struct Deferred<T>(Arc<Inner<T>>);

impl<T> Clone for Deferred<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> Deferred<T> {
    pub fn ready(value: T) -> Self {
        let cell = OnceLock::new();
        let _ = cell.set(value);
        Self(Arc::new(Inner {
            value: cell,
            init: Mutex::new(None),
        }))
    }

    pub fn lazy(init: impl FnOnce() -> T + Send + 'static) -> Self {
        Self(Arc::new(Inner {
            value: OnceLock::new(),
            init: Mutex::new(Some(Box::new(init))),
        }))
    }

    pub fn get(&self) -> &T {
        if let Some(value) = self.0.value.get() {
            return value;
        }
        let mut guard = self
            .0
            .init
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(value) = self.0.value.get() {
            return value;
        }
        if let Some(init) = guard.take() {
            let _ = self.0.value.set(init());
        }
        self.0
            .value
            .get()
            .expect("Deferred value initialized before dereference")
    }

    pub fn try_get(&self) -> Option<&T> {
        self.0.value.get()
    }

    pub fn is_ready(&self) -> bool {
        self.0.value.get().is_some()
    }
}

impl<T> Deferred<std::io::Result<T>> {
    pub fn try_load(&self) -> std::io::Result<&T> {
        self.get()
            .as_ref()
            .map_err(|error| std::io::Error::new(error.kind(), error.to_string()))
    }
}

impl<T> From<T> for Deferred<T> {
    fn from(value: T) -> Self {
        Self::ready(value)
    }
}

impl<T> Deref for Deferred<T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        self.get()
    }
}

impl<T: fmt::Debug> fmt::Debug for Deferred<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0.value.get() {
            Some(value) => f.debug_tuple("Deferred::Ready").field(value).finish(),
            None => f.write_str("Deferred::Pending"),
        }
    }
}
