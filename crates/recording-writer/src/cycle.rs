use std::fmt;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use recording_format::writer::cycle::{Image, Pending, Layout, Spent, layout, layout_background, layout_settled};
use recording_format::{Codec, ReadAt, RecordingFile, Revision, Sink};

use crate::records::RECORDS;
use crate::writer::HourWriter;

pub const CYCLE_HOURS: u64 = 7 * 24;

pub const TAIL_BUDGET: u64 = 24 << 20;

pub const THREADS: usize = 2;

pub const CHAINS: &[&str] = &[RECORDS];

pub trait Pace: Send + Sync {
    fn background(&self) {}

    fn wake(&self) {}

    fn promoted(&self) -> bool {
        false
    }

    fn spare(&self) -> bool {
        !self.promoted()
    }

    fn wait(&self, urgent: &AtomicBool) -> bool;
}

pub struct Open;

impl Pace for Open {
    fn wait(&self, _urgent: &AtomicBool) -> bool {
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Timing {
    Background,
    Inline,
}

pub type Reader<S> = dyn Fn(&S) -> io::Result<Arc<dyn ReadAt + Send + Sync>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Installed { revision: Revision, length: u64, settled: bool },
    Dropped,
    Failed(String),
}

impl fmt::Display for Outcome {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Outcome::Installed { length, settled: true, .. } => write!(out, "compacted while recording: {length} bytes"),
            Outcome::Installed { length, settled: false, .. } => write!(out, "compacted while recording: {length} bytes, its old tail is given back at the next compaction"),
            Outcome::Dropped => out.write_str("a compaction was dropped: the recording changed shape while it was laid out; the next one takes it up"),
            Outcome::Failed(why) => write!(out, "a compaction failed ({why}); the recording is left as it was and the next one tries again"),
        }
    }
}

struct Job {
    thread: thread::JoinHandle<io::Result<Image>>,
    urgent: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

pub struct Cycles {
    codec: Codec,
    every: u64,
    budget: u64,
    threads: usize,
    timing: Timing,
    pace: Arc<dyn Pace>,
    floor: u64,
    job: Option<Job>,
    unpublished: Option<(u64, u64)>,
    spent: Arc<Spent>,
    outcomes: Vec<Outcome>,
    newest: Option<Revision>,
    on: bool,
}

impl Cycles {
    pub fn new(codec: Codec) -> Cycles {
        Cycles { codec, every: CYCLE_HOURS, budget: TAIL_BUDGET, threads: THREADS, timing: Timing::Background, pace: Arc::new(Open), floor: 0, job: None, unpublished: None, spent: Arc::default(), outcomes: Vec::new(), newest: None, on: true }
    }

    pub fn off(codec: Codec) -> Cycles {
        let mut cycles = Cycles::new(codec);
        cycles.on = false;
        cycles
    }

    pub fn every(mut self, hours: u64) -> Cycles {
        self.every = hours.max(1);
        self
    }

    pub fn budget(mut self, bytes: u64) -> Cycles {
        self.budget = bytes;
        self
    }

    pub fn timed(mut self, timing: Timing) -> Cycles {
        self.timing = timing;
        self
    }

    pub fn paced(&mut self, pace: Arc<dyn Pace>) {
        self.pace = pace;
    }

    pub fn floor(&mut self, length: u64) {
        self.floor = length;
    }

    pub fn spent(&self) -> &Arc<Spent> {
        &self.spent
    }

    pub fn newest(&self) -> Option<Revision> {
        self.newest
    }

    pub fn running(&self) -> bool {
        self.job.is_some()
    }

    pub fn promoted(&self) -> bool {
        self.pace.promoted()
    }

    pub fn take_outcomes(&mut self) -> Vec<Outcome> {
        std::mem::take(&mut self.outcomes)
    }

