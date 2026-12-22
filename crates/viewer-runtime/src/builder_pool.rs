use job_priority::SpawnCarried as _;

use crate::{parallel::Workers, retirement::builder_count, worker_priority::background_priority};
use std::{
    collections::VecDeque,
    io,
    sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError},
    thread,
    time::Duration,
};
type Job = Box<dyn FnOnce() + Send>;

const TIDIES_AFTER: Duration = Duration::from_millis(500);

fn carried(job: Job) -> Job {
    Box::new(job_priority::carry(job))
}

#[derive(Default)]
struct Queue {
    jobs: VecDeque<Job>,
    closed: bool,
}

#[derive(Default)]
struct Inbox {
    queue: Mutex<Queue>,
    arrived: Condvar,
}

impl Inbox {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn work(&self) {
        let mut dirty = false;
        let mut queue = self.lock();
        loop {
            if let Some(job) = queue.jobs.pop_front() {
                drop(queue);
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
                dirty = true;
                queue = self.lock();
            } else if queue.closed {
                return;
            } else if dirty {
                let (held, waited) = self.arrived.wait_timeout(queue, TIDIES_AFTER).unwrap_or_else(PoisonError::into_inner);
                queue = held;
                if waited.timed_out() && queue.jobs.is_empty() {
                    drop(queue);
                    engine_allocation::collect();
                    dirty = false;
                    queue = self.lock();
                }
            } else {
                queue = self.arrived.wait(queue).unwrap_or_else(PoisonError::into_inner);
            }
        }
    }
}

pub struct Pool {
    inbox: Arc<Inbox>,
    room: usize,
    threads: Vec<thread::JoinHandle<()>>,
}

impl Pool {
    pub fn new(count: usize) -> io::Result<Self> {
        let mut pool = Self { inbox: Arc::default(), room: count.saturating_mul(8).max(16), threads: Vec::with_capacity(count) };
        for index in 0..count {
            let inbox = Arc::clone(&pool.inbox);
            pool.threads.push(thread::Builder::new().name(format!("map worker {index}")).spawn_carried(move || {
                let _cost = replay_frame::cpu::scope("jobs.dispatch", Some("other"));
                background_priority();
                inbox.work();
            })?);
        }
        Ok(pool)
    }

    pub fn try_submit(&self, job: Job) -> Result<(), Job> {
        let mut queue = self.inbox.lock();
        if queue.jobs.len() >= self.room {
            return Err(job);
        }
        queue.jobs.push_back(carried(job));
        drop(queue);
        self.inbox.arrived.notify_one();
        Ok(())
    }

    pub fn threads(&self) -> usize {
        self.threads.len()
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.inbox.lock().closed = true;
        self.inbox.arrived.notify_all();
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

