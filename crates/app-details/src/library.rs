use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::Receiver;
use std::time::Duration;

use app_state::library::{Entry, Read, Shelf, Stamp};
use app_state::session::RecordingId;

use crate::pool::off_frame;

const INDEX_VERSION: u32 = 1;
const INDEX_FILE: &str = "library-index.json";
const ANSWERS_WITHIN: Duration = Duration::from_secs(2);
const READERS: usize = 4;
const READER_STACK: usize = 16 << 20;

static OPENED: AtomicU64 = AtomicU64::new(0);

pub enum Told {
    Shown(Arc<Shelf>),
    Listed(Result<(Arc<Shelf>, BTreeSet<PathBuf>), String>),
    Looked(Arc<Shelf>, BTreeSet<PathBuf>),
}

pub struct StillReading {
    read: Ids,
    found: Vec<Named>,
}

impl StillReading {
    pub fn tell(mut self, say: &mut dyn FnMut(Vec<Read>)) {
        while let Ok((at, id)) = self.read.recv() {
            let named = &mut self.found[at];
            named.told(id);
            say(vec![Read { entry: named.entry.clone(), stamp: named.stamp }]);
        }
    }
}

pub fn opened() -> u64 {
    OPENED.load(Ordering::Relaxed)
}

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
            .map(|mut index| {
                index.entries.retain(|path, _| below(folder, path) && replay_files::recording_files::is_recording(path));
                index
            })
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
        if let (Some((len, mtime_ns)), true, false) = (named.stamp, named.read, id.is_empty()) {
            let stack = held.entries.get(path).filter(|known| known.id == *id).and_then(|known| known.stack.clone());
            self.entries.insert(path.clone(), Known { len, mtime_ns, id: id.clone(), stack });
        }
    }
}

struct Named {
    entry: Entry,
    stamp: Option<Stamp>,
    read: bool,
}

impl Named {
    fn again(&self) -> Self {
        Self { entry: self.entry.clone(), ..*self }
    }

    fn unlisted(folder: PathBuf, error: &io::Error) -> Self {
        Self { entry: named(folder, Some(error.to_string())), stamp: None, read: true }
    }

    fn told(&mut self, id: io::Result<RecordingId>) {
        self.read = true;
        match id {
            Ok(id) => self.entry.id = id,
            Err(error) => {
                let newer = error.get_ref().and_then(|cause| cause.downcast_ref::<recording_format::Refused>()).is_some_and(|refused| matches!(refused, recording_format::Refused::NewerFormat { .. }));
                self.entry.unread = (!newer).then(|| error.to_string());
            }
        }
    }
}

fn below(folder: &Path, path: &Path) -> bool {
    path.strip_prefix(folder).is_ok_and(|rest| rest.components().next().is_some() && rest.components().all(|part| matches!(part, Component::Normal(_))))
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
        found.push(Named { entry: named(path, None), stamp: stamp(meta), read: false });
    }
}

fn walk(mut folders: Vec<PathBuf>, found: &mut Vec<Named>) {
    while let Some(folder) = folders.pop() {
        match std::fs::read_dir(&folder) {
            Ok(listing) => walk_in(&folder, listing, &mut folders, found),
            Err(error) => found.push(Named::unlisted(folder, &error)),
        }
    }
}

fn walk_in(folder: &Path, listing: std::fs::ReadDir, folders: &mut Vec<PathBuf>, found: &mut Vec<Named>) {
    for held in listing {
        match held.and_then(|held| Ok((held.path(), held.metadata()?))) {
            Ok((path, meta)) => take(path, &meta, folders, found),
            Err(error) => found.push(Named::unlisted(folder.to_owned(), &error)),
        }
    }
}

type Ids = Receiver<(usize, io::Result<RecordingId>)>;

fn read_id(path: &Path) -> io::Result<RecordingId> {
    OPENED.fetch_add(1, Ordering::Relaxed);
    std::panic::catch_unwind(|| crate::io::recording_id(path)).unwrap_or_else(|panic| Err(io::Error::other(crate::pool::panic_text(panic.as_ref()))))
}

fn read_ids(found: &[Named], elsewhere: &BTreeSet<PathBuf>) -> Ids {
    let asked: Arc<[(usize, PathBuf)]> = found.iter().enumerate().filter(|(_, named)| !named.read && !elsewhere.contains(&named.entry.path)).map(|(at, named)| (at, named.entry.path.clone())).collect();
    let next = Arc::new(AtomicUsize::new(0));
    let (sent, read) = std::sync::mpsc::channel();
    let readers = std::thread::available_parallelism().map_or(1, usize::from).div_ceil(2).min(READERS).min(asked.len());
    for _ in 0..readers {
        let (asked, next, sent) = (Arc::clone(&asked), Arc::clone(&next), sent.clone());
        let reader = move || {
            while let Some((at, path)) = asked.get(next.fetch_add(1, Ordering::Relaxed)) {
                if sent.send((*at, read_id(path))).is_err() {
                    return;
                }
            }
        };
        if std::thread::Builder::new().name("battleplan library".into()).stack_size(READER_STACK).spawn(reader.clone()).is_err() {
            reader();
        }
    }
    read
}

fn hear(read: Ids, mut found: Vec<Named>) -> (Vec<Named>, BTreeSet<PathBuf>, Option<StillReading>) {
    while let Ok((at, id)) = read.recv_timeout(ANSWERS_WITHIN) {
        found[at].told(id);
    }
    let left: BTreeSet<PathBuf> = found.iter().filter(|named| !named.read).map(|named| named.entry.path.clone()).collect();
    let still = (!left.is_empty()).then(|| StillReading { read, found: found.iter().map(Named::again).collect() });
    (found, left, still)
}

