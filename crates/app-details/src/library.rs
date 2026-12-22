use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use app_state::library::{Entry, Shelf};
use app_state::session::RecordingId;

use crate::pool::off_frame;

const INDEX_VERSION: u32 = 1;
const INDEX_FILE: &str = "library-index.json";
const SAVED_EVERY: Duration = Duration::from_secs(1);
const READERS: usize = 4;
const READER_STACK: usize = 16 << 20;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Known {
    len: u64,
    mtime_ns: u128,
    id: String,
    #[serde(default)]
    stack: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Index {
    version: u32,
    folder: PathBuf,
    entries: BTreeMap<PathBuf, Known>,
}

impl Index {
    fn read(cache: &Path, folder: &Path) -> Self {
        std::fs::read(cache.join(INDEX_FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Self>(&bytes).ok())
            .filter(|index| index.version == INDEX_VERSION && index.folder == folder)
            .unwrap_or_else(|| Self { version: INDEX_VERSION, folder: folder.to_owned(), entries: BTreeMap::new() })
    }

    fn save(&self, cache: &Path) {
        let Ok(bytes) = serde_json::to_vec(self) else { return };
        let _ = content_reader_layers::disk_cache::write_atomic(&cache.join(INDEX_FILE), &bytes);
    }

    fn id(&self, path: &Path, stamp: Option<Stamp>) -> Option<RecordingId> {
        let (len, mtime_ns) = stamp?;
        self.entries.get(path).filter(|known| (known.len, known.mtime_ns) == (len, mtime_ns)).map(|known| RecordingId(known.id.clone()))
    }

    fn remember(&mut self, held: &Self, named: &Named) {
        let (id, path) = (&named.entry.id.0, &named.entry.path);
        if let (Some((len, mtime_ns)), false) = (named.stamp, id.is_empty()) {
            let stack = held.entries.get(path).filter(|known| known.id == *id).and_then(|known| known.stack.clone());
            self.entries.insert(path.clone(), Known { len, mtime_ns, id: id.clone(), stack });
        }
    }
}

type Stamp = (u64, u128);

struct Named {
    entry: Entry,
    stamp: Option<Stamp>,
}

fn named(path: PathBuf, unread: Option<String>) -> Entry {
    let name = path.file_stem().or(path.file_name()).unwrap_or_default().to_string_lossy().into_owned();
    Entry { id: RecordingId(String::new()), name, path, unread }
}

fn stamp(meta: &std::fs::Metadata) -> Option<Stamp> {
    Some((meta.len(), meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos()))
}

#[cfg(windows)]
fn hidden(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_HIDDEN != 0
}

#[cfg(not(windows))]
fn hidden(_: &std::fs::Metadata) -> bool {
    false
}

fn left_out(name: &std::ffi::OsStr, meta: &std::fs::Metadata) -> bool {
    meta.is_symlink() || hidden(meta) || name.to_string_lossy().starts_with('.')
}

fn take(path: PathBuf, meta: &std::fs::Metadata, folders: &mut Vec<PathBuf>, found: &mut Vec<Named>) {
    if left_out(path.file_name().unwrap_or_default(), meta) {
        return;
    }
    if meta.is_dir() {
        folders.push(path);
    } else if meta.is_file() && replay_files::recording_files::is_recording(&path) {
        found.push(Named { entry: named(path, None), stamp: stamp(meta) });
    }
}

fn walk(mut folders: Vec<PathBuf>, found: &mut Vec<Named>) {
    while let Some(folder) = folders.pop() {
        let listing = match std::fs::read_dir(&folder) {
            Ok(listing) => listing,
            Err(error) => {
                found.push(Named { entry: named(folder, Some(error.to_string())), stamp: None });
                continue;
            }
        };
        for held in listing {
            match held.and_then(|held| Ok((held.path(), held.metadata()?))) {
                Ok((path, meta)) => take(path, &meta, &mut folders, found),
                Err(error) => found.push(Named { entry: named(folder.clone(), Some(error.to_string())), stamp: None }),
            }
        }
    }
}

fn read_ids(found: &mut [Named], mut each: impl FnMut(&Named)) {
    let asked: Vec<(usize, PathBuf)> = found.iter().enumerate().filter(|(_, named)| named.entry.unread.is_none() && named.entry.id.0.is_empty()).map(|(at, named)| (at, named.entry.path.clone())).collect();
    let next = AtomicUsize::new(0);
    let (sent, read) = std::sync::mpsc::channel();
    let readers = std::thread::available_parallelism().map_or(1, usize::from).div_ceil(2).min(READERS).min(asked.len());
    std::thread::scope(|scope| {
        for _ in 0..readers {
            let (asked, next, sent) = (&asked, &next, sent.clone());
            let reader = move || {
                while let Some((at, path)) = asked.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let _ = sent.send((*at, crate::io::recording_id(path)));
                }
            };
            if std::thread::Builder::new().name("battleplan library".into()).stack_size(READER_STACK).spawn_scoped(scope, reader.clone()).is_err() {
                reader();
            }
        }
        drop(sent);
        for (at, id) in read {
            let named = &mut found[at];
            match id {
                Ok(id) => named.entry.id = id,
                Err(error) => {
                    let newer = error.get_ref().and_then(|cause| cause.downcast_ref::<recording_format::Refused>()).is_some_and(|refused| matches!(refused, recording_format::Refused::NewerFormat { .. }));
                    named.entry.unread = (!newer).then(|| error.to_string());
                }
            }
            each(named);
        }
    });
}

fn entries(found: &[Named]) -> Vec<Entry> {
    found.iter().map(|named| named.entry.clone()).collect()
}

fn read_all(folder: &Path, made_when_needed: bool, cache: Option<&Path>, mut names: impl FnMut(Vec<Entry>)) -> Result<Vec<Entry>, String> {
    off_frame();
    if let Err(error) = std::fs::read_dir(folder) {
        return if made_when_needed && error.kind() == io::ErrorKind::NotFound { Ok(Vec::new()) } else { Err(format!("{} {error}", app_state::library::UNREAD)) };
    }
    let mut found = Vec::new();
    walk(vec![folder.to_owned()], &mut found);
    let held = cache.map(|cache| Index::read(cache, folder)).unwrap_or_default();
    let mut index = Index { version: INDEX_VERSION, folder: folder.to_owned(), entries: BTreeMap::new() };
    for named in &mut found {
        if let Some(id) = held.id(&named.entry.path, named.stamp) {
            named.entry.id = id;
            index.remember(&held, named);
        }
    }
    if found.iter().any(|named| named.entry.unread.is_none() && named.entry.id.0.is_empty()) {
        names(entries(&found));
        let mut saved = Instant::now();
        read_ids(&mut found, |named| {
            index.remember(&held, named);
            if let Some(cache) = cache.filter(|_| saved.elapsed() >= SAVED_EVERY) {
                index.save(cache);
                saved = Instant::now();
            }
        });
    }
    if let Some(cache) = cache.filter(|_| index != held) {
        index.save(cache);
    }
    Ok(entries(&found))
}

pub fn entries_of(folder: &Path) -> Result<Vec<Entry>, String> {
    platform::stamps::span("library: list", || read_all(folder, false, None, drop))
}

pub fn list(folder: &Path, made_when_needed: bool, remembered: bool, cache: &Path, mut shown: impl FnMut(Arc<Shelf>)) -> Result<Arc<Shelf>, String> {
    platform::stamps::span("library: list", || {
        if remembered {
            let known = Index::read(cache, folder).entries.into_iter().map(|(path, known)| Entry { id: RecordingId(known.id), ..named(path, None) }).collect();
            shown(Arc::new(Shelf::new(known, folder)));
        }
        let read = read_all(folder, made_when_needed, Some(cache), |names| shown(Arc::new(Shelf::new(names, folder))))?;
        Ok(Arc::new(Shelf::new(read, folder)))
    })
}

fn seen_below(folder: &Path, path: &Path) -> Option<std::fs::Metadata> {
    let mut at = folder.to_owned();
    let mut seen = None;
    for part in path.strip_prefix(folder).ok()?.components() {
        at.push(part);
        let meta = std::fs::symlink_metadata(&at).ok()?;
        if left_out(part.as_os_str(), &meta) {
            return None;
        }
        seen = Some(meta);
    }
    seen
}

pub fn look(folder: &Path, shelf: &Arc<Shelf>, moved: &BTreeSet<PathBuf>, cache: &Path) -> Arc<Shelf> {
    off_frame();
    platform::stamps::span("library: look", || {
        let touched = |path: &Path| path.ancestors().any(|path| moved.contains(path));
        let (mut folders, mut found) = (Vec::new(), Vec::new());
        for path in moved.iter().filter(|path| !path.parent().is_some_and(touched)) {
            if let Some(meta) = seen_below(folder, path) {
                take(path.clone(), &meta, &mut folders, &mut found);
            }
        }
        walk(folders, &mut found);
        read_ids(&mut found, |_| {});
        let held = Index::read(cache, folder);
        let mut index = held.clone();
        index.entries.retain(|path, _| !touched(path));
        found.iter().for_each(|named| index.remember(&held, named));
        let next = Shelf::new(shelf.iter().chain(shelf.unread()).filter(|entry| !touched(&entry.path)).cloned().chain(entries(&found)).collect(), folder);
        if next == **shelf {
            return Arc::clone(shelf);
        }
        index.save(cache);
        Arc::new(next)
    })
}
