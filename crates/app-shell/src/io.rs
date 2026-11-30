use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};

use app_state::document::{Document, Stored};
use app_state::library::Entry;
use app_state::session::{Branch, Evidence, Join, JoinChoice, Notice, Recording, RecordingId};
use dashboard_engine::{Delivery, Progress, Read, Request, Store};
use dataset::Instance;
use playback_clock::Extent;

use crate::pool::off_frame;

pub const NOT_A_RECORDING: &str = "This file isn’t a BattlePlan recording.";

pub fn recording_id(path: &Path) -> io::Result<RecordingId> {
    off_frame();
    dashboard_core::protocol::replay_revision(path).map(RecordingId)
}

pub struct Reader {
    pub id: RecordingId,
    path: PathBuf,
    identity: Vec<u8>,
    cache: timeline::Cache,
    stores: Mutex<HashMap<u64, Arc<Mutex<Store>>>>,
    opened: Mutex<Option<Arc<bake::Opened>>>,
}

impl Reader {
    pub fn rebake(&self, branch: u64, content: Option<&bake::Content>, instance: &Instance, chunk: timeline::Span) -> Result<(), String> {
        off_frame();
        let opened = {
            let mut held = self.opened.lock().unwrap_or_else(PoisonError::into_inner);
            match held.as_ref().filter(|opened| opened.branch == branch) {
                Some(opened) => Arc::clone(opened),
                None => {
                    let opened = Arc::new(bake::open(&self.path, content, Some(branch)).map_err(|error| format!("Couldn’t reopen the recording to rebuild damaged data: {error}"))?);
                    *held = Some(Arc::clone(&opened));
                    opened
                }
            }
        };
        let failed = |why: String| format!("Couldn’t rebuild a damaged part of {instance}: {why}");
        let mut skipped = None;
        for _ in 0..REBAKE_TRIES {
            match bake::rebake(&opened, &self.cache, instance, chunk, &AtomicBool::new(false)).map_err(|error| failed(error.to_string()))? {
                bake::Done::Baked => return Ok(()),
                bake::Done::Stopped => return Err(failed(STOPPED.into())),
                bake::Done::Skipped(skip) => {
                    skipped = Some(skip);
                    self.stores.lock().unwrap_or_else(PoisonError::into_inner).clear();
                }
            }
        }
        Err(failed(skipped.map_or(STOPPED, bake::Skip::reason).to_owned()))
    }

    pub fn store(&self, branch: u64) -> io::Result<Option<Arc<Mutex<Store>>>> {
        off_frame();
        let mut stores = self.stores.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(store) = stores.get(&branch) {
            return Ok(Some(Arc::clone(store)));
        }
        let Some(manifest) = dataset::read_manifests(&self.cache, &self.identity)?.into_iter().find(|manifest| manifest.recording.branch == branch) else {
            return Ok(None);
        };
        let store = Arc::new(Mutex::new(Store::new(self.cache.clone(), manifest.recording, manifest.span)));
        stores.insert(branch, Arc::clone(&store));
        Ok(Some(store))
    }
}

pub const REBAKE_TRIES: u32 = 2;
pub const STOPPED: &str = "the rebuild was stopped";
pub const RECORD_MAGIC: &[u8] = b"BPTR";
pub const BROKEN_MAGIC: &[u8] = b"BPTX";
pub const HEADER_BYTES: usize = 256;

pub fn damage(cache: &Path, recording: &Path, instance: &Instance) -> Result<PathBuf, String> {
    let cache = timeline::Cache::new(cache, u64::MAX).map_err(|error| error.to_string())?;
    let identity = dataset::recording_identity(recording).map_err(|error| error.to_string())?;
    let manifest = dataset::read_manifests(&cache, &identity).map_err(|error| error.to_string())?.into_iter().next().ok_or("This recording has nothing baked to damage.")?;
    let chunk = *dataset::chunks(manifest.span).first().ok_or("The baked branch holds no hours.")?;
    let path = cache.path(&dataset::cache_key(&manifest.recording, instance, chunk));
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

pub fn open(path: &Path, cache: &Path, joins: &app_state::session::Joins) -> Result<(Recording, Reader), String> {
    off_frame();
    if !replay_files::recording_files::is_recording(path) {
        return Err(NOT_A_RECORDING.into());
    }
    let id = recording_id(path).map_err(|error| format!("Couldn’t read the recording: {error}"))?;
    let key = dashboard_base::SourceKey { source_id: "battleplan".into(), revision: id.0.clone() };
    let mut choices = std::collections::BTreeMap::new();
    for (segment, parent) in joins {
        let (Ok(segment), Ok(parent)) = (segment.parse::<u64>(), parent.parse::<u64>()) else {
            return Err(format!("The saved history choice {segment} → {parent} names a history this recording cannot hold."));
        };
        choices.insert(segment, parent);
    }
    let source = dashboard_base::Source::open_choosing(key, path.to_owned(), &choices, &AtomicBool::new(false)).map_err(|error| format!("Couldn’t open the recording: {error}"))?;
    let metadata = source.metadata().map_err(|error| format!("Couldn’t read the recording’s histories: {error}"))?;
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
    let recording = Recording { id: id.clone(), path: path.to_owned(), name: metadata.name.clone(), branches, notices };
    Ok((recording, Reader { id, path: path.to_owned(), identity, cache, stores: Mutex::default(), opened: Mutex::default() }))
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

pub fn write<T: Document>(path: &Path, document: &Stored<T>) -> Result<(), String> {
    off_frame();
    let failed = |error: io::Error| format!("Couldn’t save the {}: {error}", T::NAME);
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(failed)?;
    }
    let lock = path.with_extension("lock");
    replay_settings::exit::EXIT
        .under_lock(&lock, replay_settings::exit::What::Change, |receipt| receipt.replace(path, |out| serde_json::to_writer_pretty(out, document).map_err(io::Error::from)))
        .map(drop)
        .map_err(failed)
}

pub fn read<T: Document>(path: &Path) -> Result<Option<T>, String> {
    off_frame();
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice::<Stored<T>>(&bytes).map(|stored| Some(stored.0)).map_err(|error| format!("{}: {error}", path.display())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

pub fn deliver(store: &Mutex<Store>, asks: &[(Instance, Request)]) -> Vec<Delivery> {
    off_frame();
    let mut store = store.lock().unwrap_or_else(PoisonError::into_inner);
    asks.iter().map(|(instance, request)| store.read(instance, request)).collect()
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

pub fn pick_folder(title: &str, start: Option<&Path>) -> Option<PathBuf> {
    off_frame();
    let dialog = rfd::FileDialog::new().set_title(title);
    let dialog = match start.filter(|path| path.is_dir()) {
        Some(start) => dialog.set_directory(start),
        None => dialog,
    };
    dialog.pick_folder()
}
