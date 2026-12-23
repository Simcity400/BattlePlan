use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use app_state::document::{Document, Stored};
use app_state::library::Entry;
use app_state::session::{Recording, RecordingId};
use dashboard_live::{Delivery, Live, Request, Wanted};
use dataset::Instance;

use crate::pool::off_frame;

pub use failure::{NOT_A_RECORDING, OpenFailure, open_failure};
pub const GONE: &str = "isn’t there any more";

mod failure {
    pub use app_kit::recorded::{OpenFailure, WRONG_FILE_TYPE as NOT_A_RECORDING};
    use recording_format::refused::{DEVELOPMENT_BUILD, NEWER_FORMAT, NOT_A_RECORDING as INVALID, is_older_format};

    pub fn open_failure(why: &str) -> OpenFailure {
        match why {
            INVALID | NOT_A_RECORDING | DEVELOPMENT_BUILD => OpenFailure::WrongFile,
            older if is_older_format(older) => OpenFailure::WrongFile,
            NEWER_FORMAT => OpenFailure::NewerFormat,
            _ => OpenFailure::Unreadable,
        }
    }
}

fn campaign_start(live: &Live) -> Option<i32> {
    let on = live.reader();
    recording_facts::campaign::start(on.reader(), on.line(), &on.facts().definitions)
}

pub fn shared_folders(folders: &platform::Folders) -> std::io::Result<replay_settings::shared_folders::SharedFolders> {
    replay_settings::shared_folders::Store::in_folders(folders)?.peek()
}

pub fn settings_of(folders: &platform::Folders) -> Result<app_state::settings::Settings, String> {
    let config = folders.config().map_err(|error| error.to_string())?;
    let mut settings = read::<app_state::settings::Settings>(&Documents::under(&config).settings)?.unwrap_or_default();
    let shared = shared_folders(folders).map_err(|error| error.to_string())?;
    settings.folders.user = shared.user;
    settings.folders.recordings = shared.recordings;
    Ok(settings)
}

pub(crate) fn recording_id(path: &Path) -> io::Result<RecordingId> {
    off_frame();
    crate::native::campaign(path)
}

#[derive(Clone)]
pub struct BranchCountries {
    pub table: Result<Arc<crate::header::Countries>, String>,
    pub game_start: Option<i32>,
}

pub struct Reader {
    pub id: RecordingId,
    path: std::sync::RwLock<PathBuf>,
    identity: Vec<u8>,
    pub choices: std::collections::BTreeMap<u64, u64>,
    countries: Mutex<Option<(u64, u64, BranchCountries)>>,
    idea_presets: Mutex<Option<(u64, Vec<app_state::layout::PresetEntry>)>>,
    feed_counts: Mutex<std::collections::BTreeMap<u64, Result<Option<Arc<[(Arc<str>, u64)]>>, String>>>,
    content_generation: AtomicU64,
    pub unheld: Arc<unheld::Unheld>,
    dlc: Vec<String>,
    native: crate::native::Native,
}

pub use app_kit::recorded::RecordedWith;

impl Reader {
    pub fn recorded_with(&self) -> RecordedWith {
        let recorded = self.native.recorded();
        RecordedWith {
            game_version: recorded.identity.game_version.clone(),
            format: recorded.declared_format(),
            recorder: Some(recorded.identity.recorder_version.trim().to_owned()).filter(|version| !version.is_empty()),
            mods: recorded.identity.mods.iter().map(|entry| entry.display_name.clone()).collect(),
            dlc: self.dlc.clone(),
            histories: recorded.branches.len(),
        }
    }

    pub fn native(&self) -> &crate::native::Native {
        &self.native
    }

    pub fn content_generation(&self) -> u64 {
        self.content_generation.load(Ordering::Acquire)
    }

    pub fn reload_content(&self) {
        self.content_generation.fetch_add(1, Ordering::AcqRel);
        self.forget_failed_countries();
        *self.idea_presets.lock().unwrap_or_else(PoisonError::into_inner) = None;
        self.feed_counts.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.native.reload_content();
    }

