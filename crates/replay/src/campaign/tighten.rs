use std::fs::{self, File};
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use recording_format::writer::tighten::Tightener;
use recording_format::{FileSink, FileWriter, RecordingFile};

use super::{file, refresh_lock};

pub struct Original {
    original: same_file::Handle,
    pub file: RecordingFile,
}

impl Original {
    pub fn open(path: &Path) -> io::Result<Self> {
        let read = file::reading(path)?;
        let original = same_file::Handle::from_file(read.try_clone()?)?;
        let file = RecordingFile::open(Arc::new(read))?;
        Ok(Self { original, file })
    }

    pub fn still_recording(&self, path: &Path) -> io::Result<bool> {
        if !self.file.root().open.is_empty() || file::saved_revision(&self.file)? != Some(self.file.revision()) {
            return Ok(true);
        }
        if std::fs::metadata(path).is_ok_and(|meta| meta.permissions().readonly()) {
            return Ok(false);
        }
        match file::open_for_writing(File::options().read(true), path) {
            Ok(_) => Ok(false),
            Err(error) if error.kind() == io::ErrorKind::ResourceBusy => Ok(true),
            Err(_) => Ok(false),
        }
    }

    pub fn still_same(&self, path: &Path) -> bool {
        let Ok(read) = file::reading(path) else { return false };
        let Ok(now) = same_file::Handle::from_file(read) else { return false };
        let Ok(meta) = now.as_file().metadata() else { return false };
        now == self.original && meta.len() == self.file.revision().length && self.file.still_holds()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Already,
    Unfit,
    Done { before: u64, after: u64 },
}

pub fn tighten(path: &Path, stop: &AtomicBool) -> io::Result<Outcome> {
    let source = Original::open(path)?;
    let src = &source.file;
    if src.is_tight() {
        return Ok(Outcome::Already);
    }
    let kept = fs::metadata(path)?;
    if src.runs().is_empty() || src.damaged_roots() > 0 || kept.permissions().readonly() || source.still_recording(path)? {
        return Ok(Outcome::Unfit);
    }
    let packed = path.with_extension("tighten.tmp");
    let file = owned(&packed)?;
    let outcome = write(src, &file, stop).and_then(|()| replace(&source, path, &packed, &file, &kept, stop));
    if outcome.is_err() {
        let _ = fs::remove_file(&packed);
    }
    recording_format::codec::release_thread_scratch();
    outcome
}

fn owned(packed: &Path) -> io::Result<File> {
    let file = File::options().read(true).write(true).create(true).truncate(false).open(packed)?;
    file.try_lock().map_err(|error| match error {
        fs::TryLockError::WouldBlock => io::Error::new(io::ErrorKind::ResourceBusy, "the recording is already being tightened"),
        fs::TryLockError::Error(error) => error,
    })?;
    file.set_len(0)?;
    Ok(file)
}

fn write(src: &RecordingFile, file: &File, stop: &AtomicBool) -> io::Result<()> {
    let mut writer = FileWriter::create(FileSink::new(file.try_clone()?)?)?;
    writer.set_parallel_compression(false);
    let caller = recording_writer::caller_state(src)?;
    recording_writer::copy_all_but_runs(src, &mut writer, caller.as_deref())?;
    let mut go = || !stop.load(Ordering::Acquire);
    let mut tightener = Tightener::new(&mut go)?;
    for run in src.runs() {
        writer.append_tightened_run(src, &src.run_dir(run.run)?, &mut tightener)?;
    }
    writer.mark_tight(src.identity())?;
    writer.finish_rebuilt().map(drop)
}

type BesideRuns = (Vec<Vec<u8>>, Option<Vec<u8>>);

fn beside_runs(file: &RecordingFile) -> io::Result<BesideRuns> {
    Ok((recording_writer::records::read(file).map_err(io::Error::from)?, recording_writer::caller_state(file)?))
}

fn replace(source: &Original, path: &Path, packed: &Path, file: &File, kept: &fs::Metadata, stop: &AtomicBool) -> io::Result<Outcome> {
    let made = RecordingFile::open(Arc::new(file.try_clone()?))?;
    source.file.holds_the_same(&made, &mut || !stop.load(Ordering::Acquire))?;
    if beside_runs(&source.file)? != beside_runs(&made)? {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "the tightened recording differs in its sessions"));
    }
    if let Ok(modified) = kept.modified() {
        file.set_modified(modified)?;
    }
    let after = file.metadata()?.len();
    let _refresh = refresh_lock::acquire(path, Some(stop), || {})?;
    let _writer = file::open_for_writing(File::options().read(true).write(true), path)?;
    if !source.still_same(path) {
        return Err(io::Error::new(io::ErrorKind::ResourceBusy, "the recording changed while it was being tightened"));
    }
    file.unlock()?;
    fs::rename(packed, path)?;
    Ok(Outcome::Done { before: kept.len(), after })
}
