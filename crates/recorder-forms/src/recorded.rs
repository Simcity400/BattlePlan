use std::collections::BTreeSet;
use std::io;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use recording::RecordingSource;
use recording_format::{Codec, RecordingFile, Revision};
use replay::campaign::file;
use replay::campaign::refresh_lock::{self, check_cancelled};
use replay::campaign::tighten::Original;
use replay::campaign::recorded::{Recorded, Threads, Which};
use replay_data::codec::invalid_static;

use crate::rebuild::{self, CacheBuildOptions, Demand, ProgressSink, RebuildOptions, RebuildReport, ShardReadySink, is_cancelled};
use crate::local_cache::Lacking;
use crate::{cache, local_cache};

const DAMAGED_SAVE: &str = "The recording has a damaged revision. Its saved analytics were left in place.";
const CHANGED_WHILE_UPDATING: &str = "The recording changed while its analytics were updating";

pub type CanWriteIn = Arc<dyn Fn(&Path) -> bool + Send + Sync>;

#[derive(Clone, Default)]
pub struct OpenControl {
    pub cancel: Option<Arc<AtomicBool>>,
    pub progress: Option<ProgressSink>,
    pub can_write_in: Option<CanWriteIn>,
    pub replaced_in_place: Option<Arc<AtomicBool>>,
    pub wanted_groups: Option<BTreeSet<String>>,
    pub demand: Arc<Demand>,
    pub lanes: Option<NonZeroUsize>,
    pub on_shard_ready: Option<ShardReadySink>,
    pub cache_root: Option<PathBuf>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Views {
    #[default]
    Current,
    Updating,
    Stale { stale_groups: usize, total_groups: usize },
    ThisSession,
    StillRecording,
    NotUpdated(String),
}

pub struct Viewed {
    pub recorded: Recorded,
    pub views: Views,
    pub lacking: Option<Lacking>,
}

pub enum Refreshed {
    Updated { viewed: Box<Viewed>, replaced_in_place: bool },
    Kept(Views),
}

pub fn open_immediate(path: &Path, threads: Threads, cache_root: Option<&Path>) -> io::Result<Viewed> {
    open_saved(path, threads, None, cache_root, &[])
}

pub fn open(path: &Path, threads: Threads, control: &OpenControl) -> io::Result<Viewed> {
    check_cancelled(control.cancel.as_deref())?;
    let (views, lacking) = match refresh_for_open(path, control)? {
        RefreshOutcome::Ready(lacking) => (None, lacking),
        RefreshOutcome::Kept(views) => (Some(views), Vec::new()),
    };
    open_saved(path, threads, views, control.cache_root.as_deref(), &lacking)
}

pub fn refresh(path: &Path, threads: Threads, control: &OpenControl, on_waiting: impl Fn(), opened: Option<Arc<Recorded>>) -> io::Result<Refreshed> {
    check_cancelled(control.cancel.as_deref())?;
    let _guard = refresh_lock::acquire(path, control.cancel.as_deref(), on_waiting)?;
    match refresh_locked(path, control, opened)? {
        RefreshOutcome::Ready(lacking) => {
            let viewed = open_saved(path, threads, None, control.cache_root.as_deref(), &lacking)?;
            Ok(Refreshed::Updated { viewed: Box::new(viewed), replaced_in_place: false })
        }
        RefreshOutcome::Kept(views) => Ok(Refreshed::Kept(views)),
    }
}

pub fn work_ahead(path: &Path, cache_root: PathBuf) -> io::Result<()> {
    if refresh_lock::is_active(path) {
        return Ok(());
    }
    let control = OpenControl { lanes: Some(NonZeroUsize::MIN), cache_root: Some(cache_root), ..OpenControl::default() };
    match refresh(path, Threads::Inline, &control, || {}, None)? {
        Refreshed::Updated { .. } | Refreshed::Kept(Views::Current | Views::StillRecording) => Ok(()),
        Refreshed::Kept(Views::NotUpdated(why)) => Err(io::Error::other(why)),
        Refreshed::Kept(views) => Err(io::Error::other(format!("{views:?}"))),
    }
}

pub fn attach_overlays(recorded: &Recorded, overlays: Vec<Arc<RecordingSource>>) -> Option<Viewed> {
    let updated = recorded.with_overlays(overlays)?;
    let missing = local_cache::missing_groups(updated.reader());
    let views = if missing.is_empty() {
        Views::Current
    } else if updated.path().is_some_and(refresh_lock::is_active) {
        Views::Updating
    } else {
        Views::Stale { stale_groups: missing.len(), total_groups: cache::expected_groups().len() }
    };
    Some(Viewed { recorded: updated, views, lacking: None })
}

pub fn rebuild_forms_file(src_path: &Path, dst_path: &Path, options: &RebuildOptions) -> io::Result<RebuildReport> {
    let src = file::open_reading(src_path)?;
    if dst_path.try_exists()? && same_file::is_same_file(src_path, dst_path)? {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "A rebuild needs a different output file from its input recording"));
    }
    if src.damaged_roots() > 0 {
        return Err(invalid_static(DAMAGED_SAVE));
    }
    if file::saved_revision(&src)?.is_some_and(|saved| saved != src.revision()) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "The recording has unsaved changes"));
    }
    let (tmp, report) = rebuild_temporary(&src, dst_path.parent().unwrap_or(Path::new(".")), options)?;
    if let Err(error) = std::fs::rename(&tmp, dst_path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(error);
    }
    Ok(report)
}

