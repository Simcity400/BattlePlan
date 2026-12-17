use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use app_state::session::{Branch, Evidence, Join, JoinChoice, Joins, Notice, Recording, RecordingId};
use dashboard_live::{Live, OnReader};
use playback_clock::Extent;
use recording::{Candidate, Choices, Line, Reader, RunId, Stretch};
use replay::campaign::recorded::Recorded;

static OPEN: Mutex<Vec<Weak<Recorded>>> = Mutex::new(Vec::new());

pub const NO_CAMPAIGN: &str = "The recording names no campaign, so BattlePlan cannot tell which campaign it belongs to";
pub const NO_HISTORY: &str = "The recording holds no history the map could show";

pub fn readers_open() -> usize {
    let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
    open.retain(|held| held.strong_count() > 0);
    open.len()
}

pub fn campaign(path: &Path) -> std::io::Result<RecordingId> {
    let campaign = replay::campaign::file::newest(path)?.campaign.filter(|campaign| !campaign.is_empty()).ok_or_else(|| std::io::Error::other(NO_CAMPAIGN))?;
    Ok(hex(&campaign))
}

pub fn saved_identity(path: &Path) -> std::io::Result<Vec<u8>> {
    let saved = replay::campaign::file::newest(path)?.saved.ok_or_else(|| std::io::Error::other("the recording holds no saved revision yet, so it has no key"))?;
    Ok(dataset::revision_identity(dataset::live::Revision { number: saved.number, length: saved.length, root: saved.root }))
}