    pub fn path(&self) -> PathBuf {
        self.path.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn revision(&self) -> String {
        blake3::hash(&self.identity).to_hex().to_string()
    }

    pub fn superseded(&self) -> bool {
        self.native.reader().superseded() || self.native.shows_other_hidden_content()
    }

    pub fn holds(&self, recording: &RecordingId, revision: &str, joins: &app_state::session::Joins) -> bool {
        let chosen: Option<std::collections::BTreeMap<u64, u64>> = joins.iter().map(|(segment, parent)| Some((segment.parse().ok()?, parent.parse().ok()?))).collect();
        self.id == *recording && self.revision() == revision && chosen.as_ref() == Some(&self.choices)
    }

    pub fn logs(&self, branch: u64) -> Result<Arc<Live>, String> {
        self.native.live(branch)
    }

    pub fn map_source(&self) -> Result<(Arc<playback_frames::on_reader::OnReader>, String), String> {
        self.native.on_reader().map(|on| (on, self.revision()))
    }

    pub fn repoint(&self, path: PathBuf) {
        *self.path.write().unwrap_or_else(PoisonError::into_inner) = path;
    }

    pub fn groups(&self, branch: u64) -> crate::groups::Held {
        self.native.memberships(branch)
    }

    pub fn forget_failed_countries(&self) {
        let mut held = self.countries.lock().unwrap_or_else(PoisonError::into_inner);
        if held.as_ref().is_some_and(|(_, _, countries)| countries.table.is_err()) {
            *held = None;
        }
    }

    fn keep<T>(&self, generation: u64, held: &Mutex<T>, keep: impl FnOnce(&mut T)) {
        let mut held = held.lock().unwrap_or_else(PoisonError::into_inner);
        if self.content_generation() == generation {
            keep(&mut held);
        }
    }

    pub fn current_countries(&self, branch: u64) -> Option<BranchCountries> {
        let held = self.countries.lock().unwrap_or_else(PoisonError::into_inner);
        held.as_ref().filter(|(at, generation, _)| *at == branch && *generation == self.content_generation()).map(|(_, _, countries)| countries.clone())
    }

    pub fn cached_countries(&self, branch: u64) -> Option<BranchCountries> {
        self.countries.lock().unwrap_or_else(PoisonError::into_inner).as_ref().filter(|(held, ..)| *held == branch).map(|(_, _, countries)| countries.clone())
    }

    pub fn countries(&self, branch: u64) -> Result<Arc<crate::header::Countries>, String> {
        off_frame();
        let generation = self.content_generation();
        if let Some(countries) = self.current_countries(branch) {
            return countries.table;
        }
        if let Some(cached) = self.native.cached_branch_header(branch) {
            let table = dashboard_base::stamps::span("header: countries", || {
                let countries = crate::header::Countries::of_tenures(&cached.tenures, Arc::new(cached.identities.clone()))?;
                Ok(Arc::new(countries.with_ownership(&cached.without_states)))
            });
            self.keep_countries(generation, branch, BranchCountries { table: table.clone(), game_start: cached.game_start });
            return table;
        }
        let key = self.native.header_cache_key(branch);
        let failed_before = recording_facts::failed_reads();
        let live = self.native.live(branch);
        let game_start = live.as_ref().ok().and_then(|live| campaign_start(live));
        let mut computed_without_states = None;
        let mut computed_facts = None;
        let table = live.and_then(|live| self.native.scoped(|| dashboard_base::stamps::span("header: countries", || {
            let on = live.reader();
            let facts = on.facts();
            let countries = crate::header::Countries::of_tenures(&facts.tenures, Arc::clone(&facts.identities))?;
            let without_states = recording_facts::tenures::without_states(on.reader(), on.line());
            computed_without_states = Some(without_states.clone());
            computed_facts = Some(facts.clone());
            Ok(Arc::new(countries.with_ownership(&without_states)))
        })));
        if table.is_ok()
            && let (Some(without_states), Some(facts)) = (computed_without_states, computed_facts)
        {
            let map_levels = app_state::speeds::MapLevels::from_define(
                facts.definitions.define_numbers(app_state::speeds::GAME_SPEEDS.0, app_state::speeds::GAME_SPEEDS.1),
            );
            let whole = facts.definitions.lacking().is_none() && !facts.definitions.is_unsound() && recording_facts::failed_reads() == failed_before;
            if whole {
                self.native.save_branch_header(
                    branch,
                    key.as_ref(),
                    crate::header_cache::CachedBranchHeader {
                        map_levels,
                        game_start,
                        tenures: (*facts.tenures).clone(),
                        identities: (*facts.identities).clone(),
                        without_states,
                    },
                );
            }
        }
        self.keep_countries(generation, branch, BranchCountries { table: table.clone(), game_start });
        table
    }

    fn keep_countries(&self, generation: u64, branch: u64, countries: BranchCountries) {
        self.keep(generation, &self.countries, |held| *held = Some((branch, generation, countries)));
    }

    pub fn game_start(&self, branch: u64) -> Option<i32> {
        if let Some(countries) = self.current_countries(branch) {
            return countries.game_start;
        }
        self.native.live(branch).ok().and_then(|live| campaign_start(&live))
    }

    pub fn live(&self, branch: u64) -> Result<Arc<Live>, String> {
        off_frame();
        self.native.live(branch)
    }

    pub fn has_content_caches(&self) -> bool {
        self.native.has_content_caches()
    }

    pub fn release_content_caches(&self) {
        self.native.release_content_caches();
    }

    pub fn idea_presets(&self, branch: u64) -> Vec<app_state::layout::PresetEntry> {
        off_frame();
        let generation = self.content_generation();
        if let Some((held, presets)) = self.idea_presets.lock().unwrap_or_else(PoisonError::into_inner).as_ref()
            && *held == branch
        {
            return presets.clone();
        }
        let presets = self
            .native
            .facts(branch)
            .map(|facts| self.native.scoped(|| dashboard_base::stamps::span("catalogue: idea presets", || crate::presets::idea_category_presets(&facts.definitions, &facts.names))))
            .unwrap_or_default();
        self.keep(generation, &self.idea_presets, |held| *held = Some((branch, presets.clone())));
        presets
    }

    pub fn cached_idea_presets(&self) -> Option<Vec<app_state::layout::PresetEntry>> {
        self.idea_presets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|(_, presets)| presets.clone())
    }