fn open_saved(path: &Path, threads: Threads, views: Option<Views>, cache_root: Option<&Path>, lacking: &[Lacking]) -> io::Result<Viewed> {
    let root = cache_root.map_or_else(local_cache::cache_root, Path::to_owned);
    let (recorded, newest) = Recorded::open_revision(path, Which::Saved, threads, |primary| local_cache::load_overlays_in(&root, primary, lacking))?;
    let views = views.unwrap_or_else(|| classify_views(path, &recorded, newest.revision, newest.damaged_roots));
    Ok(Viewed { recorded, views, lacking: lacking.last().copied() })
}

fn classify_views(path: &Path, recorded: &Recorded, newest: Revision, damaged_roots: usize) -> Views {
    let Some(file) = recorded.reader().file() else {
        return Views::Current;
    };
    if file.runs().is_empty() {
        return Views::Current;
    }
    let missing = local_cache::missing_groups(recorded.reader());
    if missing.is_empty() {
        return Views::Current;
    }
    if damaged_roots > 0 {
        return Views::NotUpdated(DAMAGED_SAVE.to_owned());
    }
    if !file.root().open.is_empty() || recorded.revision() != newest {
        return Views::StillRecording;
    }
    if refresh_lock::is_active(path) {
        return Views::Updating;
    }
    Views::Stale { stale_groups: missing.len(), total_groups: cache::expected_groups().len() }
}

fn refresh_path(folder: &Path) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    folder.join(format!(".battleplan.{}.{seq}.refresh.tmp", std::process::id()))
}

fn holds_what(opened: &Recorded, src: &RecordingFile) -> bool {
    opened.reader().file().is_some_and(|file| file.identity() == src.identity())
}

fn facts_for_rebuild(src: &RecordingFile, opened: Option<&Recorded>) -> io::Result<rebuild::Facts> {
    let name = recording_facts::SESSION_FACTS;
    let pack = if let Some(current) = opened.filter(|current| holds_what(current, src)) {
        current.reader().facts().slice(name)
    } else if let Some((format, read, offset, length)) = src.fact_extent(name)? {
        Some((format, recording::FactSlice::File { read, offset, length }))
    } else {
        src.fact(name)?.map(|(format, bytes)| (format, recording::FactSlice::Bytes(Arc::new(bytes))))
    };
    let sessions = file::read_records(src)?.0.sessions;
    let identity = sessions.first().map(|first| first.identity.with_sessions_loaded(sessions.iter().map(|session| &session.identity)));
    let withheld = identity.as_ref().and_then(|first| recording_facts::unverified(first, sessions.iter().map(|session| &session.identity)));
    Ok(recording_facts::facts_from_slice(pack, identity.as_ref(), withheld.as_deref()))
}