fn hex(bytes: &[u8]) -> RecordingId {
    RecordingId(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub struct Native {
    recorded: Arc<Recorded>,
    choices: Choices,
    main: Option<u64>,
    withheld: Option<String>,
    tables: recording_facts::Scope,
    lives: Mutex<HashMap<u64, Result<(Arc<Live>, dataset::Facts), String>>>,
    show_hidden: bool,
    memberships: Mutex<HashMap<u64, crate::groups::Held>>,
    map: Mutex<Option<Result<Arc<viewer::embed::on_reader::OnReader>, String>>>,
    commands: OnceLock<Arc<recording_facts::commands::Records>>,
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

fn notices(recorded: &Recorded) -> Vec<Notice> {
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
    notices.extend(analytics_notice(&recorded.views).map(|detail| Notice::Analytics { detail: detail.to_owned() }));
    notices
}

pub const ANALYTICS_UPDATING: &str = "BattlePlan is bringing this recording's analytics up to date in the background.";
pub const ANALYTICS_WAITING: &str = "Another BattlePlan window is bringing this recording's analytics up to date.";
pub const ANALYTICS_STALE: &str = "This recording's analytics are not up to date yet. Opening it in BattlePlan brings them up to date.";
pub const ANALYTICS_THIS_SESSION: &str = "This recording is read-only, so BattlePlan updates its analytics each time it opens. Make the file writable to keep the update.";
pub const ANALYTICS_STILL_RECORDING: &str = "This recording is still open for recording, so BattlePlan has not updated its analytics, and views that need them say so. They update when it is opened after the recorder has finished it.";
pub const ANALYTICS_NOT_UPDATED: &str = "BattlePlan could not update this recording's analytics, so views that need them say so. Opening it again tries once more.";

pub fn analytics_notice(views: &replay::campaign::recorded::Views) -> Option<&'static str> {
    use replay::campaign::recorded::Views;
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

impl Native {
    pub fn shows_other_hidden_content(&self) -> bool {
        self.show_hidden != SHOW_HIDDEN.load(Ordering::Relaxed)
    }

    pub fn open(path: &Path, campaign: RecordingId, joins: &Joins) -> Result<Opened, String> {
        Self::open_with(path, campaign, joins, &replay::campaign::recorded::OpenControl::default()).map(|(opened, _)| opened)
    }

    pub fn open_with(path: &Path, campaign: RecordingId, joins: &Joins, control: &replay::campaign::recorded::OpenControl) -> Result<(Opened, bool), String> {
        let (recorded, replaced_in_place) = dashboard_base::stamps::span("open: recording index", || Recorded::open_path_reporting(path, control)).map_err(|error| error.to_string())?;
        Ok((Self::from_recorded(path, campaign, joins, recorded)?, replaced_in_place))
    }

    pub fn open_immediate(path: &Path, campaign: RecordingId, joins: &Joins) -> Result<Opened, String> {
        Self::open_immediate_in(path, campaign, joins, None)
    }

    pub fn open_immediate_in(path: &Path, campaign: RecordingId, joins: &Joins, cache_root: Option<&Path>) -> Result<Opened, String> {
        let recorded = dashboard_base::stamps::span("open: recording index", || Recorded::open_path_immediate_in(path, replay::campaign::recorded::Threads::bounded(), cache_root)).map_err(|error| error.to_string())?;
        Self::from_recorded(path, campaign, joins, recorded)
    }

    pub fn refresh_analytics(
        &self,
        path: &Path,
        campaign: RecordingId,
        joins: &Joins,
        control: &replay::campaign::recorded::OpenControl,
        on_waiting: impl Fn(),
    ) -> Result<Result<(Opened, bool), replay::campaign::recorded::Views>, std::io::Error> {
        match Recorded::refresh_from_reader(path, replay::campaign::recorded::Threads::bounded(), control, on_waiting, Some(self.recorded()))? {
            replay::campaign::recorded::Refreshed::Updated { recorded, replaced_in_place } => match Self::from_recorded(path, campaign, joins, *recorded) {
                Ok(opened) => Ok(Ok((opened, replaced_in_place))),
                Err(why) => Ok(Err(replay::campaign::recorded::Views::NotUpdated(why))),
            },
            replay::campaign::recorded::Refreshed::Kept(views) => Ok(Err(views)),
        }
    }

    pub fn attach_overlay_path(
        &self,
        shard_path: &Path,
        groups: &[String],
    ) -> Option<Self> {
        let updated = self.recorded().attach_overlay_path_for_groups(shard_path, groups)?;
        let tables = recording_facts::Scope::of(updated.reader());
        let mut next_lives = HashMap::new();
        for (&branch, held) in self.lives.lock().unwrap_or_else(PoisonError::into_inner).iter() {
            if let Ok((old_live, facts)) = held {
                let line = old_live.reader().line().clone();
                let on = Arc::new(OnReader::new(updated.reader().clone(), line, facts.clone()));
                next_lives.insert(
                    branch,
                    Ok((Arc::new(Live::on_reader(on, catalogue::dataset, catalogue::recorded_series)), facts.clone())),
                );
            }
        }
        let memberships = self.memberships.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let map_changed = groups.iter().any(|group| group == "map.engaged");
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
            choices: self.choices.clone(),
            main: self.main,
            withheld: self.withheld.clone(),
            tables,
            lives: Mutex::new(next_lives),
            show_hidden: self.show_hidden,
            memberships: Mutex::new(memberships),
            map: Mutex::new(map),
            commands,
        })
    }

    fn from_recorded(path: &Path, campaign: RecordingId, joins: &Joins, recorded: Recorded) -> Result<Opened, String> {
        if hex(&recorded.campaign_id) != campaign {
            return Err(crate::io::CHANGED_WHILE_OPENING.to_owned());
        }
        let withheld = recording_facts::unverified(&recorded.identity, recorded.sessions.iter().map(|session| &session.identity));
        let identity = dataset::revision_identity(recorded.reader().revision());
        let (choices, chosen_runs) = chosen(recorded.reader(), joins)?;
        let branches = branches(&recorded, &choices)?;
        let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
        let main = branches.iter().find(|branch| branch.main).map(|branch| branch.id);
        let revision = blake3::hash(&identity).to_hex().to_string();
        let origin = match recorded.cursors.first() {
            Some(cursor) => {
                let mut hash = blake3::Hasher::new();
                hash.update(&cursor.session.to_le_bytes());
                hash.update(&cursor.capture.to_le_bytes());
                hash.update(cursor.source.as_bytes());
                hash.finalize().to_hex().to_string()
            }
            None => revision.clone(),
        };
        let recording = Recording { id: campaign, origin: origin.into_boxed_str(), revision, path: path.to_owned(), name, branches, notices: notices(&recorded), map_levels: Box::default() };
        let tables = recording_facts::Scope::of(recorded.reader());
        let recorded = Arc::new(recorded);
        OPEN.lock().unwrap_or_else(PoisonError::into_inner).push(Arc::downgrade(&recorded));
        Ok(Opened { native: Native { recorded, choices, main, withheld, tables, lives: Mutex::default(), show_hidden: SHOW_HIDDEN.load(Ordering::Relaxed), memberships: Mutex::default(), map: Mutex::new(None), commands: OnceLock::new() }, recording, identity, choices: chosen_runs })
    }

    pub fn reader(&self) -> &Reader {
        self.recorded.reader()
    }

    pub fn recorded(&self) -> &Recorded {
        &self.recorded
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

    pub fn on_reader(&self) -> Result<Arc<viewer::embed::on_reader::OnReader>, String> {
        let mut slot = self.map.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(held) = slot.as_ref() {
            return held.clone();
        }
        let made = match self.main {
            Some(main) => viewer::embed::on_reader::OnReader::new(Arc::clone(&self.recorded), self.choices.clone(), main)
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

    pub fn release_dashboard(&self) {
        let lives = self.lives.lock().unwrap_or_else(PoisonError::into_inner);
        for held in lives.values() {
            if let Ok((live, facts)) = held {
                live.release_inactive_caches();
                facts.definitions.release_caches();
            }
        }
        drop(lives);
        self.reader().release_inactive_caches();
    }

    pub fn release_all_caches(&self) {
        let lives = self.lives.lock().unwrap_or_else(PoisonError::into_inner);
        for held in lives.values() {
            if let Ok((live, facts)) = held {
                live.clear_all_caches();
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

    pub fn reload_content(&self) {
        self.release_all_caches();
        self.lives.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.memberships.lock().unwrap_or_else(PoisonError::into_inner).clear();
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

    pub fn map_reader(&self, branch: u64) -> Result<Arc<viewer::embed::on_reader::OnReader>, String> {
        if self.main == Some(branch) {
            return self.on_reader();
        }
        viewer::embed::on_reader::OnReader::new(Arc::clone(&self.recorded), self.choices.clone(), branch).map(Arc::new).map_err(|why| format!("The map couldn’t read this recording: {why}"))
    }

    pub fn live(&self, branch: u64) -> Result<Arc<Live>, String> {
        self.held(branch).map(|(live, _)| live)
    }

    pub fn window_live(&self, branch: u64) -> Result<Arc<Live>, String> {
        let shared = self.live(branch)?;
        let on = shared.reader();
        let own = Arc::new(OnReader::new(on.reader().clone(), on.line().clone(), on.facts().clone()));
        Ok(Arc::new(Live::on_reader(own, catalogue::dataset, catalogue::recorded_series)))
    }

    pub fn facts(&self, branch: u64) -> Result<dataset::Facts, String> {
        self.held(branch).map(|(_, facts)| facts)
    }

    pub fn memberships(&self, branch: u64) -> crate::groups::Held {
        if let Some(held) = self.memberships.lock().unwrap_or_else(PoisonError::into_inner).get(&branch) {
            return held.clone();
        }
        let facts = self.facts(branch)?;
        let reader = self.reader().clone();
        let line = reader.line(branch, &self.choices).map_err(|refused| format!("Couldn’t read the recording’s history {branch}: {refused}"))?;
        let made: crate::groups::Held = Ok(Arc::new(self.scoped(|| {
            let occupied = dataset::holders::split_vacancies(&facts.tenures, &facts.identities);
            recording_facts::memberships::memberships(&reader, &line, occupied.as_ref().unwrap_or(&facts.tenures), &facts.definitions)
        })));
        self.memberships.lock().unwrap_or_else(PoisonError::into_inner).insert(branch, made.clone());
        made
    }

    fn held(&self, branch: u64) -> Result<(Arc<Live>, dataset::Facts), String> {
        let mut lives = self.lives.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(held) = lives.get(&branch) {
            return held.clone();
        }
        let made = self.make_live(branch);
        lives.insert(branch, made.clone());
        made
    }

    fn make_live(&self, branch: u64) -> Result<(Arc<Live>, dataset::Facts), String> {
        let reader = self.reader().clone();
        let line = reader.line(branch, &self.choices).map_err(|refused| format!("Couldn’t read the recording’s history {branch}: {refused}"))?;
        let mut facts = dashboard_base::stamps::span("open: recorded facts", || dashboard_base::products::equipment_icon::recorded_pictures(dashboard_live::facts::of(&reader, &line, Some(&self.recorded.identity), self.withheld.as_deref(), self.commands())));
        facts.definitions.hold_caches();
        facts.show_hidden = self.show_hidden;
        let on = Arc::new(OnReader::new(reader, line, facts.clone()));
        Ok((Arc::new(Live::on_reader(on, catalogue::dataset, catalogue::recorded_series)), facts))
    }
}

#[cfg(test)]
mod map_branch_tests {
    use std::path::PathBuf;
    use std::sync::Arc;
    use viewer::embed;
    use app_base::map::Given;

    struct Folder(PathBuf);
    impl Drop for Folder { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

    #[test]
    fn analytics_refresh_rejects_another_campaign_at_the_open_path() {
        let folder = Folder(std::env::temp_dir().join(format!("bp-refresh-replacement-{}", std::process::id())));
        std::fs::create_dir_all(&folder.0).unwrap();
        let path = folder.0.join("campaign.battleplan");
        let replacement = folder.0.join("replacement.battleplan");
        dashboard_base::test_fixtures::fixture_recording(&path, b"first", 8);
        let joins = app_state::session::Joins::new();
        let opened = super::Native::open_immediate(&path, super::campaign(&path).unwrap(), &joins).unwrap();
        dashboard_base::test_fixtures::fixture_recording(&replacement, b"second", 8);
        std::fs::rename(replacement, &path).unwrap();
        let shard_callbacks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let cb_count = Arc::clone(&shard_callbacks);
        let control = replay::campaign::recorded::OpenControl {
            on_shard_ready: Some(Arc::new(move |_, _| {
                cb_count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            })),
            cache_root: Some(folder.0.join("cache")),
            ..Default::default()
        };
        let result = opened.native.refresh_analytics(&path, opened.recording.id, &joins, &control, || {}).unwrap();
        assert!(matches!(result, Err(replay::campaign::recorded::Views::NotUpdated(_))), "the dashboard must keep its original campaign");
        assert_eq!(shard_callbacks.load(std::sync::atomic::Ordering::Relaxed), 0, "a replaced recording must never emit shard callbacks for the previously opened campaign");
    }

    #[test]
    fn player_slot_uses_the_chosen_history_when_two_runs_start_at_the_same_hour() {
        use replay_data::rows::{LocalPlayerRow, TableId, TableRows};
        use replay_frame::frame::TableView;

        let folder = Folder(std::env::temp_dir().join(format!("bp-player-slot-{}", std::process::id())));
        std::fs::create_dir_all(&folder.0).unwrap();
        let path = folder.0.join("chosen.battleplan");
        let first_run = std::cell::Cell::new(true);
        dashboard_base::test_fixtures::fixture_loads_with(&path, dashboard_core::test_fixtures::CAMPAIGN, &[(0..21, 0), (0..16, 1), (40..51, 2)], &|hour, frame| {
            if hour == 0 {
                let country = if first_run.replace(false) { 701 } else { 801 };
                frame.tables[TableId::LocalPlayer.index()] = TableView::Complete(TableRows::LocalPlayer(vec![LocalPlayerRow { country, observer_country: 0 }])).into();
            }
        });
        let campaign = super::campaign(&path).unwrap();
        for (parent, expected, alternate, other) in [("0", 7, 1, 8), ("1", 8, 0, 7)] {
            let joins = app_state::session::Joins::from([("2".to_owned(), parent.to_owned())]);
            let opened = super::Native::open(&path, campaign.clone(), &joins).unwrap();
            assert_eq!(opened.recording.default_branch().unwrap().player_slot, Some(expected), "chosen parent {parent}");
            assert_eq!(opened.recording.branch(alternate).unwrap().player_slot, Some(other), "alternate history {alternate}");
        }
    }

    #[test]
    fn the_maps_reader_offers_and_opens_exactly_the_branches_the_apps_list_offers_when_the_user_chose_a_parent() {
        let folder = Folder(std::env::temp_dir().join(format!("bp-map-chosen-{}", std::process::id())));
        std::fs::create_dir_all(&folder.0).unwrap();
        let path = folder.0.join("chosen.battleplan");
        dashboard_base::test_fixtures::fixture_loads(&path, dashboard_core::test_fixtures::CAMPAIGN, &[(0..21, 0), (5..16, 1), (40..51, 2)]);
        let campaign = super::campaign(&path).unwrap();
        let as_recorded = super::Native::open(&path, campaign.clone(), &app_state::session::Joins::new()).unwrap();
        let joins = app_state::session::Joins::from([("2".to_owned(), "0".to_owned())]);
        let opened = super::Native::open(&path, campaign.clone(), &joins).unwrap();
        let ids = |branches: &[app_state::session::Branch]| branches.iter().map(|branch| branch.id).collect::<std::collections::BTreeSet<_>>();
        let offered = ids(&opened.recording.branches);
        assert_ne!(offered, ids(&as_recorded.recording.branches), "the chosen parent changes the histories the app offers");
        let on = opened.native.on_reader().unwrap();
        let runs: Vec<u64> = on.reader().branches().runs.iter().map(|run| u64::from(run.id.0)).collect();
        assert_eq!(runs.iter().copied().filter(|&id| on.holds(id)).collect::<std::collections::BTreeSet<_>>(), offered, "the map holds exactly the app's histories");
        let showing = app_state::map::Showing { recording: campaign, path, branch: opened.recording.branches[0].id, revision: opened.recording.revision.clone(), joins };
        let given = Given { showing, source: Arc::downgrade(&on) };
        for branch in &opened.recording.branches {
            assert_eq!(on.range(branch.id), Some((branch.extent.first, branch.extent.last)), "history {}: the map covers the hours the app lists", branch.id);
            let pieces = given.pieces(branch.id);
            assert_eq!((pieces.first().map(|piece| piece.1), pieces.last().map(|piece| piece.2)), (Some(branch.extent.first), Some(branch.extent.last)), "history {}: the map's pieces span the app's history", branch.id);
            let main = embed::on_reader::OnReader::new(Arc::clone(on.recorded()), on.choices().clone(), branch.id).unwrap_or_else(|why| panic!("history {}: the map opens on it: {why}", branch.id));
            assert_eq!(main.main(), branch.id);
        }
    }
}
