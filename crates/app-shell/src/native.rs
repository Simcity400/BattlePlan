use std::collections::{BTreeMap, HashMap};
use std::io::Read as _;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use app_state::session::{Branch, Evidence, Join, JoinChoice, Joins, Notice, Recording, RecordingId};
use dashboard_engine::{Live, OnReader};
use playback_clock::Extent;
use recording::{Candidate, Choices, Line, Reader, RunId, Stretch};
use replay::campaign::recorded::Recorded;

static OPEN: Mutex<Vec<Weak<Recorded>>> = Mutex::new(Vec::new());

pub const NO_CAMPAIGN: &str = "The recording names no campaign, so BattlePlan cannot tell which campaign it belongs to";
pub const NOT_BAKED: &str = "This recording format is read directly, not through prepared tables, and what reads prepared tables is not read from it yet";
pub const NO_BAKE: &str = "The background bake does not read this recording format: its dashboard reads the recording directly";
pub const NO_HISTORY: &str = "The recording holds no history the map could show";

pub fn readers_open() -> usize {
    let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
    open.retain(|held| held.strong_count() > 0);
    open.len()
}

pub fn is_native(path: &Path) -> bool {
    let mut header = [0; recording_format::header::HEADER_BYTES];
    std::fs::File::open(path).and_then(|mut file| file.read_exact(&mut header)).is_ok() && recording_format::header::check(&header).is_ok()
}

pub fn campaign(path: &Path) -> Result<RecordingId, String> {
    let campaign = replay::campaign::file::newest(path).map_err(|error| error.to_string())?.campaign.filter(|campaign| !campaign.is_empty()).ok_or(NO_CAMPAIGN)?;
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
    memberships: Mutex<HashMap<u64, crate::groups::Held>>,
    map: OnceLock<Result<Arc<viewer::embed::on_reader::OnReader>, String>>,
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

fn branches(reader: &Reader, choices: &Choices) -> Result<Vec<Branch>, String> {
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
    let main_stretches = lines.iter().find(|(id, _)| Some(*id) == main).map(|(_, line)| Arc::clone(&line.stretches));
    let extent_of = |run: RunId| runs.iter().find(|held| held.id == run).map(|held| Extent { first: held.first, last: held.last });
    let mut out = Vec::with_capacity(lines.len());
    for (id, line) in &lines {
        let (first, last) = (line.stretches[0].first, line.stretches[line.stretches.len() - 1].last);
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
        let fork = match (&main_stretches, is_main) {
            (Some(main), false) => parting(&line.stretches, main),
            _ => None,
        };
        out.push(Branch { id: *id, extent: Extent { first, last }, gaps, fork, joins, main: is_main });
    }
    out.sort_by_key(|branch| (!branch.main, branch.id));
    Ok(out)
}

fn player_slot(recorded: &Recorded, branch: Option<&Branch>) -> Option<u32> {
    use replay_data::rows::{TableId, tables};
    let branch = branch?;
    let span = recorded.index.iter().filter(|span| span.first_hour <= branch.extent.first && branch.extent.first <= span.last_hour).max_by_key(|span| span.run.0)?;
    let frame = recorded.frame(span, branch.extent.first, &[TableId::LocalPlayer, TableId::CountryLinks]).ok()?;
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
    notices.extend(recorded.controls.iter().filter_map(|control| match *control {
        replay_recording::control::ControlRecord::EventLoss { after_hour, hour, .. } => Some(Notice::EventLoss { after: after_hour, hour }),
        _ => None,
    }));
    notices
}

impl Native {
    pub fn open(path: &Path, campaign: RecordingId, joins: &Joins) -> Result<Opened, String> {
        let recorded = dashboard_base::stamps::span("open: recording index", || Recorded::open_path(path)).map_err(|error| format!("Couldn’t open the recording: {error}"))?;
        let withheld = recording_facts::unverified(&recorded.identity, recorded.sessions.iter().map(|session| &session.identity));
        let identity = dataset::revision_identity(recorded.reader().revision());
        let (choices, chosen_runs) = chosen(recorded.reader(), joins)?;
        let branches = branches(recorded.reader(), &choices)?;
        let player_slot = player_slot(&recorded, app_state::session::default_branch(&branches));
        let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
        let main = branches.iter().find(|branch| branch.main).map(|branch| branch.id);
        let recording = Recording { id: campaign, revision: blake3::hash(&identity).to_hex().to_string(), path: path.to_owned(), name, player_slot, branches, notices: notices(&recorded) };
        let tables = recording_facts::Scope::of(recorded.reader());
        let recorded = Arc::new(recorded);
        OPEN.lock().unwrap_or_else(PoisonError::into_inner).push(Arc::downgrade(&recorded));
        Ok(Opened { native: Native { recorded, choices, main, withheld, tables, lives: Mutex::default(), memberships: Mutex::default(), map: OnceLock::new(), commands: OnceLock::new() }, recording, identity, choices: chosen_runs })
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
        self.map
            .get_or_init(|| {
                let main = self.main.ok_or(NO_HISTORY)?;
                viewer::embed::on_reader::OnReader::new(Arc::clone(&self.recorded), self.choices.clone(), main).map(Arc::new).map_err(|why| format!("The map couldn’t read this recording: {why}"))
            })
            .clone()
    }

    pub fn memory(&self) -> (recording::ReaderMemory, usize) {
        let lives = self.lives.lock().unwrap_or_else(PoisonError::into_inner);
        let kept = lives.values().filter_map(|held| held.as_ref().ok()).filter_map(|(live, _)| live.reader()).map(|on| on.kept_bytes()).sum();
        (self.reader().memory(), kept)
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
        let on = shared.reader().ok_or(NOT_BAKED)?;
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
        let made: crate::groups::Held = Ok(Arc::new(self.scoped(|| recording_facts::memberships::memberships(&reader, &line, &facts.tenures, &facts.definitions))));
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
        let facts = dashboard_base::stamps::span("open: recorded facts", || dashboard_base::products::equipment_icon::recorded_pictures(dashboard_engine::facts::of(&reader, &line, Some(&self.recorded.identity), self.withheld.as_deref(), self.commands())));
        let on = Arc::new(OnReader::new(reader, line, facts.clone()));
        Ok((Arc::new(Live::on_reader(on, catalogue::dataset, catalogue::recorded_series)), facts))
    }
}
