use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;

use recording_format::writer::compact::{self as layout, Compaction, NamedCopy, STOPPED};
use recording_format::{CloseRules, Codec, Extent, FileSink, FileWriter, ReadAt, RecordingFile, Refused, Revision, Root, Sink};

use crate::records::{self, RECORDS};

pub const TEMPORARY: &str = "compacting";

pub const THREADS: usize = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Compacting {
    pub codec: Codec,
    pub rules: CloseRules,
    pub threads: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    After(Option<Revision>),
    Earliest(Option<Revision>),
}

impl Start {
    fn base(self, input: &RecordingFile) -> Result<Option<Revision>, Refused> {
        match self {
            Start::After(kept) => layout::base(input, kept),
            Start::Earliest(kept) => Ok([layout::base(input, kept)?, layout::compacted_through(input)?].into_iter().flatten().max_by_key(|revision| revision.length)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Nothing,
    Compacted { before: u64, after: u64, revision: Revision },
    HeldOpen(String),
    DiskFull(String),
    Stopped,
    Refused(String),
    Failed(String),
}

impl fmt::Display for Outcome {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Outcome::Nothing => out.write_str("compaction: nothing to compact"),
            Outcome::Compacted { before, after, .. } => write!(out, "compaction: {after} bytes, from {before}"),
            Outcome::HeldOpen(why) => write!(out, "compaction abandoned, the recording is held open by another program ({why}); it is tried again when the next run ends"),
            Outcome::DiskFull(why) => write!(out, "compaction abandoned, too little free disk for its copy ({why}); it is tried again when the next run ends"),
            Outcome::Stopped => out.write_str("compaction abandoned, the recorder was asked to stop; it is tried again when the next run ends"),
            Outcome::Refused(why) => write!(out, "compaction abandoned, the recording holds what it does not take ({why}); the recording is left as it is"),
            Outcome::Failed(why) => write!(out, "compaction abandoned ({why}); it is tried again when the next run ends"),
        }
    }
}

#[derive(Default)]
struct Relink {
    copy: NamedCopy,
    records: Option<u64>,
}

impl Relink {
    fn write<S: Sink>(&mut self, out: &mut FileWriter<S>, input: &RecordingFile, root: &Root, base: u64) -> io::Result<()> {
        for (name, extent) in &root.named {
            if name == RECORDS {
                self.records(out, input, *extent, base)?;
            } else {
                self.copy.copy(out, input, name, *extent, base)?;
            }
        }
        Ok(())
    }

    fn records<S: Sink>(&mut self, out: &mut FileWriter<S>, input: &RecordingFile, extent: Extent, base: u64) -> io::Result<()> {
        if extent.offset < base || self.records == Some(extent.offset) {
            return Ok(());
        }
        let done = self.records;
        for chunk in records::chain_after(input, extent, |link| link.offset < base || Some(link.offset) == done)? {
            records::append(out, &chunk)?;
        }
        self.records = Some(extent.offset);
        Ok(())
    }
}

pub fn compact_into<S: Sink>(input: &RecordingFile, base: Option<Revision>, sink: S, how: &Compacting, stop: &dyn Fn() -> bool) -> io::Result<Option<(S, Revision)>> {
    let compaction = Compaction { codec: how.codec, rules: how.rules, threads: how.threads, stop, resident: None };
    let mut relink = Relink::default();
    let mut named = |out: &mut FileWriter<S>, input: &RecordingFile, root: &Root, base: u64| relink.write(out, input, root, base);
    Ok(layout::compact(input, base, sink, &compaction, &mut named)?.map(|(writer, revision)| (writer.into_sink(), revision)))
}

pub fn temporary(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".");
    name.push(TEMPORARY);
    PathBuf::from(name)
}

fn removed(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn guarded(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const SHARE_READ: u32 = 1;
        const SHARE_DELETE: u32 = 4;
        options.share_mode(SHARE_READ | SHARE_DELETE);
    }
    let file = options.open(path)?;
    #[cfg(unix)]
    match file.try_lock() {
        Ok(()) => {}
        Err(fs::TryLockError::WouldBlock) => return Err(io::Error::new(io::ErrorKind::ResourceBusy, "another writer has the recording open")),
        Err(fs::TryLockError::Error(error)) => return Err(error),
    }
    Ok(file)
}

