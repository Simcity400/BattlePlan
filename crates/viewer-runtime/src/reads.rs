
use crate::landed::{Landed, Published};
use job_priority::SpawnCarried;
use replay_data::rows::TableId;
use std::{
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::JoinHandle,
    time::{Duration, Instant},
};

type Job<T> = Box<dyn FnOnce() -> T + Send>;
type Trash = Box<dyn Send>;

struct State<K, T> {
    queued: Option<(K, Job<T>)>,
    running: Option<K>,
    done: Published<Option<(K, T)>>,
    missed: Published<Vec<TableId>>,
    timing: Option<Vec<u64>>,
    trash: Vec<Trash>,
    stop: bool,
}

type Shared<K, T> = Arc<(Mutex<State<K, T>>, Condvar)>;

fn lock<K, T>(shared: &Shared<K, T>) -> MutexGuard<'_, State<K, T>> {
    shared.0.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct Reads<K, T> {
    shared: Shared<K, T>,
    worker: Option<JoinHandle<()>>,
    name: &'static str,
}

impl<K: PartialEq + Clone + Send + 'static, T: Send + 'static> Reads<K, T> {
    pub fn new(name: &'static str) -> Self {
        let state = State { queued: None, running: None, done: Published::default(), missed: Published::default(), timing: None, trash: Vec::new(), stop: false };
        Self { shared: Arc::new((Mutex::new(state), Condvar::new())), worker: None, name }
    }

    pub fn ask(&mut self, key: K, job: impl FnOnce() -> T + Send + 'static, wake: impl Fn() + Send + 'static) {
        let _ = self.try_ask(key, job, wake);
    }

    pub fn try_ask(
        &mut self,
        key: K,
        job: impl FnOnce() -> T + Send + 'static,
        wake: impl Fn() + Send + 'static,
    ) -> std::io::Result<()> {
        if self.worker.as_ref().is_some_and(JoinHandle::is_finished)
            && let Some(Err(panic)) = self.worker.take().map(JoinHandle::join)
        {
            std::panic::resume_unwind(panic);
        }
        let mut state = lock(&self.shared);
        let known = |held: Option<&K>| held.is_some_and(|held| *held == key);
        if known(state.done.as_ref().map(|(held, _)| held)) || known(state.running.as_ref()) || known(state.queued.as_ref().map(|(held, _)| held)) {
            if self.worker.is_some() {
                state.trash.push(Box::new(job));
            } else {
                drop(state);
                self.start(wake)?;
            }
            return Ok(());
        }
        if let Some((_, replaced)) = state.queued.replace((key, Box::new(job))) {
            state.trash.push(Box::new(replaced));
        }
        drop(state);
        self.shared.1.notify_all();
        if self.worker.is_none() {
            self.start(wake)?;
        }
        Ok(())
    }

    fn start(&mut self, wake: impl Fn() + Send + 'static) -> std::io::Result<()> {
        let shared = Arc::clone(&self.shared);
        self.worker = Some(std::thread::Builder::new().name(self.name.into()).spawn_carried(move || run(&shared, wake))?);
        Ok(())
    }

    pub fn latest(&self, keep: impl FnOnce(&K) -> bool) -> Option<(K, Landed<T>)>
    where
        T: Clone,
    {
        let state = lock(&self.shared);
        let (key, _) = state.done.as_ref().filter(|(key, _)| keep(key))?;
        let key = key.clone();
        let landed = state.done.landed_clone()?.map(|(_, value)| value);
        Some((key, landed))
    }

    pub fn take(&mut self, keep: impl FnOnce(&K) -> bool) -> Option<(K, Landed<T>)> {
        let mut state = lock(&self.shared);
        if state.done.as_ref().is_some_and(|(key, _)| keep(key)) {
            let (key, value) = state.done.take()?.split();
            Some((key.into_inner(), value))
        } else {
            None
        }
    }

    pub fn wait(&self, keep: impl Fn(&K) -> bool, limit: Duration) -> bool {
        let until = Instant::now() + limit;
        let mut state = lock(&self.shared);
        loop {
            if state.done.as_ref().is_some_and(|(key, _)| keep(key)) {
                return true;
            }
            let now = Instant::now();
            if now >= until || (state.running.is_none() && state.queued.is_none()) {
                return false;
            }
            state = self.shared.1.wait_timeout(state, until - now).unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    pub fn busy(&self) -> bool {
        let state = lock(&self.shared);
        state.running.is_some() || state.queued.is_some()
    }

    pub fn discard(&self, value: impl Send + 'static) {
        if self.worker.is_none() {
            return;
        }
        lock(&self.shared).trash.push(Box::new(value));
        self.shared.1.notify_all();
    }

    pub fn time(&self) {
        lock(&self.shared).timing.get_or_insert_with(Vec::new);
    }

    pub fn times(&self) -> Vec<u64> {
        lock(&self.shared).timing.clone().unwrap_or_default()
    }

    pub fn take_missed(&mut self) -> Vec<TableId> {
        lock(&self.shared).missed.take_all().map(Landed::into_inner).unwrap_or_default()
    }
}

impl<K, T> Drop for Reads<K, T> {
    fn drop(&mut self) {
        lock(&self.shared).stop = true;
        self.shared.1.notify_all();
    }
}

fn run<K: Clone, T>(shared: &Shared<K, T>, wake: impl Fn()) {
    loop {
        let (key, job) = {
            let mut state = lock(shared);
            loop {
                if state.stop {
                    return;
                }
                if !state.trash.is_empty() {
                    let trash = std::mem::take(&mut state.trash);
                    drop(state);
                    drop(trash);
                    state = lock(shared);
                    continue;
                }
                if let Some(next) = state.queued.take() {
                    state.running = Some(next.0.clone());
                    break next;
                }
                state = shared.1.wait(state).unwrap_or_else(PoisonError::into_inner);
            }
        };
        let started = std::time::Instant::now();
        let (value, missed) = replay_frame::frame::discovering(job);
        let spent = started.elapsed().as_nanos() as u64;
        let mut state = lock(shared);
        state.running = None;
        if let Some(timing) = &mut state.timing {
            timing.push(spent);
        }
        if missed.is_empty() {
            state.done.set_some((key, value));
        } else {
            let novel: Vec<TableId> = missed.into_iter().filter(|table| !state.missed.get().contains(table)).collect();
            state.missed.extend_nonempty(novel);
        }
        drop(state);
        shared.1.notify_all();
        wake();
    }
}
