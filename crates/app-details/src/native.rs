use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use app_state::session::{Branch, Evidence, Join, JoinChoice, Joins, Notice, Recording, RecordingId};
use dashboard_live::{Live, OnReader};
use playback_clock::Extent;
use recording::{Candidate, Choices, Line, Reader, RunId, Stretch};
use recorder_forms::recorded::{OpenControl, Refreshed, Viewed, Views};
use replay::campaign::recorded::{Recorded, Threads};

static OPEN: Mutex<Vec<Weak<Recorded>>> = Mutex::new(Vec::new());

pub const NO_CAMPAIGN: &str = "The recording names no campaign, so BattlePlan cannot tell which campaign it belongs to";
pub const NO_HISTORY: &str = "The recording holds no history the map could show";

pub fn readers_open() -> usize {
    let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
    open.retain(|held| held.strong_count() > 0);
    open.len()
}

pub fn campaign(path: &Path) -> std::io::Result<RecordingId> {
    named_campaign(replay::campaign::file::newest(path)?)
}

pub fn campaign_held(file: &std::fs::File) -> std::io::Result<RecordingId> {
    named_campaign(replay::campaign::file::newest_of(file)?)
}

fn named_campaign(newest: replay::campaign::file::Newest) -> std::io::Result<RecordingId> {
    let campaign = newest.campaign.filter(|campaign| !campaign.is_empty()).ok_or_else(|| std::io::Error::other(NO_CAMPAIGN))?;
    Ok(hex(&campaign))
}

pub(crate) fn saved_identity(path: &Path) -> std::io::Result<Vec<u8>> {
    let saved = replay::campaign::file::newest(path)?.identity.ok_or_else(|| std::io::Error::other("the recording holds no saved revision yet, so it has no key"))?;
    Ok(recording_line::revision_identity(recording_line::Revision { number: saved.number, length: saved.length, root: saved.root }))
}

pub fn campaign_of(recorded: &Recorded) -> RecordingId {
    hex(&recorded.campaign_id)
}

pub fn origin(recorded: &Recorded) -> String {
    let mut hash = blake3::Hasher::new();
    match recorded.cursors.first() {
        Some(cursor) => {
            hash.update(&cursor.session.to_le_bytes());
            hash.update(&cursor.capture.to_le_bytes());
            hash.update(cursor.source.as_bytes());
        }
        None => {
            hash.update(&recording_line::revision_identity(recorded.reader().revision()));
        }
    }
    hash.finalize().to_hex().to_string()
}

