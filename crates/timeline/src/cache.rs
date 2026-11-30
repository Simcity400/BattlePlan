use crate::{
    CacheKey, Codec, Cursor, Error, FORMAT_VERSION, Span, Writer,
    sys::{self, Identity, Lock},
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
            let diagnosed = match Writer::resume_identified(&path, key, codec()) {
                Ok(writer) if writer.span() == span => return Ok(writer),
                Ok(writer) => Some(writer.identity()?),
                Err((Error::ForeignKey | Error::Mismatch(_) | Error::Corrupt(_) | Error::Codec(_), diagnosed)) => diagnosed,
                Err((Error::Io(error), _)) if error.kind() == io::ErrorKind::NotFound => None,
                Err((error, _)) => return Err(error),
            };
            if let Some(identity) = diagnosed {
                match remove_unused(&path, Some(identity))? {
                    Removal::Removed => {}
                    Removal::Replaced => continue,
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
        Ok(matches!(remove_unused(&self.path(key), None)?, Removal::Removed))
    }

    pub fn usage(&self) -> io::Result<u64> {
        Ok(self.files()?.iter().map(|file| file.bytes).sum())
    }

    pub fn evict(&self) -> io::Result<Eviction> {
        let mut files = self.files()?;
        files.sort_by_key(|file| (!file.temporary, file.used));
        let mut total: u64 = files.iter().map(|file| file.bytes).sum();
        let mut report = Eviction::default();
        for file in &files {
            if !file.temporary && total <= self.budget {
                break;
            }
            if matches!(remove_unused(&file.path, None)?, Removal::Removed) {
                total -= file.bytes;
                report.removed_files += 1;
                report.removed_bytes += file.bytes;
            } else {
                report.busy_files += 1;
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
                let Ok(entry) = entry else { continue };
                let path = entry.path();
                let name = entry.file_name();
                let name = name.to_string_lossy();
                let temporary = name.ends_with(".tmp");
                if !temporary && !name.ends_with(".bptl") {
                    continue;
                }
                let Ok(metadata) = entry.metadata() else { continue };
                let used = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                files.push(CachedFile { path, bytes: metadata.len(), used, temporary });
            }
        }
        Ok(files)
    }
}

struct CachedFile {
    path: PathBuf,
    bytes: u64,
    used: SystemTime,
    temporary: bool,
}

fn touch(path: &Path) {
    if let Ok(file) = OpenOptions::new().write(true).open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

#[derive(Debug)]
enum Removal {
    Removed,
    Replaced,
    Kept(Error),
}

fn remove_unused(path: &Path, diagnosed: Option<Identity>) -> io::Result<Removal> {
    for _ in 0..4 {
        let Some(file) = open_for_removal(path)? else { return Ok(Removal::Removed) };
        if let Some(removal) = finish_removal(path, file, diagnosed)? {
            return Ok(removal);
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

fn finish_removal(path: &Path, file: File, diagnosed: Option<Identity>) -> io::Result<Option<Removal>> {
    if !sys::try_lock(&file, Lock::Writer, true)? {
        return Ok(Some(Removal::Kept(Error::WriterBusy)));
    }
    if !sys::try_lock(&file, Lock::Presence, true)? {
        return Ok(Some(Removal::Kept(Error::ReadersPresent)));
    }
    if !sys::named(path, &file)? {
        return Ok(None);
    }
    if diagnosed.is_some_and(|diagnosed| sys::identity(&file).is_ok_and(|identity| identity != diagnosed)) {
        return Ok(Some(Removal::Replaced));
    }
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    drop::<File>(file);
    Ok(Some(Removal::Removed))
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
        assert!(matches!(remove_unused(&path, None).expect("remove"), Removal::Removed));
        let replacement = Writer::create(&path, &key(), Span::new(0, 47).expect("span"), Raw, &vec![2]).expect("a replacement");
        assert!(finish_removal(&path, paused, None).expect("finish").is_none(), "the path names another file: start again");
        assert!(path.exists(), "the replacement is still there");
        assert!(matches!(remove_unused(&path, None).expect("remove"), Removal::Kept(Error::WriterBusy)));
        drop(replacement);
    }

    #[test]
    fn a_resume_never_carries_on_in_a_file_that_was_unlinked() {
        let dir = Dir::new("resume-race");
        let path = dir.file("t.bptl");
        bake(&path, 10, 1);
        let paused = OpenOptions::new().read(true).write(true).open(&path).expect("open");
        assert!(matches!(remove_unused(&path, None).expect("remove"), Removal::Removed));
        bake(&path, 3, 2);
        assert!(Writer::<Raw>::claim(&path, paused).expect("claim").is_none(), "the path names another file: start again");
        let resumed = Writer::resume(&path, &key(), Raw).expect("resume");
        assert_eq!(resumed.frontier().fine_through, 3, "the replacement, not the unlinked file");
    }

    #[test]
    fn removal_takes_only_the_file_that_was_diagnosed() {
        let dir = Dir::new("diagnosed");
        let path = dir.file("t.bptl");
        bake(&path, 10, 1);
        let len = fs::metadata(&path).expect("metadata").len();
        OpenOptions::new().write(true).open(&path).expect("open").set_len(len - 1).expect("cut");
        let Err((Error::Corrupt(_), Some(diagnosed))) = Writer::resume_identified(&path, &key(), Raw) else {
            panic!("a cut file is diagnosed as corrupt")
        };
        assert!(matches!(remove_unused(&path, None).expect("remove"), Removal::Removed));
        bake(&path, 3, 2);
        assert!(matches!(remove_unused(&path, Some(diagnosed)).expect("remove"), Removal::Replaced));
        assert_eq!(Writer::resume(&path, &key(), Raw).expect("the rebuilt file resumes").frontier().fine_through, 3);
    }
}
