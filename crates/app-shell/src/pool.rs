use std::cell::Cell;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

thread_local! {
    static FRAME_THREAD: Cell<bool> = const { Cell::new(false) };
}

pub const ON_THE_FRAME_THREAD: &str = "a file or a store was touched on the frame thread; that work belongs on the pool";

pub struct InFrame(());

impl InFrame {
    pub fn enter() -> Self {
        FRAME_THREAD.set(true);
        Self(())
    }
}

impl Drop for InFrame {
    fn drop(&mut self) {
        FRAME_THREAD.set(false);
    }
}

pub fn is_frame_thread() -> bool {
    FRAME_THREAD.get()
}

#[track_caller]
pub fn off_frame() {
    debug_assert!(!is_frame_thread(), "{ON_THE_FRAME_THREAD}");
}

type Task<D> = Box<dyn FnOnce() -> D + Send>;

pub struct Pool<D: Send + 'static> {
    jobs: Option<Sender<Task<D>>>,
    done: Receiver<D>,
    threads: Vec<JoinHandle<()>>,
    sent: u64,
    received: u64,
}

impl<D: Send + 'static> Pool<D> {
    pub fn new(threads: usize, wake: Arc<dyn Fn() + Send + Sync>) -> std::io::Result<Self> {
        let (jobs, queue) = mpsc::channel::<Task<D>>();
        let (finished, done) = mpsc::channel();
        let queue = Arc::new(Mutex::new(queue));
        let mut spawned = Vec::with_capacity(threads);
        for at in 0..threads.max(1) {
            let (queue, finished, wake) = (Arc::clone(&queue), finished.clone(), Arc::clone(&wake));
            spawned.push(std::thread::Builder::new().name(format!("battleplan work {at}")).spawn(move || {
                loop {
                    let next = queue.lock().unwrap_or_else(PoisonError::into_inner).recv();
                    let Ok(task) = next else { return };
                    if finished.send(task()).is_err() {
                        return;
                    }
                    wake();
                }
            })?);
        }
        Ok(Self { jobs: Some(jobs), done, threads: spawned, sent: 0, received: 0 })
    }

    pub fn run(&mut self, task: impl FnOnce() -> D + Send + 'static) {
        if let Some(jobs) = &self.jobs
            && jobs.send(Box::new(task)).is_ok()
        {
            self.sent += 1;
        }
    }

    pub fn finished(&mut self) -> Vec<D> {
        let out: Vec<D> = self.done.try_iter().collect();
        self.received += out.len() as u64;
        out
    }

    pub fn in_flight(&self) -> u64 {
        self.sent - self.received
    }

    pub fn wait_one(&mut self) -> Option<D> {
        off_frame();
        let one = self.done.recv().ok();
        self.received += u64::from(one.is_some());
        one
    }
}

impl<D: Send + 'static> Drop for Pool<D> {
    fn drop(&mut self) {
        self.jobs = None;
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "touched on the frame thread")]
    fn a_file_touched_inside_a_frame_fails_the_blocking_rule() {
        let _in = super::InFrame::enter();
        let _ = crate::io::list(&std::env::temp_dir());
    }
}
