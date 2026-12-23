use crate::{
    flags::{BackgroundPriority, FlagContent, FlagImage},
    host::{AppEvent, Host},
    panel,
    fault::{Fix, Notice},
    recordings::Shelves,
    snapshot::{self, OmissionReason, OmittedLoads, Phase, Snapshot},
    words,
    targets, tray,
    tightening::Tightening,
};
use recorder::controller::{
    self, Backoff, CaptureOutcome, Control, Discovery, GameProcess, LoadedCampaign, Omission, Probe,
    Recording, Refusal, SetAside, Stage, Stop, Undiscarded, Waiting,
};
use replay_files::recording_files;
use replay_settings::{
    exit::{Exit, Receipt, What},
    recorder_settings::{self, RecorderSettings},
    shared_folders::{SharedFolders, Store},
};
use serde_json::Value;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard, mpsc},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub fn recordings_changed(host: &Host) {
    host.send(AppEvent::Recordings);
}

pub(crate) fn settings_used(host: &Host) {
    host.send(AppEvent::Settings);
}

#[derive(Default)]
struct Inner {
    snapshot: Snapshot,
    record_requested: bool,
    quit_after_stop: Option<u64>,
    prompts: panel::Prompts,
    prompt_revision: u64,
    seen_prompt: BTreeMap<u64, u64>,
    closing_itself: BTreeMap<u64, u64>,
    sessions: u64,
    stopped: Option<(u64, bool)>,
    stop_reply: Option<mpsc::Sender<Snapshot>>,
    capturing: bool,
    unloading: bool,
    result: bool,
    sticky: Option<Notice>,
    new_file: Option<controller::NotContinued>,
    trying: bool,
    loaded: Option<(String, i64)>,
    stop_asked: Option<Option<(String, i64)>>,
    panel_open: bool,
    seen: bool,
    hours: u64,
    earlier: Option<(String, Option<PathBuf>, Option<u64>)>,
    session: Option<(PathBuf, PathBuf)>,
    game_running: bool,
    set_aside: Vec<Waiting>,
    names: BTreeMap<String, String>,
    flag_keys: Option<FlagAsk>,
    flag_folders: Option<(PathBuf, PathBuf)>,
    last_flags: BTreeMap<String, FlagImage>,
    idle_flag: Option<(FlagAsk, Option<FlagImage>)>,
    exit: Coordinator,
    tray: u64,
}

struct Coordinator(&'static Exit);

impl Default for Coordinator {
    fn default() -> Self {
        Self(&replay_settings::exit::EXIT)
    }
}

pub struct SessionEnding(pub Host, pub &'static app_update::session::Done);

impl app_update::session::Ending for SessionEnding {
    fn commit(&self) {
        self.0.recorder().exit_requested(&self.0);
    }

    fn done(&self) -> &app_update::session::Done {
        self.1
    }

    fn saving(&self) -> Option<&'static str> {
        let inner = self.0.recorder().lock();
        inner.live_session().map(|_| RECORDING).or_else(|| inner.exit.0.held().map(saving))
    }
}

pub fn saving(held: What) -> &'static str {
    match held {
        What::Install => STARTING_UPDATE,
        What::Recording => FINISHING_RECORDING,
        _ => SAVING,
    }
}

pub enum Leave {
    Exit,
    Install(app_update::Launch),
}
const SAVING_FOR_UPDATE: &str =
    "BattlePlan Recorder is saving a recording. Restart to update once it has saved.";
const RECORDING_FOR_UPDATE: &str =
    "BattlePlan Recorder is recording. Restart to update once the recording stops.";
const CONNECTED_FOR_UPDATE: &str =
    "BattlePlan Recorder is connected to the game. Restart to update once the game has closed.";
const CLOSING_FOR_UPDATE: &str = "BattlePlan Recorder is closing for an update.";
const QUITTING: &str = "BattlePlan Recorder is quitting, so it starts nothing more.";
const STARTING_UPDATE: &str = "Starting the update before BattlePlan Recorder quits…";
const FINISHING_RECORDING: &str = "Saving the recording before BattlePlan Recorder quits…";
const SAVING: &str = "Saving your changes before BattlePlan Recorder quits…";
const RECORDING: &str = "Recording a campaign, which is saved before BattlePlan Recorder quits";
const SESSION_ENDED: &str = "The session you asked about has already ended, so nothing was changed.";
const SESSION_STOPPING: &str = "BattlePlan Recorder is already stopping this session.";
const SESSION_SAVING: &str =
    "BattlePlan Recorder had already begun saving this session, so nothing was changed.";

fn cancelled(inner: &mut Inner, through: u64, stopping: bool) {
    inner.prompts.retire(through);
    if !stopping && inner.quit_after_stop.is_some_and(|quit| quit <= through) {
        inner.quit_after_stop = None;
    }
}

impl Inner {
    fn quit(&mut self) -> bool {
        if let Some(session) = self.live_session() {
            self.ask(session, true);
            return true;
        }
        self.exit();
        false
    }

    fn exiting(&self) -> bool {
        self.exit.0.sealed()
    }

    fn settle(&mut self, control: &Control) {
        if !self.capturing && self.quit_after_stop.is_some() {
            self.exit();
        }
        if self.exiting() && self.capturing && (control.stopping() || control.stop(Stop::Save(None))) && !self.snapshot.stopping {
            self.snapshot.stopping = true;
            self.prompts.clear();
            if self.snapshot.phase == Phase::Recording {
                self.snapshot.phase = Phase::Saving;
                self.snapshot.problem = None;
            }
        }
    }

    fn exit(&mut self) {
        if self.exiting() {
            return;
        }
        self.record_requested = false;
        self.exit.0.seal();
    }

    fn finishing(&self) -> bool {
        self.capturing || self.unloading || self.exit.0.held().is_some()
    }

    fn saving_to_quit(&self) -> bool {
        self.exiting() && self.finishing()
    }

    fn new_session(&mut self) {
        self.sessions += 1;
        self.snapshot.session_key = Some(self.sessions);
        let quit = self.prompts.follow(self.sessions);
        if self.quit_after_stop.is_some() && quit.is_some() {
            self.quit_after_stop = quit;
        }
    }

    fn live_session(&self) -> Option<u64> {
        (self.capturing && self.snapshot.phase == Phase::Recording && !self.snapshot.stopping)
            .then_some(self.snapshot.session_key)
            .flatten()
    }

    fn stop_trying(&mut self) {
        self.trying = false;
        self.sticky = None;
        self.snapshot.trying = false;
        self.snapshot.problem = None;
    }

    fn ask(&mut self, session: u64, quitting: bool) -> panel::Prompt {
        let prompt = self.prompts.ask(session, quitting);
        if quitting {
            self.quit_after_stop = Some(prompt.id);
        }
        prompt
    }

    fn publish(&mut self, before: &Snapshot) -> Option<Snapshot> {
        self.snapshot.prompt = self.prompts.pending(self.live_session());
        self.snapshot.revision = before.revision;
        if self.snapshot == *before {
            return None;
        }
        self.snapshot.revision += 1;
        if self.snapshot.prompt != before.prompt {
            self.prompt_revision = self.snapshot.revision;
        }
        Some(self.snapshot.clone())
    }

    fn dismiss(&mut self, panel: u64, revision: u64) -> bool {
        let dismissible = self.snapshot.prompt.is_none() || self.prompt_revision <= revision;
        if dismissible {
            self.closing_itself.insert(panel, self.prompts.issued());
        }
        dismissible
    }

    fn prompt_seen(&mut self, panel: u64, prompt: u64) {
        let seen = self.seen_prompt.entry(panel).or_insert(prompt);
        *seen = (*seen).max(prompt);
    }