    pub fn cached_feed_kind_counts(&self, branch: u64) -> Option<Result<Option<Arc<[(Arc<str>, u64)]>>, String>> {
        self.feed_counts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&branch)
            .cloned()
    }

    pub fn record_feed_kind_counts_error(&self, branch: u64, why: String) {
        self.feed_counts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(branch)
            .or_insert(Err(why));
    }

    pub fn feed_kind_counts(&self, branch: u64) -> Result<Option<Arc<[(Arc<str>, u64)]>>, String> {
        off_frame();
        let generation = self.content_generation();
        if let Some(counts) = self.cached_feed_kind_counts(branch) {
            return counts;
        }
        let result = (|| -> Result<Option<Arc<[(Arc<str>, u64)]>>, String> {
            let live = self.native.live(branch)?;
            let on = live.reader();
            let Some(span) = on.span() else {
                return Ok(Some(native_politics::feed_view::count_occurrences(i32::MIN, std::iter::empty())));
            };
            let instance = native_politics::feed::FEED_LOG.instance(native_politics::feed::FEED_LOG.defaults());
            let rows = on
                .scan_log_index_filtered(
                    dataset::Registration::Stream(&native_politics::feed::DATASET),
                    &instance,
                    span.last(),
                    native_politics::feed::column::KIND,
                    native_politics::feed_view::is_shown_kind,
                )
                .map_err(|refusal| match refusal {
                    dashboard_live::Refusal::Refused { detail, .. } => detail.to_string(),
                    dashboard_live::Refusal::Gap(gap) => gap.reason.to_string(),
                    other => format!("{other:?}"),
                })?;
            Ok(rows.map(|rows| native_politics::feed_view::count_occurrences(span.first(), rows.iter())))
        })();
        self.keep(generation, &self.feed_counts, |held| drop(held.insert(branch, result.clone())));
        result
    }
}

