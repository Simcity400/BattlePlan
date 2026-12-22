use content_reader_layers::stop::{Entered, Stop};
use std::{
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::JoinHandle,
};

static HELD: Mutex<bool> = Mutex::new(false);
static LET_GO: Condvar = Condvar::new();

pub fn hold(held: bool) {
    *lock(&HELD) = held;
    LET_GO.notify_all();
}

pub(crate) fn wait_while_held() {
    let mut held = lock(&HELD);
    while *held {
        held = LET_GO.wait(held).unwrap_or_else(PoisonError::into_inner);
    }
}

fn lock<T>(held: &Mutex<T>) -> MutexGuard<'_, T> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
struct Shared {
    closed: Stop,
    unwanted: Stop,
    thread: Mutex<Option<JoinHandle<()>>>,
}

#[derive(Clone, Default)]
pub struct LateWork(Arc<Shared>);

impl LateWork {
    pub fn run_by(&self, thread: JoinHandle<()>) {
        *lock(&self.0.thread) = Some(thread);
    }

    pub fn enter(&self) -> Entered {
        self.0.closed.enter()
    }

    pub(crate) fn unwanted(&self) {
        self.0.unwanted.request();
    }

    pub(crate) fn stopped(&self) -> bool {
        self.0.closed.requested() || self.0.unwanted.requested()
    }

    pub fn finish(&self) {
        let mut thread = lock(&self.0.thread);
        if let Some(thread) = thread.take() {
            let _ = thread.join();
        }
    }

    pub fn finish_if_stopped(&self) {
        if self.stopped() {
            self.finish();
        }
    }
}

#[derive(Default)]
pub struct LateWorkOwner(LateWork);

impl LateWorkOwner {
    pub fn work(&self) -> LateWork {
        self.0.clone()
    }
}

impl Drop for LateWorkOwner {
    fn drop(&mut self) {
        self.0.0.closed.request();
    }
}
