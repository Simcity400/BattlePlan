use std::fmt;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use recording_format::writer::cycle::{Image, Layout, Spent, layout};
use recording_format::{Codec, ReadAt, RecordingFile, Revision, Sink};

use crate::records::RECORDS;
use crate::writer::HourWriter;

pub const CYCLE_HOURS: u64 = 7 * 24;

pub const TAIL_BUDGET: u64 = 8 << 20;

pub const THREADS: usize = 4;

pub const CHAINS: &[&str] = &[RECORDS];

pub trait Pace: Send + Sync {
    fn background(&self) {}

    fn wake(&self) {}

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
    Inline { after: u32 },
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

enum Job {
    Running { started: u64, thread: thread::JoinHandle<io::Result<Image>>, urgent: Arc<AtomicBool>, stop: Arc<AtomicBool> },
    Ready { image: Box<Image>, wait: u32 },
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
    spent: Arc<Spent>,
    outcomes: Vec<Outcome>,
    newest: Option<Revision>,
    on: bool,
}

impl Cycles {
    pub fn new(codec: Codec) -> Cycles {
        Cycles { codec, every: CYCLE_HOURS, budget: TAIL_BUDGET, threads: THREADS, timing: Timing::Background, pace: Arc::new(Open), floor: 0, job: None, spent: Arc::default(), outcomes: Vec::new(), newest: None, on: true }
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

    pub fn take_outcomes(&mut self) -> Vec<Outcome> {
        std::mem::take(&mut self.outcomes)
    }

    pub fn at_commit<S: Sink + Send>(&mut self, writer: &mut HourWriter<S>, reader: &Reader<S>) -> io::Result<()> {
        if !self.on || !writer.file().at_rest() {
            return Ok(());
        }
        let hours = writer.file().hours();
        let mut overdue = false;
        match self.job.take() {
            Some(Job::Ready { image, wait }) if wait > 0 => {
                self.job = Some(Job::Ready { image, wait: wait - 1 });
                return Ok(());
            }
            Some(Job::Ready { image, .. }) => return self.install(writer, *image),
            Some(Job::Running { started, thread, urgent, stop }) => {
                if thread.is_finished() {
                    return match thread.join() {
                        Ok(Ok(image)) => self.install(writer, image),
                        Ok(Err(error)) => {
                            self.outcomes.push(Outcome::Failed(error.to_string()));
                            Ok(())
                        }
                        Err(_) => {
                            self.outcomes.push(Outcome::Failed("its thread ended without an image".to_owned()));
                            Ok(())
                        }
                    };
                }
                if hours.saturating_sub(started) < self.every {
                    self.job = Some(Job::Running { started, thread, urgent, stop });
                    return Ok(());
                }
                stop.store(true, Ordering::Release);
                urgent.store(true, Ordering::Release);
                self.pace.wake();
                let _ = thread.join();
                overdue = true;
            }
            None => {}
        }        let settled = writer.file().settled()?;
        if !overdue && hours.saturating_sub(settled.hours) < self.every {
            return Ok(());
        }
        let length = writer.sink().len();
        let from = settled.from(false).max(self.floor);
        if from >= length {
            return Ok(());
        }
        let read = reader(writer.sink())?;
        let timing = if overdue { Timing::Inline { after: 0 } } else { self.timing };
        match timing {
            Timing::Inline { after } => {
                let image = self.inline(read, length, from, 1)?;
                if after == 0 {
                    self.install(writer, image)
                } else {
                    self.job = Some(Job::Ready { image: Box::new(image), wait: after - 1 });
                    Ok(())
                }
            }
            Timing::Background => {
                let (urgent, stop) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
                let (pace, spent, codec, budget) = (Arc::clone(&self.pace), Arc::clone(&self.spent), self.codec, self.budget);
                let (waiting, stopping) = (Arc::clone(&urgent), Arc::clone(&stop));
                let thread = thread::Builder::new().name("recording compaction".to_owned()).spawn(move || {
                    pace.background();
                    let input = open_at_length(read, length)?;
                    let go_on = || !stopping.load(Ordering::Acquire) && pace.wait(&waiting) && !stopping.load(Ordering::Acquire);
                    layout(&input, from, &Layout { codec, budget, threads: 1, chains: CHAINS, pace: &go_on, spent: Some(&spent) })
                })?;
                self.job = Some(Job::Running { started: hours, thread, urgent, stop });
                Ok(())
            }
        }
    }

    fn inline(&self, read: Arc<dyn ReadAt + Send + Sync>, length: u64, from: u64, threads: usize) -> io::Result<Image> {
        let (codec, budget, spent) = (self.codec, self.budget, &*self.spent);
        thread::scope(|scope| {
            scope
                .spawn(move || {
                    let input = open_at_length(read, length)?;
                    layout(&input, from, &Layout { codec, budget, threads, chains: CHAINS, pace: &|| true, spent: Some(spent) })
                })
                .join()
                .unwrap_or_else(|_| Err(io::Error::other("a compaction's thread ended without an image")))
        })
    }

    fn install<S: Sink + Send>(&mut self, writer: &mut HourWriter<S>, image: Image) -> io::Result<()> {
        let file = writer.file();
        let installed = thread::scope(|scope| {
            scope
                .spawn(move || -> io::Result<Option<(Revision, Option<Revision>)>> {
                    let Some(revision) = file.install(image)? else { return Ok(None) };
                    let settled = file.settle(CHAINS)?;
                    Ok(Some((revision, settled)))
                })
                .join()
                .unwrap_or_else(|_| Err(io::Error::other("a compaction's install ended without an outcome")))
        })?;
        writer.rebased();
        if let Some((revision, settled)) = installed {
            self.newest = Some(settled.unwrap_or(revision));
        }
        self.outcomes.push(match installed {
            None => Outcome::Dropped,
            Some((revision, None)) => Outcome::Installed { revision, length: revision.length, settled: false },
            Some((_, Some(settled))) => Outcome::Installed { revision: settled, length: settled.length, settled: true },
        });
        Ok(())
    }

    pub fn stop(&mut self) {
        match self.job.take() {
            Some(Job::Running { thread, urgent, stop, .. }) => {
                stop.store(true, Ordering::Release);
                urgent.store(true, Ordering::Release);
                self.pace.wake();
                let _ = thread.join();
            }
            Some(Job::Ready { .. }) | None => {}
        }
    }

    pub fn taken_up<S: Sink + Send>(&mut self, writer: &mut HourWriter<S>) -> io::Result<()> {
        let file = writer.file();
        let settled = thread::scope(|scope| scope.spawn(move || file.settle(CHAINS)).join().unwrap_or_else(|_| Err(io::Error::other("a compaction's move ended without an outcome"))))?;
        writer.rebased();
        if let Some(revision) = settled {
            self.newest = Some(revision);
            self.outcomes.push(Outcome::Installed { revision, length: revision.length, settled: true });
        }
        Ok(())
    }

    pub fn end<S: Sink + Send>(&mut self, writer: &mut HourWriter<S>, reader: &Reader<S>) -> io::Result<()> {
        self.stop();
        if !self.on || !writer.file().at_rest() {
            return Ok(());
        }
        self.taken_up(writer)?;
        let settled = writer.file().settled()?;
        if settled.moving.is_none() && settled.revision == writer.file().revision() {
            return Ok(());
        }
        let length = writer.sink().len();
        let from = settled.from(true).max(self.floor);
        if from >= length {
            return Ok(());
        }
        let image = self.inline(reader(writer.sink())?, length, from, self.threads)?;
        self.install(writer, image)
    }
}

impl Drop for Cycles {
    fn drop(&mut self) {
        self.stop();
    }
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
