
use job_priority::SpawnCarried as _;
use std::{
    ops::{Deref, DerefMut},
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    sync::mpsc,
    thread,
};

type Job<T> = Box<dyn FnOnce() -> T + Send>;

struct Worker<T> {
    jobs: mpsc::Sender<Job<T>>,
    done: mpsc::Receiver<thread::Result<T>>,
}

pub struct Lane<T> {
    name: &'static str,
    worker: Option<Worker<T>>,
    refused: bool,
    started: Started<T>,
}

enum Started<T> {
    None,
    Away,
    Here(thread::Result<T>),
}

impl<T: Send + 'static> Lane<T> {
    pub fn new(name: &'static str) -> Self {
        Self {
            name,
            worker: None,
            refused: false,
            started: Started::None,
        }
    }

    pub fn start(&mut self, job: impl FnOnce() -> T + Send + 'static) {
        debug_assert!(
            matches!(self.started, Started::None),
            "the {} job started before was not taken",
            self.name
        );
        drop(self.take());
        let mut job: Job<T> = Box::new(job);
        if let Some(worker) = self.worker() {
            match worker.jobs.send(job) {
                Ok(()) => {
                    self.started = Started::Away;
                    return;
                }
                Err(refused) => {
                    job = refused.0;
                    self.worker = None;
                    self.refused = true;
                }
            }
        }
        self.started = Started::Here(catch_unwind(AssertUnwindSafe(job)));
    }

    pub fn take(&mut self) -> Option<T> {
        let result = match std::mem::replace(&mut self.started, Started::None) {
            Started::None => return None,
            Started::Here(result) => result,
            Started::Away => match self.worker.as_ref().map(|worker| worker.done.recv()) {
                Some(Ok(result)) => result,
                _ => {
                    self.worker = None;
                    self.refused = true;
                    panic!("the {} thread ended with a job under way", self.name)
                }
            },
        };
        match result {
            Ok(result) => Some(result),
            Err(_) if thread::panicking() => None,
            Err(panic) => resume_unwind(panic),
        }
    }

    fn worker(&mut self) -> Option<&Worker<T>> {
        if self.worker.is_none() && !self.refused {
            let (jobs, inbox) = mpsc::channel::<Job<T>>();
            let (finished, done) = mpsc::channel();
            let (name, class) = (self.name, viewer_runtime::worker_priority::calling());
            let spawned = thread::Builder::new()
                .name(self.name.to_owned())
                .spawn_carried(move || {
                    let _cost = replay_frame::cpu::scope(name, Some("lane"));
                    viewer_runtime::worker_priority::enter(class);
                    while let Ok(job) = inbox.recv() {
                        if finished.send(catch_unwind(AssertUnwindSafe(job))).is_err() {
                            return;
                        }
                    }
                });
            match spawned {
                Ok(_) => self.worker = Some(Worker { jobs, done }),
                Err(_) => self.refused = true,
            }
        }
        self.worker.as_ref()
    }
}

pub struct Frame<'a, O> {
    owner: &'a mut O,
    join: fn(&mut O),
}

impl<'a, O> Frame<'a, O> {
    pub fn new(owner: &'a mut O, join: fn(&mut O)) -> Self {
        Self { owner, join }
    }
}

impl<O> Deref for Frame<'_, O> {
    type Target = O;
    fn deref(&self) -> &O {
        self.owner
    }
}

impl<O> DerefMut for Frame<'_, O> {
    fn deref_mut(&mut self) -> &mut O {
        self.owner
    }
}

impl<O> Drop for Frame<'_, O> {
    fn drop(&mut self) {
        (self.join)(self.owner);
    }
}