    fn panel_gone(&mut self, panel: u64, stopping: bool, dismissed: bool) -> bool {
        self.panel_open = false;
        let issued = self.closing_itself.remove(&panel);
        let seen = self.seen_prompt.remove(&panel);
        self.closing_itself.retain(|&by, _| by > panel);
        self.seen_prompt.retain(|&by, _| by > panel);
        let through = match issued {
            Some(issued) => seen.filter(|_| issued > 0).map(|seen| seen.min(issued - 1)),
            None => seen,
        };
        if let Some(through) = through {
            cancelled(self, through, stopping);
        }
        if std::mem::take(&mut self.seen) {
            self.result = false;
            if !self.trying {
                self.sticky = None;
            }
        }
        !dismissed && self.prompts.pending(self.live_session()).is_some()
    }
}

fn update_busy(inner: &Inner) -> Option<&'static str> {
    let saving = [What::Change, What::WaitingRecording, What::Recovery].into_iter().any(|what| inner.exit.0.count(what) > 0);
    if inner.exit.0.count(What::Install) > 0 {
        Some(CLOSING_FOR_UPDATE)
    } else if inner.unloading || saving || inner.snapshot.phase == Phase::Saving {
        Some(SAVING_FOR_UPDATE)
    } else if inner.capturing && inner.snapshot.phase == Phase::Recording {
        Some(RECORDING_FOR_UPDATE)
    } else if inner.capturing {
        Some(CONNECTED_FOR_UPDATE)
    } else {
        None
    }
}


#[derive(Default)]
pub struct Recorder {
    control: Control,
    inner: Mutex<Inner>,
    wake: Condvar,
    flag_content: Mutex<Option<(FlagSource, Arc<FlagContent>)>>,
    recordings: Mutex<Recordings>,
}

#[derive(Default)]
struct Recordings {
    idle: targets::RecordingCache,
    saved: targets::RecordingCache,
}

