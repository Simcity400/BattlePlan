use crate::{
    CacheKey, Codec, Cursor, Error, FORMAT_VERSION, Span, Writer,
    cursor::FOREIGN_KEY,
    sys::{self, Lock},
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
            Err(Error::Mismatch(FOREIGN_KEY)) => {
                remove_unused(&path)?;
                Ok(None)
            }
            Err(Error::InUse | Error::Mismatch(_) | Error::Corrupt(_) | Error::Codec(_)) => Ok(None),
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
        match Writer::resume(&path, key, codec()) {
            Ok(writer) if writer.span() == span => return Ok(writer),
            Ok(writer) => {
                drop(writer);
                if !remove_unused(&path)? {
                    return Err(Error::InUse);
                }
            }
            Err(Error::Io(error)) if error.kind() == io::ErrorKind::NotFound => {}
            Err(Error::Mismatch(_) | Error::Corrupt(_) | Error::Codec(_)) => {
                if !remove_unused(&path)? {
                    return Err(Error::InUse);
                }
            }
            Err(error) => return Err(error),
        }
        fs::create_dir_all(path.parent().ok_or(Error::Mismatch("cache path"))?)?;
        Writer::create(&path, key, span, codec(), &initial())
    }

    pub fn discard(&self, key: &CacheKey) -> io::Result<bool> {
        remove_unused(&self.path(key))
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
            if remove_unused(&file.path)? {
                total -= file.bytes;
                report.removed_files += 1;
                report.removed_bytes += file.bytes;
            } else {
                report.busy_files += 1;
            }
        }
        for recording in fs::read_dir(&self.dir)? {
            let _ = fs::remove_dir(recording?.path());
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
            for entry in fs::read_dir(recording.path())? {
                let entry = entry?;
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

fn remove_unused(path: &Path) -> io::Result<bool> {
    let file = match OpenOptions::new().read(true).write(true).open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(true),
        Err(error) => return Err(error),
    };
    if !sys::try_lock(&file, Lock::Presence, true)? {
        return Ok(false);
    }
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    drop::<File>(file);
    Ok(true)
}