fn held_open(error: &io::Error) -> bool {
    const SHARING_VIOLATION: i32 = 32;
    const LOCK_VIOLATION: i32 = 33;
    matches!(error.kind(), io::ErrorKind::PermissionDenied | io::ErrorKind::ResourceBusy)
        || cfg!(windows) && matches!(error.raw_os_error(), Some(SHARING_VIOLATION | LOCK_VIOLATION))
}

fn written(error: io::Error) -> Outcome {
    match error.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Outcome::DiskFull(error.to_string()),
        io::ErrorKind::Interrupted if error.to_string() == STOPPED => Outcome::Stopped,
        io::ErrorKind::InvalidData => Outcome::Refused(error.to_string()),
        _ => Outcome::Failed(error.to_string()),
    }
}

fn verify(temporary: &Path, revision: Revision, input: &RecordingFile) -> io::Result<()> {
    let read: Arc<dyn ReadAt + Send + Sync> = Arc::new(fs::File::open(temporary)?);
    let output = RecordingFile::open(read)?;
    let differs = |what: &str| io::Error::other(format!("its copy differs from the recording in {what}"));
    if output.revision() != revision {
        return Err(differs("its last revision"));
    }
    let runs = |file: &RecordingFile| file.runs().iter().map(|run| (run.run, run.first, run.through)).collect::<Vec<_>>();
    if runs(&output) != runs(input) {
        return Err(differs("its runs"));
    }
    for run in output.runs() {
        output.run_dir(run.run)?;
    }
    let (made, held) = (output.root(), input.root());
    let names = |root: &Root| (root.facts.iter().map(|fact| (fact.name.clone(), fact.format)).collect::<Vec<_>>(), root.named.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>());
    if names(made) != names(held) || made.forms != held.forms {
        return Err(differs("its facts, named sections or forms"));
    }
    Ok(())
}