struct GameCountry {
    start: u64,
    game_dir: Option<PathBuf>,
    country: controller::LocalCountry,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum FlagSource {
    Session(PathBuf),
    Game { start: u64, game_dir: PathBuf, user_dir: PathBuf },
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FlagAsk {
    source: FlagSource,
    campaign: String,
    keys: Vec<String>,
}

fn request_flag(app: &Host, (game_dir, user_dir): (PathBuf, PathBuf), ask: FlagAsk) {
    let worker_app = app.clone();
    let worker_ask = ask.clone();
    let spawned = std::thread::Builder::new()
        .name("recorder-flag".into())
        .spawn(move || {
            let app = worker_app;
            let ask = worker_ask;
            let recorder = Arc::clone(app.recorder());
            let _priority = BackgroundPriority::enter();
            let flag = recorder
                .flag_content(&ask.source, game_dir, user_dir)
                .and_then(|content| content.find(&ask.keys))
                .unwrap_or_else(|error| {
                    eprintln!(
                        "The flag of {} could not be resolved: {error}",
                        ask.campaign
                    );
                    None
                });
            recorder.update(&app, |inner| flag_found(inner, &ask, flag));
        });
    if let Err(error) = spawned {
        app.recorder().update(app, |inner| {
            if inner.flag_keys.as_ref() == Some(&ask) {
                inner.flag_keys = None;
            }
        });
        eprintln!("The flag could not be resolved: {error}");
    }
}

fn flag_found(inner: &mut Inner, ask: &FlagAsk, flag: Option<FlagImage>) {
    if inner.flag_keys.as_ref() != Some(ask) {
        return;
    }
    if matches!(ask.source, FlagSource::Game { .. }) {
        inner.idle_flag = Some((ask.clone(), flag.clone()));
        if inner.snapshot.campaign.as_deref() == Some(ask.campaign.as_str()) {
            inner.snapshot.flag = flag;
        }
        return;
    }
    match &flag {
        Some(flag) => {
            inner.last_flags.insert(ask.campaign.clone(), flag.clone());
        }
        None => {
            inner.last_flags.remove(&ask.campaign);
        }
    }
    if inner.snapshot.campaign.as_deref() == Some(ask.campaign.as_str()) {
        inner.snapshot.flag = flag;
    }
}

fn file_name(path: &Path) -> Option<String> {
    path.file_stem()?.to_str().map(str::to_owned)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

pub fn shelves() -> Shelves {
    let settings = RecorderSettings::load().unwrap_or_else(|error| {
        eprintln!("BattlePlan Recorder settings could not be read: {error}");
        RecorderSettings::default()
    });
    let (folders, default, unread) = shared_folders();
    Shelves { settings, folders, default, unread }
}

pub fn shared_folders() -> (SharedFolders, PathBuf, Option<String>) {
    let read = Store::process().and_then(|store| store.read().map(|read| (read, store.default_recordings)));
    match read {
        Ok((read, default)) => {
            for warning in &read.warnings {
                eprintln!("Shared folders: {warning}");
            }
            (read.folders, default, None)
        }
        Err(error) => (SharedFolders::default(), recorder_settings::default_save_folder(), Some(error.to_string())),
    }
}

fn keep_session_root(root: &Path) {
    let kept = Store::process().and_then(|store| {
        let default = store.default_recordings.clone();
        store.change(|folders| Ok(folders.keep_session_root(root.to_path_buf(), &default)))
    });
    match kept {
        Ok(applied) => drop(applied.logged("The session's recordings folder")),
        Err(error) => eprintln!("The session's recordings folder could not be kept listed: {error}"),
    }
}

enum BlockedFolder {
    User(Option<PathBuf>),
    Recordings(PathBuf),
}

impl BlockedFolder {
    fn of(fix: Option<Fix>, shelves: &Shelves) -> Option<Self> {
        match fix {
            Some(Fix::BrowseUser) => Some(Self::User(shelves.folders.user.clone())),
            Some(Fix::ChooseFolder) => Some(Self::Recordings(shelves.root())),
            _ => None,
        }
    }

    fn replaced(&self, shelves: &Shelves) -> bool {
        shelves.unread.is_none() && match self {
            Self::User(path) => *path != shelves.folders.user,
            Self::Recordings(path) => *path != shelves.root(),
        }
    }
}

fn save_root(shelves: &Shelves) -> Result<PathBuf, String> {
    let root = shelves.root();
    fs::create_dir_all(&root)
        .and_then(|()| root.canonicalize())
        .map_err(|error| format!("Recordings folder {}: {error}", root.display()))
}

struct GameProbe {
    pid: u32,
    start: u64,
    probe: Result<Probe, String>,
}

impl GameProbe {
    fn settled(&self, start: u64) -> bool {
        self.start == start
            && self
                .probe
                .as_ref()
                .err()
                .is_none_or(|error| controller::probe_withheld(error))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hold {
    Game,
    Load,
    Attach,
}

#[derive(Debug, PartialEq, Eq)]
struct Held {
    start: u64,
    stopped: Option<Option<(String, i64)>>,
}

impl Held {
    fn game(start: u64) -> Self {
        Self {
            start,
            stopped: None,
        }
    }

    fn released_by(&self, loaded: Option<&LoadedCampaign>, settings: &RecorderSettings) -> bool {
        self.stopped.as_ref().is_some_and(|stopped| {
            loaded.is_some_and(|loaded| {
                settings.records_campaign(&loaded.campaign)
                    && stopped.as_ref().is_none_or(|(campaign, load)| {
                        *campaign != loaded.campaign || *load != loaded.load
                    })
            })
        })
    }
}

#[derive(Default)]
struct Present(Vec<(u32, u64)>);

impl Present {
    fn update(&mut self, found: &[GameProcess]) -> bool {
        let now: Vec<(u32, u64)> = found
            .iter()
            .map(|game| (game.pid, game.start_time))
            .collect();
        let left = self.0.iter().any(|seen| !now.contains(seen));
        self.0 = now;
        left
    }

    fn contains(&self, pid: u32, start: u64) -> bool {
        self.0.contains(&(pid, start))
    }

    fn look(
        &mut self,
        found: &[GameProcess],
        choice: &Discovery,
        followed: Option<(u32, u64)>,
        ended_abandoned: bool,
        retry_due: bool,
    ) -> Look {
        let left = self.update(found);
        Look {
            pass: !ended_abandoned || left || retry_due,
            gone: matches!(choice, Discovery::None)
                && followed.is_none_or(|(pid, start)| !self.contains(pid, start)),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Look {
    pass: bool,
    gone: bool,
}

struct Ended {
    hold: Option<Hold>,
    last_load: Option<(String, i64)>,
    rerouted: bool,
    handover: Option<String>,
}

fn show_saved_on_exit(outcome: &CaptureOutcome, stopped: bool) -> bool {
    outcome.process_exited && !stopped && !outcome.discarded && !outcome.replays.is_empty()
        && outcome.failure_report.is_none() && outcome.undiscarded.is_none()
        && outcome.unrenamed.is_empty() && outcome.omitted.is_empty()
}

fn continuation(outcome: &CaptureOutcome, stopped: bool) -> Ended {
    let rerouted = outcome.rerouted && !stopped;
    Ended {
        hold: (outcome.detach_requested && !outcome.process_exited && !rerouted)
            .then_some(Hold::Load),
        last_load: None,
        rerouted,
        handover: None,
    }
}

impl Ended {
    fn failed(error: &str, started: bool) -> Self {
        let hold = if controller::tries_again(error, started) {
            Hold::Attach
        } else {
            Hold::Game
        };
        Self {
            hold: Some(hold),
            ..Self::again()
        }
    }

    fn again() -> Self {
        Self {
            hold: None,
            last_load: None,
            rerouted: false,
            handover: None,
        }
    }
}

struct SessionAdmission<'a> {
    settings: &'a Path,
    root: &'a Path,
    target: &'a Path,
    manual: bool,
    manual_campaign: RefCell<Option<String>>,
    first_loaded: Box<dyn Fn() -> Option<String> + 'a>,
    handover: RefCell<Option<String>>,
    used_up: Box<dyn Fn() + 'a>,
}

impl SessionAdmission<'_> {
    fn asked_for(&self, campaign: &str) -> bool {
        self.manual && {
            let mut chosen = self.manual_campaign.borrow_mut();
            if chosen.is_none() {
                *chosen = Some((self.first_loaded)().unwrap_or_else(|| campaign.to_owned()));
            }
            chosen.as_deref() == Some(campaign)
        }
    }

    fn admit(&self, campaign: &str, recorded: bool) -> Result<(), Refusal> {
        let pressed = self.asked_for(campaign);
        let Ok(settings) = RecorderSettings::load_from(self.settings) else {
            return Err(Refusal::Settings);
        };
        if !pressed && !settings.records_campaign(campaign) {
            return Err(Refusal::Off);
        }
        let target =
            targets::session_target_at(self.settings, self.root, campaign, recorded);
        if let Ok((_, true)) = target {
            (self.used_up)();
        }
        match target {
            Ok((folder, _)) if folder == self.target => Ok(()),
            Ok(_) => {
                if pressed {
                    *self.handover.borrow_mut() = Some(campaign.to_owned());
                }
                Err(Refusal::Elsewhere)
            }
            Err(_) => Err(Refusal::Settings),
        }
    }
}

fn omitted_loads(omitted: &[Omission]) -> Option<OmittedLoads> {
    let shown: Vec<_> = omitted
        .iter()
        .filter(|omission| omission.hours > 0)
        .collect();
    let first = shown.first()?;
    let reason = shown
        .iter()
        .all(|omission| omission.refusal == first.refusal)
        .then_some(match first.refusal {
            Some(Refusal::Off) => OmissionReason::Off,
            Some(Refusal::Elsewhere) => OmissionReason::Elsewhere,
            Some(Refusal::Settings) => OmissionReason::Settings,
            None => OmissionReason::NotAdmitted,
        });
    Some(OmittedLoads {
        loads: shown.len(),
        hours: shown.iter().map(|omission| omission.hours).sum(),
        reason,
    })
}

impl Recorder {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn flag_content(
        &self,
        source: &FlagSource,
        game_dir: PathBuf,
        user_dir: PathBuf,
    ) -> std::io::Result<Arc<FlagContent>> {
        let mut cached = self
            .flag_content
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some((owner, content)) = cached.as_ref()
            && owner == source
        {
            return Ok(Arc::clone(content));
        }
        let content = Arc::new(match source {
            FlagSource::Session(session) => {
                let identity = controller::session_identity(session).map_err(std::io::Error::other)?;
                let options = content_reader_layers::ResolveOptions {
                    game_dir,
                    user_dir,
                    cache_dir: replay_settings::recorder_settings::content_cache_directory(),
                };
                FlagContent::load(&identity, &options)?
            }
            FlagSource::Game { .. } => FlagContent::installed(game_dir, user_dir)?,
        });
        *cached = Some((source.clone(), Arc::clone(&content)));
        Ok(content)
    }

    fn recordings(&self) -> MutexGuard<'_, Recordings> {
        self.recordings.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn update(&self, app: &Host, change: impl FnOnce(&mut Inner)) {
        let (published, shown) = {
            let mut inner = self.lock();
            let before = inner.snapshot.clone();
            change(&mut inner);
            inner.settle(&self.control);
            let published = inner.publish(&before);
            if !inner.capturing && let Some(reply) = inner.stop_reply.take() {
                let _ = reply.send(inner.snapshot.clone());
            }
            if inner.panel_open && (inner.result || inner.sticky.is_some()) {
                inner.seen = true;
            }
            inner.tray += 1;
            let saving_to_quit = inner.saving_to_quit();
            let shown = tray::Tray {
                revision: inner.tray,
                light: if saving_to_quit { crate::snapshot::Light::Saving } else { inner.snapshot.light() },
                tooltip: tray::tooltip_for(&inner.snapshot, saving_to_quit),
                can_start: inner.game_running && !inner.capturing && !inner.unloading,
                can_stop: inner.capturing
                    && inner.snapshot.phase == Phase::Recording
                    && !inner.snapshot.stopping,
                saving: saving_to_quit || inner.snapshot.phase == Phase::Saving || inner.snapshot.stopping,
            };
            (published, shown)
        };
        self.wake.notify_all();
        if let Some(snapshot) = &published {
            app.status(snapshot);
        }
        tray::show(app, shown);
    }

    pub fn exit_requested(&self, app: &Host) {
        self.update(app, Inner::exit);
    }

    pub fn admit(&self, what: What) -> Result<Receipt<'static>, String> {
        self.lock().exit.0.admit(what).map_err(|error| match error.kind() {
            std::io::ErrorKind::Interrupted => QUITTING.to_owned(),
            std::io::ErrorKind::ResourceBusy => CLOSING_FOR_UPDATE.to_owned(),
            _ => error.to_string(),
        })
    }

    pub fn snapshot(&self) -> Snapshot {
        self.lock().snapshot.clone()
    }

    pub fn set_aside(
        &self,
    ) -> (
        Option<(PathBuf, PathBuf)>,
        Vec<Waiting>,
        BTreeMap<String, String>,
    ) {
        let inner = self.lock();
        (
            inner.session.clone().filter(|_| inner.capturing),
            inner.set_aside.clone(),
            inner.names.clone(),
        )
    }

    pub(crate) fn live_target(&self, session: &Path) -> Option<PathBuf> {
        let inner = self.lock();
        inner
            .session
            .as_ref()
            .filter(|(live, _)| inner.capturing && live == session)
            .map(|(_, target)| target.clone())
    }

    pub fn flags(&self) -> BTreeMap<String, FlagImage> {
        self.lock().last_flags.clone()
    }

    pub(crate) fn act_on_recording(&self, target: &Path, campaign: &str, discard: bool) -> bool {
        let running = {
            let inner = self.lock();
            inner.capturing
                && inner
                    .session
                    .as_ref()
                    .is_some_and(|(_, live)| live == target)
        };
        running && self.control.set_aside(campaign.to_owned(), discard)
    }

    pub fn start(self: &Arc<Self>, app: Host) -> std::io::Result<()> {
        let recorder = Arc::clone(self);
        std::thread::Builder::new()
            .name("recorder".into())
            .spawn(move || recorder.run(&app))
            .map(|_| ())
    }

    pub fn record(&self) {
        let mut inner = self.lock();
        if inner.exiting() || (inner.capturing && !inner.snapshot.stopping) {
            return;
        }
        inner.record_requested = true;
        inner.stop_asked = None;
        drop(inner);
        self.wake.notify_all();
    }

    pub(crate) fn stop_trying(&self, app: &Host) {
        self.update(app, |inner| {
            if !inner.trying {
                return;
            }
            inner.record_requested = false;
            inner.stop_asked = Some(inner.loaded.clone());
            inner.stop_trying();
            if inner.capturing {
                self.control.stop(Stop::Save(None));
            }
        });
        self.wake.notify_all();
    }

    pub(crate) fn record_and_wait(&self, within: Duration) -> Option<Snapshot> {
        self.record();
        let (inner, wait) = self.wake.wait_timeout_while(self.lock(), within, |inner| {
            let attached = inner.live_session().is_some() && inner.snapshot.session.is_some();
            let failed = !inner.record_requested && !inner.capturing && inner.snapshot.problem.is_some();
            !attached && !failed
        }).unwrap_or_else(|error| error.into_inner());
        (!wait.timed_out()).then(|| inner.snapshot.clone())
    }

    pub fn stop(&self, app: &Host, discard: bool, session: u64) -> Result<(), String> {
        self.request_stop(app, discard, session, None).map(|_| ())
    }

    pub(crate) fn stop_and_wait(
        &self,
        app: &Host,
        discard: bool,
        session: u64,
        within: Duration,
    ) -> Result<Option<Snapshot>, String> {
        let (reply, result) = mpsc::channel();
        if !self.request_stop(app, discard, session, Some(reply))? {
            return Err(SESSION_STOPPING.into());
        }
        Ok(result.recv_timeout(within).ok())
    }

    fn request_stop(
        &self,
        app: &Host,
        discard: bool,
        session: u64,
        reply: Option<mpsc::Sender<Snapshot>>,
    ) -> Result<bool, String> {
        let mut accepted = Ok(false);
        self.update(app, |inner| {
            accepted = accept_stop(inner, &self.control, discard, session);
            if accepted == Ok(true) {
                inner.stop_reply = reply;
            }
        });
        accepted
    }

    pub fn save(&self, app: &Host) {
        let session = self.lock().live_session();
        if let Some(session) = session
            && let Err(error) = self.stop(app, false, session)
        {
            eprintln!("The tray’s Save didn’t stop the recording: {error}");
        }
    }

    pub fn ask_discard(&self, app: &Host) {
        let mut prompted = false;
        self.update(app, |inner| {
            if let Some(session) = inner.live_session() {
                inner.ask(session, false);
                prompted = true;
            }
        });
        if prompted {
            app.open_panel(true);
        }
    }

    pub fn quit(&self, app: &Host) {
        let mut prompted = false;
        self.update(app, |inner| prompted = inner.quit());
        if prompted {
            app.open_panel(true);
        } else {
            self.wake.notify_all();
        }
    }

    pub(crate) fn cancel_prompt(&self, app: &Host, through: u64) {
        let stopping = self.control.stopping();
        self.update(app, |inner| cancelled(inner, through, stopping));
    }

    pub fn panel_opened(&self, app: &Host) {
        self.update(app, |inner| inner.panel_open = true);
    }

    pub fn prompt_seen(&self, panel: u64, prompt: u64) {
        self.lock().prompt_seen(panel, prompt);
    }

    pub fn dismiss(&self, panel: u64, revision: u64) -> bool {
        self.lock().dismiss(panel, revision)
    }

    pub fn panel_closed(&self, app: &Host, panel: u64, dismissed: bool) {
        let stopping = self.control.stopping();
        let mut unseen = false;
        self.update(app, |inner| unseen = inner.panel_gone(panel, stopping, dismissed));
        self.wake.notify_all();
        if unseen {
            app.open_panel(true);
        }
    }

    pub(crate) fn settings_changed(&self) {
        self.wake.notify_all();
    }

    pub(crate) fn update_blocked(&self) -> Option<&'static str> {
        let inner = self.lock();
        update_busy(&inner).or(inner.exiting().then_some(QUITTING))
    }

    pub fn leave(&self, leave: Leave) -> Result<(), String> {
        let launch = {
            let mut inner = self.lock();
            match leave {
                Leave::Exit if inner.exiting() => None,
                Leave::Install(_) if inner.exiting() => return Err(QUITTING.into()),
                leave => {
                    if let Some(reason) = update_busy(&inner) {
                        return Err(reason.into());
                    }
                    match leave {
                        Leave::Exit => {
                            inner.exit();
                            None
                        }
                        Leave::Install(launch) => {
                            let receipt = inner.exit.0.admit(What::Install).map_err(|_| SAVING_FOR_UPDATE.to_owned())?;
                            Some((launch, receipt))
                        }
                    }
                }
            }
        };
        self.wake.notify_all();
        let Some((launch, receipt)) = launch else { return Ok(()) };
        struct Launching<'a> {
            recorder: &'a Recorder,
            launched: bool,
            _receipt: Receipt<'static>,
        }
        impl Drop for Launching<'_> {
            fn drop(&mut self) {
                if self.launched {
                    self.recorder.lock().exit();
                }
                self.recorder.wake.notify_all();
            }
        }
        let mut launching = Launching { recorder: self, launched: false, _receipt: receipt };
        let launched = launch();
        launching.launched = launched.is_ok();
        launched
    }

    fn wait(&self, timeout: Duration) {
        let inner = self.lock();
        if inner.record_requested {
            return;
        }
        let _ = self
            .wake
            .wait_timeout(inner, timeout)
            .unwrap_or_else(|error| error.into_inner());
    }

    fn run(&self, app: &Host) {
        let mut held: Option<Held> = None;
        let mut blocked: Option<BlockedFolder> = None;
        let mut game: Option<GameProbe> = None;
        let mut rerouted = false;
        let mut handover: Option<(u64, String)> = None;
        let mut ended_abandoned = false;
        let mut abandoned_retry = Backoff::up_to(Duration::from_secs(300));
        let mut attach = Backoff::attaching();
        let mut attach_pressed: Option<Option<String>> = None;
        let mut stopped: Option<Option<(String, i64)>> = None;
        let mut present = Present::default();
        let mut tightening = Tightening::default();
        loop {
            {
                let inner = self.lock();
                if inner.unloading {
                    let _ = self
                        .wake
                        .wait_timeout(inner, Duration::from_millis(100))
                        .unwrap_or_else(|error| error.into_inner());
                    continue;
                }
            }
            if self.lock().exiting() {
                self.update(app, |_| {});
                return;
            }
            let shelves = shelves();
            if blocked.take_if(|folder| folder.replaced(&shelves)).is_some() {
                self.lock().sticky = None;
                held = None;
            }
            let settings = &shelves.settings;
            if self.lock().snapshot.folders_unread != shelves.unread {
                self.update(app, |inner| inner.snapshot.folders_unread.clone_from(&shelves.unread));
            }
            let manual = {
                let mut inner = self.lock();
                stopped = inner.stop_asked.take().or(stopped);
                std::mem::take(&mut inner.record_requested)
            };
            let listed = controller::game_processes().map(|found| {
                let choice = controller::choose_game(&found);
                let followed = game.as_ref().map(|game| (game.pid, game.start));
                let look = present.look(
                    &found,
                    &choice,
                    followed,
                    ended_abandoned,
                    abandoned_retry.due(),
                );
                (choice, look)
            });
            if let Ok((_, look)) = &listed {
                if look.pass
                    && let Some(retry) = self.end_abandoned(app, &shelves)
                {
                    if retry {
                        abandoned_retry.again();
                    } else {
                        abandoned_retry.rest();
                    }
                    ended_abandoned = true;
                }
                if look.gone {
                    held = None;
                    handover = None;
                    rerouted = false;
                    game = None;
                    attach.rest();
                    stopped = None;
                    self.update(app, |inner| {
                        inner.stop_asked = None;
                        if std::mem::take(&mut inner.trying)
                            && let Some(notice) = &mut inner.sticky
                            && notice.is(crate::fault::Problem::NotConnected)
                        {
                            *notice = words::never_connected(notice);
                            inner.snapshot.problem = Some(notice.clone());
                        }
                        inner.snapshot.trying = false;
                    });
                }
            }
            match &listed {
                Ok((Discovery::None, _)) => tightening.game_closed(app, &shelves.root()),
                Ok(_) => tightening.game_open(),
                Err(_) => tightening.stop(),
            }
            match listed.map(|(choice, _)| choice) {
                Err(error) => self.idle(
                    app,
                    &shelves,
                    true,
                    None,
                    None,
                    Some(words::trouble(controller::trouble(&error, false), &error)),
                ),
                Ok(Discovery::None) => self.idle(app, &shelves, false, None, None, None),
                Ok(Discovery::Several(several)) => self.idle(
                    app,
                    &shelves,
                    true,
                    None,
                    None,
                    Some(words::several_games(several.0.len(), &several.to_string())),
                ),
                Ok(Discovery::One(selected)) => {
                    let start = selected.start_time;
                    if let Some(stopped) = stopped.take() {
                        attach.rest();
                        held = Some(Held { start, stopped: Some(stopped) });
                    }
                    if manual || held.as_ref().is_some_and(|held| held.start != start) {
                        held = None;
                        attach.rest();
                    }
                    let again = attach.due();
                    if again {
                        held = None;
                    }
                    if !game.as_ref().is_some_and(|game| game.settled(start)) {
                        let probe = Probe::open(&selected);
                        if let Err(error) = &probe
                            && game.as_ref().is_none_or(|game| {
                                game.start != start || game.probe.as_ref().err() != Some(error)
                            })
                        {
                            eprintln!("The running game could not be read: {error}");
                        }
                        game = Some(GameProbe {
                            pid: selected.pid,
                            start,
                            probe,
                        });
                    }
                    let probe = game.as_ref().and_then(|game| game.probe.as_ref().ok());
                    let loaded = probe.and_then(Probe::loaded);
                    if handover.as_ref().is_some_and(|(game, _)| *game != start) {
                        handover = None;
                    }
                    if let (Some(first @ None), Some(loaded)) = (&mut attach_pressed, &loaded) {
                        *first = Some(loaded.campaign.clone());
                    }
                    let pressed = attach_pressed.as_ref().is_some_and(|pressed| {
                        pressed.is_none() || pressed.as_ref() == loaded.as_ref().map(|loaded| &loaded.campaign)
                    });
                    let manual = manual
                        || again && pressed
                        || loaded.as_ref().is_some_and(|loaded| {
                            handover
                                .take_if(|(_, campaign)| *campaign == loaded.campaign)
                                .is_some()
                        });
                    rerouted &= loaded.is_none() && !manual;
                    if held
                        .as_ref()
                        .is_some_and(|held| held.released_by(loaded.as_ref(), &settings))
                    {
                        held = None;
                    }
                    let wanted = match &loaded {
                        Some(loaded) => settings.records_campaign(&loaded.campaign),
                        None => settings.record_every_campaign,
                    };
                    let between = attach_pressed.is_some() && loaded.is_none();
                    if attach.waiting() && !wanted && !pressed && !between {
                        attach.rest();
                        held = None;
                        self.update(app, Inner::stop_trying);
                    }
                    if held.is_none() && !rerouted && (manual || wanted) {
                        let started = loaded
                            .as_ref()
                            .map(|loaded| (loaded.campaign.clone(), loaded.load));
                        let ended = self.capture(app, selected, &shelves, manual, loaded, probe);
                        if ended.hold == Some(Hold::Attach) {
                            ended_abandoned = false;
                            attach.again();
                            attach_pressed = manual.then(|| started.as_ref().map(|(campaign, _)| campaign.clone()));
                        } else {
                            attach.rest();
                            self.update(app, |inner| {
                                inner.trying = false;
                                inner.snapshot.trying = false;
                            });
                        }
                        held = ended.hold.map(|hold| match hold {
                            Hold::Game | Hold::Attach => Held::game(start),
                            Hold::Load => Held {
                                start,
                                stopped: Some(ended.last_load.or(started)),
                            },
                        });
                        rerouted = ended.rerouted;
                        handover = ended.handover.map(|campaign| (start, campaign));
                        let fix = self.lock().sticky.as_ref().and_then(|notice| notice.fix);
                        blocked = BlockedFolder::of(fix, &shelves);
                        continue;
                    }
                    let country = loaded.as_ref().and(probe).and_then(|probe| {
                        let country = probe.country().ok().flatten()?;
                        Some(GameCountry { start, game_dir: probe.game_dir(), country })
                    });
                    self.idle(app, &shelves, true, loaded.as_ref(), country, None);
                }
            }
            self.wait(Duration::from_secs(1));
        }
    }

    fn abandoned_pass(&self, pass: impl FnOnce() -> bool) -> Option<bool> {
        let receipt = self.admit(What::Recovery).ok()?;
        Some(receipt.carry(pass))
    }

    fn end_abandoned(&self, app: &Host, shelves: &Shelves) -> Option<bool> {
        let retry = self.abandoned_pass(|| {
            let mut retry = false;
            for root in shelves.folders.session_roots(&shelves.default) {
                let root = root.canonicalize().unwrap_or(root);
                let pass = controller::end_abandoned_sessions(&root);
                for error in pass.errors {
                    eprintln!("An earlier session could not be ended: {error}");
                }
                retry |= !pass.unsettled.is_empty();
            }
            retry
        })?;
        recordings_changed(app);
        Some(retry)
    }

    fn idle(
        &self,
        app: &Host,
        shelves: &Shelves,
        game_running: bool,
        loaded: Option<&LoadedCampaign>,
        country: Option<GameCountry>,
        problem: Option<Notice>,
    ) {
        let named = loaded.and_then(|loaded| {
            let root = save_root(shelves).ok()?;
            let folder = shelves.settings.campaign_folder(&root, &loaded.campaign);
            let recording = self.recordings().idle.get(&folder, &loaded.campaign);
            let bytes = recording.as_ref().and_then(|recording| fs::metadata(recording).ok()).map(|metadata| metadata.len());
            Some((loaded.clone(), recording, bytes))
        });
        let shown = {
            let inner = self.lock();
            let snapshot = &inner.snapshot;
            match (inner.result, &snapshot.recording, snapshot.campaign.clone()) {
                (true, Some(recording), Some(campaign)) => {
                    Path::new(recording).parent().map(|folder| (folder.to_path_buf(), campaign))
                }
                _ => None,
            }
        };
        let saved = shown.and_then(|(folder, campaign)| self.recordings().saved.get(&folder, &campaign));
        let packed = saved.as_ref().and_then(|saved| fs::metadata(saved).ok()).map(|metadata| metadata.len());
        let user = country.as_ref().and_then(|_| {
            shelves.folders.user.clone().or_else(|| controller::resolve_user_directory().ok())
        });
        let mut flag_request = None;
        self.update(app, |inner| {
            inner.game_running = game_running;
            inner.loaded = loaded.map(|loaded| (loaded.campaign.clone(), loaded.load));
            let automatic = shelves.settings.record_every_campaign;
            if inner.result {
                inner.snapshot.automatic = automatic;
                inner.snapshot.game_running = game_running;
                if let Some(saved) = saved {
                    inner.snapshot.name = file_name(&saved);
                    inner.snapshot.recording = Some(saved.display().to_string());
                }
                if inner.snapshot.phase == Phase::Saved && packed.is_some() {
                    inner.snapshot.saved_bytes = packed;
                    inner.snapshot.size_bytes = None;
                }
                return;
            }
            let session = if inner.sticky.as_ref().and_then(|notice| notice.fix) == Some(Fix::ShowFiles) {
                inner.snapshot.session.take()
            } else {
                None
            };
            inner.snapshot = Snapshot {
                session,
                phase: if game_running {
                    Phase::NotRecording
                } else {
                    Phase::NoGame
                },
                game_running,
                problem: problem.or_else(|| inner.sticky.clone()),
                trying: inner.trying,
                automatic,
                ..Snapshot::default()
            };
            if let Some((loaded, recording, bytes)) = named {
                inner.snapshot.saved_bytes = bytes;
                inner.snapshot.continued = recording.is_some();
                inner.snapshot.campaign = Some(loaded.campaign.clone());
                inner.snapshot.name = recording
                    .as_deref()
                    .and_then(file_name)
                    .or_else(|| country.as_ref().map(|country| country.country.name.clone()));
                inner.snapshot.recording = recording.map(|path| path.display().to_string());
                inner.snapshot.hour = Some(loaded.hour);
                let ask = country.zip(user).and_then(|(country, user_dir)| {
                    Some(FlagAsk {
                        source: FlagSource::Game { start: country.start, game_dir: country.game_dir?, user_dir },
                        campaign: loaded.campaign.clone(),
                        keys: replay_country_names::country_names::flag_keys(
                            Some(&country.country.original_or_own),
                            &country.country.cosmetic,
                            country.country.group.as_deref(),
                        ),
                    })
                });
                inner.snapshot.flag = match (&ask, &inner.idle_flag) {
                    (Some(ask), Some((shown, flag))) if shown == ask => flag.clone(),
                    _ => inner.last_flags.get(&loaded.campaign).cloned(),
                };
                if let Some(ask) = ask
                    && inner.flag_keys.as_ref() != Some(&ask)
                {
                    inner.flag_keys = Some(ask.clone());
                    flag_request = Some(ask);
                }
            }
        });
        if let Some(ask) = flag_request
            && let FlagSource::Game { game_dir, user_dir, .. } = &ask.source
        {
            let folders = (game_dir.clone(), user_dir.clone());
            request_flag(app, folders, ask);
        }
    }

    fn capture(
        &self,
        app: &Host,
        selected: GameProcess,
        shelves: &Shelves,
        manual: bool,
        loaded: Option<LoadedCampaign>,
        probe: Option<&Probe>,
    ) -> Ended {
        let game = match controller::open_game(&selected) {
            Ok(Some(game)) => game,
            Ok(None) => return Ended::again(),
            Err(error) => return self.fail(app, &error, false),
        };
        self.control.reset();
        let Ok(receipt) = self.admit(What::Recording) else {
            return Ended::again();
        };
        self.update(app, |inner| {
            inner.capturing = inner.stop_asked.is_none();
            inner.record_requested = false;
        });
        if !self.lock().capturing {
            return Ended::again();
        }
        receipt.carry(|| self.capture_admitted(app, game, shelves, manual, loaded, probe))
    }

    fn capture_admitted(
        &self,
        app: &Host,
        game: controller::OpenedGame,
        shelves: &Shelves,
        manual: bool,
        loaded: Option<LoadedCampaign>,
        probe: Option<&Probe>,
    ) -> Ended {
        let settings = &shelves.settings;
        let folders = (|| -> Result<(PathBuf, PathBuf, PathBuf), String> {
            let root = save_root(shelves)?;
            let target = match &loaded {
                Some(loaded) => {
                    let (target, used_up) =
                        targets::session_target(&root, &loaded.campaign)?;
                    if used_up {
                        settings_used(app);
                    }
                    target
                }
                None => root.clone(),
            };
            let user = match &shelves.folders.user {
                Some(folder) => folder.clone(),
                None => controller::resolve_user_directory()?,
            };
            let user = user
                .canonicalize()
                .map_err(|error| format!("Paradox user folder {}: {error}", user.display()))?;
            Ok((root, target, user))
        })();
        let (root, target, user) = match folders {
            Ok(folders) => folders,
            Err(error) => return self.fail(app, &error, false),
        };
        let automatic = settings.record_every_campaign;
        let playing = loaded.as_ref().filter(|_| !probe.is_some_and(Probe::at_the_main_menu));
        let opening = playing.map(|loaded| {
            let recording = targets::recording(&target, &loaded.campaign);
            let bytes = recording
                .as_ref()
                .and_then(|recording| fs::metadata(recording).ok())
                .map(|metadata| metadata.len());
            (loaded.clone(), recording, bytes)
        });
        let flag_folders = probe
            .and_then(Probe::game_dir)
            .map(|game_dir| (game_dir, user.clone()));
        self.update(app, |inner| {
            inner.game_running = true;
            inner.result = false;
            if !inner.trying {
                inner.sticky = None;
            }
            inner.loaded = loaded.as_ref().map(|loaded| (loaded.campaign.clone(), loaded.load));
            inner.seen = false;
            inner.hours = 0;
            inner.earlier = None;
            inner.session = None;
            inner.set_aside.clear();
            inner.names.clear();
            inner.flag_keys = None;
            inner.flag_folders = flag_folders;
            inner.snapshot = Snapshot {
                phase: if opening.is_some() { Phase::Connecting } else { Phase::WaitingForCampaign },
                game_running: true,
                problem: inner.sticky.clone(),
                trying: inner.trying,
                automatic,
                ..Snapshot::default()
            };
            if let Some((loaded, recording, bytes)) = opening {
                inner.earlier = Some((loaded.campaign.clone(), recording.clone(), bytes));
                inner.snapshot.flag = inner.last_flags.get(&loaded.campaign).cloned();
                let snapshot = &mut inner.snapshot;
                snapshot.campaign = Some(loaded.campaign);
                snapshot.continued = recording.is_some();
                snapshot.recording = recording.map(|path| path.display().to_string());
                snapshot.hour = Some(loaded.hour);
                snapshot.saved_bytes = bytes;
            }
        });
        let settings_path = RecorderSettings::path();
        let session_dir: RefCell<Option<PathBuf>> = RefCell::new(None);
        let admission = SessionAdmission {
            settings: &settings_path,
            root: &root,
            target: &target,
            manual,
            manual_campaign: RefCell::new(
                manual
                    .then(|| loaded.as_ref().map(|loaded| loaded.campaign.clone()))
                    .flatten(),
            ),
            first_loaded: Box::new(|| {
                session_dir
                    .borrow()
                    .as_deref()
                    .and_then(controller::first_loaded_campaign)
            }),
            handover: RefCell::new(None),
            used_up: Box::new(|| settings_used(app)),
        };
        let admit = |campaign: &str, recorded: bool| admission.admit(campaign, recorded);
        let last_load = RefCell::new(None);
        let current = || {
            let named = probe
                .and_then(Probe::loaded)
                .map(|loaded| (loaded.campaign, loaded.load));
            if named.is_some() {
                last_load.replace(named.clone());
            }
            named
        };
        let last_auto_save = Cell::new(settings.auto_save);
        let auto_save = || match RecorderSettings::load_from(&settings_path) {
            Ok(read) => {
                last_auto_save.set(read.auto_save);
                read.auto_save
            }
            Err(error) => {
                eprintln!(
                    "BattlePlan Recorder settings could not be read. Auto save stays as it was: {error}"
                );
                last_auto_save.get()
            }
        };
        let started = Cell::new(false);
        let finished = RefCell::new(None);
        let writes_into = RefCell::new(target.clone());
        let stage = |stage: Stage<'_>| match stage {
            Stage::Attaching => self.update(app, |inner| {
                if inner.snapshot.phase == Phase::WaitingForCampaign {
                    inner.snapshot.phase = Phase::Connecting;
                }
            }),
            Stage::TakingOver { session, target } => {
                println!(
                    "Recording: taking over the recording left by a recorder that stopped ({}).",
                    session.display()
                );
                writes_into.replace(target.to_path_buf());
                self.update(app, |inner| inner.snapshot.phase = Phase::Connecting);
            }
            Stage::Restarting { reason } => {
                println!(
                    "Recording: ending the recording left by a recorder that stopped, then recording afresh: {reason}."
                );
            }
            Stage::Recording {
                session,
                status,
                names,
                recordings,
            } => {
                if !started.replace(true) {
                    let mut inner = self.lock();
                    let campaign = inner.snapshot.campaign.clone();
                    inner.sticky = inner
                        .new_file
                        .take()
                        .filter(|refused| campaign.is_none_or(|campaign| campaign == refused.campaign))
                        .map(|refused| words::not_continued(&refused));
                    inner.trying = false;
                    inner.snapshot.trying = false;
                }
                let target = writes_into.borrow();
                if session_dir.borrow().is_none() {
                    session_dir.replace(Some(session.to_path_buf()));
                    self.lock().session = Some((session.to_path_buf(), target.clone()));
                    keep_session_root(&root);
                }
                if !self.control.stopping() {
                    self.live(app, &target, session, status, (names, recordings), probe);
                }
            }
            Stage::Saving { .. } => self.update(app, |inner| {
                inner.snapshot.phase = Phase::Saving;
                inner.snapshot.problem = None;
            }),
            Stage::SetAside { waiting, done } => self.set_aside_changed(app, waiting, done),
            Stage::Finished { result } => {
                self.lock().unloading = true;
                finished.replace(Some(self.finish(app, result, started.get())));
            }
            Stage::Unloading(observation) => self.observe_unload(app, observation),
        };
        let recording = Recording {
            output: &root,
            target: &target,
            user: &user,
            admit: &admit,
            first_asked_for: manual && loaded.is_none(),
            loaded: &current,
            opening: loaded
                .as_ref()
                .map(|loaded| (loaded.campaign.as_str(), loaded.load)),
            auto_save: &auto_save,
            names_wanted: &|| self.lock().panel_open,
        };
        let result = controller::record(game, &recording, &self.control, &stage);
        let mut ended = finished.into_inner().unwrap_or_else(|| {
            self.finish(app, result.as_ref().map_err(String::as_str), started.get())
        });
        if ended.rerouted {
            ended.handover = admission.handover.take();
        }
        if !self.control.stopping()
            && let Some(refused) = result.as_ref().ok().and_then(|outcome| outcome.not_continued.as_ref())
        {
            let pressed = admission.asked_for(&refused.campaign);
            if let Err(error) = self.goes_on(app, &root, refused, pressed) {
                return self.fail(app, &error, false);
            }
            if pressed {
                ended.handover = Some(refused.campaign.clone());
            }
        }
        ended.last_load = last_load.into_inner();
        ended
    }

    fn set_aside_changed(&self, app: &Host, waiting: Option<&[Waiting]>, done: &[SetAside]) {
        let failure = done.iter().find_map(|done| match done {
            SetAside::Failed(campaign, error) => Some(format!("Campaign {campaign}: {error}")),
            _ => None,
        });
        if let Some(error) = &failure {
            eprintln!("Recording: {error}");
        }
        self.update(app, |inner| {
            if let Some(waiting) = waiting {
                inner.set_aside = waiting.to_vec();
                let unsaved: Vec<&Waiting> = waiting.iter().filter(|waiting| !waiting.saving).collect();
                inner.snapshot.waiting = unsaved.len();
                inner.snapshot.waiting_name = unsaved.first().and_then(|waiting| inner.names.get(&waiting.campaign)).cloned();
            }
            if let Some(error) = failure {
                let problem = words::trouble(controller::trouble(&error, true), &error);
                inner.sticky = Some(problem.clone());
                inner.snapshot.problem = Some(problem);
            }
        });
        recordings_changed(app);
    }

    fn live(
        &self,
        app: &Host,
        target: &Path,
        session: &Path,
        status: Option<&Value>,
        (names, recordings): (&BTreeMap<String, String>, &BTreeMap<String, PathBuf>),
        probe: Option<&Probe>,
    ) {
        let live = status.map(snapshot::read_live).unwrap_or_default();
        let mut live = loaded_live(live, probe.and_then(Probe::loaded));
        let (recording, earlier) = match &live.campaign {
            Some(campaign) => {
                let cached = self.lock().earlier.clone();
                let opened = match cached {
                    Some((id, opened, _)) if &id == campaign => opened,
                    _ => {
                        let opened = targets::recording(target, campaign);
                        self.lock().earlier = Some((campaign.clone(), opened.clone(), None));
                        opened
                    }
                };
                let current = recordings.get(campaign).cloned().or_else(|| opened.clone());
                let bytes = current.as_ref().and_then(|recording| fs::metadata(recording).ok()).map(|metadata| metadata.len());
                (LiveFile { continued: opened.is_some(), current }, bytes)
            }
            None => (LiveFile::default(), None),
        };
        let name = live
            .campaign
            .as_ref()
            .and_then(|campaign| names.get(campaign))
            .cloned();
        let flag_request = match (&live.campaign, live.flag_keys.take()) {
            (Some(campaign), Some(keys)) => {
                let ask = FlagAsk {
                    source: FlagSource::Session(session.to_path_buf()),
                    campaign: campaign.clone(),
                    keys,
                };
                let mut inner = self.lock();
                if inner.flag_keys.as_ref() == Some(&ask) {
                    None
                } else {
                    inner.flag_keys = Some(ask.clone());
                    inner.flag_folders.clone().map(|folders| (folders, ask))
                }
            }
            _ => None,
        };
        if let Some((folders, ask)) = flag_request {
            request_flag(app, folders, ask);
        }
        self.update(app, |inner| {
            fold_live(inner, live, session, names, name, recording, earlier);
        });
    }

    fn finish(
        &self,
        app: &Host,
        result: Result<&CaptureOutcome, &str>,
        started: bool,
    ) -> Ended {
        let outcome = match result {
            Ok(outcome) => outcome,
            Err(error) => return self.fail(app, error, started),
        };
        let ended = continuation(&outcome, self.control.stopping());
        recordings_changed(app);
        if outcome.discarded {
            self.update(app, |inner| {
                inner.capturing = false;
                inner.session = None;
                inner.result = true;
                inner.set_aside.clear();
                let snapshot = &mut inner.snapshot;
                snapshot.phase = Phase::Discarded;
                snapshot.stopping = false;
                snapshot.problem = outcome.failure_report.as_deref().map(discarded_failure);
                snapshot.spool_bytes = None;
            });
            return ended;
        }
        let campaign = self.lock().snapshot.campaign.clone();
        let campaign_of = |path: &Path| {
            recording_files::campaign_of(path)
                .ok()
                .flatten()
                .and_then(|id| String::from_utf8(id).ok())
        };
        let saved = outcome
            .replays
            .iter()
            .find(|path| campaign.is_some() && campaign_of(path) == campaign)
            .or(outcome.replays.last())
            .cloned();
        let omitted = omitted_loads(&outcome.omitted);
        let unsaved = campaign
            .as_ref()
            .is_some_and(|campaign| outcome.waiting.contains(campaign));
        let saved = saved.filter(|_| !unsaved);
        let unrenamed = (!outcome.unrenamed.is_empty()).then(|| words::name_not_updated(&outcome.unrenamed));
        let kept = outcome.undiscarded.map(|undiscarded| {
            words::nothing_discarded(
                undiscarded.reason(),
                match undiscarded {
                    Undiscarded::Unread => {
                        "Stop couldn’t read which campaign was loaded, so every hour was kept."
                    }
                    Undiscarded::Another => {
                        "The game had moved on to another campaign, so every hour was kept."
                    }
                },
            )
        });
        match saved {
            Some(path) => {
                let span = app.open_recorded(&path).ok().and_then(|recorded| recorded.hour_span());
                let reveal = show_saved_on_exit(outcome, self.control.stopping()) && span.is_some();
                let bytes = fs::metadata(&path).ok().map(|metadata| metadata.len());
                let named = campaign_of(&path);
                self.update(app, |inner| {
                    inner.capturing = false;
                    inner.session = None;
                    inner.result = true;
                    inner.set_aside.clear();
                    let snapshot = &mut inner.snapshot;
                    snapshot.phase = Phase::Saved;
                    snapshot.omitted = omitted;
                    snapshot.campaign = named.or(snapshot.campaign.take());
                    snapshot.name = file_name(&path);
                    snapshot.recording = Some(path.display().to_string());
                    snapshot.first_hour = span.map(|(first, _)| first);
                    snapshot.hour = span.map(|(_, last)| last).or(snapshot.hour);
                    snapshot.saved_bytes = bytes;
                    snapshot.spool_bytes = None;
                    snapshot.continued = true;
                    snapshot.stopping = false;
                    snapshot.problem = kept.or(unrenamed);
                });
                if reveal && !self.lock().exiting() {
                    match RecorderSettings::hold_at(&RecorderSettings::path(), |held| held.show_saved()) {
                        Ok(true) => {
                            settings_used(app);
                            app.send(AppEvent::ShowSaved(path.display().to_string()));
                        }
                        Ok(false) => {}
                        Err(error) => eprintln!("Show after save: {error}"),
                    }
                }
            }
            None => self.update(app, |inner| {
                inner.capturing = false;
                inner.session = None;
                inner.set_aside.clear();
                inner.snapshot.stopping = false;
                if unsaved {
                    inner.result = true;
                    inner.snapshot.phase = Phase::Unsaved;
                    inner.snapshot.omitted = omitted;
                } else {
                    inner.result = omitted.is_some();
                    inner.snapshot.phase = Phase::NotRecording;
                    inner.snapshot.omitted = omitted;
                }
                if let Some(kept) = kept {
                    inner.sticky = Some(kept.clone());
                    inner.snapshot.problem = Some(kept);
                }
            }),
        }
        ended
    }

    fn goes_on(&self, app: &Host, root: &Path, refused: &controller::NotContinued, pressed: bool) -> Result<(), String> {
        let path = RecorderSettings::path();
        let settings = RecorderSettings::load_from(&path).map_err(|error| format!("BattlePlan Recorder settings couldn’t be read: {error}"))?;
        if !pressed && !settings.records_campaign(&refused.campaign) {
            return Ok(());
        }
        if !refused.new_file {
            return Err(refused.reason.clone());
        }
        if recorder::targets::goes_on_in(&path, root, &refused.folder, &refused.campaign)?.new_file {
            eprintln!("Recording: campaign {} goes on in a new file: {}", refused.campaign, refused.reason);
            self.lock().new_file = Some(refused.clone());
            settings_used(app);
        }
        Ok(())
    }

    fn observe_unload(&self, app: &Host, observation: controller::UnloadObservation) {
        self.update(app, |inner| inner.unloading = true);
        let app_copy = app.clone();
        let recorder = Arc::clone(app.recorder());
        let carried = replay_settings::exit::Carry::current();
        let spawned = std::thread::Builder::new()
            .name("recorder-unload".into())
            .spawn(move || carried.run(|| {
                let result = observation.finish();
                recorder.update(&app_copy, |inner| unload_finished(inner, result));
                recordings_changed(&app_copy);
                recorder.wake.notify_all();
            }));
        if let Err(error) = spawned {
            self.update(app, |inner| unload_finished(inner, Err(format!(
                "Couldn’t confirm the game released the recorder: {error}. Quit the game before recording again."
            ))));
            self.wake.notify_all();
        }
    }

    fn fail(&self, app: &Host, error: &str, started: bool) -> Ended {
        eprintln!("Recording: {error}");
        let problem = words::trouble(controller::trouble(error, started), error);
        let ended = Ended::failed(error, started);
        recordings_changed(app);
        self.update(app, |inner| {
            let left_the_menu = !inner.trying && inner.snapshot.phase == Phase::WaitingForCampaign && controller::game_left(error);
            let stopped = inner.stop_asked.is_some() && !started || left_the_menu;
            let problem = (!stopped).then_some(problem);
            inner.capturing = false;
            inner.session = None;
            inner.set_aside.clear();
            inner.sticky.clone_from(&problem);
            inner.trying = ended.hold == Some(Hold::Attach) && !stopped;
            let snapshot = &mut inner.snapshot;
            snapshot.phase = Phase::NotRecording;
            snapshot.stopping = false;
            snapshot.problem = problem;
            snapshot.trying = inner.trying;
        });
        ended
    }
}

fn discarded_failure(report: &Path) -> Notice {
    words::failure_report_kept(report)
}

fn accept_stop(inner: &mut Inner, control: &Control, discard: bool, session: u64) -> Result<bool, String> {
    if inner.stopped == Some((session, discard)) {
        return Ok(false);
    }
    if inner.live_session() != Some(session) {
        return Err(if !inner.capturing || inner.snapshot.session_key != Some(session) {
            SESSION_ENDED
        } else if inner.snapshot.stopping {
            SESSION_STOPPING
        } else {
            SESSION_SAVING
        }
        .into());
    }
    let stop = match (discard, &inner.snapshot.campaign) {
        (false, campaign) => Stop::Save(campaign.clone()),
        (true, Some(campaign)) => Stop::Discard(campaign.clone()),
        (true, None) => return Err(SESSION_ENDED.into()),
    };
    if !control.stop(stop) {
        return Err(SESSION_SAVING.into());
    }
    inner.stopped = Some((session, discard));
    inner.prompts.clear();
    inner.snapshot.stopping = true;
    if inner.quit_after_stop.is_some() {
        inner.exit();
    }
    if !discard {
        inner.snapshot.phase = Phase::Saving;
        inner.snapshot.problem = None;
    }
    Ok(true)
}

fn loaded_live(mut live: snapshot::Live, loaded: Option<LoadedCampaign>) -> snapshot::Live {
    let Some(loaded) = loaded else { return live };
    if live.campaign.as_deref() != Some(loaded.campaign.as_str()) {
        live.campaign = Some(loaded.campaign);
        live.first_hour = None;
        live.flag_keys = None;
    }
    live.hour = Some(loaded.hour);
    live
}

#[derive(Debug, Default)]
struct LiveFile {
    continued: bool,
    current: Option<PathBuf>,
}

fn fold_live(
    inner: &mut Inner,
    live: snapshot::Live,
    session: &Path,
    names: &BTreeMap<String, String>,
    name: Option<String>,
    recording: LiveFile,
    earlier: Option<u64>,
) {
    if let Some(hours) = live.hours {
        inner.hours = hours;
    }
    inner.names.clone_from(names);
    if let Some(campaign) = &live.campaign
        && (inner.snapshot.phase != Phase::Recording || inner.snapshot.campaign.as_ref() != Some(campaign))
    {
        inner.new_session();
    }
    let snapshot = &mut inner.snapshot;
    snapshot.session = Some(session.display().to_string());
    if live.campaign.is_none() && snapshot.phase == Phase::Connecting {
        snapshot.phase = Phase::WaitingForCampaign;
    }
    if let Some(campaign) = live.campaign {
        if snapshot.phase != Phase::Recording {
            snapshot.phase = Phase::Recording;
            snapshot.started_at = Some(now_ms());
        }
        if snapshot.campaign.as_deref() != Some(campaign.as_str()) {
            snapshot.flag = inner.last_flags.get(&campaign).cloned();
        }
        snapshot.campaign = Some(campaign);
        snapshot.name = name;
        snapshot.continued = recording.continued;
        snapshot.recording = recording.current.map(|path| path.display().to_string());
        snapshot.first_hour = live.first_hour;
        snapshot.hour = live.hour.or(snapshot.hour);
        snapshot.saved_bytes = earlier;
        snapshot.spool_bytes = live.spool_bytes;
        snapshot.size_bytes = match (earlier, live.spool_bytes, &snapshot.recording) {
            (Some(file), Some(spool), Some(_)) => Some(file + spool),
            (None, Some(spool), None) => Some(spool),
            _ => None,
        };
    }
    if live.build_warning.is_some() {
        snapshot.build_warning = live.build_warning;
    }
    snapshot.behind = live.behind;
    snapshot.problem = live.problem.or_else(|| inner.sticky.clone());
}

fn unload_finished(inner: &mut Inner, result: Result<(), String>) {
    inner.unloading = false;
    if let Err(error) = result {
        let problem = inner
            .snapshot
            .problem
            .clone()
            .or_else(|| inner.sticky.clone())
            .unwrap_or_else(words::finished_with_warning)
            .with_details(&error);
        inner.snapshot.problem = Some(problem.clone());
        inner.sticky = Some(problem);
        inner.seen = false;
    }
}