pub const IN_USE: &str = "Another BattlePlan is already using this data folder, so this one is closing";

pub(crate) const INSTANCE_LOCK: &str = "instance.lock";

static INSTANCE: std::sync::OnceLock<std::fs::File> = std::sync::OnceLock::new();

pub fn lock_profile(data: &Path) -> Result<Option<std::fs::File>, String> {
    std::fs::create_dir_all(data).map_err(|error| format!("Couldn’t prepare the data folder {}: {error}", data.display()))?;
    let path = data.join(INSTANCE_LOCK);
    let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&path).map_err(|error| format!("Couldn’t open {}: {error}", path.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(error)) => Err(format!("Couldn’t lock {}: {error}", path.display())),
    }
}

pub fn hold_instance(data: &Path) -> Result<(), String> {
    let file = lock_profile(data)?.ok_or_else(|| format!("{IN_USE}: {}", data.display()))?;
    let _ = INSTANCE.set(file);
    Ok(())
}
pub use app_kit::publish::RECORDING_DESTINATION;
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Guard(pub crate::publish::Protection);

impl Guard {
    pub fn check(&self, destination: &Path) -> Result<(), String> {
        crate::publish::judge(&self.0, destination)
    }
}

pub const CHANGED_WHILE_OPENING: &str = "The recording changed on disk while it was being opened, so it was not opened; open it again";

fn revision_of(path: &Path) -> Option<(same_file::Handle, u64, Option<std::time::SystemTime>)> {
    let handle = same_file::Handle::from_path(path).ok()?;
    let meta = std::fs::metadata(path).ok()?;
    Some((handle, meta.len(), meta.modified().ok()))
}

pub fn open(path: &Path, joins: &app_state::session::Joins) -> Result<(Recording, Reader), String> {
    open_watched(path, joins, || Ok(()))
}

pub(crate) fn open_watched(path: &Path, joins: &app_state::session::Joins, between: impl FnOnce() -> Result<(), String>) -> Result<(Recording, Reader), String> {
    open_watched_with(path, joins, &recorder_forms::recorded::OpenControl::default(), between)
}

pub fn open_watched_with(
    path: &Path,
    joins: &app_state::session::Joins,
    control: &recorder_forms::recorded::OpenControl,
    between: impl FnOnce() -> Result<(), String>,
) -> Result<(Recording, Reader), String> {
    open_checked(path, between, |id| open_native_with(path, id, joins, control))
}

fn open_checked(path: &Path, between: impl FnOnce() -> Result<(), String>, open: impl FnOnce(RecordingId) -> Result<((Recording, Reader), bool), String>) -> Result<(Recording, Reader), String> {
    off_frame();
    if !replay_files::recording_files::is_recording(path) {
        return Err(NOT_A_RECORDING.into());
    }
    if !path.exists() {
        return Err(format!("The recording {} {GONE}.", path.display()));
    }
    let before = revision_of(path).ok_or_else(|| format!("Couldn’t read the recording {}.", path.display()))?;
    let id = dashboard_base::stamps::span("open: recording id", || recording_id(path)).map_err(|error| error.to_string())?;
    between()?;
    if revision_of(path).as_ref() != Some(&before) {
        return Err(CHANGED_WHILE_OPENING.to_owned());
    }
    let (read, replaced_in_place) = open(id)?;
    if !replaced_in_place && revision_of(path).as_ref() != Some(&before) {
        return Err(CHANGED_WHILE_OPENING.to_owned());
    }
    Ok(read)
}

