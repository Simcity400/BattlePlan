use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};

use app_state::document::{Document, Stored};
use app_state::library::Entry;
use app_state::session::{Branch, Evidence, Join, JoinChoice, Notice, Recording, RecordingId};
use dashboard_engine::{Delivery, Progress, Read, Request, Store, Wanted};
use dataset::Instance;
use playback_clock::Extent;

use crate::pool::off_frame;

pub const NOT_A_RECORDING: &str = "This file isn’t a BattlePlan recording.";

pub type Segments = Vec<(u32, i32, i32)>;

pub fn baked(cache: &timeline::Cache, identity: &[u8], branch: u64, segments: Option<&[(u32, i32, i32)]>) -> io::Result<Option<dataset::Manifest>> {
    let Some(segments) = segments else { return Ok(None) };
    Ok(dataset::chain_manifests(cache, identity, branch, segments)?.into_iter().next())
}

pub fn recording_id(path: &Path) -> io::Result<RecordingId> {
    off_frame();
    let campaign = replay::campaign::Replay::read_campaign_id(path)?;
    Ok(RecordingId(campaign.iter().map(|byte| format!("{byte:02x}")).collect()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rebuilt {
    Done,
    Held(&'static str),
}

pub struct Reader {
    pub id: RecordingId,
    path: std::sync::RwLock<PathBuf>,
    identity: Vec<u8>,
    cache: timeline::Cache,
    stores: Mutex<HashMap<u64, Arc<Mutex<Store>>>>,
    opened: Mutex<Option<Arc<bake::Opened>>>,
    pub choices: std::collections::BTreeMap<u64, u64>,
    segments: HashMap<u64, Segments>,
    countries: Mutex<Option<(u64, Result<Arc<crate::header::Countries>, String>)>>,
    variants: Mutex<HashMap<u64, String>>,
}

impl Reader {
    pub fn path(&self) -> PathBuf {
        self.path.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn variant(&self, branch: u64) -> Option<String> {
        self.variants.lock().unwrap_or_else(PoisonError::into_inner).get(&branch).cloned()
    }

    pub fn repoint(&self, path: PathBuf) {
        *self.path.write().unwrap_or_else(PoisonError::into_inner) = path;
    }

    pub fn countries(&self, branch: u64, content_cache: &Path) -> Result<Arc<crate::header::Countries>, String> {
        off_frame();
        if let Some((held, countries)) = self.countries.lock().unwrap_or_else(PoisonError::into_inner).as_ref()
            && *held == branch
        {
            return countries.clone();
        }
        let inputs = bake::Inputs { branch: Some(branch), joins: self.choices.clone(), content_cache: content_cache.to_owned() };
        let countries = bake::open_with(&self.path(), &inputs).map_err(|error| format!("Couldn’t reopen the recording: {error}")).and_then(crate::header::Countries::read).map(Arc::new);
        *self.countries.lock().unwrap_or_else(PoisonError::into_inner) = Some((branch, countries.clone()));
        countries
    }

    pub fn rebake(&self, branch: u64, content_cache: &Path, instance: &Instance, chunk: timeline::Span) -> Result<Rebuilt, String> {
        off_frame();
        let opened = {
            let mut held = self.opened.lock().unwrap_or_else(PoisonError::into_inner);
            match held.as_ref().filter(|opened| opened.branch == branch) {
                Some(opened) => Arc::clone(opened),
                None => {
                    let inputs = bake::Inputs { branch: Some(branch), joins: self.choices.clone(), content_cache: content_cache.to_owned() };
                    let opened = Arc::new(bake::open_with(&self.path(), &inputs).map_err(|error| format!("Couldn’t reopen the recording to rebuild damaged data: {error}"))?);
                    *held = Some(Arc::clone(&opened));
                    opened
                }
            }
        };
        let failed = |why: &str| format!("Couldn’t rebuild a damaged part of {instance}: {why}");
        let registration = catalogue::dataset(instance.name()).ok_or_else(|| failed("no dataset of that name is registered"))?;
        match bake::rebake_unit(&opened, &self.cache, registration, instance, chunk, &AtomicBool::new(false)).map_err(|error| failed(&error.to_string()))? {
            bake::Done::Baked | bake::Done::Present => Ok(Rebuilt::Done),
            bake::Done::Skipped(skip @ (bake::Skip::WriterBusy | bake::Skip::ReadersPresent)) => Ok(Rebuilt::Held(skip.reason())),
            bake::Done::Stopped => Err(failed(STOPPED)),
            bake::Done::Skipped(skip) => Err(failed(skip.reason())),
        }
    }

    pub fn store(&self, branch: u64) -> io::Result<Option<Arc<Mutex<Store>>>> {
        off_frame();
        let mut stores = self.stores.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(store) = stores.get(&branch) {
            return Ok(Some(Arc::clone(store)));
        }
        let Some(manifest) = baked(&self.cache, &self.identity, branch, self.segments.get(&branch).map(Vec::as_slice))? else {
            return Ok(None);
        };
        let variant = match &manifest.recording.content {
            Some((key, label)) => format!("{label} ({}), the most recently written variant for this history", key.iter().take(6).map(|byte| format!("{byte:02x}")).collect::<String>()),
            None => "the variant that reads no installed content".to_owned(),
        };
        self.variants.lock().unwrap_or_else(PoisonError::into_inner).insert(branch, variant);
        let store = Arc::new(Mutex::new(Store::new(self.cache.clone(), manifest.recording, manifest.span, catalogue::dataset)));
        stores.insert(branch, Arc::clone(&store));
        Ok(Some(store))
    }
}

pub const STOPPED: &str = "the rebuild was stopped";
pub const IN_USE: &str = "Another BattlePlan is already using this data folder, so this one is closing";

static INSTANCE: std::sync::OnceLock<std::fs::File> = std::sync::OnceLock::new();

pub fn hold_instance(data: &Path) -> Result<(), String> {
    std::fs::create_dir_all(data).map_err(|error| format!("Couldn’t prepare the data folder {}: {error}", data.display()))?;
    let path = data.join("instance.lock");
    let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&path).map_err(|error| format!("Couldn’t open {}: {error}", path.display()))?;
    match file.try_lock() {
        Ok(()) => {
            let _ = INSTANCE.set(file);
            Ok(())
        }
        Err(std::fs::TryLockError::WouldBlock) => Err(format!("{IN_USE}: {}", data.display())),
        Err(std::fs::TryLockError::Error(error)) => Err(format!("Couldn’t lock {}: {error}", path.display())),
    }
}
pub const RECORDING_DESTINATION: &str = "BattlePlan never writes over a recording, the game install or the Paradox user folder";
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Guard(pub crate::publish::Protection);

impl Guard {
    pub fn check(&self, destination: &Path) -> Result<(), String> {
        crate::publish::judge(&self.0, destination)
    }
}

pub const RECORD_MAGIC: &[u8] = b"BPTR";
pub const BROKEN_MAGIC: &[u8] = b"BPTX";
pub const HEADER_BYTES: usize = 256;

fn main_chain(recording: &Path) -> Result<(u64, Segments), String> {
    let key = dashboard_base::SourceKey { source_id: "battleplan-damage".into(), revision: dashboard_core::protocol::replay_revision(recording).map_err(|error| error.to_string())? };
    let source = dashboard_base::Source::open_choosing(key, recording.to_owned(), &Default::default(), &AtomicBool::new(false)).map_err(|error| error.to_string())?;
    let metadata = source.metadata().map_err(|error| error.to_string())?;
    let branch = metadata.branches.iter().find(|branch| branch.main).or_else(|| metadata.branches.first()).ok_or("The recording holds no history.")?;
    let id = branch.id.parse::<u64>().map_err(|error| error.to_string())?;
    let query = dashboard_base::queries::query(&source, id).map_err(|error| error.to_string())?;
    Ok((id, query.timeline.stretches.iter().map(|stretch| (stretch.run, stretch.first, stretch.last)).collect()))
}

fn first_unit(cache: &timeline::Cache, recording: &Path, instance: &Instance) -> Result<(timeline::CacheKey, timeline::Span), String> {
    let identity = dataset::recording_identity(recording).map_err(|error| error.to_string())?;
    let (branch, segments) = main_chain(recording)?;
    let manifest = baked(cache, &identity, branch, Some(&segments)).map_err(|error| error.to_string())?.ok_or("This recording has nothing baked.")?;
    let chunk = *dataset::chunks(manifest.span).first().ok_or("The baked branch holds no hours.")?;
    Ok((dataset::cache_key(&manifest.recording, instance, chunk), chunk))
}

pub fn hold_writer(guard: &Guard, cache: &Path, recording: &Path, instance: &Instance) -> Result<timeline::Writer<dataset::StateCodec>, String> {
    let cache = timeline::Cache::new(cache, u64::MAX).map_err(|error| error.to_string())?;
    let (key, chunk) = first_unit(&cache, recording, instance)?;
    guard.check(&cache.path(&key))?;
    let fresh = std::cell::Cell::new(false);
    let writer = cache.writer(&key, chunk, || dataset::StateCodec, || {
        fresh.set(true);
        Arc::new(dataset::State::default())
    }).map_err(|error| error.to_string())?;
    if fresh.get() {
        return Err("The baked unit wasn’t intact, so no writer could hold it.".into());
    }
    Ok(writer)
}

pub fn damage(guard: &Guard, cache: &Path, recording: &Path, instance: &Instance) -> Result<PathBuf, String> {
    let cache = timeline::Cache::new(cache, u64::MAX).map_err(|error| error.to_string())?;
    let (key, _) = first_unit(&cache, recording, instance)?;
    let path = cache.path(&key);
    guard.check(&path)?;
    let mut bytes = std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut at = HEADER_BYTES;
    let mut broken = 0;
    while let Some(found) = bytes.get(at..).and_then(|rest| rest.windows(RECORD_MAGIC.len()).position(|window| window == RECORD_MAGIC)) {
        let start = at + found;
        bytes[start..start + BROKEN_MAGIC.len()].copy_from_slice(BROKEN_MAGIC);
        at = start + RECORD_MAGIC.len();
        broken += 1;
    }
    if broken == 0 {
        return Err(format!("{} holds no record to damage.", path.display()));
    }
    std::fs::write(&path, &bytes).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(path)
}

pub const MOVED_ELSEWHERE: &str = "The recording seems to have moved, but the file there is a different recording, so BattlePlan did not follow it:";
pub const CHANGED_WHILE_OPENING: &str = "The recording changed on disk while it was being opened, so it was not opened; open it again";

fn revision_of(path: &Path) -> Option<(same_file::Handle, u64, Option<std::time::SystemTime>)> {
    let handle = same_file::Handle::from_path(path).ok()?;
    let meta = std::fs::metadata(path).ok()?;
    Some((handle, meta.len(), meta.modified().ok()))
}

pub fn open(path: &Path, cache: &Path, joins: &app_state::session::Joins) -> Result<(Recording, Reader), String> {
    open_watched(path, cache, joins, || Ok(()))
}

pub fn open_watched(path: &Path, cache: &Path, joins: &app_state::session::Joins, between: impl FnOnce() -> Result<(), String>) -> Result<(Recording, Reader), String> {
    off_frame();
    if !replay_files::recording_files::is_recording(path) {
        return Err(NOT_A_RECORDING.into());
    }
    let before = revision_of(path).ok_or_else(|| format!("Couldn’t read the recording {}.", path.display()))?;
    let id = recording_id(path).map_err(|error| format!("Couldn’t read the recording: {error}"))?;
    between()?;
    let read = (|| -> Result<(Recording, Reader), String> {
    let revision = dashboard_core::protocol::replay_revision(path).map_err(|error| format!("Couldn’t read the recording: {error}"))?;
    let key = dashboard_base::SourceKey { source_id: "battleplan".into(), revision };
    let mut choices = std::collections::BTreeMap::new();
    for (segment, parent) in joins {
        let (Ok(segment), Ok(parent)) = (segment.parse::<u64>(), parent.parse::<u64>()) else {
            return Err(format!("The saved history choice {segment} → {parent} names a history this recording cannot hold."));
        };
        choices.insert(segment, parent);
    }
    let source = dashboard_base::Source::open_choosing(key, path.to_owned(), &choices, &AtomicBool::new(false)).map_err(|error| format!("Couldn’t open the recording: {error}"))?;
    let metadata = source.metadata().map_err(|error| format!("Couldn’t read the recording’s histories: {error}"))?;
    let mut segments = HashMap::new();
    for branch in &metadata.branches {
        let Ok(id) = branch.id.parse::<u64>() else { continue };
        let query = dashboard_base::queries::query(&source, id).map_err(|error| format!("Couldn’t read the recording’s history {id}: {error}"))?;
        segments.insert(id, query.timeline.stretches.iter().map(|stretch| (stretch.run, stretch.first, stretch.last)).collect::<Segments>());
    }
    drop(source);
    let mut branches = Vec::with_capacity(metadata.branches.len());
    for branch in &metadata.branches {
        let id = branch.id.parse::<u64>().map_err(|_| format!("The recording names a history “{}” this BattlePlan cannot read.", branch.id))?;
        let gaps = branch.gaps.iter().map(|gap| Extent { first: gap.first_hour, last: gap.last_hour }).collect();
        let joins = branch.joins.iter().map(|join| Join {
            segment: join.segment_id.clone(),
            at: join.hour,
            evidence: match join.evidence {
                dashboard_core::dto::JoinEvidence::Counters | dashboard_core::dto::JoinEvidence::Only | dashboard_core::dto::JoinEvidence::Process => Evidence::Confirmed,
                dashboard_core::dto::JoinEvidence::Unconfirmed => Evidence::Unconfirmed,
                dashboard_core::dto::JoinEvidence::Unrecorded => Evidence::Unrecorded,
                dashboard_core::dto::JoinEvidence::Chosen => Evidence::Chosen,
            },
            parent: join.parent_id.clone(),
            choices: join.choices.iter().map(|choice| JoinChoice { segment: choice.segment_id.clone(), extent: Extent { first: choice.first_hour, last: choice.last_hour } }).collect(),
        });
        let fork = branch.fork.as_ref().map(|fork| fork.hour);
        branches.push(Branch { id, extent: Extent { first: branch.first_hour, last: branch.last_hour }, gaps, fork, joins: joins.collect(), main: branch.main });
    }
    let mut notices = Vec::new();
    if let Some(partial) = &metadata.partial {
        notices.push(Notice::Partial { detail: partial.reason.clone() });
    }
    if let Some(damaged) = &metadata.damaged {
        notices.push(Notice::Damaged { parts: u32::try_from(damaged.parts).unwrap_or(u32::MAX), detail: damaged.reasons.join(" ") });
    }
    notices.extend(metadata.build_warnings.iter().map(|warning| Notice::UnrecognisedBuild { version: warning.clone() }));
    let identity = dataset::recording_identity(path).map_err(|error| format!("Couldn’t read the recording: {error}"))?;
    let cache = timeline::Cache::new(cache, u64::MAX).map_err(|error| format!("Couldn’t prepare the data folder: {error}"))?;
    let recording = Recording { id: id.clone(), revision: blake3::hash(&identity).to_hex().to_string(), path: path.to_owned(), name: metadata.name.clone(), branches, notices };
    Ok((recording, Reader { id, path: std::sync::RwLock::new(path.to_owned()), identity, cache, stores: Mutex::default(), opened: Mutex::default(), choices, segments, countries: Mutex::default(), variants: Mutex::default() }))
    })();
    if revision_of(path).as_ref() != Some(&before) {
        return Err(CHANGED_WHILE_OPENING.to_owned());
    }
    read
}

pub fn list(folder: &Path) -> Result<Vec<Entry>, String> {
    off_frame();
    let unread = |error: io::Error| format!("{} {error}", app_state::library::UNREAD);
    let mut pending = vec![folder.to_owned()];
    let mut entries = Vec::new();
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory).map_err(unread)? {
            let entry = entry.map_err(unread)?;
            let kind = entry.file_type().map_err(unread)?;
            if kind.is_symlink() || entry.file_name().to_string_lossy().starts_with('.') || hidden(&entry) {
                continue;
            }
            let path = entry.path();
            if kind.is_dir() {
                pending.push(path);
            } else if kind.is_file() && replay_files::recording_files::is_recording(&path) {
                let id = recording_id(&path).map_err(unread)?;
                let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                entries.push(Entry { id, path, name });
            }
        }
    }
    entries.sort_by_cached_key(|entry| entry.path.to_string_lossy().to_lowercase());
    Ok(entries)
}

#[cfg(windows)]
fn hidden(entry: &std::fs::DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    entry.metadata().is_ok_and(|metadata| metadata.file_attributes() & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_HIDDEN != 0)
}

#[cfg(not(windows))]
fn hidden(_: &std::fs::DirEntry) -> bool {
    false
}

pub fn write<T: Document>(published: &crate::publish::Published, path: &Path, document: &Stored<T>, stopped: &AtomicBool) -> Result<(), String> {
    off_frame();
    let failed = |why: String| format!("Couldn’t save the {}: {why}", T::NAME);
    if let Some(folder) = path.parent() {
        crate::publish::judge(&published.now(), path).map_err(failed)?;
        std::fs::create_dir_all(folder).map_err(|error| failed(error.to_string()))?;
    }
    let lock = path.with_extension("lock");
    crate::publish::publish(published, path, Some(&lock), stopped, |out| serde_json::to_writer_pretty(out, document).map_err(io::Error::from)).map_err(failed)
}

pub fn read<T: Document>(path: &Path) -> Result<Option<T>, String> {
    off_frame();
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice::<Stored<T>>(&bytes).map(|stored| Some(stored.0)).map_err(|error| format!("{}: {error}", path.display())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

pub fn deliver(store: &Mutex<Store>, asks: &[(Instance, Request)], wanted: &Wanted) -> Vec<Delivery> {
    off_frame();
    if !asks.iter().any(|(_, request)| wanted.wants(request)) {
        return Vec::new();
    }
    let mut store = store.lock().unwrap_or_else(PoisonError::into_inner);
    asks.iter().filter(|(_, request)| wanted.wants(request)).map(|(instance, request)| store.read(instance, request)).collect()
}

pub fn progress(store: &Mutex<Store>, instances: &[Instance]) -> Vec<Progress> {
    off_frame();
    let mut store = store.lock().unwrap_or_else(PoisonError::into_inner);
    instances.iter().map(|instance| store.progress(instance)).collect()
}

pub struct Documents {
    pub settings: PathBuf,
    pub layouts: PathBuf,
    pub notes: PathBuf,
}

impl Documents {
    pub fn under(config: &Path) -> Self {
        Self { settings: config.join("settings.json"), layouts: config.join("pages.json"), notes: config.join("campaign-notes.json") }
    }
}

pub fn pick_file(title: &str, extension: &str) -> Option<PathBuf> {
    off_frame();
    rfd::FileDialog::new().set_title(title).add_filter(extension, &[extension]).pick_file()
}

pub fn pick_save(title: &str, name: &str) -> Option<PathBuf> {
    off_frame();
    rfd::FileDialog::new().set_title(title).set_file_name(name).add_filter("json", &["json"]).save_file()
}

pub fn pick_folder(title: &str, start: Option<&Path>) -> Option<PathBuf> {
    off_frame();
    let dialog = rfd::FileDialog::new().set_title(title);
    let dialog = match start.filter(|path| path.is_dir()) {
        Some(start) => dialog.set_directory(start),
        None => dialog,
    };
    dialog.pick_folder()
}

#[cfg(test)]
mod manifest_tests {
    use super::*;

    #[test]
    fn changed_join_rejects_the_previous_parents_bake() {
        let folder = std::env::temp_dir().join(format!("battleplan-join-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let cache = timeline::Cache::new(&folder, u64::MAX).unwrap();
        let identity = b"campaign".to_vec();
        let old_parent: Segments = vec![(1, 0, 49), (2, 50, 99)];
        let now: Segments = vec![(3, 0, 49), (2, 50, 99)];
        let recording = dataset::Recording { identity: identity.clone(), branch: 4, segments: old_parent.clone(), content: None };
        dataset::write_manifest(&cache, &dataset::Manifest { recording, span: timeline::Span::new(0, 99).unwrap() }).unwrap();
        assert!(baked(&cache, &identity, 4, Some(&now)).unwrap().is_none(), "a bake made under another parent is not this branch's bake: nothing is baked");
        assert!(baked(&cache, &identity, 4, Some(&old_parent)).unwrap().is_some(), "under the choice it was made with, it is");
        assert!(baked(&cache, &identity, 4, None).unwrap().is_none(), "a branch whose chain is unknown has nothing baked");
        let _ = std::fs::remove_dir_all(&folder);
    }
}