fn unread_folder(error: &io::Error) -> String {
    format!("{} {error}", app_state::library::UNREAD)
}

pub fn entries_of(folder: &Path) -> Result<Vec<Entry>, String> {
    off_frame();
    platform::stamps::span("library: list", || {
        let listing = std::fs::read_dir(folder).map_err(|error| unread_folder(&error))?;
        let (mut folders, mut found) = (Vec::new(), Vec::new());
        walk_in(folder, listing, &mut folders, &mut found);
        walk(folders, &mut found);
        for (at, id) in read_ids(&found, &BTreeSet::new()) {
            found[at].told(id);
        }
        let mut entries: Vec<Entry> = found.into_iter().map(|named| named.entry).collect();
        entries.sort_by_cached_key(|entry| entry.path.to_string_lossy().to_lowercase());
        Ok(entries)
    })
}

pub fn list(folder: &Path, made_when_needed: bool, remembered: bool, elsewhere: &BTreeSet<PathBuf>, cache: &Path, say: &mut dyn FnMut(Told)) -> Option<StillReading> {
    off_frame();
    let shelf = |found: &[Named]| Arc::new(Shelf::new(found.iter().map(|named| named.entry.clone()).collect(), folder));
    platform::stamps::span("library: list", || {
        let held = Index::read(cache, folder);
        let known = remembered && !held.entries.is_empty();
        if known {
            let entries = held.entries.iter().map(|(path, known)| Entry { id: RecordingId(known.id.clone()), ..named(path.clone(), None) }).collect();
            say(Told::Shown(Arc::new(Shelf::new(entries, folder))));
        }
        let listing = match std::fs::read_dir(folder) {
            Ok(listing) => listing,
            Err(error) => {
                say(Told::Listed(if made_when_needed && error.kind() == io::ErrorKind::NotFound { Ok(Default::default()) } else { Err(unread_folder(&error)) }));
                return None;
            }
        };
        let (mut folders, mut found) = (Vec::new(), Vec::new());
        walk_in(folder, listing, &mut folders, &mut found);
        walk(folders, &mut found);
        for named in &mut found {
            if let Some(id) = held.id(&named.entry.path, named.stamp) {
                named.told(Ok(id));
            }
        }
        if remembered && !known && found.iter().any(|named| !named.read) {
            say(Told::Shown(shelf(&found)));
        }
        let (found, left, still) = hear(read_ids(&found, elsewhere), found);
        let mut index = Index { version: INDEX_VERSION, folder: folder.to_owned(), entries: BTreeMap::new() };
        found.iter().for_each(|named| index.remember(&held, named));
        if index != held {
            index.save(cache);
        }
        say(Told::Listed(Ok((shelf(&found), left))));
        still
    })
}

fn seen_below(folder: &Path, root: Option<&Path>, path: &Path) -> Option<(PathBuf, std::fs::Metadata)> {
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
    let spelled = root.and_then(|root| Some(folder.join(std::fs::canonicalize(&at).ok()?.strip_prefix(root).ok()?)));
    Some((spelled.unwrap_or(at), seen?))
}

pub fn look(folder: &Path, shelf: &Arc<Shelf>, moved: &BTreeMap<PathBuf, Option<Read>>, cache: &Path, say: &mut dyn FnMut(Told)) -> Option<StillReading> {
    off_frame();
    platform::stamps::span("library: look", || {
        let root = std::fs::canonicalize(folder).ok();
        let present = |path: &Path| seen_below(folder, root.as_deref(), path);
        let touched = |path: &Path| path.ancestors().any(|path| moved.contains_key(path));
        let (mut folders, mut found, mut met) = (Vec::new(), Vec::new(), BTreeSet::new());
        for (path, read) in moved.iter().filter(|(path, _)| !path.parent().is_some_and(touched)) {
            let Some((spelled, meta)) = present(path).filter(|(spelled, _)| met.insert(spelled.clone())) else { continue };
            match read {
                Some(read) if read.entry.path == spelled && read.stamp.is_some() && read.stamp == stamp(&meta) => found.push(Named { entry: read.entry.clone(), stamp: read.stamp, read: true }),
                _ => take(spelled, &meta, &mut folders, &mut found),
            }
        }
        walk(folders, &mut found);
        let (found, left, still) = hear(read_ids(&found, &BTreeSet::new()), found);

        let lowered = |path: &Path| path.to_string_lossy().to_lowercase();
        let paths: HashSet<&Path> = found.iter().map(|named| named.entry.path.as_path()).collect();
        let sounds: HashSet<String> = paths.iter().map(|path| lowered(path)).collect();
        let respelled = |path: &Path| !sounds.is_empty() && !paths.contains(path) && sounds.contains(&lowered(path)) && present(path).is_none_or(|(spelled, _)| spelled != path);
        let (gone, kept): (Vec<&Entry>, Vec<&Entry>) = shelf.iter().chain(shelf.unread()).partition(|entry| touched(&entry.path) || respelled(&entry.path));
        let gone: BTreeMap<&Path, &Entry> = gone.into_iter().map(|entry| (entry.path.as_path(), entry)).collect();
        let now: Vec<Entry> = found.iter().map(|named| named.entry.clone()).collect();
        if gone.len() == now.len() && now.iter().all(|entry| gone.get(entry.path.as_path()) == Some(&entry)) {
            say(Told::Looked(Arc::clone(shelf), left));
            return still;
        }
        let held = Index::read(cache, folder);
        let mut index = held.clone();
        gone.keys().for_each(|path| drop(index.entries.remove(*path)));
        found.iter().for_each(|named| index.remember(&held, named));
        if index != held {
            index.save(cache);
        }
        say(Told::Looked(Arc::new(Shelf::new(kept.into_iter().cloned().chain(now).collect(), folder)), left));
        still
    })
}