pub fn reopen(path: &Path, joins: &app_state::session::Joins) -> Result<(Recording, Reader), String> {
    reopen_with(path, joins, &recorder_forms::recorded::OpenControl::default())
}

pub fn reopen_with(path: &Path, joins: &app_state::session::Joins, control: &recorder_forms::recorded::OpenControl) -> Result<(Recording, Reader), String> {
    reopen_by(path, |id| open_native_with(path, id, joins, control).map(|(opened, _)| opened))
}

pub fn open_watched_immediate(
    path: &Path,
    joins: &app_state::session::Joins,
    between: impl FnOnce() -> Result<(), String>,
) -> Result<(Recording, Reader), String> {
    open_watched_immediate_in(path, joins, None, between)
}

pub fn open_watched_immediate_in(
    path: &Path,
    joins: &app_state::session::Joins,
    cache_root: Option<&Path>,
    between: impl FnOnce() -> Result<(), String>,
) -> Result<(Recording, Reader), String> {
    open_checked(path, between, |id| open_native_immediate_in(path, id, joins, cache_root).map(|read| (read, false)))
}

pub fn reopen_immediate(path: &Path, joins: &app_state::session::Joins) -> Result<(Recording, Reader), String> {
    reopen_by(path, |id| open_native_immediate(path, id, joins))
}

fn reopen_by(path: &Path, open: impl Fn(RecordingId) -> Result<(Recording, Reader), String>) -> Result<(Recording, Reader), String> {
    off_frame();
    let once = || -> Result<(Recording, Reader), String> {
        if !path.exists() {
            return Err(format!("The recording {} {GONE}.", path.display()));
        }
        let id = recording_id(path).map_err(|error| error.to_string())?;
        open(id)
    };
    once().or_else(|_| once())
}

pub fn refresh_analytics(
    path: &Path,
    live: &Mutex<Arc<Reader>>,
    joins: &app_state::session::Joins,
    control: &recorder_forms::recorded::OpenControl,
    content_changed: bool,
    on_waiting: impl Fn(),
) -> io::Result<Result<(Recording, Reader), recorder_forms::recorded::Views>> {
    off_frame();
    let latest = || Arc::clone(&live.lock().unwrap_or_else(PoisonError::into_inner));
    let (id, opened) = {
        let reader = latest();
        (reader.id.clone(), reader.native().shared_recorded())
    };
    match crate::native::Native::refresh_analytics(opened, path, id, joins, control, on_waiting)? {
        Ok((opened, _)) => {
            let (recording, refreshed) = wrap_opened(path, opened);
            let reader = latest();
            let kept = Reader {
                content_generation: AtomicU64::new(reader.content_generation() + u64::from(content_changed)),
                countries: Mutex::new(reader.countries.lock().unwrap_or_else(PoisonError::into_inner).clone()),
                idea_presets: Mutex::new(reader.idea_presets.lock().unwrap_or_else(PoisonError::into_inner).clone().filter(|_| !content_changed)),
                ..refreshed
            };
            if content_changed {
                for branch in reader.native.open_branches() {
                    let _ = kept.countries(branch);
                    let _ = kept.groups(branch);
                }
            }
            Ok(Ok((recording, kept)))
        }
        Err(views) => Ok(Err(views)),
    }
}

pub fn open_shard(primary: &recording::RecordingSource, path: &Path, groups: Vec<String>) -> Option<crate::native::Shard> {
    off_frame();
    crate::native::Shard::open(primary, path, groups)
}