pub struct Running {
    outcome: Option<Outcome>,
    told: Option<mpsc::Receiver<Outcome>>,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Running {
    pub fn finished(outcome: Outcome) -> Running {
        Running { outcome: Some(outcome), told: None, stop: Arc::default(), thread: None }
    }

    fn settle(&mut self, told: Result<Outcome, mpsc::RecvError>) {
        self.outcome = Some(told.unwrap_or_else(|_| Outcome::Failed("its thread ended without an outcome".to_owned())));
        self.told = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }

    pub fn poll(&mut self) -> Option<&Outcome> {
        if self.outcome.is_none()
            && let Some(told) = &self.told
        {
            match told.try_recv() {
                Ok(outcome) => self.settle(Ok(outcome)),
                Err(mpsc::TryRecvError::Disconnected) => self.settle(Err(mpsc::RecvError)),
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        self.outcome.as_ref()
    }

    pub fn wait(mut self) -> Outcome {
        if self.outcome.is_none()
            && let Some(told) = self.told.take()
        {
            self.settle(told.recv());
        }
        self.outcome.take().unwrap_or_else(|| Outcome::Failed("its outcome was taken".to_owned()))
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = &self.thread {
            thread.thread().unpark();
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub fn spawn(path: &Path, start: Start, how: &Compacting) -> Running {
    spawn_with(path, start, how, Arc::default(), copy_file, synced)
}

pub fn spawn_with<S: Sink + 'static>(
    path: &Path,
    start: Start,
    how: &Compacting,
    stop: Arc<AtomicBool>,
    create: impl FnOnce(&Path) -> io::Result<S> + Send + 'static,
    finish: impl FnOnce(S) -> io::Result<()> + Send + 'static,
) -> Running {
    let (tell, told) = mpsc::channel();
    let (path, how, stopping) = (path.to_owned(), *how, Arc::clone(&stop));
    let spawned = thread::Builder::new().name("compaction".to_owned()).spawn(move || {
        let outcome = compact_path_from(&path, start, &how, &|| stopping.load(Ordering::Acquire), create, finish);
        let _ = tell.send(outcome);
    });
    match spawned {
        Ok(thread) => Running { outcome: None, told: Some(told), stop, thread: Some(thread) },
        Err(error) => Running::finished(Outcome::Failed(format!("its thread did not start: {error}"))),
    }
}

pub fn copy_file(temporary: &Path) -> io::Result<FileSink> {
    FileSink::new(fs::OpenOptions::new().read(true).write(true).create_new(true).open(temporary)?)
}

pub fn synced(sink: FileSink) -> io::Result<()> {
    sink.into_inner().sync_all()
}

pub fn compact_path(path: &Path, kept: Option<Revision>, how: &Compacting, stop: &dyn Fn() -> bool) -> Outcome {
    compact_path_with(path, kept, how, stop, copy_file, synced)
}

pub fn compact_path_with<S: Sink>(
    path: &Path,
    kept: Option<Revision>,
    how: &Compacting,
    stop: &dyn Fn() -> bool,
    create: impl FnOnce(&Path) -> io::Result<S>,
    finish: impl FnOnce(S) -> io::Result<()>,
) -> Outcome {
    compact_path_from(path, Start::After(kept), how, stop, create, finish)
}

pub fn compact_path_from<S: Sink>(
    path: &Path,
    start: Start,
    how: &Compacting,
    stop: &dyn Fn() -> bool,
    create: impl FnOnce(&Path) -> io::Result<S>,
    finish: impl FnOnce(S) -> io::Result<()>,
) -> Outcome {
    let temporary = temporary(path);
    if let Err(error) = removed(&temporary) {
        return Outcome::Failed(format!("an earlier copy {} could not be removed: {error}", temporary.display()));
    }
    let outcome = attempt(path, &temporary, start, how, stop, create, finish);
    if !matches!(outcome, Outcome::Compacted { .. }) {
        let _ = removed(&temporary);
    }
    outcome
}

fn attempt<S: Sink>(
    path: &Path,
    temporary: &Path,
    start: Start,
    how: &Compacting,
    stop: &dyn Fn() -> bool,
    create: impl FnOnce(&Path) -> io::Result<S>,
    finish: impl FnOnce(S) -> io::Result<()>,
) -> Outcome {
    let guard = match guarded(path) {
        Ok(file) => file,
        Err(error) if held_open(&error) => return Outcome::HeldOpen(error.to_string()),
        Err(error) => return Outcome::Failed(error.to_string()),
    };
    let read: Arc<dyn ReadAt + Send + Sync> = Arc::new(guard);
    let before = match read.len() {
        Ok(length) => length,
        Err(error) => return Outcome::Failed(error.to_string()),
    };
    let input = match RecordingFile::open(Arc::clone(&read)) {
        Ok(input) => input,
        Err(refused) => return Outcome::Refused(refused.to_string()),
    };
    let base = match start.base(&input) {
        Ok(base) => base,
        Err(refused) => return Outcome::Refused(refused.to_string()),
    };
    let sink = match create(temporary) {
        Ok(sink) => sink,
        Err(error) => return written(error),
    };
    let (sink, revision) = match compact_into(&input, base, sink, how, stop) {
        Ok(Some(done)) => done,
        Ok(None) => return Outcome::Nothing,
        Err(error) => return written(error),
    };
    if let Err(error) = finish(sink) {
        return written(error);
    }
    if let Err(error) = verify(temporary, revision, &input) {
        return Outcome::Failed(error.to_string());
    }
    if stop() {
        return Outcome::Stopped;
    }
    match read.len() {
        Ok(length) if length == before => {}
        Ok(_) => return Outcome::Failed("the recording grew while it was compacted".to_owned()),
        Err(error) => return Outcome::Failed(error.to_string()),
    }
    if !fs::metadata(path).is_ok_and(|named| named.len() == before) {
        return Outcome::Failed("the recording was removed or replaced while it was compacted".to_owned());
    }
    if let Err(error) = fs::rename(temporary, path) {
        return if held_open(&error) { Outcome::HeldOpen(error.to_string()) } else { Outcome::Failed(error.to_string()) };
    }
    drop(input);
    drop(read);
    #[cfg(unix)]
    if let Some(folder) = path.parent()
        && let Ok(folder) = fs::File::open(folder)
    {
        let _ = folder.sync_all();
    }
    Outcome::Compacted { before, after: revision.length, revision }
}
