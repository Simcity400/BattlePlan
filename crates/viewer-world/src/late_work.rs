use content_reader_layers::stop::{Entered, Stop};
use std::{
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::Duration,
};

const LOOK_AGAIN: Duration = Duration::from_millis(10);

#[derive(Clone, Copy, Debug, Default)]
pub struct Seen {
    pub reached: bool,
    pub stopped: bool,
    pub awaited: bool,
}

struct Gate {
    held: bool,
    seen: Seen,
}

static GATE: Mutex<Gate> = Mutex::new(Gate { held: false, seen: Seen { reached: false, stopped: false, awaited: false } });
static LET_GO: Condvar = Condvar::new();

pub fn hold(held: bool) {
    let mut gate = lock(&GATE);
    gate.held = held;
    if held {
        gate.seen = Seen::default();
    }
    LET_GO.notify_all();
}

pub fn seen() -> Seen {
    lock(&GATE).seen
}

fn lock<T>(held: &Mutex<T>) -> MutexGuard<'_, T> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
struct Threads(Mutex<Vec<JoinHandle<()>>>);

impl Threads {
    fn add(&self, thread: JoinHandle<()>) {
        let mut threads = lock(&self.0);
        threads.retain(|thread| !thread.is_finished());
        threads.push(thread);
    }

    fn finish(&self) {
        for thread in lock(&self.0).drain(..) {
            let _ = thread.join();
        }
    }
}

#[derive(Default)]
struct Shared {
    closed: Stop,
    unwanted: Stop,
    awaited: AtomicBool,
    scene: Threads,
    sounds: Threads,
    release: Threads,
}

#[derive(Clone, Default)]
pub struct LateWork(Arc<Shared>);

impl LateWork {
    pub fn scene_by(&self, thread: JoinHandle<()>) {
        self.0.scene.add(thread);
    }

    pub fn sounds_by(&self, thread: JoinHandle<()>) {
        self.0.sounds.add(thread);
    }

    pub fn release_by(&self, thread: JoinHandle<()>) {
        self.0.release.add(thread);
    }

    pub fn refine(&self, name: &'static str, job: impl FnOnce() + Send + 'static) {
        let work = self.clone();
        let refining = move || {
            let _entered = work.enter();
            viewer_runtime::worker_priority::enter(viewer_runtime::worker_priority::Class::Refining);
            job();
        };
        if let Ok(thread) = std::thread::Builder::new().name(name.into()).spawn(refining) {
            self.release_by(thread);
        }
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

    pub fn finish_scene(&self) {
        self.0.scene.finish();
    }

    pub fn finish_sounds(&self) {
        self.0.sounds.finish();
    }

    fn finish(&self) {
        self.0.awaited.store(true, Ordering::Release);
        self.finish_scene();
        self.finish_sounds();
        self.0.release.finish();
    }

    pub(crate) fn wait_while_held(&self) {
        let mut gate = lock(&GATE);
        while gate.held {
            gate.seen = Seen { reached: true, stopped: self.stopped(), awaited: self.0.awaited.load(Ordering::Acquire) };
            gate = LET_GO.wait_timeout(gate, LOOK_AGAIN).unwrap_or_else(PoisonError::into_inner).0;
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

#[derive(Clone, Default)]
pub struct LateWorks(Arc<Mutex<Vec<LateWork>>>);

impl LateWorks {
    pub fn add(&self, work: LateWork) {
        let mut works = lock(&self.0);
        works.retain(|kept| Arc::strong_count(&kept.0) > 1 && !Arc::ptr_eq(&kept.0, &work.0));
        works.push(work);
    }

    pub fn finish(&self) {
        let works = std::mem::take(&mut *lock(&self.0));
        for work in works {
            work.finish();
        }
    }
}