pub fn attach_shards(reader: &Reader, shards: &[crate::native::Shard]) -> Option<Reader> {
    off_frame();
    let native = reader.native.attach_shards(shards)?;
    let countries = reader.countries.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let idea_presets = reader.idea_presets.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let feed_counts = if shards.iter().flat_map(crate::native::Shard::groups).any(|group| group == "politics.feed") {
        std::collections::BTreeMap::new()
    } else {
        reader.feed_counts.lock().unwrap_or_else(PoisonError::into_inner).clone()
    };
    Some(Reader {
        id: reader.id.clone(),
        path: std::sync::RwLock::new(reader.path()),
        identity: reader.identity.clone(),
        choices: reader.choices.clone(),
        countries: Mutex::new(countries),
        idea_presets: Mutex::new(idea_presets),
        feed_counts: Mutex::new(feed_counts),
        content_generation: AtomicU64::new(reader.content_generation()),
        unheld: Arc::clone(&reader.unheld),
        dlc: reader.dlc.clone(),
        native,
    })
}

fn wrap_opened(path: &Path, crate::native::Opened { native, mut recording, identity, choices }: crate::native::Opened) -> (Recording, Reader) {
    recording.map_levels = Box::new(dashboard_base::stamps::span("open: map levels", || map_levels(&native, &recording)));
    let dlc = dashboard_base::stamps::span("open: dlc names", || {
        let recorded = native.recorded();
        recording_facts::dlc_names(recorded.reader(), &recorded.identity)
    });
    let reader = Reader { id: recording.id.clone(), path: std::sync::RwLock::new(path.to_owned()), identity, choices, countries: Mutex::default(), idea_presets: Mutex::default(), feed_counts: Mutex::default(), content_generation: AtomicU64::new(0), unheld: Arc::default(), dlc, native };
    (recording, reader)
}

fn open_native_immediate(
    path: &Path,
    id: RecordingId,
    joins: &app_state::session::Joins,
) -> Result<(Recording, Reader), String> {
    open_native_immediate_in(path, id, joins, None)
}

fn open_native_immediate_in(
    path: &Path,
    id: RecordingId,
    joins: &app_state::session::Joins,
    cache_root: Option<&Path>,
) -> Result<(Recording, Reader), String> {
    let opened = crate::native::Native::open_immediate_in(path, id, joins, cache_root)?;
    Ok(wrap_opened(path, opened))
}

fn open_native_with(
    path: &Path,
    id: RecordingId,
    joins: &app_state::session::Joins,
    control: &recorder_forms::recorded::OpenControl,
) -> Result<((Recording, Reader), bool), String> {
    let (opened, replaced_in_place) = crate::native::Native::open_with(path, id, joins, control)?;
    Ok((wrap_opened(path, opened), replaced_in_place))
}

pub fn map_levels(native: &crate::native::Native, recording: &Recording) -> app_state::speeds::MapLevels {
    use app_state::speeds::{GAME_SPEEDS, MapLevels};
    let Some(branch) = app_state::session::default_branch(&recording.branches) else { return MapLevels::Missing(NO_HISTORY.to_owned()) };
    if let Some(cached) = native.cached_branch_header(branch.id) {
        return cached.map_levels.clone();
    }
    MapLevels::from_define(native.facts(branch.id).and_then(|facts| facts.definitions.define_numbers(GAME_SPEEDS.0, GAME_SPEEDS.1)))
}

pub const NO_HISTORY: &str = "The recording holds no history to read its speed levels from";