fn rebuild_temporary(src: &RecordingFile, folder: &Path, options: &RebuildOptions) -> io::Result<(PathBuf, RebuildReport)> {
    let facts = facts_for_rebuild(src, None)?;
    let mut opts = options.clone();
    if opts.resume_caller.is_none() {
        opts.resume_caller = recording_writer::caller_state(src)?;
    }
    loop {
        let path = refresh_path(folder);
        match rebuild::rebuild_to_path(src, &path, &facts, &opts) {
            Ok(report) => return Ok((path, report)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
}

enum RefreshOutcome {
    Ready(Vec<Lacking>),
    Kept(Views),
}

fn cache_options_from(control: &OpenControl, wanted_groups: BTreeSet<String>, already_cached: BTreeSet<String>, lacking: Option<Lacking>, primary: Option<Arc<RecordingSource>>) -> CacheBuildOptions {
    CacheBuildOptions {
        wanted_groups,
        codec: Some(Codec::Lz4),
        demand: Arc::clone(&control.demand),
        lanes: control.lanes,
        primary,
        cancel: control.cancel.clone(),
        progress: control.progress.clone(),
        on_shard_ready: control.on_shard_ready.clone(),
        cache_root: control.cache_root.clone(),
        already_cached,
        lacking,
    }
}

fn refresh_for_open(path: &Path, control: &OpenControl) -> io::Result<RefreshOutcome> {
    check_cancelled(control.cancel.as_deref())?;
    let _guard = refresh_lock::acquire(path, control.cancel.as_deref(), || {})?;
    refresh_locked(path, control, None)
}

fn refresh_locked(path: &Path, control: &OpenControl, opened: Option<Arc<Recorded>>) -> io::Result<RefreshOutcome> {
    check_cancelled(control.cancel.as_deref())?;
    let source = match Original::open(path) {
        Ok(src) => src,
        Err(error) => return Ok(RefreshOutcome::Kept(Views::NotUpdated(error.to_string()))),
    };
    let src = &source.file;
    if let Some(opened) = &opened
        && !holds_what(opened, src)
    {
        return Ok(RefreshOutcome::Kept(Views::NotUpdated(CHANGED_WHILE_UPDATING.to_owned())));
    }
    if src.runs().is_empty() {
        return Ok(RefreshOutcome::Ready(Vec::new()));
    }
    let wanted = control.wanted_groups.clone().unwrap_or_else(cache::all_group_names);
    let root = control.cache_root.clone().unwrap_or_else(local_cache::cache_root);
    let complete = local_cache::cached_groups_on_disk_in(&root, src, &[]);
    if wanted.is_subset(&complete) {
        return Ok(RefreshOutcome::Ready(Vec::new()));
    }
    if src.damaged_roots() > 0 {
        return Ok(RefreshOutcome::Kept(Views::NotUpdated(DAMAGED_SAVE.to_owned())));
    }
    match source.still_recording(path) {
        Ok(true) => return Ok(RefreshOutcome::Kept(Views::StillRecording)),
        Ok(false) => {}
        Err(error) => return Ok(RefreshOutcome::Kept(Views::NotUpdated(error.to_string()))),
    }
    let facts = match facts_for_rebuild(src, opened.as_deref()) {
        Ok(facts) => facts,
        Err(error) => return Ok(RefreshOutcome::Kept(Views::NotUpdated(error.to_string()))),
    };
    let mut shown = opened.as_deref().map_or_else(|| complete.clone(), |opened| local_cache::present_groups(opened.reader()));
    let primary = opened.and_then(|opened| opened.reader().primary_file()).filter(|primary| primary.recording_file().revision() == src.revision());
    let lacking = facts.definitions.lacking();
    let kept_while_lacking = lacking.map(|lacking| local_cache::kept_files(&root, src, Some(&lacking))).unwrap_or_default();
    let already: BTreeSet<String> = kept_while_lacking.iter().flat_map(|(_, groups)| groups).chain(&complete).cloned().collect();
    if wanted.is_subset(&already) {
        return Ok(RefreshOutcome::Ready(lacking.into_iter().collect()));
    }
    if let Some(show) = &control.on_shard_ready {
        let mut kept = local_cache::kept_files(&root, src, None);
        kept.extend(kept_while_lacking);
        kept.sort_by_cached_key(|(_, groups)| (!control.demand.awaits(groups), !groups.iter().all(|group| complete.contains(group)), std::cmp::Reverse(groups.len())));
        kept.retain(|(_, groups)| groups.iter().fold(false, |new, group| shown.insert(group.clone()) || new));
        kept.into_iter().for_each(|(path, groups)| show(path, groups));
    }
    let options = cache_options_from(control, wanted, already, lacking, primary);
    let result = rebuild::build_groups_to_cache(src, &facts, &options);
    src.clear_bundle_cache();
    recording_format::codec::release_encoder();
    engine_allocation::collect();
    match result {
        Ok(unsettled) => {
            check_cancelled(control.cancel.as_deref())?;
            if !source.still_same(path) {
                return Ok(RefreshOutcome::Kept(Views::NotUpdated(CHANGED_WHILE_UPDATING.to_owned())));
            }
            Ok(RefreshOutcome::Ready(lacking.into_iter().chain(unsettled).collect()))
        }
        Err(error) if is_cancelled(&error) => Err(error),
        Err(error) => Ok(RefreshOutcome::Kept(Views::NotUpdated(error.to_string()))),
    }
}