fn hex(bytes: &[u8]) -> RecordingId {
    RecordingId(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub struct Native {
    recorded: Arc<Recorded>,
    views: Views,
    choices: Choices,
    main: Option<u64>,
    withheld: Option<String>,
    tables: recording_facts::Scope,
    lives: Mutex<HashMap<u64, Result<(Arc<Live>, dataset::Facts), String>>>,
    show_hidden: bool,
    memberships: Mutex<HashMap<u64, crate::groups::Held>>,
    map: Mutex<Option<Result<Arc<playback_frames::on_reader::OnReader>, String>>>,
    commands: OnceLock<Arc<recording_facts::commands::Records>>,
    forms: Option<PathBuf>,
    header_cache: Mutex<HashMap<u64, Option<Arc<crate::header_cache::CachedBranchHeader>>>>,
    held_dirs: Mutex<Option<(PathBuf, PathBuf)>>,
}

pub struct Opened {
    pub native: Native,
    pub recording: Recording,
    pub identity: Vec<u8>,
    pub choices: BTreeMap<u64, u64>,
}

fn evidence(evidence: recording::Evidence) -> Evidence {
    match evidence {
        recording::Evidence::Process | recording::Evidence::Only | recording::Evidence::Counters => Evidence::Confirmed,
        recording::Evidence::Unrecorded => Evidence::Unrecorded,
        recording::Evidence::Unconfirmed => Evidence::Unconfirmed,
        recording::Evidence::Chosen => Evidence::Chosen,
    }
}

fn open_evidence(evidence: recording::Evidence) -> bool {
    matches!(evidence, recording::Evidence::Unconfirmed | recording::Evidence::Unrecorded | recording::Evidence::Chosen)
}

fn chosen(reader: &Reader, joins: &Joins) -> Result<(Choices, BTreeMap<u64, u64>), String> {
    let mut choices = Choices::default();
    let mut held = BTreeMap::new();
    for (segment, parent) in joins {
        let cannot = || format!("The saved history choice {segment} → {parent} names a history this recording cannot hold.");
        let (Ok(child), Ok(parent)) = (segment.parse::<u32>(), parent.parse::<u32>()) else { return Err(cannot()) };
        let run = reader.branches().runs.iter().find(|run| run.id == RunId(child)).ok_or_else(cannot)?;
        let candidate = run.candidates.iter().chain(run.parent.iter()).find(|candidate| candidate.run == RunId(parent)).ok_or_else(cannot)?;
        choices.parents.insert(RunId(child), Some(Candidate { evidence: recording::Evidence::Chosen, ..*candidate }));
        held.insert(u64::from(child), u64::from(parent));
    }
    Ok((choices, held))
}

fn parting(own: &[Stretch], main: &[Stretch]) -> Option<i32> {
    for (at, (own, held)) in own.iter().zip(main).enumerate() {
        if own.run != held.run || own.first != held.first {
            return (at != 0).then_some(own.first.min(held.first));
        }
        if own.last != held.last {
            return Some(own.last.min(held.last) + 1);
        }
    }
    let shared = own.len().min(main.len());
    shared.checked_sub(1).map(|at| own[at].last + 1)
}

fn branches(recorded: &Recorded, choices: &Choices) -> Result<Vec<Branch>, String> {
    let reader = recorded.reader();
    let runs = &reader.branches().runs;
    let mut lines: Vec<(u64, Line)> = Vec::new();
    for branch in &reader.branches().tips(choices) {
        let line = reader.line(branch.id, choices).map_err(|refused| format!("Couldn’t read the recording’s history {}: {refused}", branch.id))?;
        if !line.stretches.is_empty() {
            lines.push((branch.id, line));
        }
    }
    let latest = runs.iter().filter(|run| run.last >= run.first).map(|run| run.id).max();
    let main = lines.iter().find(|(_, line)| line.stretches.iter().any(|stretch| Some(stretch.run) == latest)).or(lines.first()).map(|(id, _)| *id);
    let main_stretches = lines.iter().find(|(id, _)| Some(*id) == main).map(|(_, line)| line.stretches.as_ref());
    let extent_of = |run: RunId| runs.iter().find(|held| held.id == run).map(|held| Extent { first: held.first, last: held.last });
    let mut players = HashMap::new();
    let mut out = Vec::with_capacity(lines.len());
    for (id, line) in &lines {
        let start = line.stretches[0];
        let player_slot = *players.entry((start.run, start.first)).or_insert_with(|| player_slot(recorded, start));
        let (first, last) = (start.first, line.stretches[line.stretches.len() - 1].last);
        let gaps = line.stretches.windows(2).map(|pair| Extent { first: pair[0].last + 1, last: pair[1].first - 1 }).filter(|gap| gap.first <= gap.last).collect();
        let joins = line
            .joins
            .iter()
            .map(|join| {
                let run = runs.iter().find(|run| run.id == join.child);
                let held = match choices.parents.get(&join.child) {
                    Some(_) => recording::Evidence::Chosen,
                    None => run.and_then(|run| run.parent).map_or(recording::Evidence::Unrecorded, |parent| parent.evidence),
                };
                let choices = match run {
                    Some(run) if open_evidence(held) => run.candidates.iter().filter_map(|candidate| extent_of(candidate.run).map(|extent| JoinChoice { segment: candidate.run.0.to_string(), extent })).collect(),
                    _ => Vec::new(),
                };
                Join { segment: join.child.0.to_string(), at: join.hour, evidence: evidence(held), parent: join.parent.0.to_string(), choices }
            })
            .collect();
        let is_main = Some(*id) == main;
        let fork = match (main_stretches, is_main) {
            (Some(main), false) => parting(&line.stretches, main),
            _ => None,
        };
        out.push(Branch { id: *id, player_slot, extent: Extent { first, last }, gaps, fork, joins, main: is_main });
    }
    out.sort_by_key(|branch| (!branch.main, branch.id));
    Ok(out)
}

fn player_slot(recorded: &Recorded, stretch: Stretch) -> Option<u32> {
    use replay_data::rows::{TableId, tables};
    let span = recorded.index.iter().find(|span| span.run == stretch.run)?;
    let frame = recorded.frame(span, stretch.first, &[TableId::LocalPlayer, TableId::CountryLinks]).ok()?;
    let links = frame.complete::<tables::CountryLinks>().ok()?;
    let [player] = frame.complete::<tables::LocalPlayer>().ok()? else { return None };
    player.viewing_country().and_then(|country| dashboard_base::metadata::link_slot(links, country))
}

fn notices(recorded: &Recorded, views: &Views) -> Vec<Notice> {
    let mut notices = Vec::new();
    if let Some(replay_recording::control::ControlRecord::Partial { reason, .. }) = recorded.partial() {
        notices.push(Notice::Partial { detail: reason.clone() });
    }
    if !recorded.warnings.is_empty() {
        notices.push(Notice::Damaged { parts: u32::try_from(recorded.damaged_parts).unwrap_or(u32::MAX), detail: recorded.warnings.join(" ") });
    }
    notices.extend(dashboard_base::metadata::identity_build_warnings(&recorded.identity).into_iter().map(|version| Notice::UnrecognisedBuild { version }));
    notices.extend(recording_facts::unverified(&recorded.identity, recorded.sessions.iter().map(|session| &session.identity)).map(|version| Notice::UnrecognisedBuild { version }));
    notices.extend(recording_facts::partly_withheld(&recorded.identity, recorded.sessions.iter().map(|session| &session.identity)).map(|detail| Notice::Mods { detail }));
    notices.extend(recorded.controls.iter().filter_map(|control| match *control {
        replay_recording::control::ControlRecord::EventLoss { after_hour, hour, .. } => Some(Notice::EventLoss { after: after_hour, hour }),
        _ => None,
    }));
    notices.extend(analytics_notice(views).map(|detail| Notice::Analytics { detail: detail.to_owned() }));
    notices
}

pub const ANALYTICS_UPDATING: &str = "BattlePlan is bringing this recording's analytics up to date in the background.";
pub const ANALYTICS_WAITING: &str = "Another BattlePlan window is bringing this recording's analytics up to date.";
pub const ANALYTICS_STALE: &str = "This recording's analytics are not up to date yet. Opening it in BattlePlan brings them up to date.";
pub const ANALYTICS_THIS_SESSION: &str = "This recording is read-only, so BattlePlan updates its analytics each time it opens. Make the file writable to keep the update.";
pub const ANALYTICS_STILL_RECORDING: &str = "This recording is still open for recording, so BattlePlan has not updated its analytics, and views that need them say so. They update when it is opened after the recorder has finished it.";
pub const ANALYTICS_NOT_UPDATED: &str = "BattlePlan could not update this recording's analytics, so views that need them say so. Opening it again tries once more.";

pub fn analytics_notice(views: &Views) -> Option<&'static str> {
    match views {
        Views::Current | Views::Updating | Views::Stale { .. } => None,
        Views::ThisSession => Some(ANALYTICS_THIS_SESSION),
        Views::StillRecording => Some(ANALYTICS_STILL_RECORDING),
        Views::NotUpdated(_) => Some(ANALYTICS_NOT_UPDATED),
    }
}

static SHOW_HIDDEN: AtomicBool = AtomicBool::new(false);

pub fn show_hidden(shown: bool) {
    SHOW_HIDDEN.store(shown, Ordering::Relaxed);
}

pub(crate) type HeaderKey = ([u8; 32], PathBuf);

pub struct Shard {
    overlay: Arc<recording::RecordingSource>,
    folder: PathBuf,
    groups: Vec<String>,
}

impl Shard {
    pub fn open(primary: &recording::RecordingSource, path: &Path, groups: Vec<String>) -> Option<Self> {
        let overlay = recorder_forms::local_cache::open_valid_overlay_for_groups(primary.recording_file(), path, &groups)?;
        Some(Self { overlay, folder: path.parent()?.to_owned(), groups })
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn groups(&self) -> &[String] {
        &self.groups
    }
}

impl Native {
    pub(crate) fn shows_other_hidden_content(&self) -> bool {
        self.show_hidden != SHOW_HIDDEN.load(Ordering::Relaxed)
    }

    pub fn open(path: &Path, campaign: RecordingId, joins: &Joins) -> Result<Opened, String> {
        Self::open_with(path, campaign, joins, &OpenControl::default()).map(|(opened, _)| opened)
    }

    pub fn open_with(path: &Path, campaign: RecordingId, joins: &Joins, control: &OpenControl) -> Result<(Opened, bool), String> {
        let viewed = dashboard_base::stamps::span("open: recording index", || recorder_forms::recorded::open(path, Threads::bounded(), control)).map_err(|error| error.to_string())?;
        Ok((Self::from_viewed(path, campaign, joins, viewed, control.cache_root.as_deref())?, false))
    }


    pub fn open_immediate_in(path: &Path, campaign: RecordingId, joins: &Joins, cache_root: Option<&Path>) -> Result<Opened, String> {
        let viewed = dashboard_base::stamps::span("open: recording index", || recorder_forms::recorded::open_immediate(path, Threads::bounded(), cache_root)).map_err(|error| error.to_string())?;
        Self::from_viewed(path, campaign, joins, viewed, cache_root)
    }

    pub fn refresh_analytics(
        opened: Arc<Recorded>,
        path: &Path,
        campaign: RecordingId,
        joins: &Joins,
        control: &OpenControl,
        on_waiting: impl Fn(),
    ) -> Result<Result<(Opened, bool), Views>, std::io::Error> {
        match recorder_forms::recorded::refresh(path, Threads::bounded(), control, on_waiting, Some(opened))? {
            Refreshed::Updated { viewed, replaced_in_place } => match Self::from_viewed(path, campaign, joins, *viewed, control.cache_root.as_deref()) {
                Ok(opened) => Ok(Ok((opened, replaced_in_place))),
                Err(why) => Ok(Err(Views::NotUpdated(why))),
            },
            Refreshed::Kept(views) => Ok(Err(views)),
        }
    }

    pub fn attach_shards(&self, shards: &[Shard]) -> Option<Self> {
        let overlays = shards.iter().map(|shard| Arc::clone(&shard.overlay)).collect();
        let Viewed { recorded: updated, views, .. } = recorder_forms::recorded::attach_overlays(self.recorded(), overlays)?;
        let file = updated.reader().file()?;
        let folders = self.forms.iter().chain(shards.iter().map(|shard| &shard.folder)).cloned();
        let forms = folders.reduce(|held, shard_in| recorder_forms::local_cache::shorter_lived(file, held, shard_in));
        let tables = recording_facts::Scope::of(updated.reader());
        let mut next_lives = HashMap::new();
        for (&branch, held) in self.lives.lock().unwrap_or_else(PoisonError::into_inner).iter() {
            if let Ok((old_live, facts)) = held
                && let Ok(line) = updated.reader().line(branch, &self.choices)
            {
                let on = Arc::new(OnReader::new(updated.reader().clone(), line, facts.clone()).keeping_rows_of(old_live.reader()).keeping_rows_in(forms.clone()));
                next_lives.insert(
                    branch,
                    Ok((Arc::new(Live::on_reader(on, catalogue::dataset, catalogue::recorded_series)), facts.clone())),
                );
            }
        }
        let memberships = self.memberships.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let map_changed = shards.iter().flat_map(|shard| &shard.groups).any(|group| group == "map.engaged");
        let map = if map_changed {
            None
        } else {
            self.map.lock().unwrap_or_else(PoisonError::into_inner).clone()
        };
        let commands = OnceLock::new();
        if let Some(held) = self.commands.get() {
            let _ = commands.set(Arc::clone(held));
        }
        let recorded = Arc::new(updated);
        OPEN.lock().unwrap_or_else(PoisonError::into_inner).push(Arc::downgrade(&recorded));
        Some(Self {
            recorded,
            views,
            choices: self.choices.clone(),
            main: self.main,
            withheld: self.withheld.clone(),
            tables,
            lives: Mutex::new(next_lives),
            show_hidden: self.show_hidden,
            memberships: Mutex::new(memberships),
            map: Mutex::new(map),
            commands,
            forms,
            header_cache: Mutex::new(self.header_cache.lock().unwrap_or_else(PoisonError::into_inner).clone()),
            held_dirs: Mutex::new(self.held_dirs.lock().unwrap_or_else(PoisonError::into_inner).clone()),
        })
    }

    fn from_viewed(path: &Path, campaign: RecordingId, joins: &Joins, viewed: Viewed, cache_root: Option<&Path>) -> Result<Opened, String> {
        let Viewed { recorded, views, lacking } = viewed;
        let forms = recorded.reader().file().map(|file| match cache_root {
            Some(root) => recorder_forms::local_cache::recording_dir_in(root, file, lacking.as_ref()),
            None => recorder_forms::local_cache::recording_dir(file, lacking.as_ref()),
        });
        if campaign_of(&recorded) != campaign {
            return Err(crate::io::CHANGED_WHILE_OPENING.to_owned());
        }
        let withheld = recording_facts::unverified(&recorded.identity, recorded.sessions.iter().map(|session| &session.identity));
        let identity = recording_line::revision_identity(recorded.reader().file().map_or(recorded.reader().revision(), |file| {
            let held = file.identity();
            recording_line::Revision { number: held.number, length: held.length, root: held.root }
        }));
        let (choices, chosen_runs) = chosen(recorded.reader(), joins)?;
        let branches = branches(&recorded, &choices)?;
        let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
        let main = branches.iter().find(|branch| branch.main).map(|branch| branch.id);
        let revision = blake3::hash(&identity).to_hex().to_string();
        let recording = Recording { id: campaign, origin: origin(&recorded).into_boxed_str(), revision, path: path.to_owned(), name, branches, notices: notices(&recorded, &views), map_levels: Box::default() };
        let tables = recording_facts::Scope::of(recorded.reader());
        let recorded = Arc::new(recorded);
        OPEN.lock().unwrap_or_else(PoisonError::into_inner).push(Arc::downgrade(&recorded));
        Ok(Opened { native: Native { recorded, views, choices, main, withheld, tables, lives: Mutex::default(), show_hidden: SHOW_HIDDEN.load(Ordering::Relaxed), memberships: Mutex::default(), map: Mutex::new(None), commands: OnceLock::new(), forms, header_cache: Mutex::default(), held_dirs: Mutex::default() }, recording, identity, choices: chosen_runs })
    }

    pub fn reader(&self) -> &Reader {
        self.recorded.reader()
    }

    pub fn recorded(&self) -> &Recorded {
        &self.recorded
    }

    pub(crate) fn shared_recorded(&self) -> Arc<Recorded> {
        Arc::clone(&self.recorded)
    }

    pub fn views(&self) -> &Views {
        &self.views
    }

    pub fn choices(&self) -> &Choices {
        &self.choices
    }

    fn commands(&self) -> Arc<recording_facts::commands::Records> {
        Arc::clone(self.commands.get_or_init(|| Arc::new(recording_facts::commands::Records { sessions: self.recorded.sessions.clone(), branches: self.recorded.branches.clone(), controls: self.recorded.controls.clone() })))
    }

    pub fn scoped<T>(&self, work: impl FnOnce() -> T) -> T {
        self.tables.run(work)
    }

    pub fn on_reader(&self) -> Result<Arc<playback_frames::on_reader::OnReader>, String> {
        let mut slot = self.map.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(held) = slot.as_ref() {
            return held.clone();
        }
        let made = match self.main {
            Some(main) => playback_frames::on_reader::OnReader::new(Arc::clone(&self.recorded), self.choices.clone(), main)
                .map(Arc::new)
                .map_err(|why| format!("The map couldn’t read this recording: {why}")),
            None => Err(NO_HISTORY.to_owned()),
        };
        *slot = Some(made.clone());
        made
    }

    pub fn has_content_caches(&self) -> bool {
        let Ok(lives) = self.lives.try_lock() else { return false };
        lives.values().any(|held| held.as_ref().is_ok_and(|(_, facts)| facts.definitions.has_caches()))
    }

    pub fn release_content_caches(&self) {
        for held in self.lives.lock().unwrap_or_else(PoisonError::into_inner).values() {
            if let Ok((_, facts)) = held {
                facts.definitions.release_caches();
            }
        }
    }

    pub fn release_caches(&self, all: bool) {
        let lives = self.lives.lock().unwrap_or_else(PoisonError::into_inner);
        for held in lives.values() {
            if let Ok((live, facts)) = held {
                if all {
                    live.clear_all_caches();
                } else {
                    live.release_inactive_caches();
                }
                facts.definitions.release_caches();
            }
        }
        drop(lives);
        self.reader().release_inactive_caches();
    }

    pub fn release_map(&self) {
        *self.map.lock().unwrap_or_else(PoisonError::into_inner) = None;
        self.reader().release_inactive_caches();
    }

    pub fn hold_content(&self, dirs: &(PathBuf, PathBuf)) {
        let lives = self.lives.lock().unwrap_or_else(PoisonError::into_inner);
        self.held_dirs.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_with(|| dirs.clone());
        lives.values().flatten().for_each(|(_, facts)| facts.definitions.hold());
    }

    pub fn open_branches(&self) -> Vec<u64> {
        self.lives.lock().unwrap_or_else(PoisonError::into_inner).keys().copied().collect()
    }

    pub fn reload_content(&self) {
        self.release_caches(true);
        self.lives.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.memberships.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.header_cache.lock().unwrap_or_else(PoisonError::into_inner).clear();
        *self.map.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    pub fn memory(&self) -> (recording::ReaderMemory, usize) {
        let lives = self.lives.lock().unwrap_or_else(PoisonError::into_inner);
        let kept = lives.values().filter_map(|held| held.as_ref().ok()).map(|(live, _)| live.reader()).map(|on| on.kept_bytes()).sum();
        (self.reader().memory(), kept)
    }

    pub fn live_memory(&self) -> dashboard_live::LiveMemory {
        let lives = self.lives.lock().unwrap_or_else(PoisonError::into_inner);
        let mut total = dashboard_live::LiveMemory::default();
        for (live, _) in lives.values().filter_map(|held| held.as_ref().ok()) {
            total += live.memory();
        }
        total
    }

    pub fn has_map_reader(&self) -> bool {
        self.map.lock().unwrap_or_else(PoisonError::into_inner).is_some()
    }

    pub fn map_reader(&self, branch: u64) -> Result<Arc<playback_frames::on_reader::OnReader>, String> {
        if self.main == Some(branch) {
            return self.on_reader();
        }
        playback_frames::on_reader::OnReader::new(Arc::clone(&self.recorded), self.choices.clone(), branch).map(Arc::new).map_err(|why| format!("The map couldn’t read this recording: {why}"))
    }

    pub fn live(&self, branch: u64) -> Result<Arc<Live>, String> {
        self.held(branch).map(|(live, _)| live)
    }

    pub fn window_live(&self, branch: u64) -> Result<Arc<Live>, String> {
        let shared = self.live(branch)?;
        let on = shared.reader();
        let own = Arc::new(OnReader::new(on.reader().clone(), on.line().clone(), on.facts().clone()).keeping_rows_of(on));
        Ok(Arc::new(Live::on_reader(own, catalogue::dataset, catalogue::recorded_series)))
    }

    pub fn facts(&self, branch: u64) -> Result<dataset::Facts, String> {
        self.held(branch).map(|(_, facts)| facts)
    }

    pub fn cached_memberships(&self, branch: u64) -> Option<crate::groups::Held> {
        self.memberships.lock().unwrap_or_else(PoisonError::into_inner).get(&branch).cloned()
    }

    pub fn memberships(&self, branch: u64) -> crate::groups::Held {
        if let Some(held) = self.cached_memberships(branch) {
            return held;
        }
        use crate::details::reader::Source;

        let (live, facts) = self.held(branch)?;
        let reader = self.reader().clone();
        let line = reader.line(branch, &self.choices).map_err(|refused| format!("Couldn’t read the recording’s history {branch}: {refused}"))?;
        let made: crate::groups::Held = Ok(Arc::new(self.scoped(|| {
            let occupied = dataset::holders::split_vacancies(&facts.tenures, &facts.identities);
            let mut groups = recording_facts::memberships::memberships(&reader, &line, occupied.as_ref().unwrap_or(&facts.tenures), &facts.definitions);
            if let Ok(history) = live.spans(&dataset::factions::FACTION_HISTORY, live.frontier().through) {
                groups.record_leaders(&history);
            }
            groups
        })));
        let lives = self.lives.lock().unwrap_or_else(PoisonError::into_inner);
        if lives.get(&branch).and_then(|held| held.as_ref().ok()).is_some_and(|(now, _)| Arc::ptr_eq(now, &live)) {
            self.memberships.lock().unwrap_or_else(PoisonError::into_inner).insert(branch, made.clone());
        }
        made
    }

    fn held(&self, branch: u64) -> Result<(Arc<Live>, dataset::Facts), String> {
        let mut lives = self.lives.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(held) = lives.get(&branch) {
            return held.clone();
        }
        let dirs = self.held_dirs.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let made = match dirs {
            Some((game, user)) => content_reader_layers::with_install_dirs(game, user, || self.make_live(branch)),
            None => self.make_live(branch),
        };
        lives.insert(branch, made.clone());
        made
    }

    pub fn results_folder(&self) -> Option<&Path> {
        self.forms.as_deref()
    }

    pub fn keep_rows(&self, dir: &Path, forms: &[String], going: &recording::Generation) {
        let reader = self.reader();
        let mut lines: Vec<Line> = self.lives.lock().unwrap_or_else(PoisonError::into_inner).values().filter_map(|held| held.as_ref().ok()).map(|(live, _)| live.reader().line().clone()).collect();
        if let Some(line) = self.main.and_then(|main| reader.line(main, &self.choices).ok())
            && !lines.iter().any(|held| held.id == line.id)
        {
            lines.push(line);
        }
        lines.retain(|line| line.stretches.last().is_some_and(|stretch| reader.branches().runs.get(stretch.run.0 as usize).is_some_and(|run| !run.live)));
        let began = going.load();
        for name in forms {
            if going.load() != began {
                return;
            }
            let Some(registration) = catalogue::dataset(name.split('?').next().unwrap_or(name)) else { continue };
            let recorder_forms::back::Route::Form(decl) = recorder_forms::back::route(registration) else { continue };
            if !registration.chain() || recorder_forms::kind_of(decl, registration) != recording_format::FormKind::Points {
                continue;
            }
            let Ok(ids) = recorder_forms::back::form_ids(reader, registration, name) else { continue };
            for line in &lines {
                let _ = recorder_forms::rows::stored(reader, going, line, ids, decl, registration, name, dir);
            }
        }
    }

    fn complete_dir(&self) -> Option<PathBuf> {
        Some(self.forms.as_deref()?.with_file_name(recorder_forms::local_cache::recording_fingerprint(self.reader().file()?, None)))
    }

    pub fn holds_complete_analytics(&self) -> bool {
        matches!(self.views, Views::Current) && self.forms == self.complete_dir()
    }

    pub(crate) fn header_cache_key(&self, branch: u64) -> Option<HeaderKey> {
        let dir = self.complete_dir()?;
        let file = self.reader().file()?;
        if !file.root().open.is_empty() {
            return None;
        }
        let has_session_facts = self.reader().facts().slice(recording_facts::SESSION_FACTS).is_some();
        if !has_session_facts {
            return None;
        }
        let key = crate::header_cache::key_digest(
            file.identity().root,
            branch,
            &self.choices,
            &self.recorded.identity.language,
            self.withheld.as_deref(),
            has_session_facts,
            &content_reader_layers::install_dirs(),
        );
        Some((key, dir))
    }

    pub(crate) fn cached_branch_header(&self, branch: u64) -> Option<Arc<crate::header_cache::CachedBranchHeader>> {
        let map = self.header_cache.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(entry) = map.get(&branch) {
            return entry.clone();
        }
        drop(map);
        let key = self.header_cache_key(branch);
        let loaded = key.as_ref().and_then(|(digest, dir)| crate::header_cache::load(dir, branch, digest)).map(Arc::new);
        self.keep_branch_header(branch, key.as_ref(), loaded.clone());
        loaded
    }

    fn keep_branch_header(&self, branch: u64, key: Option<&HeaderKey>, header: Option<Arc<crate::header_cache::CachedBranchHeader>>) {
        let mut map = self.header_cache.lock().unwrap_or_else(PoisonError::into_inner);
        if self.header_cache_key(branch).as_ref() == key {
            map.insert(branch, header);
        }
    }

    pub(crate) fn save_branch_header(&self, branch: u64, key: Option<&HeaderKey>, header: crate::header_cache::CachedBranchHeader) {
        let Some((digest, dir)) = key.filter(|_| self.header_cache_key(branch).as_ref() == key) else { return };
        crate::header_cache::save(dir, branch, digest, &header);
        self.keep_branch_header(branch, key, Some(Arc::new(header)));
    }

    fn make_live(&self, branch: u64) -> Result<(Arc<Live>, dataset::Facts), String> {
        let reader = self.reader().clone();
        let line = reader.line(branch, &self.choices).map_err(|refused| format!("Couldn’t read the recording’s history {branch}: {refused}"))?;
        let cached = self.cached_branch_header(branch);
        let (cached_tenures, cached_identities) = match cached.as_deref() {
            Some(header) => (Some(header.tenures.clone()), Some(header.identities.clone())),
            None => (None, None),
        };
        let mut facts = dashboard_base::stamps::span("open: recorded facts", || {
            dashboard_base::products::equipment_icon::recorded_pictures(dashboard_live::facts::of_cached(
                &reader,
                &line,
                Some(&self.recorded.identity),
                self.withheld.as_deref(),
                self.commands(),
                cached_tenures,
                cached_identities,
            ))
        });
        facts.definitions.hold_caches();
        facts.show_hidden = self.show_hidden;
        let on = Arc::new(OnReader::new(reader, line, facts.clone()).keeping_rows_in(self.forms.clone()));
        Ok((Arc::new(Live::on_reader(on, catalogue::dataset, catalogue::recorded_series)), facts))
    }
}