const LIBRARY_INDEX_VERSION: u32 = 1;
const LIBRARY_INDEX_FILE: &str = "library-index.json";

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct CachedRecording {
    len: u64,
    mtime_ns: u128,
    id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct LibraryIndexCache {
    version: u32,
    folder: PathBuf,
    entries: std::collections::BTreeMap<PathBuf, CachedRecording>,
}

fn file_meta_stamp(entry: &std::fs::DirEntry) -> Option<(u64, u128)> {
    let meta = entry.metadata().ok()?;
    let mtime_ns = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    Some((meta.len(), mtime_ns))
}

fn read_library_cache(path: &Path, folder: &Path) -> LibraryIndexCache {
    let Ok(bytes) = std::fs::read(path) else {
        return LibraryIndexCache { version: LIBRARY_INDEX_VERSION, folder: folder.to_path_buf(), entries: Default::default() };
    };
    match serde_json::from_slice::<LibraryIndexCache>(&bytes) {
        Ok(cache) if cache.version == LIBRARY_INDEX_VERSION && cache.folder == folder => cache,
        _ => LibraryIndexCache { version: LIBRARY_INDEX_VERSION, folder: folder.to_path_buf(), entries: Default::default() },
    }
}

fn write_library_cache(path: &Path, cache: &LibraryIndexCache) {
    let Ok(bytes) = serde_json::to_vec(cache) else { return };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let temp = path.with_extension(format!("tmp.{}", std::process::id()));
    if std::fs::write(&temp, bytes).is_ok() {
        let _ = std::fs::rename(&temp, path);
    }
}

pub fn list(folder: &Path) -> Result<Vec<Entry>, String> {
    off_frame();
    dashboard_base::stamps::span("library: list", || list_inner(folder, false, None, recording_id))
}

pub fn list_cached(folder: &Path, made_when_needed: bool, cache_dir: &Path) -> Result<Vec<Entry>, String> {
    off_frame();
    dashboard_base::stamps::span("library: list", || list_inner(folder, made_when_needed, Some(&cache_dir.join(LIBRARY_INDEX_FILE)), recording_id))
}

fn list_inner(
    folder: &Path,
    made_when_needed: bool,
    cache_path: Option<&Path>,
    mut read_id: impl FnMut(&Path) -> io::Result<RecordingId>,
) -> Result<Vec<Entry>, String> {
    let unread = |error: io::Error| format!("{} {error}", app_state::library::UNREAD);
    let named = |path: &Path| path.file_stem().or(path.file_name()).unwrap_or_default().to_string_lossy().into_owned();
    let skipped = |path: PathBuf, why: String| Entry { id: RecordingId(String::new()), name: named(&path), path, unread: Some(why) };
    let previous = cache_path.map(|path| read_library_cache(path, folder));
    let mut next_cache: std::collections::BTreeMap<PathBuf, CachedRecording> = Default::default();
    let mut pending = vec![folder.to_owned()];
    let mut entries = Vec::new();
    while let Some(directory) = pending.pop() {
        let listing = match std::fs::read_dir(&directory) {
            Ok(listing) => listing,
            Err(error) if directory == folder && made_when_needed && error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) if directory == folder => return Err(unread(error)),
            Err(error) => {
                entries.push(skipped(directory, error.to_string()));
                continue;
            }
        };
        for entry in listing {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    entries.push(skipped(directory.clone(), error.to_string()));
                    continue;
                }
            };
            let path = entry.path();
            let kind = match entry.file_type() {
                Ok(kind) => kind,
                Err(error) => {
                    entries.push(skipped(path, error.to_string()));
                    continue;
                }
            };
            if kind.is_symlink() || entry.file_name().to_string_lossy().starts_with('.') || hidden(&entry) {
                continue;
            }
            if kind.is_dir() {
                pending.push(path);
            } else if kind.is_file() && replay_files::recording_files::is_recording(&path) {
                let stamp = cache_path.and_then(|_| file_meta_stamp(&entry));
                let hit = stamp.and_then(|(len, mtime_ns)| {
                    previous
                        .as_ref()?
                        .entries
                        .get(&path)
                        .filter(|held| held.len == len && held.mtime_ns == mtime_ns)
                        .map(|held| RecordingId(held.id.clone()))
                });
                match hit.map_or_else(|| read_id(&path), Ok) {
                    Ok(id) => {
                        if let Some((len, mtime_ns)) = stamp {
                            next_cache.insert(path.clone(), CachedRecording { len, mtime_ns, id: id.0.clone() });
                        }
                        entries.push(Entry { id, name: named(&path), path, unread: None });
                    }
                    Err(error) => {
                        let refused = error.get_ref().and_then(|cause| cause.downcast_ref::<recording_format::Refused>());
                        if matches!(refused, Some(recording_format::Refused::NewerFormat { .. })) {
                            entries.push(Entry { id: RecordingId(String::new()), name: named(&path), path, unread: None });
                        } else {
                            entries.push(skipped(path, error.to_string()));
                        }
                    }
                }
            }
        }
    }
    entries.sort_by_cached_key(|entry| entry.path.to_string_lossy().to_lowercase());
    if let (Some(cache_path), Some(previous)) = (cache_path, previous)
        && previous.entries != next_cache
    {
        write_library_cache(cache_path, &LibraryIndexCache { version: LIBRARY_INDEX_VERSION, folder: folder.to_path_buf(), entries: next_cache });
    }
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