    pub fn at_commit<S: Sink + Send>(&mut self, writer: &mut HourWriter<S>, reader: &Reader<S>) -> io::Result<()> {
        self.unpublished = None;
        if !self.on || !writer.file().at_rest() {
            return Ok(());
        }
        if writer.file().pending()?.is_some() {
            return self.install_pending(writer, reader);
        }
        self.stop();
        let hours = writer.file().hours();
        let settled = writer.file().settled()?;
        if settled.revision == writer.file().revision() || hours.saturating_sub(settled.hours) < self.every {
            return Ok(());
        }
        let length = writer.sink().len();
        let from = settled.from(false).max(self.floor);
        if from >= length || (matches!(self.timing, Timing::Background) && length.saturating_sub(from) < (4 << 20)) {
            return Ok(());
        }
        let read = reader(writer.sink())?;
        match self.timing {
            Timing::Inline => {
                let image = self.inline(read, length, from, self.threads, false)?;
                self.install(writer, image)
            }
            Timing::Background => {
                let (urgent, stop) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
                let (pace, spent, codec, budget) = (Arc::clone(&self.pace), Arc::clone(&self.spent), self.codec, self.budget);
                let (waiting, stopping) = (Arc::clone(&urgent), Arc::clone(&stop));
                let thread = thread::Builder::new().name("recording compaction".to_owned()).spawn(move || {
                    let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("compaction"), engine_allocation::labels::Kind::Seal);
                    pace.background();
                    let out = (|| {
                        let input = open_at_length(read, length)?;
                        let go_on = || !stopping.load(Ordering::Acquire) && pace.wait(&waiting) && !stopping.load(Ordering::Acquire);
                        let spare = || !waiting.load(Ordering::Acquire) && !stopping.load(Ordering::Acquire) && pace.spare();
                        let how = Layout { codec, budget, threads: 1, chains: CHAINS, pace: &go_on, spent: Some(&spent) };
                        layout_background(&input, from, &how, spare)
                    })();
                    engine_allocation::collect_now();
                    out
                })?;
                self.job = Some(Job { thread, urgent, stop });
                self.unpublished = Some((writer.file().revision(), length));
                let file = writer.file();
                on_own_thread(&self.pace, move || file.lay(Pending { length, from }))
            }
        }
    }

    fn install_pending<S: Sink + Send>(&mut self, writer: &mut HourWriter<S>, reader: &Reader<S>) -> io::Result<()> {
        let Some(pending) = writer.file().pending()? else { return Ok(()) };
        if pending.from < self.floor {
            self.stop();
            writer.file().unlay();
            self.outcomes.push(Outcome::Dropped);
            return Ok(());
        }
        let laid = match self.job.take() {
            Some(job) => self.finish(job),
            None => Err(io::Error::other("the cycle was laid out by a recorder that stopped")),
        };
        let image = laid.or_else(|_| reader(writer.sink()).and_then(|read| self.inline(read, pending.length, pending.from, self.threads, false)));
        match image {
            Ok(image) => self.install(writer, image),
            Err(error) => {
                writer.file().unlay();
                self.outcomes.push(Outcome::Failed(error.to_string()));
                Ok(())
            }
        }
    }

    fn finish(&self, job: Job) -> io::Result<Image> {
        job.urgent.store(true, Ordering::Release);
        self.pace.wake();
        job.thread.join().unwrap_or_else(|_| Err(io::Error::other("its thread ended without an image")))
    }

