use crate::{
    CacheKey, Codec, Cursor, Error, FORMAT_VERSION, Span, Writer,
    sys::{self, Lock, Stat},
};
use std::{
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Eviction {
    pub kept_bytes: u64,
    pub removed_files: u32,
    pub removed_bytes: u64,
    pub busy_files: u32,
    pub gone_files: u32,
}

#[derive(Clone, Debug)]
pub struct Cache {
    dir: PathBuf,
    budget: u64,
}

impl Cache {
    pub fn new(root: impl AsRef<Path>, budget: u64) -> io::Result<Self> {
        let dir = root.as_ref().join("timelines").join(format!("v{FORMAT_VERSION}"));
        fs::create_dir_all(&dir)?;
        Ok(Self { dir, budget })
    }

    pub fn path(&self, key: &CacheKey) -> PathBuf {
        self.dir.join(key.recording_dir()).join(key.file_name())
    }

    pub fn open<C: Codec>(&self, key: &CacheKey, span: Span, codec: C) -> Result<Option<Cursor<C>>, Error> {
        let path = self.path(key);
        match Cursor::open(&path, key, span, codec) {
            Ok(cursor) => {
                touch(&path);
                Ok(Some(cursor))
            }
            Err(Error::Io(error)) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(Error::InUse | Error::ForeignKey | Error::Mismatch(_) | Error::Corrupt(_) | Error::Codec(_)) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn writer<C: Codec>(
        &self,
        key: &CacheKey,
        span: Span,
        codec: impl Fn() -> C,
        initial: impl FnOnce() -> C::State,
    ) -> Result<Writer<C>, Error> {
        let path = self.path(key);
        let mut initial = Some(initial);
        let mut state = None;
        for _ in 0..4 {
            let diagnosed = match Writer::resume_held(&path, key, codec()) {
                Ok(writer) if writer.span() == span => return Ok(writer),
                Ok(writer) => Some(writer.into_file()),
                Err((Error::ForeignKey | Error::Mismatch(_) | Error::Corrupt(_) | Error::Codec(_), held)) => held,
                Err((Error::Io(error), _)) if error.kind() == io::ErrorKind::NotFound => None,
                Err((error, _)) => return Err(error),
            };
            if let Some(file) = diagnosed {
                match remove_locked(&path, file, None)? {
                    Removal::Removed => {}
                    Removal::Gone => continue,
                    Removal::Kept(busy) => return Err(busy),
                }
            }
            fs::create_dir_all(path.parent().ok_or(Error::Mismatch("cache path"))?)?;
            let state = state.get_or_insert_with(|| (initial.take().expect("the initial state is made once"))());
            match Writer::create(&path, key, span, codec(), state) {
                Err(Error::Exists) => {}
                created => return created,
            }
        }
        Err(Error::InUse)
    }

    pub fn discard(&self, key: &CacheKey) -> io::Result<bool> {
        Ok(!matches!(remove_unused(&self.path(key))?, Removal::Kept(_)))
    }

    pub fn usage(&self) -> io::Result<u64> {
        Ok(self.files()?.iter().map(|file| file.stat.len).sum())
    }

    pub fn evict(&self) -> io::Result<Eviction> {
        let mut files = self.files()?;
        files.sort_by_key(|file| (!file.temporary, file.stat.modified));
        let mut total: u64 = files.iter().map(|file| file.stat.len).sum();
        let mut report = Eviction::default();
        for file in &files {
            if !file.temporary && total <= self.budget {
                break;
            }
            #[cfg(test)]
            sys::pause(&file.path);
            let removal = match open_for_removal(&file.path)? {
                Some(held) => finish_removal(&file.path, held, Some(&file.stat))?,
                None => Removal::Gone,
            };
            match removal {
                Removal::Removed => {
                    total -= file.stat.len;
                    report.removed_files += 1;
                    report.removed_bytes += file.stat.len;
                }
                Removal::Gone => {
                    total -= file.stat.len;
                    report.gone_files += 1;
                }
                Removal::Kept(_) => report.busy_files += 1,
            }
        }
        report.kept_bytes = total;
        Ok(report)
    }

    fn files(&self) -> io::Result<Vec<CachedFile>> {
        let mut files = Vec::new();
        for recording in fs::read_dir(&self.dir)? {
            let recording = recording?;
            if !recording.file_type()?.is_dir() {
                continue;
            }
            let entries = match fs::read_dir(recording.path()) {
                Ok(entries) => entries,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            for entry in entries {
                let entry = entry?;
                let path = entry.path();
                let name = entry.file_name();
                let name = name.to_string_lossy();
                let temporary = name.ends_with(".tmp");
                if !temporary && !name.ends_with(".bptl") {
                    continue;
                }
                let stat = match sys::stat_path(&path) {
                    Ok(stat) => stat,
                    Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                    Err(error) => return Err(error),
                };
                files.push(CachedFile { path, stat, temporary });
            }
        }
        Ok(files)
    }
}

struct CachedFile {
    path: PathBuf,
    stat: Stat,
    temporary: bool,
}

fn touch(path: &Path) {
    if let Ok(file) = OpenOptions::new().write(true).open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

#[derive(Debug)]
pub(crate) enum Removal {
    Removed,
    Gone,
    Kept(Error),
}

fn remove_unused(path: &Path) -> io::Result<Removal> {
    for _ in 0..4 {
        let Some(file) = open_for_removal(path)? else { return Ok(Removal::Gone) };
        match finish_removal(path, file, None)? {
            Removal::Gone => {}
            removal => return Ok(removal),
        }
    }
    Ok(Removal::Kept(Error::InUse))
}

fn open_for_removal(path: &Path) -> io::Result<Option<File>> {
    match OpenOptions::new().read(true).write(true).open(path) {
        Ok(file) => Ok(Some(file)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn finish_removal(path: &Path, file: File, listed: Option<&Stat>) -> io::Result<Removal> {
    if !sys::try_lock(&file, Lock::Writer, true)? {
        return Ok(Removal::Kept(Error::WriterBusy));
    }
    remove_locked(path, file, listed)
}

pub(crate) fn remove_locked(path: &Path, file: File, listed: Option<&Stat>) -> io::Result<Removal> {
    if !sys::try_lock(&file, Lock::Presence, true)? {
        return Ok(Removal::Kept(Error::ReadersPresent));
    }
    match sys::named(path, &file) {
        Ok(true) => {}
        Ok(false) => return Ok(Removal::Gone),
        Err(Error::Io(error)) => return Err(error),
        Err(busy) => return Ok(Removal::Kept(busy)),
    }
    if let Some(listed) = listed {
        let held = sys::stat(&file)?;
        if held.identity != listed.identity {
            return Ok(Removal::Gone);
        }
        if held != *listed {
            return Ok(Removal::Kept(Error::InUse));
        }
    }
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    drop::<File>(file);
    Ok(Removal::Removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Dir, Raw, key};

    fn bake(path: &Path, through: i32, fill: u8) {
        let span = Span::new(0, 47).expect("span");
        let mut writer = Writer::create(path, &key(), span, Raw, &vec![0]).expect("create");
        for hour in 1..=through {
            writer.append_hour(hour, Some(&vec![fill; hour as usize])).expect("append");
        }
        writer.close().expect("close");
    }

    #[test]
    fn a_remover_never_unlinks_a_file_it_did_not_lock() {
        let dir = Dir::new("remove-race");
        let path = dir.file("t.bptl");
        bake(&path, 5, 1);
        let paused = open_for_removal(&path).expect("open").expect("the old file");
        assert!(matches!(remove_unused(&path).expect("remove"), Removal::Removed));
        let replacement = Writer::create(&path, &key(), Span::new(0, 47).expect("span"), Raw, &vec![2]).expect("a replacement");
        assert!(matches!(finish_removal(&path, paused, None).expect("finish"), Removal::Gone), "the path names another file: start again");
        assert!(path.exists(), "the replacement is still there");
        assert!(matches!(remove_unused(&path).expect("remove"), Removal::Kept(Error::WriterBusy)));
        drop(replacement);
    }

    #[test]
    fn a_resume_never_carries_on_in_a_file_that_was_unlinked() {
        let dir = Dir::new("resume-race");
        let path = dir.file("t.bptl");
        bake(&path, 10, 1);
        let paused = OpenOptions::new().read(true).write(true).open(&path).expect("open");
        assert!(matches!(remove_unused(&path).expect("remove"), Removal::Removed));
        bake(&path, 3, 2);
        assert!(Writer::<Raw>::claim(&path, paused).expect("claim").is_none(), "the path names another file: start again");
        let resumed = Writer::resume(&path, &key(), Raw).expect("resume");
        assert_eq!(resumed.frontier().fine_through, 3, "the replacement, not the unlinked file");
    }

    #[test]
    fn a_replacement_that_reuses_the_diagnosed_identity_survives_the_removal() {
        let dir = Dir::new("diagnosed");
        let path = dir.file("t.bptl");
        bake(&path, 10, 1);
        let len = fs::metadata(&path).expect("metadata").len();
        OpenOptions::new().write(true).open(&path).expect("open").set_len(len - 1).expect("cut");
        sys::REUSED_IDENTITY.set(true);
        let Err((Error::Corrupt(_), Some(held))) = Writer::resume_held(&path, &key(), Raw) else {
            panic!("a cut file is diagnosed as corrupt")
        };
        assert!(matches!(remove_unused(&path).expect("another remover"), Removal::Kept(Error::WriterBusy)));
        assert!(matches!(remove_locked(&path, held, None).expect("remove the diagnosed file"), Removal::Removed));
        bake(&path, 3, 2);
        sys::REUSED_IDENTITY.set(false);
        assert_eq!(Writer::resume(&path, &key(), Raw).expect("the replacement resumes").frontier().fine_through, 3);
    }

    #[test]
    fn eviction_removes_only_the_file_it_listed() {
        let dir = Dir::new("evict-race");
        let cache = Cache::new(&dir.0, 0).expect("cache");
        let path = cache.path(&key());
        fs::create_dir_all(path.parent().expect("parent")).expect("dir");
        bake(&path, 20, 1);
        let (other, replace) = (cache.clone(), path.clone());
        sys::PAUSE.set(Some(Box::new(move |_| {
            assert_eq!(other.evict().expect("another evictor").removed_files, 1);
            bake(&replace, 3, 2);
        })));
        let report = cache.evict().expect("evict");
        assert_eq!((report.removed_files, report.gone_files), (0, 1), "the listed file was already gone");
        assert_eq!(Writer::resume(&path, &key(), Raw).expect("the replacement survives").frontier().fine_through, 3);
    }

    #[test]
    fn a_writer_that_finds_its_file_corrupt_removes_it_and_the_cache_rebuilds() {
        let dir = Dir::new("late-corrupt");
        let cache = Cache::new(&dir.0, u64::MAX).expect("cache");
        let span = Span::new(0, 47).expect("span");
        let mut writer = cache.writer(&key(), span, || Raw, || vec![0; 4]).expect("create");
        writer.append_day(0, Some(&b"first day state".to_vec())).expect("day 0");
        writer.append_day(1, Some(&b"second day state".to_vec())).expect("day 1");
        writer.close().expect("close");
        let path = cache.path(&key());
        let mut bytes = fs::read(&path).expect("read");
        let at = bytes.windows(15).position(|window| window == b"first day state").expect("the day 0 delta");
        bytes[at] = b'F';
        fs::write(&path, &bytes).expect("damage day 0's delta");
        let mut writer = cache.writer(&key(), span, || Raw, || vec![0; 4]).expect("resume");
        assert!(matches!(writer.append_hour(1, Some(&b"first day state".to_vec())), Err(Error::Corrupt(_))));
        writer.remove_file().expect("the writer removes its own file");
        let mut writer = cache.writer(&key(), span, || Raw, || vec![0; 4]).expect("rebuild");
        writer.append_hour(1, Some(&b"first day state".to_vec())).expect("a rebuilt file takes the hour");
    }
}