fn save_failure(name: &str, why: &str) -> String {
    match why.split_once('\n') {
        Some((cause, technical)) => format!("{cause}\nCouldn’t save the {name}: {technical}"),
        None => format!("{why}\nCouldn’t save the {name}."),
    }
}

pub fn write<T: Document>(published: &crate::publish::Published, path: &Path, document: &Stored<T>, stopped: &AtomicBool) -> Result<Option<String>, String> {
    off_frame();
    let failed = |why: String| save_failure(T::NAME, &why);
    if let Some(folder) = path.parent() {
        crate::publish::judge(&published.now(), path).map_err(failed)?;
        std::fs::create_dir_all(folder).map_err(|error| failed(chrome_controls::status::explained(&error)))?;
    }
    let lock = path.with_extension("lock");
    crate::publish::publish(published, path, Some(&lock), stopped, |out| T::write(document, out).map_err(io::Error::from)).map_err(failed)
}

pub fn read<T: Document>(path: &Path) -> Result<Option<T>, String> {
    off_frame();
    match std::fs::read(path) {
        Ok(bytes) => T::read(&bytes).map(|stored| Some(stored.0)).map_err(|error| format!("{}: {error}", path.display())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

pub fn deliver_live(live: &Live, asks: &[(Instance, Request)], wanted: &Wanted) -> Vec<Delivery> {
    off_frame();
    live.deliver(asks, wanted)
}

pub fn answered(reader: &Reader, deliveries: Vec<Delivery>) -> Vec<Delivery> {
    if reader.superseded() { Vec::new() } else { deliveries }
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

pub enum Picker {
    Window,
    Given(Option<PathBuf>),
}

impl Picker {
    fn or(self, window: impl FnOnce() -> Option<PathBuf>) -> Option<PathBuf> {
        off_frame();
        match self {
            Picker::Window => window(),
            Picker::Given(path) => path,
        }
    }
}

pub fn pick_file(picker: Picker, title: &str, extension: &str) -> Option<PathBuf> {
    picker.or(|| rfd::FileDialog::new().set_title(title).add_filter(extension, &[extension]).pick_file())
}

pub fn pick_program(picker: Picker, title: &str) -> Option<PathBuf> {
    picker.or(|| rfd::FileDialog::new().set_title(title).pick_file())
}

pub fn pick_save(picker: Picker, title: &str, name: &str) -> Option<PathBuf> {
    picker.or(|| rfd::FileDialog::new().set_title(title).set_file_name(name).add_filter("json", &["json"]).save_file())
}

pub fn pick_media(picker: Picker, title: &str, name: &str, extension: &str) -> Option<PathBuf> {
    picker.or(|| rfd::FileDialog::new().set_title(title).set_file_name(name).add_filter(extension.to_uppercase(), &[extension]).save_file())
}

pub fn pick_folder(picker: Picker, title: &str, start: Option<&Path>) -> Option<PathBuf> {
    picker.or(|| {
        let dialog = rfd::FileDialog::new().set_title(title);
        let dialog = match start.filter(|path| path.is_dir()) {
            Some(start) => dialog.set_directory(start),
            None => dialog,
        };
        dialog.pick_folder()
    })
}