    fn inline(&self, read: Arc<dyn ReadAt + Send + Sync>, length: u64, from: u64, threads: usize, settled: bool) -> io::Result<Image> {
        let (codec, budget, spent, pace) = (self.codec, self.budget, &*self.spent, Arc::clone(&self.pace));
        thread::scope(|scope| {
            scope
                .spawn(move || {
                    let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("compaction"), engine_allocation::labels::Kind::Seal);
                    if !pace.promoted() {
                        pace.background();
                    }
                    let out = (|| {
                        let input = open_at_length(read, length)?;
                        let how = Layout { codec, budget, threads, chains: CHAINS, pace: &|| true, spent: Some(spent) };
                        if settled { layout_settled(&input, from, &how) } else { layout(&input, from, &how) }
                    })();
                    engine_allocation::collect_now();
                    out
                })
                .join()
                .unwrap_or_else(|_| Err(io::Error::other("a compaction's thread ended without an image")))
        })
    }

    fn install<S: Sink + Send>(&mut self, writer: &mut HourWriter<S>, image: Image) -> io::Result<()> {
        let file = writer.file();
        let floor = self.floor;
        let installed = on_own_thread(&self.pace, move || -> io::Result<Option<(Revision, Option<Revision>)>> {
            let Some(revision) = file.install(image)? else { return Ok(None) };
            let settled = file.settle(CHAINS, floor)?;
            Ok(Some((revision, settled)))
        })?;
        writer.rebased();
        match installed {
            Some((revision, settled)) => self.newest = Some(settled.unwrap_or(revision)),
            None => writer.file().unlay(),
        }
        self.outcomes.push(match installed {
            None => Outcome::Dropped,
            Some((revision, None)) => Outcome::Installed { revision, length: revision.length, settled: false },
            Some((_, Some(settled))) => Outcome::Installed { revision: settled, length: settled.length, settled: true },
        });
        Ok(())
    }

    pub fn stop(&mut self) {
        if let Some(Job { thread, urgent, stop }) = self.job.take() {
            stop.store(true, Ordering::Release);
            urgent.store(true, Ordering::Release);
            self.pace.wake();
            let _ = thread.join();
        }
    }

    pub fn taken_up<S: Sink + Send>(&mut self, writer: &mut HourWriter<S>) -> io::Result<()> {
        let file = writer.file();
        let floor = self.floor;
        let settled = on_own_thread(&self.pace, move || file.settle(CHAINS, floor))?;
        writer.rebased();
        if let Some(revision) = settled {
            self.newest = Some(revision);
            self.outcomes.push(Outcome::Installed { revision, length: revision.length, settled: true });
        }
        Ok(())
    }

    pub fn end<S: Sink + Send>(&mut self, writer: &mut HourWriter<S>, reader: &Reader<S>) -> io::Result<()> {
        if let Some((revision, published)) = self.unpublished.take()
            && revision == writer.file().revision()
        {
            self.stop();
            let file = writer.file();
            on_own_thread(&self.pace, move || file.unlay_unpublished(published))?;
        }
        if !self.on || !writer.file().at_rest() {
            self.stop();
            return Ok(());
        }
        let mut had_pending = false;
        if let Some(pending) = writer.file().pending()? {
            if self.job.is_some() && pending.length == writer.sink().len() {
                self.install_pending(writer, reader)?;
            } else {
                self.stop();
                writer.file().unlay();
                had_pending = true;
            }
        }
        self.stop();
        self.taken_up(writer)?;
        for _ in 0..2 {
            let settled = writer.file().settled()?;
            if !had_pending
                && settled.moving.is_none()
                && settled.revision == writer.file().revision()
                && settled.hours == writer.file().hours()
            {
                return Ok(());
            }
            let length = writer.sink().len();
            let settled_from = settled.from(false).max(self.floor);
            let from = if length.saturating_sub(settled_from) <= self.budget {
                settled_from
            } else {
                settled.from(true).max(self.floor)
            };
            if from >= length {
                return Ok(());
            }
            let end_threads = std::thread::available_parallelism()
                .map_or(self.threads, usize::from)
                .div_ceil(2)
                .clamp(self.threads.max(1), 8);
            let image = self.inline(reader(writer.sink())?, length, from, end_threads, true)?;
            self.install(writer, image)?;
            had_pending = false;
        }
        Ok(())
    }
}

impl Drop for Cycles {
    fn drop(&mut self) {
        self.stop();
    }
}

fn on_own_thread<T: Send>(pace: &Arc<dyn Pace>, work: impl FnOnce() -> io::Result<T> + Send) -> io::Result<T> {
    let pace = Arc::clone(pace);
    let out = thread::scope(|scope| {
        scope
            .spawn(move || {
                let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("cycle_own"), engine_allocation::labels::Kind::Seal);
                if !pace.promoted() {
                    pace.background();
                }
                let result = work();
                engine_allocation::collect_now();
                result
            })
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("a compaction's step ended without an outcome")))
    });
    engine_allocation::collect_now();
    out
}

fn open_at_length(read: Arc<dyn ReadAt + Send + Sync>, length: u64) -> io::Result<RecordingFile> {
    let held = RecordingFile::open(Arc::new(Cut { read, length }))?;
    if held.revision().length != length {
        return Err(io::Error::other("the recording's newest revision is not the one its compaction began from"));
    }
    Ok(held)
}
struct Cut {
    read: Arc<dyn ReadAt + Send + Sync>,
    length: u64,
}

impl ReadAt for Cut {
    fn len(&self) -> io::Result<u64> {
        Ok(self.length)
    }

    fn read_at(&self, at: u64, out: &mut [u8]) -> io::Result<()> {
        if at.checked_add(out.len() as u64).is_none_or(|end| end > self.length) {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
        }
        self.read.read_at(at, out)
    }
}
