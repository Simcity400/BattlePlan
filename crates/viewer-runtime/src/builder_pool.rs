mod capacity;
pub use capacity::CapacityListener;
use job_priority::SpawnCarried as _;
use capacity::Capacity;

use crate::{parallel::{Spawn, Workers}, retirement::builder_count, worker_priority::background_priority};
use std::{
    io,
    sync::{Arc, Mutex, OnceLock, mpsc},
    thread,
};
type Job = Box<dyn FnOnce() + Send>;

fn carried(job: Job) -> Job {
    Box::new(job_priority::carry(job))
}

pub enum TrySubmitError {
    Full(Job),
    Disconnected(Job),
}

pub struct Pool {
    jobs: Option<mpsc::SyncSender<Job>>,
    threads: Vec<thread::JoinHandle<()>>,
    capacity: Arc<Capacity>,
}

impl Pool {
    pub fn new(count: usize) -> io::Result<Self> {
        let (jobs, inbox) = mpsc::sync_channel::<Job>(count.saturating_mul(8).max(16));
        let inbox = Arc::new(Mutex::new(inbox));
        let capacity = Arc::new(Capacity::default());
        let threads = (0..count)
            .map(|index| {
                let inbox = Arc::clone(&inbox);
                let capacity = Arc::clone(&capacity);
                thread::Builder::new()
                    .name(format!("map worker {index}"))
                    .spawn_carried(move || {
                        let _cost = replay_frame::cpu::scope("jobs.dispatch", Some("other"));
                        background_priority();
                        let mut dirty = false;
                        loop {
                            let received = match inbox.lock() {
                                Ok(inbox) => {
                                    if dirty {
                                        inbox.recv_timeout(std::time::Duration::from_millis(500))
                                    } else {
                                        inbox.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected)
                                    }
                                }
                                Err(_) => return,
                            };
                            match received {
                                Ok(job) => {
                                    capacity.dequeued();
                                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
                                    dirty = true;
                                }
                                Err(mpsc::RecvTimeoutError::Timeout) => {
                                    engine_allocation::collect();
                                    dirty = false;
                                }
                                Err(mpsc::RecvTimeoutError::Disconnected) => return,
                            }
                        }
                    })
            })
            .collect::<io::Result<Vec<_>>>()?;
        Ok(Self {
            jobs: Some(jobs),
            threads,
            capacity,
        })
    }

    pub fn submit(&self, job: Job) {
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(carried(job));
        }
    }

    pub fn try_submit(&self, job: Job) -> Result<(), Job> {
        self.try_submit_status(job).map_err(|error| match error {
            TrySubmitError::Full(job) | TrySubmitError::Disconnected(job) => job,
        })
    }

    pub fn try_submit_status(&self, job: Job) -> Result<(), TrySubmitError> {
        match &self.jobs {
            Some(jobs) => jobs.try_send(carried(job)).map_err(|error| match error {
                mpsc::TrySendError::Full(job) => TrySubmitError::Full(job),
                mpsc::TrySendError::Disconnected(job) => TrySubmitError::Disconnected(job),
            }),
            None => Err(TrySubmitError::Disconnected(job)),
        }
    }

    pub fn listen_capacity(&self, wake: impl Fn() + Send + Sync + 'static) -> CapacityListener {
        self.capacity.listen(wake)
    }

}

impl Spawn for Pool {
    fn try_spawn(&self, job: Job) -> Result<(), Job> {
        self.try_submit(job)
    }

    fn threads(&self) -> usize {
        self.threads.len()
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.jobs = None;
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

pub fn shared_workers() -> Workers {
    static WORKERS: OnceLock<Workers> = OnceLock::new();
    WORKERS
        .get_or_init(|| {
            Pool::new(builder_count())
                .map(|pool| Workers::new(Arc::new(pool)))
                .unwrap_or_default()
        })
        .clone()
}

#[cfg(any(test, feature = "test-support"))]
pub fn builder_workers() -> io::Result<Workers> {
    Ok(Workers::new(Arc::new(Pool::new(builder_count())?)))
}

#[cfg(test)]
mod tests;
