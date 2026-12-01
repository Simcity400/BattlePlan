use crate::{
    CacheKey, Codec, Cursor, Error, FORMAT_VERSION, Span, StreamCursor, StreamWriter, Writer,
    format::{CREATION_AT, MAGIC},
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
    pub gone_files: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OldFormats {
    pub removed_files: u32,
    pub removed_bytes: u64,
    pub held_files: u32,
    pub in_flight_files: u32,
    pub foreign_files: u32,
    pub kept_bytes: u64,
}

#[derive(Clone, Debug)]
pub struct Cache {
    dir: PathBuf,
    budget: u64,
    old_formats: OldFormats,
}

impl Cache {
    pub fn new(root: impl AsRef<Path>, budget: u64) -> io::Result<Self> {
        let timelines = std::path::absolute(root)?.join("timelines");
        let dir = timelines.join(format!("v{FORMAT_VERSION}"));
        fs::create_dir_all(&dir)?;
        let old_formats = remove_older_formats(&timelines);
        Ok(Self { dir, budget, old_formats })
    }

    pub fn old_formats(&self) -> OldFormats {
        self.old_formats
    }

    pub fn path(&self, key: &CacheKey) -> PathBuf {
        self.dir.join(key.recording_dir()).join(key.file_name())
    }

    pub fn stream_path(&self, key: &CacheKey) -> PathBuf {
        self.dir.join(key.recording_dir()).join(key.stream_file_name())
    }

    pub fn open<C: Codec>(&self, key: &CacheKey, span: Span, codec: C) -> Result<Option<Cursor<C>>, Error> {
        let path = self.path(key);
        found(&path, Cursor::open(&path, key, span, codec))
    }

    pub fn open_stream(&self, key: &CacheKey, span: Span) -> Result<Option<StreamCursor>, Error> {
        let path = self.stream_path(key);
        found(&path, StreamCursor::open(&path, key, span))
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
        acquire(
            &path,
            span,
            || Writer::resume_held(&path, key, codec()).map(|writer| (writer.span(), writer)),
            Writer::into_file,
            || {
                let state = state.get_or_insert_with(|| (initial.take().expect("the initial state is made once"))());
                Writer::create(&path, key, span, codec(), state)
            },
        )
    }

    pub fn stream_writer(&self, key: &CacheKey, span: Span, first: &[u8]) -> Result<StreamWriter, Error> {
        let path = self.stream_path(key);
        acquire(
            &path,
            span,
            || StreamWriter::resume_held(&path, key).map(|writer| (writer.span(), writer)),
            StreamWriter::into_file,
            || StreamWriter::create(&path, key, span, first),
        )
    }

    pub fn discard(&self, key: &CacheKey) -> io::Result<bool> {
        Ok(!matches!(remove_unused(&self.path(key))?, Removal::Kept(_)))
    }

    pub fn discard_stream(&self, key: &CacheKey) -> io::Result<bool> {
        Ok(!matches!(remove_unused(&self.stream_path(key))?, Removal::Kept(_)))
    }

    pub fn usage(&self) -> io::Result<u64> {
        let files = self.files()?;
        Ok(files.iter().filter(|file| !left_over(file, &files)).map(|file| file.listed.len).sum())
    }

    pub fn evict(&self) -> io::Result<Eviction> {
        let mut files = self.files()?;
        files.sort_by_key(|file| (!file.temporary, file.listed.modified));
        let mut total: u64 = files.iter().map(|file| file.listed.len).sum();
        let mut report = Eviction::default();
        for file in &files {
            if !file.temporary && total <= self.budget {
                break;
            }
            if left_over(file, &files) {
                let _ = fs::remove_file(&file.path);
                total -= file.listed.len;
                continue;
            }
            #[cfg(test)]
            sys::pause(&file.path);
            let removal = match open_for_removal(&file.path)? {
                Some(held) => finish_removal(&file.path, held, Some(&file.listed))?,
                None => Removal::Gone,
            };
            match removal {
                Removal::Removed => {
                    total -= file.listed.len;
                    report.removed_files += 1;
                    report.removed_bytes += file.listed.len;
                }
                Removal::Gone => {
                    total -= file.listed.len;
                    report.gone_files += 1;
                }
                Removal::Changed(len) => {
                    total = total - file.listed.len + len;
                    report.busy_files += 1;
                }
                Removal::Kept(_) => {
                    if let Ok(now) = fs::metadata(&file.path) {
                        total = total - file.listed.len + now.len();
                    }
                    report.busy_files += 1;
                }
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
                let listed = match File::open(&path).and_then(|file| Listed::of(&file)) {
                    Ok(listed) => listed,
                    Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                    Err(error) => return Err(error),
                };
                files.push(CachedFile { path, listed, temporary });
            }
        }
        Ok(files)
    }
}

fn entries(dir: &Path) -> Vec<fs::DirEntry> {
    fs::read_dir(dir).map(|entries| entries.filter_map(Result::ok).collect()).unwrap_or_default()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Found {
    Timeline,
    Manifest,
    InFlight,
    Foreign,
}

fn digits(text: &str, hex: bool) -> bool {
    !text.is_empty() && text.bytes().all(|byte| if hex { byte.is_ascii_hexdigit() } else { byte.is_ascii_digit() })
}

fn creation_stamp(text: &str) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    matches!(parts[..], [pid, stamp, count] if digits(pid, false) && digits(stamp, true) && digits(count, false))
}

fn reads_as_timeline(path: &Path, version: u32) -> bool {
    let mut head = [0u8; 12];
    File::open(path).and_then(|file| sys::read_exact_at(&file, &mut head, 0)).is_ok()
        && head[..8] == MAGIC
        && u32::from_le_bytes([head[8], head[9], head[10], head[11]]) == version
}

fn classify(path: &Path, name: &str, version: u32) -> Found {
    if let Some(stem) = name.strip_suffix(".tmp") {
        let created = stem.rsplit_once('.').is_some_and(|(base, stamp)| base.ends_with(".bptl") && creation_stamp(stamp));
        return match (created, created && reads_as_timeline(path, version)) {
            (true, true) => Found::Timeline,
            (true, false) => Found::InFlight,
            _ => Found::Foreign,
        };
    }
    if name.ends_with(".bptl") {
        return if reads_as_timeline(path, version) { Found::Timeline } else { Found::Foreign };
    }
    let manifest = |name: &str| name.strip_prefix("branch-").is_some_and(|branch| digits(branch, false));
    if let Some(stem) = name.strip_suffix(".manifest-tmp") {
        let published = stem.rsplit_once('.').is_some_and(|(branch, stamp)| manifest(branch) && creation_stamp(stamp));
        return if published { Found::InFlight } else { Found::Foreign };
    }
    let text = name.strip_suffix(".manifest").is_some_and(manifest) && fs::read(path).is_ok_and(|bytes| bytes.starts_with(b"identity="));
    if text { Found::Manifest } else { Found::Foreign }
}

fn remove_older_formats(timelines: &Path) -> OldFormats {
    let mut report = OldFormats::default();
    for format in entries(timelines) {
        let name = format.file_name().to_string_lossy().into_owned();
        let Some(version) = name.strip_prefix('v').filter(|number| digits(number, false)).and_then(|number| number.parse::<u32>().ok()) else {
            continue;
        };
        if format!("v{version}") != name || version >= FORMAT_VERSION || !format.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        for recording in entries(&format.path()) {
            if !recording.file_type().is_ok_and(|kind| kind.is_dir()) {
                report.foreign_files += 1;
                continue;
            }
            let (mut held, mut in_flight, mut manifests) = (false, false, Vec::new());
            for file in entries(&recording.path()) {
                let (path, name) = (file.path(), file.file_name().to_string_lossy().into_owned());
                let len = fs::metadata(&path).map_or(0, |metadata| metadata.len());
                let found = if file.file_type().is_ok_and(|kind| kind.is_file()) { classify(&path, &name, version) } else { Found::Foreign };
                match found {
                    Found::Timeline => {
                        let removal = match open_for_removal(&path) {
                            Ok(Some(open)) => finish_removal(&path, open, None),
                            Ok(None) => Ok(Removal::Gone),
                            Err(error) => Err(error),
                        };
                        match removal {
                            Ok(Removal::Removed) => (report.removed_files, report.removed_bytes) = (report.removed_files + 1, report.removed_bytes + len),
                            Ok(Removal::Gone) => {}
                            Ok(Removal::Kept(_) | Removal::Changed(_)) | Err(_) => {
                                held = true;
                                (report.held_files, report.kept_bytes) = (report.held_files + 1, report.kept_bytes + len);
                            }
                        }
                    }
                    Found::Manifest => manifests.push((path, len)),
                    Found::InFlight => {
                        in_flight = true;
                        (report.in_flight_files, report.kept_bytes) = (report.in_flight_files + 1, report.kept_bytes + len);
                    }
                    Found::Foreign => (report.foreign_files, report.kept_bytes) = (report.foreign_files + 1, report.kept_bytes + len),
                }
            }
            for (path, len) in manifests {
                if !held && !in_flight && fs::remove_file(&path).is_ok() {
                    (report.removed_files, report.removed_bytes) = (report.removed_files + 1, report.removed_bytes + len);
                } else if in_flight {
                    (report.in_flight_files, report.kept_bytes) = (report.in_flight_files + 1, report.kept_bytes + len);
                } else {
                    (report.held_files, report.kept_bytes) = (report.held_files + 1, report.kept_bytes + len);
                }
            }
            let _ = fs::remove_dir(recording.path());
        }
        let _ = fs::remove_dir(format.path());
    }
    report
}

fn found<T>(path: &Path, opened: Result<T, Error>) -> Result<Option<T>, Error> {
    match opened {
        Ok(cursor) => {
            touch(path);
            Ok(Some(cursor))
        }
        Err(Error::Io(error)) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(Error::InUse | Error::ForeignKey | Error::Mismatch(_) | Error::Corrupt(_) | Error::Codec(_)) => Ok(None),
        Err(error) => Err(error),
    }
}

fn acquire<W>(
    path: &Path,
    span: Span,
    mut resume: impl FnMut() -> Result<(Span, W), (Error, Option<File>)>,
    into_file: impl Fn(W) -> File,
    mut create: impl FnMut() -> Result<W, Error>,
) -> Result<W, Error> {
    for _ in 0..4 {
        let diagnosed = match resume() {
            Ok((held, writer)) if held == span => return Ok(writer),
            Ok((_, writer)) => Some(into_file(writer)),
            Err((Error::ForeignKey | Error::Mismatch(_) | Error::Corrupt(_) | Error::Codec(_), held)) => held,
            Err((Error::Io(error), _)) if error.kind() == io::ErrorKind::NotFound => None,
            Err((error, _)) => return Err(error),
        };
        if let Some(file) = diagnosed {
            match remove_locked(path, file, None)? {
                Removal::Removed => {}
                Removal::Kept(busy) => return Err(busy),
                Removal::Gone | Removal::Changed(_) => continue,
            }
        }
        fs::create_dir_all(path.parent().ok_or(Error::Mismatch("cache path"))?)?;
        match create() {
            Err(Error::Exists) => {}
            created => return created,
        }
    }
    Err(Error::InUse)
}

struct CachedFile {
    path: PathBuf,
    listed: Listed,
    temporary: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Listed {
    creation: Option<u64>,
    len: u64,
    modified: SystemTime,
}

impl Listed {
    fn of(file: &File) -> io::Result<Self> {
        let metadata = file.metadata()?;
        let mut creation = [0; 8];
        let creation = match sys::read_exact_at(file, &mut creation, CREATION_AT) {
            Ok(()) => Some(u64::from_le_bytes(creation)),
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => None,
            Err(error) => return Err(error),
        };
        Ok(Self { creation, len: metadata.len(), modified: metadata.modified()? })
    }
}

fn left_over(file: &CachedFile, files: &[CachedFile]) -> bool {
    file.temporary
        && file.listed.creation.is_some()
        && files.iter().filter(|other| !other.temporary && other.listed.creation == file.listed.creation).any(|published| {
            File::open(&published.path).is_ok_and(|held| sys::named(&file.path, &held).unwrap_or(false))
        })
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
    Changed(u64),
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

fn finish_removal(path: &Path, file: File, listed: Option<&Listed>) -> io::Result<Removal> {
    if !sys::try_lock(&file, Lock::Writer, true)? {
        return Ok(Removal::Kept(Error::WriterBusy));
    }
    remove_locked(path, file, listed)
}

pub(crate) fn remove_locked(path: &Path, file: File, listed: Option<&Listed>) -> io::Result<Removal> {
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
        let held = Listed::of(&file)?;
        if held.creation != listed.creation && listed.creation.is_some() {
            return Ok(Removal::Gone);
        }
        if held != *listed {
            return Ok(Removal::Changed(held.len));
        }
    }
    #[cfg(test)]
    sys::pause(path);
    let removal = match fs::remove_file(path) {
        Ok(()) => Removal::Removed,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Removal::Gone,
        Err(error) => return Err(error),
    };
    drop::<File>(file);
    Ok(removal)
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

    fn old_timeline(path: &Path, version: u32) {
        bake(path, 10, 1);
        let file = OpenOptions::new().write(true).open(path).expect("open");
        sys::write_all_at(&file, &version.to_le_bytes(), 8).expect("an older format's version");
    }

    #[test]
    fn opening_a_cache_removes_only_what_older_formats_provably_left() {
        let dir = Dir::new("old-formats");
        let timelines = dir.0.join("timelines");
        let old = timelines.join("v4");
        let (held, flight, free, foreign) = (old.join("held"), old.join("flight"), old.join("free"), old.join("foreign"));
        let (newer, current) = (timelines.join(format!("v{}", FORMAT_VERSION + 1)).join("r"), timelines.join(format!("v{FORMAT_VERSION}")).join("r"));
        for folder in [&held, &flight, &free, &foreign, &newer, &current, &timelines.join("v3"), &timelines.join("notes")] {
            fs::create_dir_all(folder).expect("folder");
        }
        for (folder, name) in [(&held, "a.bptl"), (&held, "b.bptl"), (&flight, "c.bptl"), (&free, "d.bptl"), (&free, "d.bptl.77-1f-0.tmp"), (&foreign, "e.bptl")] {
            old_timeline(&folder.join(name), 4);
        }
        bake(&newer.join("f.bptl"), 10, 1);
        bake(&current.join("g.bptl"), 10, 1);
        for folder in [&held, &flight, &free] {
            fs::write(folder.join("branch-1.manifest"), b"identity=00\nbranch=1\n").expect("manifest");
        }
        fs::write(flight.join("branch-2.9-ab-0.manifest-tmp"), b"identity=00\n").expect("a manifest being published");
        fs::write(foreign.join("notes.txt"), b"the user's").expect("a file that is not ours");
        fs::write(foreign.join("photo.bptl"), b"not a timeline at all").expect("a .bptl that is not ours");
        fs::write(timelines.join("notes").join("keep.txt"), b"not a format folder").expect("notes");
        let holder = File::open(held.join("a.bptl")).expect("open");
        assert!(sys::try_lock(&holder, Lock::Presence, false).expect("lock"), "a reader holds a.bptl");
        let held_len = fs::metadata(held.join("a.bptl")).expect("a").len();
        let report = Cache::new(&dir.0, u64::MAX).expect("cache").old_formats();
        assert_eq!((report.held_files, report.in_flight_files, report.foreign_files), (2, 2, 2), "{report:?}");
        assert_eq!(report.removed_files, 6, "b, c, d, its temporary, e and the free folder's manifest: {report:?}");
        assert!(report.kept_bytes >= held_len);
        assert!(held.join("a.bptl").exists() && held.join("branch-1.manifest").exists() && !held.join("b.bptl").exists());
        assert!(!flight.join("c.bptl").exists() && flight.join("branch-1.manifest").exists() && flight.join("branch-2.9-ab-0.manifest-tmp").exists());
        assert!(!free.exists() && !timelines.join("v3").exists());
        assert!(foreign.join("notes.txt").exists() && foreign.join("photo.bptl").exists() && !foreign.join("e.bptl").exists());
        assert!(newer.join("f.bptl").exists() && current.join("g.bptl").exists() && timelines.join("notes").join("keep.txt").exists());
        drop(holder);
        fs::remove_file(flight.join("branch-2.9-ab-0.manifest-tmp")).expect("the publication finished");
        let report = Cache::new(&dir.0, u64::MAX).expect("cache").old_formats();
        assert_eq!((report.removed_files, report.held_files, report.in_flight_files, report.foreign_files), (3, 0, 0, 2), "{report:?}");
        assert!(!held.exists() && !flight.exists() && foreign.join("notes.txt").exists());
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
    fn a_writer_that_was_refused_removes_its_file_and_the_cache_rebuilds() {
        let dir = Dir::new("late-refused");
        let cache = Cache::new(&dir.0, u64::MAX).expect("cache");
        let span = Span::new(0, 47).expect("span");
        let mut writer = cache.writer(&key(), span, || Raw, || vec![0; 4]).expect("create");
        writer.append_day(0, Some(&b"first day state".to_vec())).expect("day 0");
        writer.append_day(1, Some(&b"second day state".to_vec())).expect("day 1");
        writer.close().expect("close");
        let mut writer = cache.writer(&key(), span, || Raw, || vec![0; 4]).expect("resume");
        let refused = writer.append_hour_delta(1, Some(b"a wrong delta"), || b"first day state".to_vec());
        assert!(matches!(refused, Err(Error::WrongDelta { hour: 1 })), "{refused:?}");
        writer.remove_file().expect("the writer removes its own file");
        let mut writer = cache.writer(&key(), span, || Raw, || vec![0; 4]).expect("rebuild");
        writer.append_hour(1, Some(&b"first day state".to_vec())).expect("a rebuilt file takes the hour");
    }

    #[test]
    fn eviction_tells_a_replacement_from_the_listed_file_by_its_creation() {
        let dir = Dir::new("evict-lookalike");
        let cache = Cache::new(&dir.0, 0).expect("cache");
        let path = cache.path(&key());
        fs::create_dir_all(path.parent().expect("parent")).expect("dir");
        bake(&path, 20, 1);
        let replace = path.clone();
        sys::REUSED_IDENTITY.set(true);
        sys::PAUSE.set(Some(Box::new(move |_| {
            let listed = fs::metadata(&replace).expect("metadata").modified().expect("time");
            fs::remove_file(&replace).expect("remove the listed file");
            bake(&replace, 20, 2);
            OpenOptions::new().write(true).open(&replace).expect("open").set_modified(listed).expect("the listed time");
        })));
        let report = cache.evict().expect("evict");
        sys::REUSED_IDENTITY.set(false);
        assert_eq!((report.removed_files, report.gone_files), (0, 1), "the replacement is another file");
        assert_eq!(Writer::resume(&path, &key(), Raw).expect("the replacement survives").frontier().fine_through, 20);
    }

    #[test]
    fn eviction_counts_a_file_that_shrank_since_listing_at_its_new_size() {
        let dir = Dir::new("evict-shrunk");
        let folder = Cache::new(&dir.0, 0).expect("cache").path(&key()).parent().expect("parent").to_owned();
        fs::create_dir_all(&folder).expect("dir");
        let (a, b) = (folder.join("a.bptl"), folder.join("b.bptl"));
        bake(&a, 10, 1);
        bake(&b, 10, 2);
        let (a_len, b_len) = (fs::metadata(&a).expect("a").len(), fs::metadata(&b).expect("b").len());
        let file = OpenOptions::new().write(true).open(&a).expect("open a");
        file.set_len(a_len + 65_536).expect("an uncommitted tail");
        file.set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000)).expect("a is older");
        drop(file);
        sys::PAUSE.set(Some(Box::new(move |_| {
            Writer::resume(&a,&key(), Raw).expect("a baker resumes a and cuts its tail").close().expect("close");
        })));
        let report = Cache::new(&dir.0, a_len + b_len).expect("cache").evict().expect("evict");
        assert!(b.exists(), "b fits the budget once a shrank");
        assert_eq!((report.removed_files, report.busy_files, report.kept_bytes), (0, 1, a_len + b_len));
    }

    #[test]
    fn eviction_counts_a_busy_file_at_the_size_it_has_now() {
        let dir = Dir::new("evict-busy-shrunk");
        let folder = Cache::new(&dir.0, 0).expect("cache").path(&key()).parent().expect("parent").to_owned();
        fs::create_dir_all(&folder).expect("dir");
        let (a, b) = (folder.join("a.bptl"), folder.join("b.bptl"));
        bake(&a, 10, 1);
        bake(&b, 10, 2);
        let (a_len, b_len) = (fs::metadata(&a).expect("a").len(), fs::metadata(&b).expect("b").len());
        let file = OpenOptions::new().write(true).open(&a).expect("open a");
        file.set_len(a_len + 65_536).expect("an uncommitted tail");
        file.set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000)).expect("a is older");
        drop(file);
        let held = std::rc::Rc::new(std::cell::RefCell::new(None));
        let keep = held.clone();
        sys::PAUSE.set(Some(Box::new(move |_| {
            *keep.borrow_mut() = Some(Writer::resume(&a, &key(), Raw).expect("a baker resumes a, cuts its tail and stays"));
        })));
        let report = Cache::new(&dir.0, a_len + b_len).expect("cache").evict().expect("evict");
        assert!(b.exists(), "b fits the budget at the size a has now");
        assert_eq!((report.removed_files, report.busy_files, report.kept_bytes), (0, 1, a_len + b_len));
        drop(held.borrow_mut().take());
    }

    #[test]
    fn a_temporary_file_that_gains_its_header_since_listing_is_still_there() {
        let dir = Dir::new("evict-growing-temporary");
        let folder = Cache::new(&dir.0, 0).expect("cache").path(&key()).parent().expect("parent").to_owned();
        fs::create_dir_all(&folder).expect("dir");
        let temporary = folder.join("a.bptl.1.tmp");
        fs::write(&temporary, []).expect("a temporary file its creator has only opened");
        let grows = temporary.clone();
        sys::PAUSE.set(Some(Box::new(move |_| fs::write(&grows, vec![7u8; 4096]).expect("the creator writes on"))));
        let report = Cache::new(&dir.0, 0).expect("cache").evict().expect("evict");
        assert!(temporary.exists());
        assert_eq!((report.removed_files, report.gone_files, report.busy_files, report.kept_bytes), (0, 0, 1, 4096));
    }

    #[test]
    fn a_temporary_name_left_on_a_published_file_is_dropped_and_its_bytes_count_once() {
        let dir = Dir::new("evict-left-temporary");
        let folder = Cache::new(&dir.0, 0).expect("cache").path(&key()).parent().expect("parent").to_owned();
        fs::create_dir_all(&folder).expect("dir");
        let (a, b, left) = (folder.join("a.bptl"), folder.join("b.bptl"), folder.join("a.bptl.7.tmp"));
        bake(&a, 10, 1);
        bake(&b, 10, 2);
        fs::hard_link(&a, &left).expect("the creator stopped between its link and its unlink");
        let file = OpenOptions::new().write(true).open(&b).expect("open b");
        file.set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000)).expect("b is the oldest");
        drop(file);
        let (a_len, b_len) = (fs::metadata(&a).expect("a").len(), fs::metadata(&b).expect("b").len());
        let reader = crate::Cursor::open(&a, &key(), Span::new(0, 47).expect("span"), Raw).expect("a reader holds a");
        let report = Cache::new(&dir.0, a_len + b_len).expect("cache").evict().expect("evict");
        drop(reader);
        assert!(b.exists(), "both files fit the budget: the unused one stays");
        assert!(a.exists() && !left.exists(), "the left-over name goes, the file stays under its own name");
        assert_eq!((report.removed_files, report.kept_bytes), (0, a_len + b_len));
    }

    #[test]
    fn a_temporary_file_that_only_reads_like_a_published_one_is_not_taken_for_its_left_over_name() {
        let dir = Dir::new("evict-lookalike-temporary");
        let cache = Cache::new(&dir.0, u64::MAX).expect("cache");
        let folder = cache.path(&key()).parent().expect("parent").to_owned();
        fs::create_dir_all(&folder).expect("dir");
        let (published, creating) = (folder.join("b.bptl"), folder.join("a.bptl.3.tmp"));
        bake(&published, 10, 2);
        fs::copy(&published, &creating).expect("another file whose header reads with the same creation value");
        let creator = OpenOptions::new().read(true).write(true).open(&creating).expect("its creator");
        assert!(sys::try_lock(&creator, Lock::Writer, true).expect("lock"), "the creator holds its temporary file");
        let both = fs::metadata(&published).expect("published").len() + fs::metadata(&creating).expect("creating").len();
        assert_eq!(cache.usage().expect("usage"), both, "two files are two files");
        let report = cache.evict().expect("evict");
        assert!(creating.exists(), "a creator's temporary file is never unlinked under it");
        assert_eq!((report.removed_files, report.busy_files), (0, 1));
        drop(creator);
    }

    #[test]
    fn a_left_over_temporary_name_is_counted_once_in_the_usage() {
        let dir = Dir::new("usage-left-temporary");
        let cache = Cache::new(&dir.0, u64::MAX).expect("cache");
        let folder = cache.path(&key()).parent().expect("parent").to_owned();
        fs::create_dir_all(&folder).expect("dir");
        let (a, left) = (folder.join("a.bptl"), folder.join("a.bptl.7.tmp"));
        bake(&a, 10, 1);
        fs::hard_link(&a, &left).expect("the creator stopped between its link and its unlink");
        assert_eq!(cache.usage().expect("usage"), fs::metadata(&a).expect("a").len());
    }

    #[test]
    fn a_file_unlinked_under_a_remover_is_gone_not_removed() {
        let dir = Dir::new("unlinked-under");
        let path = dir.file("t.bptl");
        bake(&path, 5, 1);
        let file = open_for_removal(&path).expect("open").expect("the file");
        let unlink = path.clone();
        sys::PAUSE.set(Some(Box::new(move |_| fs::remove_file(&unlink).expect("another creator's cleanup"))));
        assert!(matches!(finish_removal(&path, file, None).expect("finish"), Removal::Gone));
    }
}
