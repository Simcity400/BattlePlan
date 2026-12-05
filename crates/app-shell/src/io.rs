use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};

use app_state::document::{Document, Stored};
use app_state::library::Entry;
use app_state::session::{Branch, Evidence, Join, JoinChoice, Notice, Recording, RecordingId};
use dashboard_engine::{Delivery, Live, Progress, Read, Request, Store, Wanted};
use dataset::Instance;
use playback_clock::Extent;

use crate::pool::off_frame;

pub const NOT_A_RECORDING: &str = "This file isn’t a BattlePlan recording.";
pub const GONE: &str = "isn’t there any more";

pub type Segments = Vec<(u32, i32, i32)>;

fn choose_variant(variants: &[dataset::Discovered]) -> Option<&dataset::Discovered> {
    variants.iter().find(|variant| variant.certified).or(variants.first())
}

pub fn baked(cache: &timeline::Cache, identity: &[u8], branch: u64, segments: Option<&[(u32, i32, i32)]>) -> io::Result<Option<dataset::Manifest>> {
    let Some(segments) = segments else { return Ok(None) };
    let variants = dataset::chain_variants(cache, identity, branch, segments)?;
    Ok(choose_variant(&variants).map(|variant| variant.manifest.clone()))
}

pub fn recording_id(path: &Path) -> io::Result<RecordingId> {
    off_frame();
    if crate::native::is_native(path) {
        return crate::native::campaign(path).map_err(io::Error::other);
    }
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
    shown_as: Mutex<HashMap<u64, dataset::Recording>>,
    pub choices: std::collections::BTreeMap<u64, u64>,
    replay: Option<(Arc<replay::campaign::Replay>, String)>,
    source: Option<Arc<dashboard_base::Source>>,
    segments: HashMap<u64, Segments>,
    opened: Mutex<HashMap<u64, Result<Arc<Opened>, String>>>,
    countries: Mutex<Option<(u64, Result<Arc<crate::header::Countries>, String>)>>,
    variants: Mutex<HashMap<u64, String>>,
    lives: Mutex<HashMap<u64, Arc<Live>>>,
    pub unheld: Arc<unheld::Unheld>,
    native: Option<crate::native::Native>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordedWith {
    pub game_version: String,
    pub format: u16,
    pub mods: Vec<String>,
    pub dlc: Vec<String>,
}

pub struct Opened {
    pub held: dashboard_base::opened::Opened,
    span: timeline::Span,
}

impl dashboard_engine::Recorded for Opened {
    fn recording(&self) -> &dashboard_engine::live::Recording {
        self.held.source.replay_ref().recording()
    }

    fn branch(&self) -> u64 {
        self.held.branch
    }

    fn stretches(&self) -> &[(u32, i32, i32)] {
        &self.held.stretches
    }

    fn span(&self) -> timeline::Span {
        self.span
    }

    fn facts(&self) -> &dataset::Facts {
        &self.held.facts
    }

    fn scoped(&self, work: &mut dyn FnMut()) {
        self.held.source.in_scope(work);
    }
}

impl Reader {
    pub fn recorded_with(&self) -> Option<RecordedWith> {
        if let Some(native) = &self.native {
            let recorded = native.recorded();
            return Some(RecordedWith {
                game_version: recorded.identity.game_version.clone(),
                format: recorded.format.version(),
                mods: recorded.identity.mods.iter().map(|entry| entry.display_name.clone()).collect(),
                dlc: recorded.identity.dlc.iter().map(|entry| entry.id.clone()).collect(),
            });
        }
        let (replay, _) = self.replay.as_ref()?;
        Some(RecordedWith {
            game_version: replay.identity.game_version.clone(),
            format: replay.format.version(),
            mods: replay.identity.mods.iter().map(|entry| entry.display_name.clone()).collect(),
            dlc: replay.identity.dlc.iter().map(|entry| entry.id.clone()).collect(),
        })
    }

    pub fn native(&self) -> Option<&crate::native::Native> {
        self.native.as_ref()
    }

    pub fn format(&self) -> Format {
        if self.native.is_some() { Format::Native } else { Format::Old }
    }

    pub fn path(&self) -> PathBuf {
        self.path.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn variant(&self, branch: u64) -> Option<String> {
        self.variants.lock().unwrap_or_else(PoisonError::into_inner).get(&branch).cloned()
    }

    pub fn revision(&self) -> String {
        blake3::hash(&self.identity).to_hex().to_string()
    }

    pub fn superseded(&self) -> bool {
        self.native.as_ref().is_some_and(|native| native.reader().superseded())
    }

    pub fn holds(&self, recording: &RecordingId, revision: &str, joins: &app_state::session::Joins) -> bool {
        let chosen: Option<std::collections::BTreeMap<u64, u64>> = joins.iter().map(|(segment, parent)| Some((segment.parse().ok()?, parent.parse().ok()?))).collect();
        self.id == *recording && self.revision() == revision && chosen.as_ref() == Some(&self.choices)
    }

    pub fn replay(&self) -> Option<(Arc<replay::campaign::Replay>, String)> {
        self.replay.clone()
    }

    pub fn logs(&self, branch: u64) -> Result<crate::details::battle::Logs, String> {
        match &self.native {
            Some(native) => native.live(branch).map(crate::details::battle::Logs::Live),
            None => self.store(branch).map_err(|why| why.to_string())?.map(crate::details::battle::Logs::Store).ok_or_else(|| crate::details::battle::NOT_BAKED.to_owned()),
        }
    }

    pub fn map_source(&self) -> Result<Option<(viewer::embed::on_reader::Held, String)>, String> {
        match &self.native {
            Some(native) => native.on_reader().map(|on| Some((viewer::embed::on_reader::Held::Reader(on), self.revision()))),
            None => Ok(self.replay.clone().map(|(replay, revision)| (viewer::embed::on_reader::Held::Replay(replay), revision))),
        }
    }

    pub fn source(&self) -> Option<Arc<dashboard_base::Source>> {
        self.source.clone()
    }

    pub fn pieces(&self, branch: u64) -> Option<&Segments> {
        self.segments.get(&branch)
    }

    pub fn repoint(&self, path: PathBuf) {
        *self.path.write().unwrap_or_else(PoisonError::into_inner) = path;
    }

    pub fn groups(&self, branch: u64) -> crate::groups::Held {
        match &self.native {
            Some(native) => native.memberships(branch),
            None => Err(crate::groups::OLD_FORMAT.to_owned()),
        }
    }

    pub fn forget_failed_countries(&self) {
        let mut held = self.countries.lock().unwrap_or_else(PoisonError::into_inner);
        if held.as_ref().is_some_and(|(_, countries)| countries.is_err()) {
            *held = None;
        }
    }

    pub fn countries(&self, branch: u64, content_cache: &Path) -> Result<Arc<crate::header::Countries>, String> {
        off_frame();
        if let Some((held, countries)) = self.countries.lock().unwrap_or_else(PoisonError::into_inner).as_ref()
            && *held == branch
        {
            return countries.clone();
        }
        let countries = match &self.native {
            Some(native) => native.facts(branch).and_then(|facts| native.scoped(|| dashboard_base::stamps::span("header: countries", || crate::header::Countries::of_tenures(&facts.tenures, Arc::clone(&facts.identities), crate::presets::idea_category_presets(&facts.definitions, &facts.names))))).map(Arc::new),
            None => self.old_countries(branch, content_cache),
        };
        *self.countries.lock().unwrap_or_else(PoisonError::into_inner) = Some((branch, countries.clone()));
        countries
    }

    fn old_countries(&self, branch: u64, content_cache: &Path) -> Result<Arc<crate::header::Countries>, String> {
        self.opened(branch, content_cache)
            .and_then(|opened| {
                dashboard_base::stamps::span("header: countries", || {
                    crate::header::Countries::read(&opened.held.source, opened.held.branch, Arc::clone(&opened.held.facts.identities), crate::presets::idea_category_presets(&opened.held.facts.definitions, &opened.held.facts.names))
                })
            })
            .map(Arc::new)
    }

    pub fn live(&self, branch: u64, content_cache: &Path) -> Result<Arc<Live>, String> {
        off_frame();
        if let Some(native) = &self.native {
            return native.live(branch);
        }
        let mut lives = self.lives.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(live) = lives.get(&branch) {
            return Ok(Arc::clone(live));
        }
        let opened = self.opened(branch, content_cache)?;
        let live = Arc::new(dashboard_base::stamps::span("live reader", || Live::new(opened, catalogue::dataset, catalogue::recorded_series)));
        lives.insert(branch, Arc::clone(&live));
        Ok(live)
    }

    pub fn opened(&self, branch: u64, content_cache: &Path) -> Result<Arc<Opened>, String> {
        off_frame();
        let mut opened = self.opened.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(held) = opened.get(&branch) {
            return held.clone();
        }
        let made = self.open_branch(branch, content_cache);
        opened.insert(branch, made.clone());
        made
    }

    fn open_branch(&self, branch: u64, content_cache: &Path) -> Result<Arc<Opened>, String> {
        if self.native.is_some() {
            return Err(crate::native::NOT_BAKED.to_owned());
        }
        let source = self.source.as_ref().ok_or_else(|| NOT_OPENED.to_owned())?;
        let load = dashboard_base::opened::recorded(content_cache);
        let held = dashboard_base::stamps::span("open: branch and facts", || dashboard_base::opened::open(source, Some(branch), &load, |branch, stretches| bake_app::commands(source, branch, stretches))).map_err(|error| format!("Couldn’t read the recording’s history {branch}: {error}"))?;
        let span = timeline::Span::new(held.first, held.last).ok_or_else(|| format!("The recording’s history {branch} holds no recorded hour."))?;
        Ok(Arc::new(Opened { held, span }))
    }

    pub fn discard(&self, branch: u64, instance: &Instance, chunk: timeline::Span) -> Result<Rebuilt, String> {
        off_frame();
        let failed = |why: &str| format!("Couldn’t discard a damaged part of {instance}: {why}");
        let registration = catalogue::dataset(instance.name()).ok_or_else(|| failed("no dataset of that name is registered"))?;
        let store = self.stores.lock().unwrap_or_else(PoisonError::into_inner).remove(&branch);
        let recording = match store {
            Some(store) => store.lock().unwrap_or_else(PoisonError::into_inner).recording().clone(),
            None => self.shown_as.lock().unwrap_or_else(PoisonError::into_inner).get(&branch).cloned().ok_or_else(|| failed("nothing of this history was read"))?,
        };
        match dataset::discard_unit(&self.cache, &recording, registration, instance, chunk).map_err(|error| failed(&error.to_string()))? {
            true => Ok(Rebuilt::Done),
            false => Ok(Rebuilt::Held(bake::Skip::ReadersPresent.reason())),
        }
    }

    pub fn store(&self, branch: u64) -> io::Result<Option<Arc<Mutex<Store>>>> {
        off_frame();
        if self.native.is_some() {
            return Err(io::Error::other(crate::native::NOT_BAKED));
        }
        let mut stores = self.stores.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(store) = stores.get(&branch) {
            return Ok(Some(Arc::clone(store)));
        }
        let variants = match self.segments.get(&branch) {
            Some(segments) => dataset::chain_variants(&self.cache, &self.identity, branch, segments)?,
            None => Vec::new(),
        };
        let mut shown_as = self.shown_as.lock().unwrap_or_else(PoisonError::into_inner);
        let kept = shown_as.get(&branch).and_then(|shown| variants.iter().find(|variant| variant.manifest.recording == *shown));
        let (which, chosen) = match kept {
            Some(variant) => ("the variant this history was first shown with", variant),
            None => match choose_variant(&variants) {
                Some(variant) if variant.certified => ("the most recently written variant for this history", variant),
                Some(variant) => ("the most recently started variant for this history", variant),
                None => return Ok(None),
            },
        };
        let manifest = chosen.manifest.clone();
        shown_as.insert(branch, manifest.recording.clone());
        drop(shown_as);
        let variant = match &manifest.recording.content {
            Some((key, label)) => format!("{label} ({}), {which}", key.iter().take(6).map(|byte| format!("{byte:02x}")).collect::<String>()),
            None => "the variant that reads no installed content".to_owned(),
        };
        self.variants.lock().unwrap_or_else(PoisonError::into_inner).insert(branch, variant);
        let store = Arc::new(Mutex::new(Store::new(self.cache.clone(), manifest.recording, manifest.span, catalogue::dataset)));
        stores.insert(branch, Arc::clone(&store));
        Ok(Some(store))
    }

    pub fn cached_idea_presets(&self) -> Option<Vec<app_state::layout::PresetEntry>> {
        self.countries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .and_then(|(_, result)| result.as_ref().ok())
            .map(|countries| countries.idea_presets().to_vec())
    }
}

pub const STOPPED: &str = "the rebuild was stopped";
pub const NOT_OPENED: &str = "The recording was not opened for reading";
pub const IN_USE: &str = "Another BattlePlan is already using this data folder, so this one is closing";

pub const INSTANCE_LOCK: &str = "instance.lock";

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

fn first_chunk(cache: &timeline::Cache, recording: &Path) -> Result<(dataset::Manifest, timeline::Span), String> {
    let identity = dataset::recording_identity(recording).map_err(|error| error.to_string())?;
    let (branch, segments) = main_chain(recording)?;
    let manifest = baked(cache, &identity, branch, Some(&segments)).map_err(|error| error.to_string())?.ok_or("This recording has nothing baked.")?;
    let chunk = *dataset::chunks(manifest.span).first().ok_or("The baked branch holds no hours.")?;
    Ok((manifest, chunk))
}

fn first_unit(cache: &timeline::Cache, recording: &Path, instance: &Instance) -> Result<(timeline::CacheKey, timeline::Span), String> {
    let (manifest, chunk) = first_chunk(cache, recording)?;
    Ok((dataset::cache_key(&manifest.recording, instance, chunk), chunk))
}

pub fn hold_writer(guard: &Guard, cache: &Path, recording: &Path, instance: &Instance) -> Result<timeline::Writer<dataset::StateCodec>, String> {
    let cache = timeline::Cache::new(cache, u64::MAX).map_err(|error| error.to_string())?;
    let (key, chunk) = first_unit(&cache, recording, instance)?;
    guard.check(&cache.path(&key))?;
    let fresh = std::cell::Cell::new(false);
    let writer = cache.writer(&key, chunk, || dataset::StateCodec::of(instance.descriptor), || {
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
    let registration = catalogue::dataset(instance.name()).ok_or_else(|| format!("No dataset is named {}.", instance.name()))?;
    let (manifest, chunk) = first_chunk(&cache, recording)?;
    let keys = dataset::unit_keys(&manifest.recording, registration, instance, chunk);
    let mut damaged = Vec::new();
    if let Some(key) = &keys.chain {
        let path = cache.path(key);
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
        damaged.push(path);
    }
    for (_, key) in &keys.streams {
        let path = cache.stream_path(key);
        guard.check(&path)?;
        let mut bytes = std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        let index = (HEADER_BYTES + key.canonical().len()).next_multiple_of(8);
        if bytes.len() <= index {
            return Err(format!("{} holds no hour to damage.", path.display()));
        }
        bytes[index..].iter_mut().for_each(|byte| *byte = !*byte);
        std::fs::write(&path, &bytes).map_err(|error| format!("{}: {error}", path.display()))?;
        damaged.push(path);
    }
    damaged.into_iter().next().ok_or_else(|| format!("{instance} is baked into no file to damage."))
}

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
    if !path.exists() {
        return Err(format!("The recording {} {GONE}.", path.display()));
    }
    let before = revision_of(path).ok_or_else(|| format!("Couldn’t read the recording {}.", path.display()))?;
    let id = dashboard_base::stamps::span("open: recording id", || recording_id(path)).map_err(|error| format!("Couldn’t read the recording: {error}"))?;
    between()?;
    let read = if crate::native::is_native(path) { open_native(path, id, cache, joins) } else { (|| -> Result<(Recording, Reader), String> {
    let mut choices = std::collections::BTreeMap::new();
    for (segment, parent) in joins {
        let (Ok(segment), Ok(parent)) = (segment.parse::<u64>(), parent.parse::<u64>()) else {
            return Err(format!("The saved history choice {segment} → {parent} names a history this recording cannot hold."));
        };
        choices.insert(segment, parent);
    }
    let dashboard_base::opened::Indexed { source, metadata, stretches } = dashboard_base::stamps::span("open: recording index", || dashboard_base::opened::index(path, &choices)).map_err(|error| format!("Couldn’t open the recording: {error}"))?;
    let segments: HashMap<u64, Segments> = stretches.into_iter().collect();
    let replay = (source.replay(), source.key().revision.clone());
    crate::missing::log_changed("recorded with DLC", &[], &replay.0.identity.dlc.iter().map(|dlc| dlc.id.clone()).collect::<Vec<_>>());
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
    notices.extend(viewer::embed::omitted(&replay.0).map(|omits| Notice::MapOnly { omits: omits.to_owned() }));
    notices.extend(dashboard_base::opened::unverified(&source).map(|warning| Notice::UnrecognisedBuild { version: warning }));
    let identity = dataset::revision_identity(replay.0.recording().revision().into());
    let cache = timeline::Cache::new(cache, u64::MAX).map_err(|error| format!("Couldn’t prepare the data folder: {error}"))?;
    let player_slot = metadata.player_country_id.as_deref().and_then(|id| id.parse::<u32>().ok());
    let recording = Recording { id: id.clone(), revision: blake3::hash(&identity).to_hex().to_string(), path: path.to_owned(), name: metadata.name.clone(), player_slot, branches, notices };
    Ok((recording, Reader { id, path: std::sync::RwLock::new(path.to_owned()), identity, cache, stores: Mutex::default(), shown_as: Mutex::default(), choices, replay: Some(replay), source: Some(source), segments, opened: Mutex::default(), countries: Mutex::default(), variants: Mutex::default(), lives: Mutex::default(), unheld: Arc::default(), native: None }))
    })() };
    if revision_of(path).as_ref() != Some(&before) {
        return Err(CHANGED_WHILE_OPENING.to_owned());
    }
    read
}

pub fn admit(path: &Path, cache: &Path, joins: &app_state::session::Joins) -> Result<(Recording, Reader), String> {
    use std::io::Read as _;
    off_frame();
    let mut header = [0; recording_format::header::HEADER_BYTES];
    let checked = match std::fs::File::open(path) {
        Ok(mut file) => match file.read_exact(&mut header) {
            Ok(()) => recording_format::header::check(&header),
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Err(recording_format::refused::Refused::NotARecording),
            Err(error) => Err(error.into()),
        },
        Err(error) => Err(error.into()),
    };
    checked.map_err(|refused| format!("{}: {}: {refused}", path.display(), refused.name()))?;
    let id = crate::native::campaign(path)?;
    open_native(path, id, cache, joins)
}

pub fn reopen(path: &Path, cache: &Path, joins: &app_state::session::Joins) -> Result<(Recording, Reader), String> {
    off_frame();
    let once = || -> Result<(Recording, Reader), String> {
        if !path.exists() {
            return Err(format!("The recording {} {GONE}.", path.display()));
        }
        if !crate::native::is_native(path) {
            return Err(NOT_A_RECORDING.into());
        }
        let id = recording_id(path).map_err(|error| format!("Couldn’t read the recording: {error}"))?;
        open_native(path, id, cache, joins)
    };
    once().or_else(|_| once())
}

fn open_native(path: &Path, id: RecordingId, cache: &Path, joins: &app_state::session::Joins) -> Result<(Recording, Reader), String> {
    let crate::native::Opened { native, recording, identity, choices } = crate::native::Native::open(path, id, joins)?;
    let cache = timeline::Cache::new(cache, u64::MAX).map_err(|error| format!("Couldn’t prepare the data folder: {error}"))?;
    let reader = Reader { id: recording.id.clone(), path: std::sync::RwLock::new(path.to_owned()), identity, cache, stores: Mutex::default(), shown_as: Mutex::default(), choices, replay: None, source: None, segments: HashMap::new(), opened: Mutex::default(), countries: Mutex::default(), variants: Mutex::default(), lives: Mutex::default(), unheld: Arc::default(), native: Some(native) };
    Ok((recording, reader))
}

pub fn list(folder: &Path) -> Result<Vec<Entry>, String> {
    off_frame();
    let unread = |error: io::Error| format!("{} {error}", app_state::library::UNREAD);
    let named = |path: &Path| path.file_stem().or(path.file_name()).unwrap_or_default().to_string_lossy().into_owned();
    let skipped = |path: PathBuf, why: String| Entry { id: RecordingId(String::new()), name: named(&path), path, unread: Some(why) };
    let mut pending = vec![folder.to_owned()];
    let mut entries = Vec::new();
    while let Some(directory) = pending.pop() {
        let listing = match std::fs::read_dir(&directory) {
            Ok(listing) => listing,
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
                entries.push(match recording_id(&path) {
                    Ok(id) => Entry { id, name: named(&path), path, unread: None },
                    Err(error) => skipped(path, error.to_string()),
                });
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

pub fn write<T: Document>(published: &crate::publish::Published, path: &Path, document: &Stored<T>, stopped: &AtomicBool) -> Result<Option<String>, String> {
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

pub fn live(instance: &Instance) -> bool {
    catalogue::dataset(instance.name()).is_some_and(catalogue::read_live)
}

pub fn deliver_live(live: &Live, asks: &[(Instance, Request)], wanted: &Wanted) -> Vec<Delivery> {
    off_frame();
    live.deliver(asks, wanted)
}

pub fn answered(reader: &Reader, deliveries: Vec<Delivery>) -> Vec<Delivery> {
    if reader.superseded() { Vec::new() } else { deliveries }
}

pub fn whole(extent: Extent) -> Progress {
    let span = timeline::Span::new(extent.first, extent.last.max(extent.first));
    let hours = span.map_or(0, |span| u64::try_from(dataset::hours(span)).unwrap_or(0));
    let days = span.map_or(0, |span| u64::from(span.day_count()));
    Progress { hours_baked: hours, hours, days_baked: days, days, revision: 0 }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Native,
    Old,
}

pub fn progress(store: Option<&Mutex<Store>>, instances: &[Instance], extent: Extent, format: Format) -> Vec<Progress> {
    off_frame();
    let mut store = store.map(|store| store.lock().unwrap_or_else(PoisonError::into_inner));
    instances
        .iter()
        .map(|instance| match store.as_mut() {
            _ if format == Format::Native || live(instance) => whole(extent),
            Some(store) => store.progress(instance),
            None => Progress::default(),
        })
        .collect()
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

pub fn pick_program(title: &str) -> Option<PathBuf> {
    off_frame();
    rfd::FileDialog::new().set_title(title).pick_file()
}

pub fn pick_save(title: &str, name: &str) -> Option<PathBuf> {
    off_frame();
    rfd::FileDialog::new().set_title(title).set_file_name(name).add_filter("json", &["json"]).save_file()
}

pub fn pick_media(title: &str, name: &str, extension: &str) -> Option<PathBuf> {
    off_frame();
    rfd::FileDialog::new().set_title(title).set_file_name(name).add_filter(extension.to_uppercase(), &[extension]).save_file()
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
mod scan_tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("battleplan-scan-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("older")).unwrap();
        folder
    }

    fn healthy(path: &Path, campaign: &[u8]) {
        dashboard_base::test_fixtures::bakeable_recording(path, campaign, 2);
    }

    #[test]
    fn a_scan_lists_every_readable_recording_and_names_each_file_it_could_not_read() {
        let folder = folder("bad-file");
        healthy(&folder.join("north.battleplan"), b"campaign-north");
        healthy(&folder.join("older").join("north.battleplan"), b"campaign-older");
        let bytes = std::fs::read(folder.join("north.battleplan")).unwrap();
        std::fs::write(folder.join("truncated.battleplan"), &bytes[..bytes.len().min(64)]).unwrap();
        let listed = list(&folder).expect("a folder holding one unreadable file is still listed");
        let readable: Vec<_> = listed.iter().filter(|entry| entry.unread.is_none()).map(|entry| entry.path.clone()).collect();
        assert_eq!(readable, [folder.join("north.battleplan"), folder.join("older").join("north.battleplan")], "both healthy recordings are listed: {listed:#?}");
        let unread: Vec<_> = listed.iter().filter_map(|entry| entry.unread.as_ref().map(|why| (entry.name.clone(), why.clone()))).collect();
        assert!(matches!(&unread[..], [(name, why)] if name == "truncated" && !why.is_empty()), "the truncated file is named with its reason: {unread:?}");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn opening_a_recording_that_is_gone_names_it() {
        let folder = folder("gone");
        let gone = folder.join("left behind.battleplan");
        let why = open(&gone, &folder.join("cache"), &Default::default()).err().expect("a missing file cannot open");
        assert!(why.contains(&gone.display().to_string()) && why.contains(GONE), "{why}");
        let _ = std::fs::remove_dir_all(&folder);
    }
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

    #[test]
    fn a_discard_removes_the_stores_own_variant_and_the_store_reopens_on_it() {
        let folder = std::env::temp_dir().join(format!("battleplan-variant-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let cache = timeline::Cache::new(&folder, u64::MAX).unwrap();
        let identity = b"campaign".to_vec();
        let segments: Segments = vec![(1, 0, 719)];
        let span = timeline::Span::new(0, 719).unwrap();
        let variant = |byte: u8| dataset::Recording { identity: identity.clone(), branch: 4, segments: segments.clone(), content: Some(([byte; 32], "english".into())) };
        let (shown, newer) = (variant(1), variant(2));
        let descriptor = catalogue::datasets().map(dataset::Registration::descriptor).find(|descriptor| descriptor.params(std::iter::empty()).is_ok()).expect("a registered dataset without parameters");
        let instance = descriptor.instance(descriptor.params(std::iter::empty()).unwrap());
        let registration = catalogue::dataset(instance.name()).unwrap();
        let chunk = *dataset::chunks(span).first().unwrap();
        let files = |recording: &dataset::Recording| {
            let keys = dataset::unit_keys(recording, registration, &instance, chunk);
            keys.chain.iter().map(|key| cache.path(key)).chain(keys.streams.iter().map(|(_, key)| cache.stream_path(key))).collect::<Vec<_>>()
        };
        for path in files(&shown).iter().chain(&files(&newer)) {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"unit").unwrap();
        }
        dataset::write_manifest(&cache, &dataset::Manifest { recording: shown.clone(), span }).unwrap();
        let reader = Reader { id: RecordingId("campaign".into()), path: std::sync::RwLock::new(folder.join("campaign.battleplan")), identity: identity.clone(), cache: cache.clone(), stores: Mutex::default(), shown_as: Mutex::default(), choices: std::collections::BTreeMap::new(), replay: None, source: None, segments: HashMap::from([(4, segments.clone())]), opened: Mutex::default(), countries: Mutex::default(), variants: Mutex::default(), lives: Mutex::default(), unheld: Arc::default(), native: None };
        let store = reader.store(4).unwrap().expect("the shown variant is baked");
        assert_eq!(*store.lock().unwrap().recording(), shown);
        let later = dataset::Manifest { recording: newer.clone(), span };
        dataset::write_manifest(&cache, &later).unwrap();
        std::fs::File::options().write(true).open(dataset::manifest_path(&cache, &later)).unwrap().set_modified(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(4_000_000_000)).unwrap();
        assert_eq!(dataset::chain_manifests(&cache, &identity, 4, &segments).unwrap()[0].recording, newer, "the other variant is now the most recently written");
        drop(store);
        assert_eq!(reader.discard(4, &instance, chunk), Ok(Rebuilt::Done));
        assert!(files(&shown).iter().all(|path| !path.exists()), "the variant the store read is discarded");
        assert!(files(&newer).iter().all(|path| path.exists()), "the other variant is left alone");
        let reopened = reader.store(4).unwrap().expect("the store reopens");
        assert_eq!(*reopened.lock().unwrap().recording(), shown, "on the variant it was shown with, not the most recently written");
        let _ = std::fs::remove_dir_all(&folder);
    }

    fn test_reader(folder: &Path, cache: &timeline::Cache, identity: &[u8], branch: u64, segments: &Segments) -> Reader {
        Reader {
            id: RecordingId("campaign".into()),
            path: std::sync::RwLock::new(folder.join("campaign.battleplan")),
            identity: identity.to_vec(),
            cache: cache.clone(),
            stores: Mutex::default(),
            shown_as: Mutex::default(),
            choices: std::collections::BTreeMap::new(),
            replay: None,
            source: None,
            segments: HashMap::from([(branch, segments.clone())]),
            opened: Mutex::default(),
            countries: Mutex::default(),
            variants: Mutex::default(),
            lives: Mutex::default(),
            unheld: Arc::default(),
            native: None,
        }
    }

    fn set_mtime(path: &Path, seconds: u64) {
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(seconds))
            .unwrap();
    }

    #[test]
    fn a_started_chain_with_no_manifest_opens_its_store_and_reads_the_units_already_written() {
        let folder = std::env::temp_dir().join(format!("battleplan-started-only-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let cache = timeline::Cache::new(&folder, u64::MAX).unwrap();
        let identity = b"campaign-started".to_vec();
        let segments: Segments = vec![(1, 0, 719)];
        let span = timeline::Span::new(0, 719).unwrap();
        let recording = dataset::Recording {
            identity: identity.clone(),
            branch: 4,
            segments: segments.clone(),
            content: Some(([7; 32], "english".into())),
        };
        let manifest = dataset::Manifest { recording: recording.clone(), span };
        dataset::write_discovery(&cache, &manifest).unwrap();
        assert!(!dataset::manifest_path(&cache, &manifest).exists());

        let mut tables = catalogue::datasets().filter(|reg| reg.descriptor().shape == dataset::Shape::Table && reg.chain());
        let written_desc = tables.next().expect("a registered table dataset with a chain").descriptor();
        let absent_desc = tables.next().expect("a second registered table dataset with a chain").descriptor();
        let written = written_desc.instance(written_desc.defaults());
        let absent = absent_desc.instance(absent_desc.defaults());
        let chunk = *dataset::chunks(span).first().unwrap();
        let key = dataset::cache_key(&recording, &written, chunk);
        let mut writer = cache.writer(&key, chunk, || dataset::StateCodec::of(written.descriptor), || Arc::new(dataset::State::default())).unwrap();
        let state = Arc::new(dataset::State::default());
        for hour in 1..=47 {
            writer.append_hour(hour, Some(&state)).unwrap();
        }
        writer.close().unwrap();

        assert_eq!(baked(&cache, &identity, 4, Some(&segments)).unwrap(), Some(manifest), "io::baked discovers a started chain with no manifest");
        let reader = test_reader(&folder, &cache, &identity, 4, &segments);
        let store = reader.store(4).unwrap().expect("a started chain with no manifest opens its store");
        assert_eq!(*store.lock().unwrap().recording(), recording);

        let ask = |hour: i32, serial: u64| Request { source: 0, hour, generation: 1, serial, window: None };
        let mut guard = store.lock().unwrap();
        let exact = guard.read(&written, &ask(24, 1));
        assert!(matches!(exact.found, dashboard_engine::Found::Reading { shows: 24, .. }), "written hours read directly: {:?}", exact.found);
        let beyond = guard.read(&written, &ask(100, 2));
        assert!(matches!(beyond.found, dashboard_engine::Found::Reading { shows: 47, quality: timeline::Quality::Beyond, .. }), "hours past the frontier clamp to what is committed: {:?}", beyond.found);
        let missing = guard.read(&absent, &ask(24, 3));
        assert!(matches!(missing.found, dashboard_engine::Found::Nothing), "unwritten units are absent, never an error: {:?}", missing.found);
        drop(guard);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_certified_variant_is_preferred_to_a_started_one() {
        let folder = std::env::temp_dir().join(format!("battleplan-certified-pref-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let cache = timeline::Cache::new(&folder, u64::MAX).unwrap();
        let identity = b"campaign-certified".to_vec();
        let segments: Segments = vec![(1, 0, 719)];
        let span = timeline::Span::new(0, 719).unwrap();
        let variant = |byte: u8| dataset::Recording {
            identity: identity.clone(),
            branch: 4,
            segments: segments.clone(),
            content: Some(([byte; 32], "english".into())),
        };
        let certified = dataset::Manifest { recording: variant(1), span };
        let started = dataset::Manifest { recording: variant(2), span };
        dataset::write_manifest(&cache, &certified).unwrap();
        set_mtime(&dataset::manifest_path(&cache, &certified), 2_000_000_000);
        dataset::write_discovery(&cache, &started).unwrap();
        set_mtime(&dataset::discovery_path(&cache, &started), 4_000_000_000);

        let listed = dataset::chain_variants(&cache, &identity, 4, &segments).unwrap();
        assert_eq!(listed[0].manifest, started, "the started variant is more recent");
        assert!(!listed[0].certified);
        assert_eq!(listed[1].manifest, certified);
        assert!(listed[1].certified);

        assert_eq!(baked(&cache, &identity, 4, Some(&segments)).unwrap(), Some(certified.clone()), "io::baked prefers a certified variant to a newer started one");
        let reader = test_reader(&folder, &cache, &identity, 4, &segments);
        let store = reader.store(4).unwrap().expect("opens the certified variant");
        assert_eq!(*store.lock().unwrap().recording(), certified.recording, "Reader::store prefers a certified variant to a newer started one");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_stores_own_variant_is_preferred_to_both() {
        let folder = std::env::temp_dir().join(format!("battleplan-own-variant-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let cache = timeline::Cache::new(&folder, u64::MAX).unwrap();
        let identity = b"campaign-own".to_vec();
        let segments: Segments = vec![(1, 0, 719)];
        let span = timeline::Span::new(0, 719).unwrap();
        let variant = |byte: u8| dataset::Recording {
            identity: identity.clone(),
            branch: 4,
            segments: segments.clone(),
            content: Some(([byte; 32], "english".into())),
        };
        let own = dataset::Manifest { recording: variant(1), span };
        let certified = dataset::Manifest { recording: variant(2), span };
        let started = dataset::Manifest { recording: variant(3), span };
        dataset::write_discovery(&cache, &own).unwrap();
        set_mtime(&dataset::discovery_path(&cache, &own), 1_000_000_000);

        let reader = test_reader(&folder, &cache, &identity, 4, &segments);
        let store = reader.store(4).unwrap().expect("opens the started variant first shown");
        assert_eq!(*store.lock().unwrap().recording(), own.recording);
        drop(store);

        dataset::write_manifest(&cache, &certified).unwrap();
        set_mtime(&dataset::manifest_path(&cache, &certified), 3_000_000_000);
        dataset::write_discovery(&cache, &started).unwrap();
        set_mtime(&dataset::discovery_path(&cache, &started), 4_000_000_000);

        reader.stores.lock().unwrap().remove(&4);
        let reopened = reader.store(4).unwrap().expect("reopens on the store's own variant");
        assert_eq!(*reopened.lock().unwrap().recording(), own.recording, "shown_as is preferred over both a newer certified variant and a newer started variant");
        let _ = std::fs::remove_dir_all(&folder);
    }
}
