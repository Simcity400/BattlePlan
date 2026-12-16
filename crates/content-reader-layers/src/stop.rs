use std::{
    cell::RefCell,
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

thread_local! { static CURRENT: RefCell<Option<Stop>> = const { RefCell::new(None) }; }

#[derive(Clone, Debug, Default)]
pub struct Stop(Arc<AtomicBool>);

impl Stop {
    pub fn request(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn requested(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }

    pub fn enter(&self) -> Entered {
        Entered(
            CURRENT.with(|current| current.replace(Some(self.clone()))),
            std::marker::PhantomData,
        )
    }
}

#[must_use = "the stop is current until the guard drops"]
pub struct Entered(Option<Stop>, std::marker::PhantomData<std::rc::Rc<()>>);

impl Drop for Entered {
    fn drop(&mut self) {
        CURRENT.with(|current| current.replace(self.0.take()));
    }
}

pub fn current() -> Option<Stop> {
    CURRENT.with(|current| current.borrow().clone())
}

pub(crate) struct Captured(Option<Stop>);

impl Captured {
    pub(crate) fn enter(&self) -> Option<Entered> {
        self.0.as_ref().map(Stop::enter)
    }
}

pub(crate) fn capture_for_parallel() -> Captured {
    Captured(current())
}

pub fn carry<T>(work: impl FnOnce() -> T) -> impl FnOnce() -> T {
    let stop = current();
    move || {
        let _entered = stop.as_ref().map(Stop::enter);
        work()
    }
}

pub fn requested() -> bool {
    CURRENT.with(|current| current.borrow().as_ref().is_some_and(Stop::requested))
}

pub fn check() -> io::Result<()> {
    if requested() {
        Err(stopped())
    } else {
        Ok(())
    }
}

pub fn stopped() -> io::Error {
    io::Error::new(
        io::ErrorKind::Interrupted,
        "the load was stopped: its map is no longer wanted",
    )
}
