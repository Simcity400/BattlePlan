use std::collections::BTreeMap;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread::JoinHandle;

pub(crate) const QUEUED: usize = 2;

type Work<T, R> = dyn Fn(T) -> io::Result<R> + Send + Sync;

pub(crate) struct InOrder<T, R> {
    work: Arc<Work<T, R>>,
    jobs: Option<mpsc::Sender<(u64, T)>>,
    done: mpsc::Receiver<(u64, io::Result<R>)>,
    early: BTreeMap<u64, io::Result<R>>,
    sent: u64,
    taken: u64,
    held: u64,
    dropped: Arc<AtomicBool>,
    lanes: Vec<JoinHandle<()>>,
}

impl<T: Send + 'static, R: Send + 'static> InOrder<T, R> {
    pub(crate) fn new(name: &str, lanes: usize, work: impl Fn(T) -> io::Result<R> + Send + Sync + 'static) -> io::Result<Self> {
        let (jobs, waiting) = mpsc::channel::<(u64, T)>();
        let (finished, done) = mpsc::channel();
        let work: Arc<Work<T, R>> = Arc::new(work);
        let (waiting, dropped) = (Arc::new(Mutex::new(waiting)), Arc::new(AtomicBool::new(false)));
        let mut this = Self { work: Arc::clone(&work), jobs: Some(jobs), done, early: BTreeMap::new(), sent: 0, taken: 0, held: (lanes + QUEUED) as u64, dropped, lanes: Vec::with_capacity(lanes) };
        for lane in 0..lanes {
            let (waiting, work, dropped, finished) = (Arc::clone(&waiting), Arc::clone(&work), Arc::clone(&this.dropped), finished.clone());
            this.lanes.push(std::thread::Builder::new().name(format!("{name} {lane}")).spawn(job_priority::as_caller(move || {
                loop {
                    let next = waiting.lock().unwrap_or_else(PoisonError::into_inner).recv();
                    let Ok((at, job)) = next else { return };
                    if dropped.load(Ordering::Acquire) {
                        return;
                    }
                    let made = catch_unwind(AssertUnwindSafe(|| work(job))).unwrap_or_else(|_| Err(io::Error::other("A frame's encoder stopped unexpectedly")));
                    if finished.send((at, made)).is_err() {
                        return;
                    }
                }
            }))?);
        }
        Ok(this)
    }

    pub(crate) fn push(&mut self, job: T, mut write: impl FnMut(R) -> io::Result<()>) -> io::Result<()> {
        if self.lanes.is_empty() {
            return write((self.work)(job)?);
        }
        while let Ok((at, made)) = self.done.try_recv() {
            self.early.insert(at, made);
        }
        self.write_ready(&mut write)?;
        self.write_until(self.held - 1, &mut write)?;
        let jobs = self.jobs.as_ref().ok_or_else(stopped)?;
        jobs.send((self.sent, job)).map_err(|_| stopped())?;
        self.sent += 1;
        Ok(())
    }

    pub(crate) fn finish(mut self, mut write: impl FnMut(R) -> io::Result<()>) -> io::Result<()> {
        self.write_until(0, &mut write)
    }

    fn write_until(&mut self, left: u64, write: &mut impl FnMut(R) -> io::Result<()>) -> io::Result<()> {
        while self.sent - self.taken > left {
            let (at, made) = self.done.recv().map_err(|_| stopped())?;
            self.early.insert(at, made);
            self.write_ready(write)?;
        }
        Ok(())
    }

    fn write_ready(&mut self, write: &mut impl FnMut(R) -> io::Result<()>) -> io::Result<()> {
        while let Some(made) = self.early.remove(&self.taken) {
            self.taken += 1;
            write(made?)?;
        }
        Ok(())
    }
}

impl<T, R> Drop for InOrder<T, R> {
    fn drop(&mut self) {
        self.dropped.store(true, Ordering::Release);
        self.jobs.take();
        for lane in self.lanes.drain(..) {
            let _ = lane.join();
        }
    }
}

fn stopped() -> io::Error {
    io::Error::other("The loop's encoder threads stopped unexpectedly")
}
