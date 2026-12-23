mod game_facts;
mod history_requests;
mod progress_io;
mod scripted_map_demand;
use crate::{
    directories::{default_capture_directory, resolve_user_directory},
    replay_io,
    windows::{self, Event, Process, ProcessMemory},
};
use engine_executable::build::hash_executable;
use content_reader_layers::content::{GatherOptions, GatheredContent, gather_cancellable};
use content_reader_localisation::localisation::Localisation;
use history_requests::HistoryRequest;
use recorder_platform::games::{Discovery, GameProcess, OtherGames, choose_game};
use replay_settings::{recorder_settings::RecorderSettings, shared_folders::Store as SharedFolders};
use replay_data::scope::CaptureMode;
use replay_recording::identity::{IdentityCodec, SessionStart};
use replay_data::{witness::TerminalWitness, witness::WITNESS_FILE_NAME};
use serde_json::{Value, json};
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    fs::{self, File},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::System::{
    Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT, GetConsoleCP, SetConsoleCtrlHandler},
    Performance::QueryPerformanceFrequency,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waiting {
    pub campaign: String,
    pub unsaved: replay_io::Unsaved,
    pub saving: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetAside {
    Saved(String, Option<PathBuf>),
    Discarded(String),
    Failed(String, String),
}

#[derive(Default)]
struct Settling {
    save: AtomicBool,
    requests: std::sync::Mutex<Vec<(String, bool)>>,
    waiting: std::sync::Mutex<Option<Vec<Waiting>>>,
    done: std::sync::Mutex<Vec<SetAside>>,
    loaded: std::sync::Mutex<Option<String>>,
    left: std::sync::Mutex<BTreeSet<String>>,
    stopped: Arc<AtomicBool>,
    collector: bool,
}

fn locked<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

type Settled = BTreeMap<String, (replay_io::Unsaved, Option<Waiting>, bool)>;

struct RetakeHistory<F: FnMut(&str) -> Result<(), String>> {
    request: F,
    armed: bool,
}

impl<F: FnMut(&str) -> Result<(), String>> Drop for RetakeHistory<F> {
    fn drop(&mut self) {
        if self.armed {
            if let Err(error) = (self.request)("retake") {
                eprintln!("The collector could not hold its history again: {error}");
            }
        }
    }
}

fn ask_collector_until(
    session: &Path,
    action: &str,
    subject: &str,
    stopped: &AtomicBool,
) -> Result<(), String> {
    let request = HistoryRequest::publish(session, action, subject)?;
    let result = request.wait(stopped);
    if result.is_err() {
        request.return_history()?;
    }
    result
}

fn history_loan(
    loan: &mut Option<HistoryRequest>,
    session: &Path,
    action: &str,
    campaign: &str,
    stopped: &AtomicBool,
) -> Result<(), String> {
    if action == "retake" {
        return match loan {
            Some(loan) => loan.retake(stopped),
            None => Ok(()),
        };
    }
    HistoryRequest::retry_returns(session, campaign, stopped)?;
    match HistoryRequest::publish(session, action, campaign) {
        Ok(request) => *loan = Some(request),
        Err(error) => {
            *loan = HistoryRequest::lent(session, campaign);
            return Err(error);
        }
    }
    loan.as_ref().unwrap().wait(stopped)
}

fn with_history<T>(
    settling: &Settling,
    session: &Path,
    campaign: &str,
    work: impl FnOnce() -> Result<T, String>,
) -> Option<Result<T, String>> {
    if !settling.collector {
        return Some(work());
    }
    let mut loan = None;
    let mut guard = RetakeHistory {
        request: |action: &str| {
            history_loan(&mut loan, session, action, campaign, &settling.stopped)
        },
        armed: true,
    };
    if let Err(error) = (guard.request)("release") {
        eprintln!("Campaign {campaign} cannot be saved now: {error}");
        return None;
    }
    let result = work();
    let retaken = (guard.request)("retake");
    guard.armed = retaken.is_err();
    if let Err(error) = retaken {
        eprintln!("The collector could not hold campaign {campaign}'s history again: {error}");
    }
    Some(result)
}

fn settle(
    session: &Path,
    target: &Path,
    live: &mut replay_io::Live,
    settling: &Settling,
    settled: &mut Settled,
    naming: replay_io::Naming<'_>,
) -> Result<(), String> {
    let root = session
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| failure_text(session, "not in a capture root"))?;
    let mut requests = latest_choices(std::mem::take(&mut *locked(&settling.requests)));
    let requests = &mut requests;
    let mut changed = false;
    let campaigns = live.unsaved_campaigns();
    let before = settled.len();
    settled.retain(|campaign, _| campaigns.contains(campaign));
    changed |= settled.len() != before;
    for campaign in &campaigns {
        let campaign = campaign.clone();
        let at = requests.iter().rposition(|(asked, _)| *asked == campaign);
        if locked(&settling.loaded).as_ref() == Some(&campaign) {
            changed |= settled.remove(&campaign).is_some();
            if at.is_some() {
                requests.retain(|(asked, _)| *asked != campaign);
                locked(&settling.done).push(SetAside::Failed(
                    campaign,
                    "it is being recorded again; save or discard it once the game leaves it"
                        .to_owned(),
                ));
            }
            continue;
        }
        let Some(unsaved) = live.unsaved(&campaign) else {
            continue;
        };
        let request = at.map(|at| requests[at].1);
        let unsaved_waits = settled.get(&campaign).is_some_and(|(_, waiting, failed)| {
            !failed
                && waiting
                    .as_ref()
                    .is_some_and(|waiting| !waiting.unsaved.undecided)
        });
        if request.is_none()
            && !(unsaved_waits && settling.save.load(Ordering::Acquire))
            && settled
                .get(&campaign)
                .is_some_and(|(known, _, _)| *known == unsaved)
        {
            continue;
        }
        changed = true;
        if request == Some(true) {
            requests.retain(|(asked, _)| *asked != campaign);
            let discarded = with_history(settling, session, &campaign, || discard_unsaved(live, root, session, target, &campaign));
            let Some(discarded) = discarded else {
                requeue(settling, campaign, true);
                continue;
            };
            settled.remove(&campaign);
            locked(&settling.done).push(match discarded {
                Ok(()) => SetAside::Discarded(campaign),
                Err(error) => SetAside::Failed(campaign, error),
            });
            continue;
        }
        requests.retain(|(asked, _)| *asked != campaign);
        let save = request == Some(false) || settling.save.load(Ordering::Acquire);
        let mut waiting = Waiting {
            campaign: campaign.clone(),
            saving: save && !unsaved.undecided,
            unsaved: unsaved.clone(),
        };
        if waiting.saving {
            settled.insert(
                campaign.clone(),
                (unsaved.clone(), Some(waiting.clone()), false),
            );
            *locked(&settling.waiting) = Some(waiting_list(settled));
            let saved = with_history(settling, session, &campaign, || {
                let saved = live.save(session, target, &campaign, naming)?;
                unlist_waiting_sessions(root, target, &campaign, Some(session))?;
                Ok(saved)
            });
            let Some(saved) = saved else {
                settled.insert(
                    campaign.clone(),
                    (replay_io::Unsaved::default(), Some(waiting), false),
                );
                if let Some(request) = request {
                    requeue(settling, campaign, request);
                }
                continue;
            };
            locked(&settling.done).push(match saved {
                Ok(replay) => {
                    settled.insert(campaign.clone(), (unsaved, None, false));
                    SetAside::Saved(campaign, replay)
                }
                Err(error) => {
                    waiting.saving = false;
                    settled.insert(campaign.clone(), (unsaved, Some(waiting), true));
                    SetAside::Failed(campaign, error)
                }
            });
            continue;
        }
        if request == Some(false) && unsaved.undecided {
            locked(&settling.done).push(SetAside::Failed(
                campaign.clone(),
                "it can be saved once recording stops".into(),
            ));
        }
        settled.insert(campaign, (unsaved, Some(waiting), false));
    }
    if settling.save.load(Ordering::Acquire) && !NotContinued::noted(session) {
        let left = std::mem::take(&mut *locked(&settling.left));
        for campaign in left {
            if campaigns.contains(&campaign) {
                continue;
            }
            if locked(&settling.loaded).as_ref() == Some(&campaign) {
                locked(&settling.left).insert(campaign);
                continue;
            }
            match with_history(settling, session, &campaign, || {
                save_if_present(root, target, &campaign, naming)
            }) {
                None => {
                    locked(&settling.left).insert(campaign);
                }
                Some(Ok(None)) => {}
                Some(Ok(Some(saved))) => {
                    locked(&settling.done).push(SetAside::Saved(campaign, Some(saved)));
                }
                Some(Err(error)) => locked(&settling.done).push(SetAside::Failed(campaign, error)),
            }
        }
    }
    for (campaign, discard) in std::mem::take(requests) {
        if locked(&settling.loaded).as_ref() == Some(&campaign) {
            locked(&settling.done).push(SetAside::Failed(
                campaign,
                "it is being recorded again; save or discard it once the game leaves it".to_owned(),
            ));
            continue;
        }
        let result = with_history(settling, session, &campaign, || {
            if discard {
                discard_unsaved(live, root, session, target, &campaign).map(|()| None)
            } else {
                save_recording(root, target, &campaign, naming).map(Some)
            }
        });
        let Some(result) = result else {
            requeue(settling, campaign, discard);
            continue;
        };
        locked(&settling.done).push(match result {
            Ok(None) => SetAside::Discarded(campaign),
            Ok(Some(saved)) => SetAside::Saved(campaign, Some(saved)),
            Err(error) => SetAside::Failed(campaign, error),
        });
    }
    if changed {
        *locked(&settling.waiting) = Some(waiting_list(settled));
    }
    Ok(())
}

fn waiting_list(settled: &Settled) -> Vec<Waiting> {
    settled
        .values()
        .filter_map(|(_, waiting, _)| waiting.clone())
        .collect()
}

fn background_naming<T>(work: impl FnOnce() -> T) -> T {
    job_priority::JobPriority::run(Arc::new(AtomicBool::new(true)), work)
}

type AheadResult = (replay_io::Live, Option<Arc<Localisation>>, Duration);

struct FinalizingAhead {
    packing: Option<Arc<replay_settings::packing::Packing>>,
    stop: Arc<AtomicBool>,
    promoted: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<AheadResult>>,
    asked: Arc<AtomicBool>,
    names: Arc<Mutex<BTreeMap<String, String>>>,
    saves: Arc<Mutex<Vec<crate::game_saves::GameSaved>>>,
    recordings: Arc<Mutex<BTreeMap<String, PathBuf>>>,
}

fn predicted_names(
    session: &Path,
    target: &Path,
    live: &mut replay_io::Live,
    naming: replay_io::Naming<'_>,
) -> BTreeMap<String, String> {
    let mut names = live.names(target, naming);
    let Ok(root) = root_of(session) else {
        return names;
    };
    let waiting: BTreeSet<_> = session_folders(root)
        .iter()
        .flat_map(|ended| waiting_campaigns(ended))
        .filter(|waiting| waiting.target == target && !names.contains_key(&waiting.campaign))
        .map(|waiting| waiting.campaign)
        .collect();
    for campaign in waiting {
        if let Some(name) = replay_io::waiting_name(target, &campaign, naming) {
            names.insert(campaign, name);
        }
    }
    names
}

struct IdlePace {
    stop: Arc<AtomicBool>,
    promoted: Arc<AtomicBool>,
    step: std::sync::atomic::AtomicU32,
}

impl replay_live::Pace for IdlePace {
    fn background(&self) {
        if let Err(error) = job_priority::worker(true) {
            eprintln!("Compaction while recording keeps normal priority: {error}");
        }
    }

    fn promoted(&self) -> bool {
        self.promoted.load(Ordering::Acquire) || self.stop.load(Ordering::Acquire)
    }

    fn wait(&self, urgent: &AtomicBool) -> bool {
        if urgent.load(Ordering::Acquire) || self.stop.load(Ordering::Acquire) || self.promoted.load(Ordering::Acquire) {
            let _ = job_priority::worker(false);
            return true;
        }
        if self.step.fetch_add(1, Ordering::Relaxed) & 15 == 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
        true
    }
}

fn localisation_language(language: &str) -> &str {
    language.strip_prefix("l_").unwrap_or(language)
}

fn spool_backlog_segments(session: &Path) -> usize {
    let Ok(entries) = fs::read_dir(session) else {
        return 0;
    };
    let mut total = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        if let Ok(files) = fs::read_dir(&path) {
            for file in files.flatten() {
                if file.path().extension().is_some_and(|ext| ext == "h4j") {
                    total += 1;
                }
            }
        }
    }
    total
}

impl FinalizingAhead {
    fn start(
        session: &Path,
        target: &Path,
        cache: &Path,
        content: &GatheredContent,
        settling: Option<Arc<Settling>>,
        idle: Option<Arc<Event>>,
        facts_packing: Arc<AtomicBool>,
    ) -> Self {
        let stop = settling
            .as_ref()
            .map(|settling| Arc::clone(&settling.stopped))
            .unwrap_or_default();
        let (session, target, cache, stopping) = (
            session.to_owned(),
            target.to_owned(),
            cache.to_owned(),
            stop.clone(),
        );
        let layers = content.layers.clone();
        let naming_session = session.to_owned();
        let language = localisation_language(&content.language).to_owned();
        let names = Arc::<Mutex<BTreeMap<String, String>>>::default();
        let (published, asked) = (Arc::clone(&names), Arc::new(AtomicBool::new(false)));
        let asking = Arc::clone(&asked);
        let saves = Arc::<Mutex<Vec<crate::game_saves::GameSaved>>>::default();
        let saved = Arc::clone(&saves);
        let recordings = Arc::<Mutex<BTreeMap<String, PathBuf>>>::default();
        let placed = Arc::clone(&recordings);
        let promoted = Arc::new(AtomicBool::new(false));
        let packing = replay_settings::packing::Packing::new()
            .map(Arc::new)
            .inspect_err(|error| {
                eprintln!("Continuous packing could not start; journal retained: {error}");
            })
            .ok();
        let _ = idle;
        let pace = Arc::new(IdlePace { stop: Arc::clone(&stop), promoted: Arc::clone(&promoted), step: std::sync::atomic::AtomicU32::new(0) });
        let promoted_loop = Arc::clone(&promoted);
        let carried = replay_settings::exit::Carry::current();
        let thread = packing.clone().and_then(|packing| std::thread::Builder::new()
            .name("finalize ahead".into())
            .spawn(move || carried.run(|| {
                let _pass_progress = progress_io::passes(&session);
                packing.run(|| {
                packing.wait_for_game();
                let (loc_tx, loc_rx) = std::sync::mpsc::sync_channel(1);
                let facts_for_loc = Arc::clone(&facts_packing);
                let stop_for_loc = Arc::clone(&stopping);
                let loc_thread = std::thread::Builder::new()
                    .name("recorder localisation".into())
                    .spawn(move || {
                        let _ = job_priority::worker(true);
                        while facts_for_loc.load(Ordering::Acquire) && !stop_for_loc.load(Ordering::Acquire) {
                            std::thread::sleep(Duration::from_millis(50));
                        }
                        let named = naming_layers(&layers, &naming_session, || !stop_for_loc.load(Ordering::Acquire));
                        let scratch = engine_allocation::Arena::new();
                        let raw_loc = {
                            let _g = scratch.enter();
                            named.map_err(std::io::Error::other).and_then(|layers| content_reader_localisation::localisation::read_cached(&layers, &language, &cache))
                        };
                        let loc = raw_loc
                            .and_then(|loc| loc.packed())
                            .map(Arc::new)
                            .inspect_err(|error| {
                                eprintln!("Countries are named by tag: the localisation could not be read: {error}");
                            })
                            .ok();
                        drop(scratch);
                        drop(layers);
                        engine_allocation::collect_now();
                        let _ = loc_tx.send(loc);
                    })
                    .ok();
                let mut localisation: Option<Arc<Localisation>> = None;
                let mut loc_ready = loc_thread.is_none();
                let stopped = || stopping.load(Ordering::Acquire);
                let mut live = replay_io::Live::new(recorder_derive::writers);
                live.wait_for_facts(facts_packing);
                live.paced(pace);
                live.cycle_hours(24 * 7);
                live.cadence(168, 24 << 20);
                live.batch_hours(56);
                let mut writing = Duration::ZERO;
                let mut catch_up = false;
                let mut defer_compactions = false;
                let mut last_backlog_check = Instant::now();
                let mut failed = false;
                let mut fail = |error: String| {
                    if !std::mem::replace(&mut failed, true) {
                        eprintln!("Writing the recordings paused: {error}");
                    }
                };
                let mut settled = Settled::new();
                let settings = RecorderSettings::path();
                let saves = |_: &str| {
                    settling
                        .as_ref()
                        .is_none_or(|settling| settling.save.load(Ordering::Acquire))
                };
                while !stopped() {
                    if promoted_loop.load(Ordering::Acquire) {
                        let _ = job_priority::worker(false);
                    } else if last_backlog_check.elapsed() >= Duration::from_secs(1) {
                        last_backlog_check = Instant::now();
                        let backlog = spool_backlog_segments(&session);
                        let unread = live.unread_bytes();
                        let next_catch_up = backlog >= 2 || unread >= if catch_up { 1 << 20 } else { 4 << 20 };
                        let next_defer = if defer_compactions { backlog > 3 } else { backlog >= 6 };
                        if next_catch_up != catch_up {
                            catch_up = next_catch_up;
                            packing.catch_up(catch_up);
                            live.parallel_compression(catch_up);
                            if catch_up {
                                live.cadence(336, 48 << 20);
                            } else {
                                live.cadence(168, 24 << 20);
                            }
                        }
                        live.batch_hours(if backlog > 2 { 80 } else { 56 });
                        if next_defer != defer_compactions {
                            defer_compactions = next_defer;
                            live.defer_compactions(defer_compactions);
                        }
                    }
                    if !loc_ready {
                        match loc_rx.try_recv() {
                            Ok(loc) => {
                                localisation = loc;
                                loc_ready = true;
                            }
                            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                                loc_ready = true;
                            }
                            Err(std::sync::mpsc::TryRecvError::Empty) => {}
                        }
                    }
                    packing.wait_for_game();
                    for game_saved in std::mem::take(&mut *saved.lock().unwrap_or_else(std::sync::PoisonError::into_inner)) {
                        live.game_saved(&game_saved.campaign, game_saved.hour);
                    }
                    let before = thread_cpu();
                    let naming = replay_io::Naming {
                        localisation: localisation.as_deref(),
                        settings: &settings,
                        report: None,
                    };
                    let yield_at = last_backlog_check + Duration::from_secs(1);
                    let yield_check = || stopped() || (!promoted_loop.load(Ordering::Acquire) && Instant::now() >= yield_at);
                    let grew = {
                        let _phase = replay_settings::packing::Packing::phase(replay_settings::packing::Phase::Drain);
                        match live.advance(&session, &target, &saves, naming, &yield_check) {
                            Ok(grew) => grew,
                            Err(error) => {
                                fail(error);
                                false
                            }
                        }
                    };
                    let yielded_for_check = !promoted_loop.load(Ordering::Acquire) && Instant::now() >= yield_at;
                    let files = live.recordings();
                    if !files.is_empty() {
                        placed.lock().unwrap_or_else(std::sync::PoisonError::into_inner).extend(files);
                    }
                    if asking.swap(false, Ordering::AcqRel) {
                        let named = predicted_names(&session, &target, &mut live, naming);
                        *published
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner) = named;
                    }
                    writing += thread_cpu() - before;
                    if let Some(settling) = &settling
                        && let Err(error) =
                            settle(&session, &target, &mut live, settling, &mut settled, naming)
                    {
                        eprintln!("Set-aside campaigns could not be looked at: {error}");
                    }
                    if !grew && !yielded_for_check && !stopped() {
                        std::thread::sleep(Duration::from_millis(25));
                    }
                }
                if !loc_ready {
                    if let Ok(loc) = loc_rx.recv() {
                        localisation = loc;
                    }
                }
                if let Some(handle) = loc_thread {
                    let _ = handle.join();
                }
                (live, localisation, writing)
            }) }))
            .ok());
        Self {
            packing,
            stop,
            promoted,
            thread,
            asked,
            names,
            saves,
            recordings,
        }
    }

    fn recordings(&self) -> BTreeMap<String, PathBuf> {
        self.recordings.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    fn game_saved(&self, saved: crate::game_saves::GameSaved) {
        self.saves.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(saved);
    }

    fn promote(&self) {
        self.promoted.store(true, Ordering::Release);
        if let Some(packing) = &self.packing {
            packing.promote();
        }
    }

    fn ask_names(&self) {
        self.asked.store(true, Ordering::Release);
    }

    fn names(&self) -> BTreeMap<String, String> {
        self.names
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn finish(mut self) -> (replay_io::Live, Option<Arc<Localisation>>) {
        self.promote();
        self.stop.store(true, Ordering::Release);
        match self.thread.take().map(std::thread::JoinHandle::join) {
            Some(Ok((live, localisation, writing))) => {
                println!(
                    "Live writer: lifetime_cpu_s={:.3}",
                    writing.as_secs_f64(),
                );
                (live, localisation)
            }
            _ => (replay_io::Live::new(recorder_derive::writers), None),
        }
    }
}

impl Drop for FinalizingAhead {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

fn thread_cpu() -> Duration {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::Threading::{GetCurrentThread, GetThreadTimes},
    };
    let mut times: [FILETIME; 4] = unsafe { std::mem::zeroed() };
    let [creation, exit, kernel, user] = &mut times;
    if unsafe { GetThreadTimes(GetCurrentThread(), creation, exit, kernel, user) } == 0 {
        return Duration::ZERO;
    }
    let ticks =
        |time: &FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    Duration::from_nanos((ticks(kernel) + ticks(user)) * 100)
}

fn performance_counter() -> Option<u64> {
    let mut counter = 0;
    unsafe { windows_sys::Win32::System::Performance::QueryPerformanceCounter(&raw mut counter) }
        .ne(&0)
        .then_some(counter as u64)
}

fn counter_seconds(start: Option<u64>, frequency: u64) -> Option<f64> {
    let elapsed = performance_counter()?.checked_sub(start?)?;
    (frequency != 0).then_some(elapsed as f64 / frequency as f64)
}

fn system_times() -> Option<(u64, u64)> {
    use windows_sys::Win32::{Foundation::FILETIME, System::Threading::GetSystemTimes};
    let mut idle = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let mut kernel = idle;
    let mut user = idle;
    if unsafe { GetSystemTimes(&raw mut idle, &raw mut kernel, &raw mut user) } == 0 {
        return None;
    }
    let ticks =
        |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    Some((ticks(idle), ticks(kernel) + ticks(user)))
}

fn system_busy(before: Option<(u64, u64)>) -> Option<f64> {
    let (idle, total) = system_times()?;
    let (before_idle, before_total) = before?;
    let total = total.checked_sub(before_total)?;
    let idle = idle.checked_sub(before_idle)?;
    (total != 0).then_some(100.0 * total.saturating_sub(idle) as f64 / total as f64)
}

fn requested_stop_counter(control: &Control, directory: &Path) -> Option<u64> {
    Some(control.stop_qpc.load(Ordering::Acquire))
        .filter(|qpc| *qpc != 0)
        .or_else(|| {
            fs::read_to_string(directory.join("stop.request"))
                .ok()?
                .trim()
                .parse()
                .ok()
        })
        .filter(|qpc| *qpc != 0)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    Save(Option<String>),
    Discard(String),
}

#[derive(Debug, Default)]
struct Ending {
    stop: Option<Stop>,
    sealed: bool,
}

#[derive(Debug, Default)]
pub struct Control {
    ending: std::sync::Mutex<Ending>,
    stop_qpc: std::sync::atomic::AtomicU64,
    set_aside: std::sync::Mutex<Vec<(String, bool)>>,
    accepting: AtomicBool,
}

impl Control {
    pub const fn new() -> Self {
        Self {
            ending: std::sync::Mutex::new(Ending {
                stop: None,
                sealed: false,
            }),
            stop_qpc: std::sync::atomic::AtomicU64::new(0),
            set_aside: std::sync::Mutex::new(Vec::new()),
            accepting: AtomicBool::new(false),
        }
    }

    pub fn set_aside(&self, campaign: String, discard: bool) -> bool {
        let mut requests = locked(&self.set_aside);
        if self.accepting.load(Ordering::Acquire) {
            requests.push((campaign, discard));
        }
        self.accepting.load(Ordering::Acquire)
    }

    fn accept_requests(&self) {
        let _requests = locked(&self.set_aside);
        self.accepting.store(true, Ordering::Release);
    }

    fn end_requests(&self) -> Vec<(String, bool)> {
        let mut requests = locked(&self.set_aside);
        self.accepting.store(false, Ordering::Release);
        std::mem::take(&mut *requests)
    }

    pub fn stop(&self, stop: Stop) -> bool {
        let mut ending = locked(&self.ending);
        if let Some(asked) = &ending.stop {
            return *asked == stop;
        }
        if ending.sealed {
            return false;
        }
        if let Some(qpc) = performance_counter() {
            let _ = self
                .stop_qpc
                .compare_exchange(0, qpc, Ordering::AcqRel, Ordering::Acquire);
        }
        ending.stop = Some(stop);
        true
    }

    pub fn stopping(&self) -> bool {
        locked(&self.ending).stop.is_some()
    }

    pub fn seal(&self) -> Option<Stop> {
        let mut ending = locked(&self.ending);
        ending.sealed = true;
        ending.stop.clone()
    }

    pub fn reset(&self) {
        *locked(&self.ending) = Ending::default();
        self.stop_qpc.store(0, Ordering::Release);
        let mut requests = locked(&self.set_aside);
        self.accepting.store(false, Ordering::Release);
        requests.clear();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Undiscarded {
    Unread,
    Another,
}

impl Undiscarded {
    pub fn reason(self) -> &'static str {
        match self {
            Self::Unread => "the campaign in progress couldn’t be identified",
            Self::Another => "another campaign was loaded before Discard reached the recorder",
        }
    }
}

fn discard_target<'a>(
    ending: Option<&'a Stop>,
    read_at_stop: Option<&str>,
) -> Option<Result<&'a str, Undiscarded>> {
    let Some(Stop::Discard(asked)) = ending else {
        return None;
    };
    Some(match read_at_stop {
        Some(read) if read == asked => Ok(asked.as_str()),
        Some(_) => Err(Undiscarded::Another),
        None => Err(Undiscarded::Unread),
    })
}

#[derive(Debug)]
pub enum Stage<'a> {
    Attaching,
    TakingOver { session: &'a Path, target: &'a Path },
    Restarting { reason: &'a str },
    Recording {
        session: &'a Path,
        status: Option<&'a Value>,
        names: &'a BTreeMap<String, String>,
        recordings: &'a BTreeMap<String, PathBuf>,
    },
    Saving { records: u64 },
    Finished {
        result: Result<&'a CaptureOutcome, &'a str>,
    },
    Unloading(UnloadObservation),
    SetAside {
        waiting: Option<&'a [Waiting]>,
        done: &'a [SetAside],
    },
}

#[derive(Debug, Default)]
pub struct CaptureOutcome {
    pub detach_requested: bool,
    pub process_exited: bool,
    pub replays: Vec<PathBuf>,
    pub discarded: bool,
    pub undiscarded: Option<Undiscarded>,
    pub rerouted: bool,
    pub not_continued: Option<NotContinued>,
    pub omitted: Vec<Omission>,
    pub waiting: Vec<String>,
    pub unrenamed: Vec<String>,
    pub failure_report: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotContinued {
    pub folder: PathBuf,
    pub campaign: String,
    pub reason: String,
    pub new_file: bool,
}

impl NotContinued {
    fn noted(session: &Path) -> bool {
        session.join(replay_data::witness::NOT_CONTINUED_FILE_NAME).try_exists().unwrap_or(true)
    }

    fn read(session: &Path, folder: &Path) -> Option<Self> {
        let named = read_status(&session.join(replay_data::witness::NOT_CONTINUED_FILE_NAME))?;
        Some(Self {
            folder: folder.to_owned(),
            campaign: named["campaign"].as_str()?.to_owned(),
            reason: named["reason"].as_str()?.to_owned(),
            new_file: named["new_file"].as_bool()?,
        })
    }
}

pub(crate) type AdmitLoad<'a> = dyn Fn(&str, bool) -> Result<(), Refusal> + 'a;

use crate::replay_io::write_json;

pub use crate::replay_io::{Omission, Refusal};

pub(crate) const RECORDER_VERSION: &str = match option_env!("BATTLEPLAN_VERSION") {
    Some(version) if !version.is_empty() => version,
    _ => env!("CARGO_PKG_VERSION"),
};

struct Console {
    quit: AtomicBool,
    capture: Control,
}

impl Console {
    const fn new() -> Self {
        Self {
            quit: AtomicBool::new(false),
            capture: Control::new(),
        }
    }

    fn interrupt(&self) {
        self.quit.store(true, Ordering::Release);
        self.capture.stop(Stop::Save(None));
    }

    fn quitting(&self) -> bool {
        self.quit.load(Ordering::Acquire)
    }

    fn next_capture(&self) -> Option<&Control> {
        self.capture.reset();
        (!self.quitting()).then_some(&self.capture)
    }
}

static CONSOLE: Console = Console::new();
unsafe extern "system" fn console_control(kind: u32) -> i32 {
    if kind == CTRL_C_EVENT || kind == CTRL_BREAK_EVENT {
        CONSOLE.interrupt();
        1
    } else {
        0
    }
}

struct Options {
    output: PathBuf,
    named_output: bool,
    cache: PathBuf,
    content_cache: PathBuf,
    user: Option<PathBuf>,
    once: bool,
    game_score: bool,
    operation_outcomes: bool,
    politics_capture: bool,
    alloc_fault: Option<AllocationFault>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct AllocationFault {
    phase: String,
    ordinal: u64,
    after_hours: u64,
}

fn allocation_fault(value: &std::ffi::OsStr) -> Result<AllocationFault, String> {
    let (phase, ordinal) = value
        .to_str()
        .and_then(|value| value.split_once(':'))
        .ok_or(
            "--alloc-fault requires <phase>:<positive allocation ordinal>[:<committed-hours>]",
        )?;
    let (ordinal, after_hours) = if let Some((ordinal, after_hours)) = ordinal.split_once(':') {
        let after_hours = after_hours
            .parse::<u64>()
            .map_err(|_| "--alloc-fault requires a nonnegative committed-hours count")?;
        (ordinal, after_hours)
    } else {
        (ordinal, 0)
    };
    let ordinal = ordinal
        .parse::<u64>()
        .ok()
        .filter(|ordinal| *ordinal != 0)
        .ok_or("--alloc-fault requires a positive allocation ordinal")?;
    if phase.is_empty() {
        return Err("--alloc-fault requires a phase name".into());
    }
    Ok(AllocationFault {
        phase: phase.into(),
        ordinal,
        after_hours,
    })
}

fn fault_config(mut config: Value, fault: Option<&AllocationFault>) -> Value {
    if let Some(fault) = fault {
        let mut requested = json!({"phase":fault.phase,"ordinal":fault.ordinal});
        if fault.after_hours != 0 {
            requested["after_hours"] = json!(fault.after_hours);
        }
        config["alloc_fault"] = requested;
    }
    config
}

fn worker_sampler_config(mut config: Value, requested: Option<String>) -> Value {
    if let Some(requested) = requested {
        config["worker_sampler"] = Value::String(requested);
    }
    config
}

pub struct Oracle {
    pub usage: &'static str,
    pub command: fn(Vec<OsString>) -> std::io::Result<()>,
}

static ORACLE: std::sync::OnceLock<Oracle> = std::sync::OnceLock::new();

pub fn register_oracle(oracle: Oracle) {
    let _ = ORACLE.set(oracle);
}

#[cfg(feature = "oracle")]
fn oracle_usage() -> (&'static str, &'static str) {
    (ORACLE.get().map_or("", |oracle| oracle.usage), crate::movement_oracle::USAGE)
}

#[cfg(not(feature = "oracle"))]
fn oracle_usage() -> (&'static str, &'static str) {
    ("", "")
}

fn usage() -> String {
    let (oracle, movement_oracle) = oracle_usage();
    let fault_option = " [--alloc-fault <phase>:<ordinal>[:<committed-hours>]]";
    format!(
        "BattlePlan command-line recorder

battleplan-cli dev record [--out <directory>] [--user-dir <Paradox directory>] [--cache-dir <directory>] [--once] [--no-game-score] [--disable-operation-outcomes] [--disable-politics-capture]{fault_option}
battleplan-cli dev detach [--out <directory>]
battleplan-cli dev refresh [--out <directory>]
battleplan-cli dev finalize <session-directory> [--out <directory>]
battleplan-cli dev inspect <campaign.battleplan>
battleplan-cli dev commands <recording.battleplan> [--branch <id>] [--events]
battleplan-cli dev inspect <campaign.battleplan> --characters <substring> --hour <n> --branch <id>
{}
{}
{}
{}
{}
{}
{}
Environment: BATTLEPLAN_CACHE names the folder for what the recorder keeps and reads from the game. --cache-dir overrides it for a recording.
Environment: BATTLEPLAN_WORKER_SAMPLER (comma-separated off, interval_us=<n>)
  Forwarded verbatim to collector attach; a nonempty value requires collector feature worker_sampler.
Environment: BATTLEPLAN_MAP_EVENTS (comma-separated map event family names, or none)
  The map event families the collector installs; every family when unset. The others record unavailable coverage.",
        crate::clock::USAGE,
        crate::metrics::USAGE,
        oracle,
        movement_oracle,
        crate::ship_name_witness::USAGE,
        crate::sizes::USAGE,
        crate::derived::USAGE
    )
}

fn map_event_config(mut config: serde_json::Value, families: &str) -> serde_json::Value {
    let selected = families
        .split(',')
        .map(str::trim)
        .filter(|family| !family.is_empty() && *family != "none")
        .collect::<Vec<_>>();
    config["map_events"] = json!(selected);
    config
}

const CAPTURE_MODE_REMOVED: &str = "--capture-mode was removed: every recording is a full recording now.";
const COMPRESSION_REMOVED: &str = "--compression was removed: recordings always use the recorder's one compression setting now.";

fn parse_options(command: &str, args: Vec<OsString>) -> Result<Options, String> {
    let mut options = Options {
        output: default_capture_directory(),
        named_output: false,
        cache: crate::directories::cache_directory(),
        content_cache: crate::directories::content_cache_directory(),
        user: None,
        once: false,
        game_score: true,
        operation_outcomes: true,
        politics_capture: true,
        alloc_fault: None,
    };
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--out") => {
                options.output = PathBuf::from(args.next().ok_or_else(usage)?);
                options.named_output = true;
            }
            Some("--cache-dir") if command == "record" => {
                options.cache = PathBuf::from(args.next().filter(|path| !path.is_empty()).ok_or_else(usage)?);
                options.content_cache.clone_from(&options.cache);
            }
            Some("--user-dir") if command == "record" => {
                options.user = Some(PathBuf::from(args.next().ok_or_else(usage)?))
            }
            Some("--once") if command == "record" => options.once = true,
            Some("--capture-mode") if command == "record" => return Err(CAPTURE_MODE_REMOVED.into()),
            Some("--compression") if command == "record" => return Err(COMPRESSION_REMOVED.into()),
            Some("--no-game-score") if command == "record" => options.game_score = false,
            Some("--disable-operation-outcomes") if command == "record" => {
                options.operation_outcomes = false
            }
            Some("--disable-politics-capture") if command == "record" => {
                options.politics_capture = false
            }
            Some("--alloc-fault") if command == "record" && options.alloc_fault.is_none() => {
                options.alloc_fault = Some(allocation_fault(&args.next().ok_or_else(usage)?)?);
            }
            _ => return Err(usage()),
        }
    }
    Ok(options)
}

pub fn record_output(args: &[OsString]) -> Result<Option<PathBuf>, String> {
    parse_options("record", args.to_vec()).map(|options| options.named_output.then_some(options.output))
}

pub fn command(mut args: Vec<OsString>) -> Result<(), String> {
    engine_heap::return_freed_memory_promptly();
    let _ = rayon::ThreadPoolBuilder::new().num_threads(2).build_global();
    if args.first().is_some_and(|arg| replay_files::recording_files::is_recording(Path::new(arg))) {
        return crate::metrics::command(args);
    }
    let command = if args
        .first()
        .is_some_and(|arg| !arg.to_string_lossy().starts_with('-'))
    {
        args.remove(0).into_string().map_err(|_| usage())?
    } else {
        "record".into()
    };
    if command == "inspect" && args.len() == 1 {
        return replay_io::inspect(Path::new(&args[0]));
    }
    if command == "commands" {
        return crate::player_commands::command(args);
    }
    if command == "features" {
        println!("features: {}", replay_journal::FEATURES.join(", "));
        return Ok(());
    }
    if command == "inspect" {
        return inspect_characters(&args);
    }
    if command == "oracle" {
        let Some(oracle) = ORACLE.get() else { return Err("oracle requires the `recorder/oracle` feature".into()) };
        return (oracle.command)(args).map_err(|error| error.to_string());
    }
    if command == "movement-oracle" {
        #[cfg(feature = "oracle")]
        return crate::movement_oracle::command(args);
        #[cfg(not(feature = "oracle"))]
        return Err("movement-oracle requires the `recorder/oracle` feature".into());
    }
    if command == "ship-name-witness" {
        return crate::ship_name_witness::command(args);
    }
    if command == "metrics" {
        return crate::metrics::command(args);
    }
    if command == "sizes" {
        return crate::sizes::command(args);
    }
    if command == "derived" {
        return crate::derived::command(args);
    }
    if command == "clock" {
        return crate::clock::command(args);
    }
    if command == "--help" || args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("{}", usage());
        return Ok(());
    }
    let session = if command == "finalize" && !args.is_empty() {
        Some(PathBuf::from(args.remove(0)))
    } else {
        None
    };
    let mut options = parse_options(&command, args)?;
    prepare_destination(&options.output, session.as_deref())?;
    options.output = options.output.canonicalize().map_err(|e| e.to_string())?;
    match command.as_str() {
        "record" => record(options),
        "detach" => request_detach(&options.output),
        "refresh" => request_refresh(&options.output),
        "finalize" => {
            let session = session.ok_or_else(usage)?;
            if session_discarded(&session) {
                return Err(format!(
                    "{} was discarded; there is nothing to finalize",
                    session.display()
                ));
            }
            let (config, _) = collector_config(&session)?;
            let own = recording_folder(&config)?;
            if !own.canonicalize().is_ok_and(|own| own == options.output) {
                return Err(failure_text(&session, format!("its hours belong to {}. Use that folder as --out.", own.display())));
            }
            let (process, expected) = ensure_finalizable(&session)?;
            let proc_game = process
                .as_ref()
                .and_then(|p| p.path.parent().map(Path::to_owned));
            register_installed_content(proc_game, options.user.clone(), Some(options.content_cache.clone()));
            let dll = session.join("bin/collector.dll");
            let process_exited = CollectorPresence::observe(process.as_ref(), &dll).process_exited;
            let refresh = || CollectorPresence::wait(process.as_ref(), &dll);
            let _lock = finalization_lock(&options.output)?;
            let terminal = terminal_outcome(
                &session,
                expected.id,
                expected.process_start_time,
                false,
                process_exited,
                true,
            );
            if terminal.recovery_allowed && replay_io::session_admissions(&session)?.is_some() {
                let settings = deciding_settings()?;
                let undecided = undecided(&session, &settings)?;
                let found = session.canonicalize().map_err(|error| failure_text(&session, error))?;
                let why = belongs_elsewhere(root_of(&found)?, &options.output, &settings, &undecided).or_else(|| {
                    let campaign = undecided.first()?;
                    Some(format!("whether campaign {campaign} is recorded is not decided yet. Start BattlePlan Recorder: it decides that and keeps the hours"))
                });
                if let Some(why) = why {
                    return Err(failure_text(&session, why));
                }
            }
            finalize_cli_session(&session, &options.output, terminal, refresh)
        }
        _ => Err(usage()),
    }
}

fn packed_waiting(session: &Path, output: &Path) -> Result<BTreeSet<String>, String> {
    let path = waiting_record(session);
    if !path.try_exists().map_err(|error| failure_text(&path, error))? {
        return Ok(BTreeSet::new());
    }
    let record = read_status(&path).ok_or_else(|| failure_text(&path, "unreadable"))?;
    if path.ends_with("completed.json") && record.get("waiting").is_none() {
        return Ok(BTreeSet::new());
    }
    let mut listed = waiting_ids(&path, &record)?;
    for campaign in replay_io::written_campaigns(session)? {
        listed.remove(&campaign);
    }
    if !listed.is_empty() {
        check_waiting_target(&path, &record, output)?;
    }
    Ok(listed)
}

fn finalize_cli_session(
    session: &Path,
    output: &Path,
    mut terminal: TerminalOutcome,
    refresh: impl FnOnce() -> CollectorPresence,
) -> Result<(), String> {
    let _pass_progress = progress_io::passes(session);
    replay_io::with_packing(|| {
        if !terminal.recovery_allowed {
            return Err(terminal.issues.join("; "));
        }
        if let Some(witness) = &terminal.witness {
            publish_failure_status(session, witness)?;
        }
        let packed = packed_waiting(session, output)?;
        let finalized = match replay_io::finalize_session_outcome(session, output, recorder_derive::writers) {
            Ok(mut finalized) => {
                for campaign in packed {
                    match replay_io::save_recovered(session, terminal.session, output, &campaign) {
                        Ok(path) => {
                            println!("Saved {}", path.display());
                            finalized.saved_campaigns.insert(campaign);
                            finalized.replays.push(path);
                        }
                        Err(error) => finalized.errors.push(error),
                    }
                }
                finalized
            }
            Err(error) => {
                terminal
                    .issues
                    .push(format!("replay finalization failed: {error}"));
                replay_io::Finalized::default()
            }
        };
        terminal.issues.extend(
            finalized
                .errors
                .iter()
                .map(|error| format!("replay finalization failed: {error}")),
        );
        complete_cli_finalization(
            session,
            output,
            &finalized,
            json!({
                "detach_requested": terminal.witness.is_some(),
                "drain_complete": terminal.drain_complete,
                "capture_failed": terminal.capture_failed,
                "failure_code": terminal.witness.as_ref().map(|_| "allocation_failed"),
                "failed_hour": terminal.witness.as_ref().and_then(|witness| witness.failed_hour),
                "partial": !terminal.issues.is_empty(), "issues": terminal.issues,
                "warnings": terminal.warnings,
                "omitted": finalized.omitted.iter().map(Omission::to_json).collect::<Vec<_>>(),
            }),
            refresh,
        )?;
        if terminal.issues.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "recording completion is partial: {}; spool retained at {}",
                terminal.issues.join("; "),
                session.display()
            ))
        }
    })
}

fn complete_cli_finalization(
    session: &Path,
    output: &Path,
    finalized: &replay_io::Finalized,
    details: Value,
    refresh: impl FnOnce() -> CollectorPresence,
) -> Result<(), String> {
    let _lock = completion_lock(session)?;
    let presence = refresh();
    let path = waiting_record(session);
    let mut completed = if path.exists() {
        read_status(&path).ok_or_else(|| failure_text(&path, "unreadable; spool retained"))?
    } else {
        json!({})
    };
    if !completed.is_object() {
        return Err(failure_text(
            &path,
            "invalid completion record; spool retained",
        ));
    }
    let mut waiting = match completed.get("waiting") {
        Some(waiting) => waiting
            .as_array()
            .cloned()
            .ok_or_else(|| failure_text(&path, "invalid waiting list; spool retained"))?,
        None => Vec::new(),
    };
    waiting.retain(|entry| {
        !entry["campaign"].as_str().is_some_and(|campaign| {
            finalized.saved_campaigns.contains(campaign)
                || finalized.failed_campaigns.contains(campaign)
        })
    });
    for campaign in &finalized.failed_campaigns {
        waiting.extend(waits(output, campaign));
    }
    let mut replays = completed["replays"].as_array().cloned().unwrap_or_default();
    for replay in &finalized.replays {
        let replay = json!(replay);
        if !replays.contains(&replay) {
            replays.push(replay);
        }
    }
    let left_out = completed
        .get("omitted")
        .filter(|_| finalized.omitted.is_empty())
        .cloned();
    for (key, value) in details.as_object().unwrap() {
        completed[key] = value.clone();
    }
    if let Some(left_out) = left_out {
        completed["omitted"] = left_out;
    }
    completed["replays"] = json!(replays);
    completed["target"] = json!(output);
    completed["waiting"] = json!(waiting);
    publish_completion(session, output, completed, presence)?;
    if session.join(WAITING_FILE).exists() {
        fs::remove_file(session.join(WAITING_FILE))
            .map_err(|error| failure_text(&session.join(WAITING_FILE), error))?;
    }
    Ok(())
}

fn inspect_characters(args: &[OsString]) -> Result<(), String> {
    let (path, options) = args.split_first().ok_or_else(usage)?;
    let (mut needle, mut hour, mut branch) = (None, None, None);
    for pair in options.chunks(2) {
        let [option, value] = pair else {
            return Err(usage());
        };
        let value = value.to_str().ok_or_else(usage)?;
        let slot = match option.to_str() {
            Some("--characters") => &mut needle,
            Some("--hour") => &mut hour,
            Some("--branch") => &mut branch,
            _ => return Err(usage()),
        };
        if slot.replace(value).is_some() {
            return Err(usage());
        }
    }
    let (Some(needle), Some(hour), Some(branch)) = (needle, hour, branch) else {
        return Err(usage());
    };
    replay_io::inspect_characters(
        Path::new(path),
        needle,
        hour.parse()
            .map_err(|_| "--hour requires an engine i32 hour".to_string())?,
        branch
            .parse()
            .map_err(|_| "--branch requires a u64 branch id".to_string())?,
    )
}

pub(crate) const COLLECTOR_LOADED: &str =
    "collector.dll is already loaded in this process; detach its recorder first";
pub(crate) const GAME_CLAIMED: &str =
    "another recorder is attaching to or recording this game; nothing recorded";

fn game_claim(pid: u32, start_time: u64) -> String {
    format!("Local\\BattlePlan.Game.{pid}.{start_time}")
}
const COLLECTOR_UNLOAD_WARNING: &str =
    "collector unload is unconfirmed; quit the game before recording again";

pub(crate) fn discover_game() -> Result<Discovery, String> {
    Ok(choose_game(&windows::game_processes()?))
}

fn watch_chosen(
    pid: u32,
    exited: bool,
    found: Option<&[GameProcess]>,
    others: &mut OtherGames,
) -> Result<(), String> {
    if exited {
        return Err(LEFT_WHILE_CHECKING.into());
    }
    if let Some(notice) = found.and_then(|found| others.notice(pid, found, windows::local_clock)) {
        eprintln!("{notice}");
    }
    Ok(())
}

const STILL_LOADING: &str = "the game is still loading the collector of an earlier try; nothing more is loaded into it before that has ended";
const ORPHAN_ELSEWHERE: &str = "collector.dll is loaded from a session in another capture folder; record into that folder to take it over";
const ORPHAN_PINNED: &str = "the collector left by a recorder that stopped did not unload after its detach; quit the game before recording again";

struct Build<'a> {
    recorder_version: &'a str,
    collector_hash: [u8; 32],
}

struct Orphan {
    directory: PathBuf,
    target: PathBuf,
    config: Value,
    session: SessionStart,
}

impl Orphan {
    fn cancel_file(&self) -> PathBuf {
        self.config["cancel_file"].as_str().map_or_else(
            || self.directory.join("bin/collector.cancel"),
            PathBuf::from,
        )
    }
}

struct Events {
    ready: Event,
    detach: Event,
    done: Event,
    idle: Event,
}

impl Events {
    fn create(names: [&str; 4]) -> Result<Self, String> {
        let [ready, detach, done, idle] = names;
        Ok(Self {
            ready: Event::new(ready)?,
            detach: Event::new(detach)?,
            done: Event::new(done)?,
            idle: Event::new(idle)?,
        })
    }

    fn open(config: &Value) -> Result<Self, String> {
        let open = |key: &str| {
            config[key]
                .as_str()
                .ok_or_else(|| format!("the configuration has no {key}"))
                .and_then(Event::open)
        };
        Ok(Self {
            ready: open("ready_event")?,
            detach: open("detach_event")?,
            done: open("done_event")?,
            idle: open("idle_event")?,
        })
    }
}

enum Inherited {
    Nothing,
    TakeOver(Orphan, Events),
    Restart(Orphan, String),
}

fn claim_game(
    output: &Path,
    pid: u32,
    start_time: u64,
    loaded: impl FnOnce() -> Result<Vec<PathBuf>, String>,
    build: &Build<'_>,
    recorder_alive: impl Fn(u32, u64) -> bool,
) -> Result<(windows::Claim, Inherited), String> {
    let claim = windows::Claim::take(&game_claim(pid, start_time))?.ok_or(GAME_CLAIMED)?;
    let inherited = match loaded()?.as_slice() {
        [] => Inherited::Nothing,
        [dll] => orphan(output, pid, start_time, dll, build, recorder_alive)?,
        _ => return Err(COLLECTOR_LOADED.into()),
    };
    Ok((claim, inherited))
}

fn orphan(
    output: &Path,
    pid: u32,
    start_time: u64,
    dll: &Path,
    build: &Build<'_>,
    recorder_alive: impl Fn(u32, u64) -> bool,
) -> Result<Inherited, String> {
    let sessions = output.join("sessions");
    let name = dll
        .parent()
        .filter(|bin| {
            bin.file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("bin"))
        })
        .and_then(Path::parent)
        .filter(|session| {
            let canonical = |path: &Path| path.canonicalize().ok();
            session
                .parent()
                .and_then(canonical)
                .is_some_and(|parent| Some(parent) == canonical(&sessions))
        })
        .and_then(Path::file_name)
        .ok_or_else(|| format!("{ORPHAN_ELSEWHERE}: {}", dll.display()))?;
    let directory = sessions.join(name);
    let refused = |why: &str| format!("{COLLECTOR_LOADED}; session {}: {why}", directory.display());
    let (config, session) = collector_config(&directory).map_err(|error| {
        refused(&format!(
            "its configuration cannot be read ({error}); quit the game before recording again"
        ))
    })?;
    if session.process_id != pid || session.process_start_time != start_time {
        return Err(refused("it names another game process"));
    }
    if directory.join("completed.json").is_file() || directory.join(WAITING_FILE).is_file() {
        return Err(COLLECTOR_LOADED.into());
    }
    if let Some(active) = read_status(&output.join("active.json"))
        && names_session(&active, &directory)
        && let Some(recorder) = active["recorder_pid"]
            .as_u64()
            .and_then(|pid| u32::try_from(pid).ok())
        && let Some(started) = active["recorder_start_time"].as_u64()
        && recorder_alive(recorder, started)
    {
        return Err(GAME_CLAIMED.into());
    }
    let target = PathBuf::from(
        config["replay_dir"]
            .as_str()
            .ok_or_else(|| refused("its configuration names no recording folder"))?,
    );
    let orphan = Orphan {
        directory,
        target,
        config,
        session,
    };
    let identity = &orphan.session.identity;
    if identity.recorder_version != build.recorder_version
        || identity.collector_hash != build.collector_hash
    {
        let reason = format!(
            "it was started by recorder {} with collector {}, and this is recorder {} with collector {}",
            identity.recorder_version,
            hex(&identity.collector_hash),
            build.recorder_version,
            hex(&build.collector_hash)
        );
        return Ok(Inherited::Restart(orphan, reason));
    }
    let reason = match live_failure(&orphan.directory, orphan.session.id, start_time) {
        Ok(Some(witness)) => Some(format!(
            "its collector's capture failed at hour {:?}",
            witness.failed_hour
        )),
        Ok(None) => None,
        Err(error) => Some(error),
    };
    let reason = reason.or_else(|| {
        let error = orphan.directory.join("bin/collector.error.txt");
        error.exists().then(|| {
            format!(
                "its collector stopped with an error: {}",
                fs::read_to_string(&error)
                    .unwrap_or_else(|e| e.to_string())
                    .trim()
            )
        })
    });
    if let Some(reason) = reason {
        return Ok(Inherited::Restart(orphan, reason));
    }
    let events = match Events::open(&orphan.config) {
        Ok(events) => events,
        Err(error) => {
            let reason = format!("its collector's events cannot be opened: {error}");
            return Ok(Inherited::Restart(orphan, reason));
        }
    };
    if events.detach.handle.signaled()?
        || events.done.handle.signaled()?
        || orphan.cancel_file().exists()
    {
        let reason = "its recorder had already asked its collector to detach".to_owned();
        return Ok(Inherited::Restart(orphan, reason));
    }
    Ok(Inherited::TakeOver(orphan, events))
}

fn recorder_alive(pid: u32, start_time: u64) -> bool {
    Process::open(pid, false).is_ok_and(|process| {
        process.start_time == start_time && !process.handle.signaled().unwrap_or(false)
    })
}

fn loaded_collectors(process: &Process) -> Result<Vec<PathBuf>, String> {
    let images = process.images()?;
    let found: Vec<PathBuf> = images
        .modules
        .into_iter()
        .filter(|image| {
            image
                .path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case("collector.dll"))
        })
        .map(|image| image.path.canonicalize().unwrap_or(image.path))
        .collect();
    match images.unnamed {
        Some(error) if found.is_empty() => Err(error),
        _ => Ok(found),
    }
}

fn names_session(active: &Value, directory: &Path) -> bool {
    active["session_dir"]
        .as_str()
        .is_some_and(|held| Path::new(held) == directory)
}

fn write_active(
    output: &Path,
    recorder: (u32, u64),
    session: &SessionStart,
    (directory, dll): (&Path, &Path),
    detach_event: &str,
    done_event: &str,
) -> Result<(), String> {
    write_json(
        &output.join("active.json"),
        &json!({
            "recorder_pid":recorder.0,"recorder_start_time":recorder.1,
            "game_pid":session.process_id,"session_id":session.id,
            "process_start_time":session.process_start_time,"session_dir":directory,
            "dll":dll,"detach_event":detach_event,"done_event":done_event,
        }),
    )
}

fn take_over(output: &Path, orphan: &Orphan, recorder: (u32, u64)) -> Result<(), String> {
    let held = read_status(&output.join("active.json"))
        .filter(|active| names_session(active, &orphan.directory));
    let held_path = |key: &str| {
        held.as_ref()
            .and_then(|active| active[key].as_str())
            .map(PathBuf::from)
    };
    let directory = held_path("session_dir").unwrap_or_else(|| orphan.directory.clone());
    let dll = held_path("dll").unwrap_or_else(|| directory.join("bin").join("collector.dll"));
    let stopped = held
        .as_ref()
        .and_then(|active| active["recorder_pid"].as_u64());
    let status = read_status(&orphan.directory.join("status.json"));
    let status = status.as_ref();
    let after_hour = status
        .filter(|status| status["hours"].as_u64().is_some_and(|hours| hours > 0))
        .and_then(|status| status["last_hour"].as_i64());
    let path = orphan.directory.join(replay_io::RESTARTS_FILE);
    let mut restarts = read_status(&path)
        .and_then(|restarts| restarts.as_array().cloned())
        .unwrap_or_default();
    restarts.push(json!({
        "recorder_pid":recorder.0,"stopped_pid":stopped,"after_hour":after_hour,
        "campaign":status.and_then(|status| status["campaign"].as_str()),
    }));
    write_json(&path, &Value::Array(restarts))?;
    let event = |key: &str| {
        orphan.config[key]
            .as_str()
            .ok_or_else(|| format!("the session's configuration has no {key}"))
    };
    write_active(
        output,
        recorder,
        &orphan.session,
        (&directory, &dll),
        event("detach_event")?,
        event("done_event")?,
    )
}

fn end_orphan(
    output: &Path,
    orphan: &Orphan,
    reason: &str,
    unloaded: impl FnOnce() -> Result<CollectorPresence, String>,
) -> Result<(), String> {
    let cancel = orphan.cancel_file();
    let cancelled =
        fs::write(&cancel, b"cancelled\n").map_err(|error| failure_text(&cancel, error));
    let signalled = orphan.config["detach_event"]
        .as_str()
        .ok_or_else(|| "the session's configuration has no detach event".to_owned())
        .and_then(|name| Event::open(name)?.set());
    if let (Err(cancelled), Err(signalled)) = (&cancelled, &signalled) {
        return Err(format!(
            "the collector left by a recorder that stopped could not be asked to detach: {cancelled}; {signalled}"
        ));
    }
    let presence = unloaded()?;
    if presence.collector_loaded != Some(false) {
        return Err(ORPHAN_PINNED.into());
    }
    match end_session(
        output,
        &orphan.directory,
        &orphan.config,
        &orphan.session,
        presence,
        Some(reason),
    )? {
        Abandoned::Settled => Ok(()),
        Abandoned::Busy => Err(format!(
            "the session left by a recorder that stopped waits for a save in {}; record again once it ends",
            orphan.target.display()
        )),
        Abandoned::Refused(why) => Err(failure_text(&orphan.directory, why)),
    }
}

fn orphan_unloaded(process: &Process, orphan: &Orphan) -> Result<CollectorPresence, String> {
    let dll = orphan.directory.join("bin").join("collector.dll");
    let done = orphan.config["done_event"]
        .as_str()
        .and_then(|name| Event::open(name).ok());
    let mut wait = CollectorWait::new(Instant::now(), DONE_STALL);
    loop {
        let finished = done
            .as_ref()
            .is_some_and(|done| done.handle.signaled().unwrap_or(false));
        let gone = collector_present(process, &dll).ok() == Some(false);
        if finished || gone || process.handle.signaled()? {
            break;
        }
        if let Some(end) = wait.ended(Instant::now(), collector_stamp(&orphan.directory)) {
            return Err(format!(
                "the collector left by a recorder that stopped did not detach {}; its spool is retained",
                end.describe(&orphan.directory)
            ));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(CollectorPresence::wait(Some(process), &dll))
}

fn install_console_control() -> Result<bool, String> {
    // SAFETY: the handler and its state live for this process's lifetime. Only this process's interrupt handling changes.
    unsafe {
        if GetConsoleCP() == 0 {
            return Ok(false);
        }
        if SetConsoleCtrlHandler(Some(console_control), 1) == 0 || SetConsoleCtrlHandler(None, 0) == 0 {
            return Err(format!("Could not enable Ctrl+C to stop recording: {}", std::io::Error::last_os_error()));
        }
    }
    Ok(true)
}

fn record(options: Options) -> Result<(), String> {
    let console = install_console_control()?;
    let user = options
        .user
        .clone()
        .map(Ok)
        .unwrap_or_else(resolve_user_directory)?;
    let user = user.canonicalize().map_err(|e| {
        format!(
            "Paradox user folder {}: {e}; pass --user-dir",
            user.display()
        )
    })?;
    println!("Paradox user folder: {}", user.display());
    if console {
        println!("Waiting for hoi4.exe. Recording is passive; Ctrl+C detaches and finalizes.");
    } else {
        println!("Waiting for hoi4.exe. To stop an active recording, run battleplan-cli dev detach --out \"{}\".", options.output.display());
    }
    let mut several_named = None;
    let mut attempts = crate::controller::Backoff::attaching();
    let mut failed: Option<((u32, u64), String)> = None;
    let mut into = options.output.clone();
    loop {
        if CONSOLE.quitting() {
            return Ok(());
        }
        let game = match discover_game()? {
            Discovery::One(game) => game,
            Discovery::None => {
                if let Some((_, error)) = failed.take_if(|_| options.once) {
                    return Err(error);
                }
                several_named = None;
                std::thread::sleep(Duration::from_secs(2));
                continue;
            }
            Discovery::Several(several) => {
                if several_named.as_ref() != Some(&several) {
                    eprintln!("{several}");
                    several_named = Some(several);
                }
                std::thread::sleep(Duration::from_secs(2));
                continue;
            }
        };
        several_named = None;
        let this = (game.pid, game.start_time);
        if let Some((_, error)) = failed.take_if(|(tried, _)| *tried != this) {
            if options.once {
                return Err(error);
            }
            attempts.rest();
        }
        let process = match Process::open_selected(&game, true) {
            Ok(None) => continue,
            Ok(Some(process)) => Ok(process),
            Err(error) => Err(error),
        };
        let Some(control) = CONSOLE.next_capture() else {
            return Ok(());
        };
        let started = std::cell::Cell::new(false);
        let outcome = process.and_then(|process| {
            capture(process, &cli_capture(&options, &into, &user), control, &|stage| match stage {
                Stage::Recording { .. } => started.set(true),
                Stage::Unloading(observation) => {
                    if let Err(error) = observation.finish() {
                        eprintln!("Collector warning: {error}");
                    }
                }
                _ => {}
            })
        });
        let outcome = outcome.and_then(|outcome| match &outcome.not_continued {
            Some(refused) if !refused.new_file => {
                started.set(false);
                Err(refused.reason.clone())
            }
            _ => Ok(outcome),
        });
        match outcome {
            Ok(CaptureOutcome {
                not_continued: Some(refused),
                process_exited: false,
                ..
            }) if !CONSOLE.quitting() => {
                let choices = options.output.join(CHOICES_FILE);
                let goes_on = crate::targets::goes_on_in(&choices, &options.output, &refused.folder, &refused.campaign)?;
                if goes_on.new_file {
                    println!("The earlier recording can't be continued and stays as it is: {}.", refused.reason);
                }
                println!("Campaign {} goes on in {}.", refused.campaign, goes_on.folder.display());
                into = goes_on.folder;
            }
            Ok(outcome) => {
                attempts.rest();
                failed = None;
                into.clone_from(&options.output);
                if outcome.detach_requested || options.once || CONSOLE.quitting() {
                    return Ok(());
                }
                println!("Waiting for the next game process.");
            }
            Err(error) if crate::controller::tries_again(&error, started.get()) => {
                for error in end_abandoned_sessions(&options.output).errors {
                    eprintln!("The try that failed could not be ended: {error}");
                }
                eprintln!(
                    "Nothing is being recorded yet: {error}. Trying again in {} s while the game runs.",
                    attempts.again().as_secs()
                );
                failed = Some((this, error));
                while windows::game_present(game.pid, game.start_time).unwrap_or(true) && !attempts.due() {
                    if CONSOLE.quitting() {
                        return Err(failed.take().map(|(_, error)| error).unwrap_or_default());
                    }
                    std::thread::sleep(Duration::from_millis(250));
                }
            }
            Err(error) => return Err(error),
        }
    }
}

pub(crate) struct CaptureOptions<'a> {
    pub output: &'a Path,
    pub cache: &'a Path,
    pub content_cache: &'a Path,
    pub target: &'a Path,
    pub user: &'a Path,
    pub game_score: bool,
    pub operation_outcomes: bool,
    pub politics_capture: bool,
    pub capture_mode: CaptureMode,
    pub nothing_recorded_is_ok: bool,
    pub live_status: bool,
    pub admit: Option<&'a AdmitLoad<'a>>,
    pub first_asked_for: bool,
    pub loaded: Option<&'a dyn Fn() -> Option<(String, i64)>>,
    pub opening: Option<(&'a str, i64)>,
    pub auto_save: Option<&'a dyn Fn() -> bool>,
    pub names_wanted: Option<&'a dyn Fn() -> bool>,
    pub alloc_fault: Option<&'a AllocationFault>,
}

struct ContentScan {
    cancelled: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<std::io::Result<GatheredContent>>>,
}

impl ContentScan {
    fn start(options: GatherOptions) -> Self {
        let cancelled = Arc::new(AtomicBool::new(false));
        let stopping = Arc::clone(&cancelled);
        Self {
            cancelled,
            thread: Some(std::thread::spawn(move || {
                gather_cancellable(&options, stopping)
            })),
        }
    }

    fn is_finished(&self) -> bool {
        self.thread
            .as_ref()
            .is_none_or(std::thread::JoinHandle::is_finished)
    }

    fn take(mut self) -> Result<std::io::Result<GatheredContent>, String> {
        let thread = self.thread.take().ok_or("content was taken twice")?;
        thread
            .join()
            .map_err(|_| "content hashing worker panicked".to_owned())
    }
}

impl Drop for ContentScan {
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            self.cancelled.store(true, Ordering::Release);
            let _ = thread.join();
        }
    }
}

struct DetachOnDrop {
    event: Event,
    cancel: PathBuf,
}

impl DetachOnDrop {
    fn arm(config: &Value, cancel: PathBuf) -> Result<Self, String> {
        let name = config["detach_event"]
            .as_str()
            .ok_or("the session's configuration has no detach_event")?;
        Ok(Self {
            event: Event::open(name)?,
            cancel,
        })
    }
}

impl Drop for DetachOnDrop {
    fn drop(&mut self) {
        let _ = fs::write(&self.cancel, b"cancelled\n");
        let _ = self.event.set();
    }
}

struct Preparing(Option<PathBuf>);

impl Preparing {
    fn done(mut self) {
        self.0 = None;
    }
}

impl Drop for Preparing {
    fn drop(&mut self) {
        if let Some(directory) = &self.0 {
            let _ = fs::remove_dir_all(directory);
        }
    }
}

fn await_scan(
    finished: impl Fn() -> bool,
    inherited: Option<&DetachOnDrop>,
    stopping: impl Fn() -> bool,
    mut watch: impl FnMut() -> Result<(), String>,
) -> Result<bool, String> {
    let mut detached = false;
    loop {
        if !detached && stopping() {
            let Some(inherited) = inherited else {
                return Ok(false);
            };
            inherited.event.set()?;
            detached = true;
        }
        if finished() {
            return Ok(true);
        }
        watch()?;
    }
}

const CHOICES_FILE: &str = "campaign-folders.json";

fn cli_capture<'a>(options: &'a Options, target: &'a Path, user: &'a Path) -> CaptureOptions<'a> {
    CaptureOptions {
        output: &options.output,
        cache: &options.cache,
        content_cache: &options.content_cache,
        target,
        user,
        game_score: options.game_score,
        operation_outcomes: options.operation_outcomes,
        politics_capture: options.politics_capture,
        capture_mode: CaptureMode::Full,
        nothing_recorded_is_ok: false,
        live_status: false,
        admit: None,
        first_asked_for: false,
        loaded: None,
        opening: None,
        auto_save: None,
        names_wanted: None,
        alloc_fault: options.alloc_fault.as_ref(),
    }
}

struct Admission<'a> {
    session: &'a Path,
    target: &'a Path,
    seen: BTreeSet<(String, i64)>,
    admitted: replay_io::Admissions,
}

#[derive(Debug, PartialEq, Eq)]
enum Decision {
    Seen,
    Admitted,
    Refused,
}

impl<'a> Admission<'a> {
    fn new(session: &'a Path, target: &'a Path) -> Self {
        Self {
            session,
            target,
            seen: BTreeSet::new(),
            admitted: replay_io::Admissions::default(),
        }
    }

    fn resume(session: &'a Path, target: &'a Path) -> Result<Self, String> {
        let mut admission = Self::new(session, target);
        if let Some(admitted) = replay_io::session_admissions(session)? {
            admission.seen = admitted
                .loads
                .iter()
                .flat_map(|(campaign, loads)| loads.iter().map(|load| (campaign.clone(), *load)))
                .chain(admitted.refused.keys().cloned())
                .collect();
            admission.admitted = admitted;
        }
        Ok(admission)
    }

    fn admit_opening(&mut self, campaign: &str, load: i64) -> Result<(), String> {
        self.seen.insert((campaign.to_owned(), load));
        self.admitted
            .admit(self.session, self.target, campaign, load)
    }

    fn check(
        &mut self,
        campaign: &str,
        load: i64,
        recorded: impl FnOnce() -> bool,
        admit: &dyn Fn(&str, bool) -> Result<(), Refusal>,
    ) -> Result<Decision, String> {
        if !self.seen.insert((campaign.to_owned(), load)) {
            return Ok(Decision::Seen);
        }
        match admit(campaign, recorded()) {
            Ok(()) => {
                self.admitted
                    .admit(self.session, self.target, campaign, load)?;
                Ok(Decision::Admitted)
            }
            Err(refusal) => {
                if let Err(error) =
                    self.admitted
                        .refuse(self.session, self.target, campaign, load, refusal)
                {
                    eprintln!(
                        "Load {load} of campaign {campaign}: its refusal could not be recorded: {error}"
                    );
                }
                Ok(Decision::Refused)
            }
        }
    }

    fn check_journaled(
        &mut self,
        live: &mut replay_io::Live,
        admit: &dyn Fn(&str, bool) -> Result<(), Refusal>,
    ) -> Result<(), String> {
        let settings = RecorderSettings::path();
        let naming = replay_io::Naming {
            localisation: None,
            settings: &settings,
            report: None,
        };
        loop {
            live.advance(self.session, self.target, &|_| false, naming, &|| false)?;
            let Some(next) = live
                .undecided()
                .into_iter()
                .find(|load| !self.seen.contains(&(load.campaign.clone(), load.load)))
            else {
                return Ok(());
            };
            let session = self.session;
            self.check(
                &next.campaign,
                next.load,
                || replay_io::recorded_before_load(session, &next.campaign, next.load),
                admit,
            )?;
        }
    }
}

struct StatusReads {
    live: bool,
    next_print: Instant,
    next_live: Instant,
}

impl StatusReads {
    const PRINT: Duration = Duration::from_secs(60);
    const LIVE: Duration = Duration::from_secs(2);

    fn new(live: bool, now: Instant) -> Self {
        Self {
            live,
            next_print: now,
            next_live: now,
        }
    }

    fn print_due(&mut self, now: Instant) -> bool {
        let due = now >= self.next_print;
        if due {
            self.next_print = now + Self::PRINT;
        }
        due
    }

    fn live_due(&self, now: Instant) -> bool {
        self.live && now >= self.next_live
    }

    fn live_read(&mut self, now: Instant) {
        self.next_live = now + Self::LIVE;
    }
}

pub(crate) fn capture(
    process: Process,
    options: &CaptureOptions<'_>,
    control: &Control,
    stage: &dyn Fn(Stage<'_>),
) -> Result<CaptureOutcome, String> {
    let CaptureOptions {
        output,
        cache,
        content_cache,
        target,
        user,
        game_score,
        operation_outcomes,
        politics_capture,
        capture_mode,
        nothing_recorded_is_ok,
        live_status,
        admit,
        first_asked_for,
        loaded,
        opening,
        auto_save,
        names_wanted,
        alloc_fault,
    } = *options;
    let pid = process.pid;
    let tables = engine_executable::executable_tables::initialize_executable(&process.path)
        .map_err(|error| format!("Cannot prepare game tables: {error}"))?;
    engine_allocation::collect();
    let exe = tables.identity().clone();
    for warning in tables.warnings() {
        println!("Warning: {warning}");
    }
    let game_version = match &tables.version {
        Ok(version) => version.clone(),
        Err(_) => format!("unknown version, SHA-256 {}", hex(&exe.sha256)),
    };
    let collector_source = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name("collector.dll");
    let build = Build {
        recorder_version: RECORDER_VERSION,
        collector_hash: hash_executable(
            File::open(&collector_source).map_err(|e| failure_text(&collector_source, e))?,
        )
        .map_err(|e| e.to_string())?
        .sha256,
    };
    let recorder = (
        std::process::id(),
        Process::open(std::process::id(), false)?.start_time,
    );
    if windows::collector_still_loading(pid, process.start_time) {
        return Err(STILL_LOADING.into());
    }
    let (_attachment, inherited) = claim_game(
        output,
        pid,
        process.start_time,
        || loaded_collectors(&process),
        &build,
        |pid, start_time| (pid, start_time) != recorder && recorder_alive(pid, start_time),
    )?;
    let game_dir = process
        .path
        .parent()
        .ok_or("game executable has no folder")?
        .to_owned();
    register_installed_content(
        Some(game_dir.clone()),
        Some(user.to_owned()),
        Some(content_cache.to_owned()),
    );
    let mut armed = None;
    let taken = match inherited {
        Inherited::Nothing => None,
        Inherited::TakeOver(orphan, events) => {
            println!(
                "Taking over the recording left by a recorder that stopped: {}",
                orphan.directory.display()
            );
            stage(Stage::TakingOver {
                session: &orphan.directory,
                target: &orphan.target,
            });
            take_over(output, &orphan, recorder)?;
            armed = Some(DetachOnDrop::arm(&orphan.config, orphan.cancel_file())?);
            Some((orphan, events))
        }
        Inherited::Restart(orphan, reason) => {
            println!(
                "Ending the recording left by a recorder that stopped, then recording afresh: {reason}."
            );
            stage(Stage::Restarting { reason: &reason });
            end_orphan(output, &orphan, &reason, || {
                orphan_unloaded(&process, &orphan)
            })?;
            require_collector_absent(Some(!loaded_collectors(&process)?.is_empty()))?;
            None
        }
    };
    let taking_over = taken.is_some();
    let taken_target = taken.as_ref().map(|(orphan, _)| orphan.target.clone());
    let target: &Path = taken_target.as_deref().unwrap_or(target);
    if !taking_over {
        recover_before_attachment(output, target, (pid, process.start_time))?;
    }
    prepare_destination(target, taken.as_ref().map(|(orphan, _)| orphan.directory.as_path()))?;
    let gather_options = GatherOptions {
        game_dir,
        user_dir: user.to_owned(),
        cache_dir: content_cache.to_owned(),
        dlc_order: None,
    };
    println!("Verifying game, DLC and enabled mod hashes in the background...");
    let scan = ContentScan::start(gather_options);
    let mut next_discovery = Instant::now();
    let mut others = OtherGames::default();
    let watch = || {
        let exited = process.handle.signaled()?;
        let found = if !exited && Instant::now() >= next_discovery {
            next_discovery = Instant::now() + Duration::from_secs(2);
            windows::game_processes().ok()
        } else {
            None
        };
        watch_chosen(pid, exited, found.as_deref(), &mut others)?;
        std::thread::sleep(Duration::from_millis(100));
        Ok(())
    };
    if !await_scan(|| scan.is_finished(), armed.as_ref(), || control.stopping(), watch)? {
        return Ok(CaptureOutcome {
            detach_requested: true,
            ..CaptureOutcome::default()
        });
    }
    let content = scan.take()?.map_err(|e| e.to_string())?;
    println!(
        "Content: {} files, {:.1} MB covered, {} cache hits, {:.3} s.",
        content.stats.files,
        content.stats.bytes as f64 / 1e6,
        content.stats.cache_hits,
        content.stats.elapsed_ms as f64 / 1000.0
    );
    if let Some(unsaved) = &content.stats.cache_unsaved {
        println!("Content hash cache was not saved: {unsaved}");
    }
    if let Some(note) = content.order_note() {
        println!("Content order is unverified: {note}");
    }
    for (index, reason) in &content.withheld {
        let layer = &content.layers.layers[*index];
        println!(
            "Mod {} is recorded without its game facts, which are withheld: {}",
            layer.display_name().unwrap_or(&layer.id),
            content.withheld_causes.get(index).unwrap_or(reason)
        );
    }
    let (directory, session, events, config, game_facts) = match taken {
        Some((orphan, events)) => {
            let game_facts = game_facts::GameFacts::start(
                &content,
                &orphan.session.identity,
                &orphan.directory,
                cache,
            );
            (
                orphan.directory,
                orphan.session,
                events,
                orphan.config,
                game_facts,
            )
        }
        None => {
            let base = process.image_base()?;
            let readable = crate::game_sites::locate(&process.path, base)?
                .layouts()
                .map_err(|withheld| withheld.to_string())
                .and_then(|()| {
                    engine_native::cgame_state::clock_sites(base)
                        .and_then(|()| engine_native_air::command_inputs::idler_sites(base))
                        .map_err(str::to_owned)
                });
            if let Err(withheld) = readable {
                println!(
                    "The loaded campaign can’t be read on this build ({withheld}); connecting now."
                );
            } else if !wait_for_loaded_campaign(&process, control)? {
                return Ok(CaptureOutcome {
                    detach_requested: true,
                    ..CaptureOutcome::default()
                });
            }
            stage(Stage::Attaching);
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|e| e.to_string())?
                .as_nanos();
            let directory = output
                .join("sessions")
                .join(format!("{}-{nonce}", process.start_time));
            let bin = directory.join("bin");
            let prepared = Preparing(Some(directory.clone()));
            fs::create_dir_all(&bin).map_err(|e| e.to_string())?;
            let dll = bin.join("collector.dll");
            fs::copy(&collector_source, &dll)
                .map_err(|e| format!("copy {}: {e}", collector_source.display()))?;
            let dll_hash = hash_executable(File::open(&dll).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?
                .sha256;
            let identity = content
                .identity(
                    game_version,
                    exe.sha256,
                    exe.size,
                    RECORDER_VERSION.into(),
                    dll_hash,
                )
                .map_err(|e| e.to_string())?;
            let game_facts =
                game_facts::GameFacts::start(&content, &identity, &directory, cache);
            let mut frequency = 0;
            if unsafe { QueryPerformanceFrequency(&raw mut frequency) } == 0 || frequency <= 0 {
                return Err("QueryPerformanceFrequency failed".into());
            }
            let session = SessionStart {
                id: process.start_time,
                process_id: pid,
                process_start_time: process.start_time,
                qpc_frequency: frequency as u64,
                sample_boundary: replay_recording::identity::SampleBoundary::AfterHourlyUpdate,
                capture_mode,
                identity,
            };
            let mut session_bytes = Vec::new();
            session
                .encode(&mut session_bytes)
                .map_err(|e| e.to_string())?;
            let prefix = format!("Local\\BattlePlan.{}.{}", process.start_time, nonce);
            let names =
                ["ready", "detach", "done", "idle"].map(|event| format!("{prefix}.{event}"));
            let events = Events::create(names.each_ref().map(String::as_str))?;
            events.idle.set()?;
            let [ready_name, detach_name, done_name, idle_name] = &names;
            let cancel_file = bin.join("collector.cancel");
            let expected_mounts = &content.expected_mounts;
            let scripted_maps = scripted_map_capture(&content)?;
            create_failure_witness(&directory, session.id, session.process_start_time)?;
            let config = json!({"session_id":session.id,"output_dir":directory,"replay_dir":target,"session_start":session_bytes,"ready_event":ready_name,"detach_event":detach_name,"done_event":done_name,"idle_event":idle_name,"cancel_file":cancel_file,"content_order_notes":order_notes(&content),"expected_mounts":expected_mounts,"mount_layers":mount_layers(&content),"mod_descriptors":content.mod_descriptors,"game_score":game_score,"operation_outcomes":operation_outcomes,"politics_capture":politics_capture,"scripted_maps":scripted_maps,"without_history":Vec::<String>::new()});
            let sampler = match std::env::var("BATTLEPLAN_WORKER_SAMPLER") {
                Ok(value) => Some(value),
                Err(std::env::VarError::NotPresent) => None,
                Err(std::env::VarError::NotUnicode(_)) => {
                    return Err("BATTLEPLAN_WORKER_SAMPLER is not valid Unicode".into());
                }
            };
            let config = worker_sampler_config(config, sampler);
            let config = match std::env::var("BATTLEPLAN_MAP_EVENTS") {
                Ok(families) => map_event_config(config, &families),
                Err(std::env::VarError::NotPresent) => config,
                Err(std::env::VarError::NotUnicode(_)) => {
                    return Err("BATTLEPLAN_MAP_EVENTS is not valid Unicode".into());
                }
            };
            let config = fault_config(config, alloc_fault);
            write_json(&bin.join("collector.json"), &config)?;
            prepared.done();
            (directory, session, events, config, game_facts)
        }
    };
    let _pass_progress = progress_io::passes(&directory);
    let bin = directory.join("bin");
    let dll = bin.join("collector.dll");
    let named = |key: &str| {
        config[key]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| format!("the session's configuration has no {key}"))
    };
    let (detach_name, done_name) = (named("detach_event")?, named("done_event")?);
    let cancel_file = PathBuf::from(named("cancel_file")?);
    let Events {
        ready,
        detach,
        done,
        idle,
    } = events;
    let idle = Arc::new(idle);
    let mut admission = Admission::resume(&directory, target)?;
    let admit_staged = admit;
    if admit.is_some() {
        if replay_io::session_admissions(&directory)?.is_none() {
            replay_io::begin_admissions(&directory, target, first_asked_for)?;
        }
        if let Some((campaign, load)) = opening {
            admission.admit_opening(campaign, load)?;
        }
    }
    let _detach_on_error = match armed {
        Some(armed) => armed,
        None => DetachOnDrop::arm(&config, cancel_file)?,
    };
    if !taking_over {
        process.inject(&dll, || control.stopping())?;
    }
    let error_path = bin.join("collector.error.txt");
    let mut wait = CollectorWait::new(Instant::now(), READY_STALL);
    let mut next_progress = Instant::now() + Duration::from_secs(10);
    while !ready.handle.signaled()? {
        if let Some(witness) = live_failure(&directory, session.id, session.process_start_time)? {
            publish_failure_status(&directory, &witness)?;
            detach.set()?;
            break;
        }
        if error_path.exists() {
            let error = fs::read_to_string(&error_path).unwrap_or_else(|e| e.to_string());
            return Err(collector_error(&directory, &error));
        }
        if process.handle.signaled()? {
            return Err("game exited before collector became ready".into());
        }
        if let Some(end) = wait.ended(Instant::now(), collector_stamp(&directory)) {
            return Err(format!(
                "collector readiness timed out {}; detach requested; spool retained",
                end.describe(&directory)
            ));
        }
        if control.stopping() {
            detach.set()?;
        }
        if Instant::now() >= next_progress {
            println!("Preparing collector and prior campaign history before hourly sampling...");
            next_progress = Instant::now() + Duration::from_secs(10);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    if let Some(summary) = step_summary(&directory, "attach_started", "ready") {
        println!("Collector attach {summary}");
    }
    let active = output.join("active.json");
    if !taking_over {
        write_active(
            output,
            recorder,
            &session,
            (&directory, &dll),
            &detach_name,
            &done_name,
        )?;
    }
    println!("Recording process {pid}. Spool: {}", directory.display());
    let settling = auto_save.map(|auto_save| {
        let settling = Arc::new(Settling {
            collector: true,
            ..Settling::default()
        });
        settling.save.store(auto_save(), Ordering::Release);
        settling
    });
    let ahead = FinalizingAhead::start(
        &directory,
        target,
        cache,
        &content,
        settling.clone(),
        Some(Arc::clone(&idle)),
        game_facts.packing(),
    );
    drop(content);
    engine_allocation::collect_now();
    let status_path = directory.join("status.json");
    stage(Stage::Recording {
        session: &directory,
        status: None,
        names: &BTreeMap::new(),
        recordings: &BTreeMap::new(),
    });
    let mut status_reads = StatusReads::new(live_status, Instant::now());
    let mut admission_failures = Vec::new();
    let mut rerouted = false;
    let mut requested_detach = false;
    let mut stop_qpc = None;
    let mut stop_observed = false;
    let mut stop_load = None;
    let mut next_discovery = Instant::now();
    control.accept_requests();
    let mut admitted: Option<(String, i64)> =
        opening.map(|(campaign, load)| (campaign.to_owned(), load));
    let mut read_at_stop: Option<Option<String>> = None;
    let mut closing = Vec::new();
    let capture_ended = Arc::new(AtomicBool::new(false));
    let mut saves = crate::game_saves::SaveProbe::open(&process)
        .inspect_err(|error| println!("Game saves aren't watched, so recordings keep their temporary names: {error}"))
        .ok();
    loop {
        if let Some(saved) = saves.as_mut().and_then(crate::game_saves::SaveProbe::poll) {
            println!("Game saved campaign {} at hour {}; its recording takes its final name.", saved.campaign, saved.hour);
            ahead.game_saved(saved);
        }
        requested_detach |= control.stopping() || detach.handle.signaled()?;
        if requested_detach && !stop_observed {
            stop_observed = true;
            stop_qpc = requested_stop_counter(control, &directory);
            stop_load = system_times();
            if control.stopping() && admit_staged.is_some() {
                let now = loaded.and_then(|loaded| loaded());
                read_at_stop = Some(now.as_ref().map(|(campaign, _)| campaign.clone()));
                if let Some((campaign, load)) = now {
                    if let Some((left, _)) = admitted
                        .replace((campaign.clone(), load))
                        .filter(|(left, _)| *left != campaign)
                        && let Some(settling) = &settling
                        && admission.admitted.loads.contains_key(&left)
                    {
                        locked(&settling.left).insert(left);
                    }
                    if let Some(settling) = &settling {
                        *locked(&settling.loaded) = Some(campaign);
                    }
                }
            }
            ahead.promote();
        }
        if process.handle.signaled()? {
            break;
        }
        if let Some(witness) = live_failure(&directory, session.id, session.process_start_time)? {
            publish_failure_status(&directory, &witness)?;
            eprintln!(
                "Collector capture failed at hour {:?} (phase {}, code {}); detaching and recovering the committed prefix.",
                witness.failed_hour, witness.phase, witness.code
            );
            detach.set()?;
            requested_detach = true;
            break;
        }
        if requested_detach {
            detach.set()?;
            break;
        }
        if done.handle.signaled()? {
            requested_detach = true;
            break;
        }
        if Instant::now() >= next_discovery {
            if let Some(notice) = windows::game_processes()
                .ok()
                .and_then(|found| others.notice(pid, &found, windows::local_clock))
            {
                eprintln!("{notice}");
            }
            next_discovery = Instant::now() + Duration::from_secs(2);
        }
        if status_reads.print_due(Instant::now()) {
            print_status(&status_path);
        }
        if status_reads.live_due(Instant::now()) {
            let status = read_status(&status_path);
            if let Some(admit) = &admit_staged
                && let Some((campaign, load)) = loaded.and_then(|loaded| loaded())
            {
                if let Some((left, left_load)) = admitted
                    .replace((campaign.clone(), load))
                    .filter(|(left, _)| *left != campaign)
                {
                    if let Some(settling) = &settling
                        && admission.admitted.loads.contains_key(&left)
                    {
                        locked(&settling.left).insert(left.clone());
                    }
                    let session = directory.clone();
                    let ended = Arc::clone(&capture_ended);
                    closing.push(std::thread::spawn(move || {
                        let subject = format!("{left} {left_load}");
                        if let Err(error) = ask_collector_until(&session, "close", &subject, &ended)
                        {
                            eprintln!("Campaign {left} saves after the next hour: {error}");
                        }
                    }));
                }
                let recorded = || replay_io::recorded_before_load(&directory, &campaign, load);
                match admission.check(&campaign, load, recorded, admit) {
                    Ok(Decision::Refused) => {
                        println!(
                            "Load {load} of campaign {campaign} is not recorded in this session; detaching."
                        );
                        requested_detach = true;
                        rerouted = true;
                    }
                    Ok(Decision::Admitted | Decision::Seen) => {}
                    Err(error) => {
                        eprintln!(
                            "Load {load} of campaign {campaign} could not be admitted: {error}"
                        );
                        admission_failures.push(error);
                        requested_detach = true;
                    }
                }
                if requested_detach {
                    detach.set()?;
                    break;
                }
            }
            if names_wanted.is_some_and(|wanted| wanted()) {
                ahead.ask_names();
            }
            stage(Stage::Recording {
                session: &directory,
                status: status.as_ref(),
                names: &ahead.names(),
                recordings: &ahead.recordings(),
            });
            if let (Some(settling), Some(auto_save)) = (&settling, auto_save) {
                settling.save.store(auto_save(), Ordering::Release);
                locked(&settling.loaded)
                    .clone_from(&admitted.as_ref().map(|(campaign, _)| campaign.clone()));
                let asked = std::mem::take(&mut *locked(&control.set_aside));
                locked(&settling.requests).extend(asked);
                report_set_aside(settling, stage);
            }
            status_reads.live_read(Instant::now());
        }
        if error_path.exists() {
            detach.set()?;
            requested_detach = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if requested_detach && !stop_observed {
        stop_observed = true;
        stop_qpc = requested_stop_counter(control, &directory);
        stop_load = system_times();
    }
    ahead.promote();
    capture_ended.store(true, Ordering::Release);
    ahead.stop.store(true, Ordering::Release);
    for worker in closing {
        let _ = worker.join();
    }
    let packing = ahead.packing.clone();
    let join_began = Instant::now();
    let (mut ahead, localisation, unanswered) = finish_ahead(ahead, settling.as_deref());
    let mut decisions: BTreeMap<String, bool> = unanswered.into_iter().collect();
    let join_seconds = join_began.elapsed().as_secs_f64();
    if !process.handle.signaled()? {
        detach.set()?;
        let mut wait = CollectorWait::new(Instant::now(), DONE_STALL);
        while !done.handle.signaled()? && !process.handle.signaled()? {
            if let Some(end) = wait.ended(Instant::now(), collector_stamp(&directory)) {
                let timed_out = format!(
                    "detach timed out {}; collector may still be loaded",
                    end.describe(&directory)
                );
                decisions.extend(control.end_requests());
                let timed_out = with_lost_decisions(timed_out, &decisions);
                let ending = control.seal();
                let read = read_at_stop.as_ref().and_then(Option::as_deref);
                let discarded = match discard_target(ending.as_ref(), read) {
                    None => {
                        return Err(format!("{timed_out}; spool retained and not finalized"));
                    }
                    Some(Err(undiscarded)) => {
                        return Err(format!(
                            "{timed_out}; spool retained and not finalized, and nothing was discarded: {}",
                            undiscarded.reason()
                        ));
                    }
                    Some(Ok(discarded)) => discarded,
                };
                let besides = others_admitted(
                    admit.is_some().then_some(&admission.admitted),
                    Some(discarded),
                );
                let dropped = dropped_by_discard(
                    &directory,
                    target,
                    &ahead,
                    Some(discarded),
                    besides,
                    &mut Vec::new(),
                );
                drop(ahead);
                return Err(
                    match dropped.and_then(|(dropped, _)| discard_held(&directory, target, &dropped)) {
                        Ok(()) => format!(
                            "{timed_out}; the session is discarded: its recording is as it was before it, and its journal goes once the game exits"
                        ),
                        Err(error) => format!(
                            "{timed_out}; Discard is recorded but not carried out yet, and is finished when the session is next taken up: {error}"
                        ),
                    },
                );
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if let Some(summary) = step_summary(&directory, "detach_requested", "done") {
            println!("Collector detach {summary}");
        }
    }
    let process_exited = process.handle.signaled()?;
    let spool_final = process_exited || done.handle.signaled()?;
    let not_continued = NotContinued::read(&directory, target);
    let refusal_noted = NotContinued::noted(&directory);
    rerouted |= not_continued.as_ref().is_some_and(|refused| refused.new_file);
    HistoryRequest::retire_session(&directory, false, process_exited);
    print_status(&status_path);
    let ending = control.seal();
    requested_detach |= ending.is_some() || detach.handle.signaled()?;
    if requested_detach && !stop_observed {
        stop_qpc = requested_stop_counter(control, &directory);
        stop_load = system_times();
    }
    let detach_seconds = counter_seconds(stop_qpc, session.qpc_frequency);
    let settings = RecorderSettings::path();
    let naming = replay_io::Naming {
        localisation: localisation.as_deref(),
        settings: &settings,
        report: None,
    };
    if let Some(settling) = &settling {
        report_set_aside(settling, stage);
    }
    let current = in_progress(
        admitted.as_ref().map(|(campaign, _)| campaign.as_str()),
        read_at_stop.as_ref().map(Option::is_some),
        status_campaign(&status_path),
    );
    if read_at_stop == Some(None) && admitted.is_some() && current.is_none() {
        println!(
            "The campaign in progress could not be read when Stop was chosen, so Stop neither saves nor discards one."
        );
    }
    let _lock = finalization_lock(target)?;
    let mut outcome = terminal_outcome(
        &directory,
        session.id,
        session.process_start_time,
        requested_detach,
        process_exited,
        spool_final,
    );
    outcome.issues.extend(
        admission_failures
            .drain(..)
            .map(|error| format!("a load could not be admitted, so it is not published: {error}")),
    );
    decisions.extend(control.end_requests());
    let recorded_here = replay_io::written_campaigns(&directory)?;
    decisions.retain(|campaign, &mut discard| {
        let here = recorded_here.contains(campaign);
        if !here {
            settle_decision(output, target, campaign, discard, naming, settling.as_deref(), &mut outcome.issues);
        } else if discard {
            ahead.forget_save(campaign);
        }
        here
    });
    if let Some(settling) = &settling {
        report_set_aside(settling, stage);
    }
    for warning in &outcome.warnings {
        eprintln!("Collector warning: {warning}");
    }
    if let Some(witness) = &outcome.witness
        && let Err(error) = publish_failure_status(&directory, witness)
    {
        outcome
            .issues
            .push(format!("terminal status publication failed: {error}"));
    }
    if !outcome.recovery_allowed
        && let Err(error) = write_json(
            &directory.join("status.json"),
            &json!({
                "state":"incomplete","session":session.id,"partial":true,
                "capture_failed":outcome.capture_failed,"failure_code":null,"failed_hour":null,
                "drain_complete":outcome.drain_complete,"error":outcome.issues.join("; "),
            }),
        )
    {
        outcome
            .issues
            .push(format!("incomplete status publication failed: {error}"));
    }
    let discard = discard_target(ending.as_ref(), read_at_stop.flatten().as_deref());
    let discarding = discard.is_some();
    let discarded = discard.and_then(Result::ok);
    let undiscarded = discard.and_then(Result::err);
    let current = stopped_on(ending.as_ref(), discarding, discarded, current);
    let (dropped, others_keep) = match discarded {
        Some(discarded) => {
            let besides = others_admitted(
                admit.is_some().then_some(&admission.admitted),
                Some(discarded),
            );
            dropped_by_discard(
                &directory,
                target,
                &ahead,
                Some(discarded),
                besides,
                &mut outcome.issues,
            )?
        }
        None => (Vec::new(), false),
    };
    note_discards(&directory, target, &dropped)?;
    match game_facts.finish() {
        Ok(summary) => println!("Game facts: {summary}."),
        Err(error) => {
            println!("Game facts are not carried: {error}");
            outcome
                .warnings
                .push(format!("The recording carries no game facts: {error}"));
        }
    }
    if let Some(undiscarded) = undiscarded {
        println!("Nothing is discarded: {}.", undiscarded.reason());
    }
    if discarded.is_some() && others_keep {
        if let Some(current) = dropped.first() {
            println!("Discarding campaign {current} of this session.");
        }
        discard_dropped(&directory, target, &mut ahead, &dropped)?;
    } else if discarded.is_some() {
        if process_exited {
            println!("Game process exited; discarding this session.");
        } else {
            println!("Collector journal closed; discarding this session.");
        }
        discard_dropped(&directory, target, &mut ahead, &dropped)?;
        let (completed, result) = discarded_end(
            &directory,
            target,
            &outcome,
            requested_detach,
            current.as_deref(),
            CaptureOutcome {
                detach_requested: requested_detach,
                process_exited,
                rerouted,
                not_continued,
                ..CaptureOutcome::default()
            },
        );
        return finish_capture(
            &directory,
            target,
            &active,
            &session,
            &dll,
            process_exited,
            completed,
            result,
            stage,
            || None,
        );
    }
    if let Some(admit) = &admit_staged
        && outcome.recovery_allowed
        && let Err(error) = admission.check_journaled(&mut ahead, admit)
    {
        admission_failures.push(error);
    }
    outcome.issues.extend(
        admission_failures
            .into_iter()
            .map(|error| format!("a load could not be admitted, so it is not published: {error}")),
    );
    if process_exited {
        println!("Game process exited; recovering the flushed journal.");
    } else {
        println!("Collector journal closed; finalizing the committed prefix.");
    }
    let auto = auto_save.is_none_or(|auto_save| auto_save());
    let destination = |campaign: &str| {
        if let Some(decided) = decided_destination(&decisions, campaign) {
            decided
        } else if saved_at_end(
            campaign,
            current.as_deref(),
            auto,
            ending.is_some(),
            discarding,
        ) {
            replay_io::Destination::Recording
        } else if discarding && current.as_deref() == Some(campaign) {
            replay_io::Destination::Neither
        } else {
            replay_io::Destination::Unsaved
        }
    };
    let spooled = replay_io::written_campaigns(&directory)?;
    let admitted = admit.is_some().then_some(&admission.admitted);
    let recovery_allowed = outcome.recovery_allowed;
    let saving_now = |campaign: &str| {
        recovery_allowed
            && publishes(admitted, campaign)
            && destination(campaign) == replay_io::Destination::Recording
    };
    let mut waiting = Vec::new();
    for campaign in spooled.iter().filter(|campaign| {
        outcome.recovery_allowed
            && publishes(admitted, campaign)
            && destination(campaign) == replay_io::Destination::Unsaved
    }) {
        waiting.push((campaign.clone(), ahead.unsaved(campaign)));
    }
    let listed: Vec<_> = waiting
        .iter()
        .map(|(campaign, unsaved)| waiting_json(campaign, unsaved.as_ref()))
        .chain(
            spooled
                .iter()
                .filter(|campaign| saving_now(campaign))
                .map(|campaign| waiting_json(campaign, None)),
        )
        .collect();
    if !spooled.is_empty() {
        replay_io::write_session_end(
            &directory,
            target,
            WAITING_FILE,
            &json!({"target":target, "waiting":listed}),
        )?;
    }
    let (continued, blocked) = save_continued(
        output,
        target,
        &spooled,
        admitted,
        &|campaign| !refusal_noted && destination(campaign) == replay_io::Destination::Recording,
        naming,
    );
    outcome.issues.extend(blocked.values().cloned());
    if (nothing_recorded_is_ok || not_continued.is_some())
        && outcome.recovery_allowed
        && outcome.issues.is_empty()
        && outcome.witness.is_none()
        && spooled.is_empty()
    {
        if continued.is_empty() {
            println!("Nothing was recorded in this session.");
        }
        return finish_capture(
            &directory,
            target,
            &active,
            &session,
            &dll,
            process_exited,
            json!({
                "replays":continued,"nothing_recorded":continued.is_empty(),"cleanup_pending":not_continued.is_some(),
                "discarded_campaign":current.as_ref().filter(|_| discarding),
                "detach_requested":requested_detach,
                "drain_complete":outcome.drain_complete,"capture_failed":false,
                "partial":false,"issues":[],"warnings":outcome.warnings,
            }),
            Ok(CaptureOutcome {
                detach_requested: requested_detach,
                process_exited,
                replays: continued,
                discarded: discarded.is_some(),
                undiscarded,
                rerouted,
                not_continued,
                ..CaptureOutcome::default()
            }),
            stage,
            || None,
        );
    }
    let destination = |campaign: &str| {
        if blocked.contains_key(campaign) {
            replay_io::Destination::Neither
        } else {
            destination(campaign)
        }
    };
    let saving = |records| stage(Stage::Saving { records });
    let progress = FinalizationProgress::new(&directory, &saving);
    if spooled
        .iter()
        .any(|campaign| destination(campaign) == replay_io::Destination::Recording)
    {
        stage(Stage::Saving { records: 0 });
    }
    let finalize = || {
        replay_io::finalize_session_ahead(
            &directory,
            target,
            &|| {
                progress.advance();
                Ok(())
            },
            ahead,
            naming,
            &destination,
        )
    };
    let finalized_result = outcome.recovery_allowed.then(|| match &packing {
        Some(packing) => packing.run(finalize),
        None => finalize(),
    });
    let (mut finalized, omitted, unrenamed, failed, saved_campaigns) = match finalized_result {
        Some(Ok(done)) => {
            outcome.issues.extend(
                done.errors
                    .into_iter()
                    .map(|error| format!("replay finalization failed: {error}")),
            );
            (done.replays, done.omitted, done.unrenamed, done.failed_campaigns, done.saved_campaigns)
        }
        Some(Err(error)) => {
            outcome
                .issues
                .push(format!("replay finalization failed: {error}"));
            Default::default()
        }
        None => Default::default(),
    };
    finalized.extend(continued);
    for (campaign, _) in decisions.iter().filter(|(_, discard)| **discard) {
        if let Err(error) = discard_recording(output, target, campaign) {
            outcome.issues.push(format!("campaign {campaign} wasn’t discarded: {error}"));
        }
    }
    let waiting: Vec<(String, Value)> = spooled
        .iter()
        .filter(|campaign| {
            failed.contains(*campaign) || waiting.iter().any(|(set_aside, _)| set_aside == *campaign)
        })
        .filter_map(|campaign| Some((campaign.clone(), waits(target, campaign)?)))
        .collect();
    for campaign in &saved_campaigns {
        if let Err(error) = unlist_waiting_sessions(output, target, campaign, Some(&directory)) {
            eprintln!("Campaign {campaign} is saved, and still listed as waiting: {error}");
        }
    }
    if !waiting.is_empty() {
        print!(
            "{} campaign(s) wait to be saved in {}",
            waiting.len(),
            directory.display()
        );
        match auto_save {
            None => println!(
                "; `battleplan-cli dev finalize \"{}\" --out \"{}\"` saves them.",
                directory.display(),
                target.display()
            ),
            Some(_) => println!("."),
        }
    }
    drop(localisation);
    let completed = json!({
        "replays":finalized,
        "target":target,
        "waiting":waiting.iter().map(|(_, entry)| entry).collect::<Vec<_>>(),
        "discarded_campaign":current.as_ref().filter(|_| discarding),
        "omitted":omitted.iter().map(Omission::to_json).collect::<Vec<_>>(),
        "detach_requested":requested_detach,
        "drain_complete":outcome.drain_complete,
        "capture_failed":outcome.capture_failed,
        "failure_code":outcome.witness.as_ref().map(|_| "allocation_failed"),
        "failed_hour":outcome.witness.as_ref().and_then(|witness| witness.failed_hour),
        "partial":!outcome.issues.is_empty(),
        "issues":outcome.issues,
        "warnings":outcome.warnings,
    });
    let result = capture_result(
        &directory,
        &outcome,
        CaptureOutcome {
            detach_requested: requested_detach,
            process_exited,
            replays: finalized,
            discarded: discarded.is_some(),
            undiscarded,
            rerouted,
            not_continued,
            omitted,
            waiting: waiting.into_iter().map(|(campaign, _)| campaign).collect(),
            unrenamed,
            failure_report: None,
        },
    );
    finish_capture(
        &directory,
        target,
        &active,
        &session,
        &dll,
        process_exited,
        completed,
        result,
        stage,
        || {
            let seconds =
                |duration: Option<Duration>| duration.map(|duration| duration.as_secs_f64());
            let phases = packing
                .as_ref()
                .map(|packing| packing.timings())
                .unwrap_or([None; 5]);
            let diagnostics = json!({
                "save_ready": outcome.issues.is_empty(),
                "stop_to_save_ready_s": outcome.issues.is_empty().then(|| counter_seconds(stop_qpc, session.qpc_frequency)).flatten(),
                "detach_s": detach_seconds, "join_s": join_seconds,
                "drain_s": seconds(phases[0]), "pack_s": seconds(phases[1]),
                "write_s": seconds(phases[2]), "readback_s": seconds(phases[3]),
                "publication_s": seconds(phases[4]),
                "machine_cpu_busy_percent": system_busy(stop_load),
                "phase_accounting": "coordinator wall intervals after promotion; detach and join overlap packing; unobserved phases are null",
            });
            Some(diagnostics)
        },
    )
}

fn status_campaign(status_path: &Path) -> Option<String> {
    read_status(status_path)
        .and_then(|status| status["campaign"].as_str().map(str::to_owned))
        .filter(|campaign| replay_data::witness::is_campaign_uuid(campaign.as_bytes()))
}

fn others_admitted(admitted: Option<&replay_io::Admissions>, current: Option<&str>) -> bool {
    admitted.is_some_and(|admitted| {
        admitted
            .loads
            .keys()
            .any(|campaign| Some(campaign.as_str()) != current)
    })
}

fn dropped_by_discard(
    directory: &Path,
    target: &Path,
    live: &replay_io::Live,
    current: Option<&str>,
    others_admitted: bool,
    issues: &mut Vec<String>,
) -> Result<(Vec<String>, bool), String> {
    let spooled = replay_io::written_campaigns(directory)?;
    let others_keep =
        others_admitted || others_unsaved(directory, target, live, &spooled, current, issues);
    let dropped = if others_keep {
        current
            .filter(|current| spooled.iter().any(|spooled| spooled == current))
            .map(str::to_owned)
            .into_iter()
            .collect()
    } else {
        spooled
    };
    Ok((dropped, others_keep))
}

fn note_discards(directory: &Path, target: &Path, dropped: &[String]) -> Result<(), String> {
    for campaign in dropped {
        replay_io::note_discard(directory, target, campaign).map_err(|error| {
            format!("The discard couldn’t be recorded, so nothing was discarded: {error}")
        })?;
    }
    Ok(())
}

fn discard_dropped(
    directory: &Path,
    target: &Path,
    live: &mut replay_io::Live,
    dropped: &[String],
) -> Result<(), String> {
    for campaign in dropped {
        live.discard(directory, target, campaign, replay_io::Discarded::Session)
            .map_err(|error| {
                format!(
                    "campaign {campaign} is not discarded yet: {error}; the discard stands and is finished when the session is next taken up"
                )
            })?;
    }
    Ok(())
}

fn discard_held(directory: &Path, target: &Path, dropped: &[String]) -> Result<(), String> {
    let _lock = finalization_lock(target)?;
    note_discards(directory, target, dropped)?;
    replay_io::reconcile_session(directory, target)
}

fn in_progress(
    loaded: Option<&str>,
    stop_read: Option<bool>,
    written: Option<String>,
) -> Option<String> {
    match loaded {
        Some(loaded)
            if stop_read == Some(false)
                && written.as_deref().is_some_and(|written| written != loaded) =>
        {
            None
        }
        Some(loaded) => Some(loaded.to_owned()),
        None => written,
    }
}

fn stopped_on(ending: Option<&Stop>, discarding: bool, discarded: Option<&str>, current: Option<String>) -> Option<String> {
    match ending {
        _ if discarding => discarded.map(str::to_owned),
        Some(Stop::Save(Some(confirmed))) => Some(confirmed.clone()),
        _ => current,
    }
}

fn saved_at_end(
    campaign: &str,
    current: Option<&str>,
    auto_save: bool,
    stop: bool,
    discard: bool,
) -> bool {
    let in_progress = current == Some(campaign);
    !(discard && in_progress) && (auto_save || (stop && !discard && in_progress))
}

fn with_lost_decisions(timed_out: String, decisions: &BTreeMap<String, bool>) -> String {
    if decisions.is_empty() {
        return timed_out;
    }
    let lost: Vec<String> = decisions.iter().map(|(campaign, &discard)| format!("{} of campaign {campaign}", if discard { "Discard" } else { "Save" })).collect();
    format!("{timed_out}; not carried out, so choose again once the session is taken up: {}", lost.join(", "))
}

fn latest_choices(requests: Vec<(String, bool)>) -> Vec<(String, bool)> {
    let mut seen = BTreeSet::new();
    let mut latest: Vec<_> = requests.into_iter().rev().filter(|(campaign, _)| seen.insert(campaign.clone())).collect();
    latest.reverse();
    latest
}

fn requeue(settling: &Settling, campaign: String, discard: bool) {
    let mut requests = locked(&settling.requests);
    if !requests.iter().any(|(asked, _)| *asked == campaign) {
        requests.insert(0, (campaign, discard));
    }
}

fn finish_ahead(
    ahead: FinalizingAhead,
    settling: Option<&Settling>,
) -> (replay_io::Live, Option<Arc<Localisation>>, Vec<(String, bool)>) {
    let (live, localisation) = ahead.finish();
    let unanswered = settling.map(|settling| std::mem::take(&mut *locked(&settling.requests))).unwrap_or_default();
    (live, localisation, unanswered)
}

fn decided_destination(decisions: &BTreeMap<String, bool>, campaign: &str) -> Option<replay_io::Destination> {
    decisions.get(campaign).map(|&discard| if discard { replay_io::Destination::Unsaved } else { replay_io::Destination::Recording })
}

fn settle_decision(root: &Path, target: &Path, campaign: &str, discard: bool, naming: replay_io::Naming<'_>, settling: Option<&Settling>, issues: &mut Vec<String>) {
    let settled = if discard {
        discard_recording(root, target, campaign).map(|()| SetAside::Discarded(campaign.to_owned()))
    } else {
        save_recording(root, target, campaign, naming).map(|saved| SetAside::Saved(campaign.to_owned(), Some(saved)))
    };
    let done = settled.unwrap_or_else(|error| SetAside::Failed(campaign.to_owned(), error));
    match settling {
        Some(settling) => locked(&settling.done).push(done),
        None => {
            if let SetAside::Failed(campaign, error) = done {
                issues.push(format!("campaign {campaign}: {error}"));
            }
        }
    }
}

fn report_set_aside(settling: &Settling, stage: &dyn Fn(Stage<'_>)) {
    let waiting = locked(&settling.waiting).take();
    let done = std::mem::take(&mut *locked(&settling.done));
    if waiting.is_some() || !done.is_empty() {
        stage(Stage::SetAside {
            waiting: waiting.as_deref(),
            done: &done,
        });
    }
}

fn remove_active(active: &Path, directory: &Path) -> Result<(), String> {
    if fs::read(active)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .is_some_and(|value| names_session(&value, directory))
    {
        fs::remove_file(active).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn discard_session(directory: &Path) -> Result<(), String> {
    read_status(&directory.join("completed.json"))
        .ok_or("discarded session has no readable completion record")?;
    for entry in fs::read_dir(directory).map_err(|error| failure_text(directory, error))? {
        let entry = entry.map_err(|error| failure_text(directory, error))?;
        if entry.file_name() == "completed.json" || entry.file_name() == "completion.lock" {
            continue;
        }
        let path = entry.path();
        let removed = if entry
            .file_type()
            .map_err(|error| failure_text(&path, error))?
            .is_dir()
        {
            fs::remove_dir_all(&path)
        } else {
            fs::remove_file(&path)
        };
        match removed {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            removed => removed.map_err(|error| format!("discard {}: {error}", path.display()))?,
        }
    }
    {
        let _lock = completion_lock(directory)?;
        let path = directory.join("completed.json");
        let mut completed =
            read_status(&path).ok_or("discarded session has no readable completion record")?;
        completed["cleanup_pending"] = json!(false);
        write_json(&path, &completed)?;
    }
    let _ = fs::remove_file(directory.join("completion.lock"));
    Ok(())
}

fn failure_text(path: &Path, error: impl std::fmt::Display) -> String {
    format!("{}: {error}", path.display())
}

fn session_discarded(directory: &Path) -> bool {
    read_status(&directory.join("completed.json")).is_some_and(|value| value["discarded"] == true)
}

fn content_loaded(session: &Path) -> Option<Option<replay_recording::identity::Loaded>> {
    use replay_recording::identity::{Loaded, Roster};
    let content = read_status(&session.join("content.json"))?;
    let verification = &content["verification"];
    let ids = |key: &str| -> Vec<String> {
        verification[key].as_array().into_iter().flatten().filter_map(|id| id.as_str().map(str::to_owned)).collect()
    };
    let roster = |kind: &str| Roster { dlc: ids(&format!("{kind}_dlc")), mods: ids(&format!("{kind}_mods")) };
    match verification["state"].as_str()? {
        "partial" => Some(Some(Loaded { unproven: roster("unproven"), absent: roster("absent"), order: roster("order"), shadowed: Roster::default() })),
        "unchecked" => None,
        _ => Some(None),
    }
}

const NO_CONTENT_VERDICT: &str = "the collector's verdict on the loaded content is not available, so countries are named by tag";

fn naming_layers(layers: &content_reader_layers::ResolvedLayers, session: &Path, waiting: impl Fn() -> bool) -> Result<content_reader_layers::ResolvedLayers, String> {
    loop {
        match content_loaded(session) {
            Some(Some(loaded)) => {
                return layers
                    .as_loaded(&loaded)
                    .map_err(|error| format!("the content cannot be resolved as the game loaded it: {error}"));
            }
            Some(None) => return Ok(layers.clone()),
            None if !waiting() => return Err(NO_CONTENT_VERDICT.to_owned()),
            None => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}

fn read_status(path: &Path) -> Option<Value> {
    let value = history_requests::open_shared(path)
        .and_then(std::io::read_to_string)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok());
    value
}

#[derive(Debug)]
struct TerminalOutcome {
    session: u64,
    drain_complete: Option<bool>,
    issues: Vec<String>,
    warnings: Vec<String>,
    witness: Option<TerminalWitness>,
    recovery_allowed: bool,
    capture_failed: bool,
}

fn classify_terminal(
    session: u64,
    requested_detach: bool,
    process_exited: bool,
    status: Option<&Value>,
    error_file: Option<&str>,
) -> TerminalOutcome {
    let mut outcome = TerminalOutcome {
        session,
        drain_complete: None,
        issues: Vec::new(),
        warnings: Vec::new(),
        witness: None,
        recovery_allowed: true,
        capture_failed: status.is_some_and(|status| status["capture_failed"] == true),
    };
    let mut issue = |reason: String| {
        if !outcome.issues.contains(&reason) {
            outcome.issues.push(reason);
        }
    };
    if let Some(error) = error_file.filter(|error| !error.trim().is_empty()) {
        issue(format!("collector terminal error: {}", error.trim()));
    }
    if let Some(status) = status {
        for warning in [
            status["warning"].as_str(),
            status["last_error"].as_str(),
            status["restoration_error"].as_str(),
        ]
        .into_iter()
        .flatten()
        .filter(|warning| !warning.trim().is_empty())
        {
            if !outcome.warnings.iter().any(|previous| previous == warning) {
                outcome.warnings.push(warning.to_owned());
            }
        }
        if let Some(truncated) = status["truncated_hours"].as_u64().filter(|&hours| hours > 0) {
            const SHOWN: usize = 5;
            let mut tables: Vec<(u64, &str)> = status["truncated_table_hours"]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(table, hours)| Some((hours.as_u64()?, table.as_str())))
                .collect();
            tables.sort_by_key(|&(hours, table)| (std::cmp::Reverse(hours), table));
            let mut named: Vec<String> = tables
                .iter()
                .take(SHOWN)
                .map(|(hours, table)| format!("{table} in {hours}"))
                .collect();
            if tables.len() > SHOWN {
                named.push(format!("and {} more", tables.len() - SHOWN));
            }
            let named = if named.is_empty() {
                String::new()
            } else {
                format!(": {}", named.join(", "))
            };
            outcome.warnings.push(format!(
                "{truncated} of {} recorded hours have a table the collector could not read whole{named}; the recording marks those tables as truncated, or at a keyframe unavailable, at those hours",
                status["hours"].as_u64().unwrap_or(0)
            ));
        }
        let captures = ["columnar", "columnar_finished"]
            .into_iter()
            .filter_map(|list| status["spool_work"][list].as_array())
            .flatten();
        for capture in captures {
            let failures = capture["failures"].as_u64().unwrap_or(0);
            if failures == 0 {
                continue;
            }
            let reason = capture["stopped"].as_str().unwrap_or("no reason recorded");
            let lost = capture["lost_hours"].as_u64().unwrap_or(0);
            issue(format!(
                "native capture failed {failures} time(s), last at {reason}; its lost hours are gaps ({lost} \
                 the rows hold), and each failure began a new capture"
            ));
        }
        let correct_session = status["session"].as_u64() == Some(session);
        if !correct_session {
            let reason =
                "collector terminal status has a missing or different session id".to_owned();
            if requested_detach || !process_exited {
                issue(reason);
            } else {
                outcome.warnings.push(reason);
            }
        }
        if let Some(error) = status["error"]
            .as_str()
            .filter(|error| !error.trim().is_empty())
        {
            issue(format!("collector terminal error: {}", error.trim()));
        }
        if matches!(
            status["state"].as_str(),
            Some("detached" | "pinned" | "capture_failed")
        ) && correct_session
        {
            outcome.drain_complete = status["drain_complete"].as_bool();
            if outcome.drain_complete == Some(false) {
                issue("collector final queue drain or spool sync was incomplete".into());
            }
        }
    }
    if requested_detach && outcome.drain_complete != Some(true) {
        issue(if process_exited {
            "game exited after detach was requested without confirmation of a completed collector drain".into()
        } else {
            "collector ended without confirming a completed final queue drain and spool sync".into()
        });
    }
    outcome
}

fn others_unsaved(
    directory: &Path,
    target: &Path,
    live: &replay_io::Live,
    written: &[String],
    current: Option<&str>,
    issues: &mut Vec<String>,
) -> bool {
    let journaled = replay_io::journal_campaigns(directory).unwrap_or_else(|_| written.to_vec());
    let mut unsaved = false;
    for campaign in written
        .iter()
        .filter(|campaign| Some(campaign.as_str()) != current)
    {
        if journaled.contains(campaign) || live.unsaved(campaign).is_some() {
            unsaved = true;
            continue;
        }
        match replay_io::unsaved(target, campaign) {
            Ok(held) => unsaved |= held.is_some(),
            Err(error) => {
                unsaved = true;
                issues.push(format!(
                    "campaign {campaign}'s unsaved hours could not be read, so it is kept: {error}"
                ));
            }
        }
    }
    unsaved
}

fn terminal_outcome(
    directory: &Path,
    session: u64,
    process_start_time: u64,
    requested_detach: bool,
    process_exited: bool,
    spool_final: bool,
) -> TerminalOutcome {
    let mut status_read_issues = Vec::new();
    let mut error_read_issues = Vec::new();
    let status_path = directory.join("status.json");
    let mut status = match fs::read(&status_path) {
        Ok(bytes) => match serde_json::from_slice::<Value>(&bytes) {
            Ok(status) => Some(status),
            Err(error) => {
                status_read_issues.push(format!(
                    "cannot parse terminal status {}: {error}",
                    status_path.display()
                ));
                None
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            status_read_issues.push(format!(
                "cannot read terminal status {}: {error}",
                status_path.display()
            ));
            None
        }
    };
    let witness = replay_io::read_failure_witness(directory).and_then(|witness| {
        if witness.as_ref().is_some_and(|witness| {
            witness.session != session || witness.process_start_time != process_start_time
        }) {
            Err("collector failure witness belongs to a different process session".into())
        } else {
            Ok(witness)
        }
    });
    if let Ok(Some(witness)) = &witness {
        status = Some(failure_status(status, witness));
    }
    if let Some(status) = &mut status
        && let Some(error) = status["error"]
            .as_str()
            .map(|error| collector_error(directory, error))
    {
        status["error"] = json!(error);
    }
    let error_path = directory.join("bin/collector.error.txt");
    let error_file = match fs::read_to_string(&error_path) {
        Ok(error) => Some(collector_error(directory, &error)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            error_read_issues.push(format!(
                "cannot read collector terminal error {}: {error}",
                error_path.display()
            ));
            None
        }
    };
    let mut outcome = classify_terminal(
        session,
        requested_detach,
        process_exited,
        status.as_ref(),
        error_file.as_deref(),
    );
    if requested_detach || !process_exited {
        outcome.issues.extend(status_read_issues);
    } else {
        outcome.warnings.extend(status_read_issues);
    }
    outcome.issues.extend(error_read_issues);
    match witness {
        Ok(Some(witness)) => outcome.witness = Some(witness),
        Ok(None) => {
            if status
                .as_ref()
                .is_some_and(|status| status["capture_failed"] == true)
            {
                outcome.issues.push("collector capture failed without a valid terminal witness; spool retained and not finalized".into());
                outcome.recovery_allowed = false;
            } else if requested_detach && outcome.drain_complete != Some(true) && !spool_final {
                outcome.recovery_allowed = false;
            }
        }
        Err(error) => {
            outcome.issues.push(format!(
                "invalid collector failure witness: {error}; spool retained and not finalized"
            ));
            outcome.recovery_allowed = false;
        }
    }
    outcome
}

fn create_failure_witness(
    directory: &Path,
    session: u64,
    process_start_time: u64,
) -> Result<(), String> {
    use std::io::Write;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(directory.join(WITNESS_FILE_NAME))
        .map_err(|error| error.to_string())?;
    file.write_all(&TerminalWitness::prepared(session, process_start_time))
        .and_then(|_| file.sync_all())
        .map_err(|error| error.to_string())
}

fn failure_status(status: Option<Value>, witness: &TerminalWitness) -> Value {
    let mut status = status
        .filter(|status| status.is_object() && status["session"].as_u64() == Some(witness.session))
        .unwrap_or_else(|| json!({}));
    status["state"] = json!("capture_failed");
    status["session"] = json!(witness.session);
    status["drain_complete"] = json!(witness.drain_complete);
    status["capture_failed"] = json!(true);
    status["failure_code"] = json!("allocation_failed");
    status["failure_phase"] = json!(witness.phase);
    status["failure_detail"] = json!(witness.code);
    status["failed_hour"] = json!(witness.failed_hour);
    status["partial"] = json!(true);
    status["error"] = json!("collector allocation failed");
    status
}

fn publish_failure_status(directory: &Path, witness: &TerminalWitness) -> Result<(), String> {
    let path = directory.join("status.json");
    let previous = fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    let mut status = failure_status(previous, witness);
    if let Ok(bytes) = fs::read(directory.join("collector-failure-detail.json"))
        && let Ok(detail) = serde_json::from_slice::<Value>(&bytes)
        && detail["session"].as_u64() == Some(witness.session)
        && detail["process_start_time"].as_u64() == Some(witness.process_start_time)
        && detail["family"].is_string()
        && detail["requested_bytes"].is_u64()
    {
        status["allocation_family"] = detail["family"].clone();
        status["allocation_requested_bytes"] = detail["requested_bytes"].clone();
    }
    write_json(&path, &status)
}

fn live_failure(
    directory: &Path,
    session: u64,
    process_start: u64,
) -> Result<Option<TerminalWitness>, String> {
    let Ok(Some(witness)) = replay_io::read_failure_witness(directory) else {
        return Ok(None);
    };
    if witness.session != session || witness.process_start_time != process_start {
        return Err(
            "collector failure witness belongs to a different process session; spool retained"
                .into(),
        );
    }
    Ok(Some(witness))
}

fn refuse_failed_refresh(directory: &Path, active: &Value) -> Result<(), String> {
    let process_start = active["process_start_time"]
        .as_u64()
        .ok_or("active recorder has no process start time")?;
    let session = active["session_id"].as_u64().unwrap_or(process_start);
    if let Some(witness) = live_failure(directory, session, process_start)? {
        publish_failure_status(directory, &witness)?;
        return Err(format!(
            "collector capture failed at hour {:?} (phase {}, code {}); refresh unavailable; detach recovers the committed prefix",
            witness.failed_hour, witness.phase, witness.code
        ));
    }
    Ok(())
}

fn completed_detach(value: &Value) -> Result<bool, String> {
    let partial = value["partial"]
        .as_bool()
        .ok_or("completion has no partial outcome")?;
    let issues = value["issues"]
        .as_array()
        .ok_or("completion has no issue list")?;
    let issues: Vec<_> = issues
        .iter()
        .map(|issue| issue.as_str().ok_or("completion issue is not text"))
        .collect::<Result<_, _>>()?;
    if partial || !issues.is_empty() {
        return Err(format!(
            "recording completion is partial: {}",
            if issues.is_empty() {
                "no completion details were recorded".into()
            } else {
                issues.join("; ")
            }
        ));
    }
    let requested = value["detach_requested"]
        .as_bool()
        .ok_or("completion has no detach-request outcome")?;
    let detached = value["detached"]
        .as_bool()
        .ok_or("completion has no detached outcome")?;
    let exited = value["process_exited"]
        .as_bool()
        .ok_or("completion has no process-exit outcome")?;
    if (requested || detached) && value["drain_complete"].as_bool() != Some(true) {
        return Err("requested detach has no completed collector drain".into());
    }
    if !detached && !exited {
        return Err("recording finalized, but collector unload is unconfirmed; quit the game before recording again".into());
    }
    Ok(detached)
}

fn request_refresh(output: &Path) -> Result<(), String> {
    request_refresh_with(output, |_, published| {
        if published.elapsed() >= Duration::from_secs(30) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
        true
    })
}

fn request_refresh_with(
    output: &Path,
    mut wait: impl FnMut(&Path, Instant) -> bool,
) -> Result<(), String> {
    let active: Value = serde_json::from_slice(
        &fs::read(output.join("active.json"))
            .map_err(|e| format!("no active recorder here: {e}"))?,
    )
    .map_err(|e| e.to_string())?;
    let session_dir = PathBuf::from(
        active["session_dir"]
            .as_str()
            .ok_or("active recorder has no session directory")?,
    );
    refuse_failed_refresh(&session_dir, &active)?;
    let token = format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_nanos()
    );
    let folder = session_dir.join("refresh-requests");
    fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let ack = folder.join(format!("{token}.ack"));
    let request = folder.join(format!("{token}.request"));
    let temporary = folder.join(format!("{token}.tmp"));
    fs::write(&temporary, &token).map_err(|e| e.to_string())?;
    if let Err(error) = fs::rename(&temporary, &request) {
        let _ = fs::remove_file(&temporary);
        return Err(error.to_string());
    }
    let published = Instant::now();
    let withdraw = || {
        let _ = fs::remove_file(&request);
        let _ = fs::remove_file(&ack);
    };
    loop {
        if let Err(error) = refuse_failed_refresh(&session_dir, &active) {
            withdraw();
            return Err(error);
        }
        if fs::read_to_string(&ack).is_ok_and(|text| text.trim() == token) {
            withdraw();
            println!("Full refresh requested: the next hour's sample reads every scheduled table, taken as the following hourly update is entered.");
            return Ok(());
        }
        if !wait(&request, published) {
            withdraw();
            return Err("the collector did not acknowledge the refresh request".into());
        }
    }
}

fn signal_detach_request(
    session: &Path,
    counter: Option<u64>,
    signal: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let written = counter
        .ok_or_else(|| "performance counter unavailable".to_owned())
        .and_then(|qpc| {
            fs::write(session.join("stop.request"), qpc.to_string())
                .map_err(|error| error.to_string())
        });
    if let Err(error) = written {
        eprintln!("Stop-to-save-ready timing unavailable; detach will still be requested: {error}");
    }
    signal()
}

fn request_detach(output: &Path) -> Result<(), String> {
    let active: Value = serde_json::from_slice(
        &fs::read(output.join("active.json"))
            .map_err(|e| format!("no active recorder here: {e}"))?,
    )
    .map_err(|e| e.to_string())?;
    let name = active["detach_event"]
        .as_str()
        .ok_or("active recorder has no detach event")?;
    let session_dir = PathBuf::from(
        active["session_dir"]
            .as_str()
            .ok_or("active recorder has no session directory")?,
    );
    let recorder_pid = active["recorder_pid"]
        .as_u64()
        .and_then(|pid| u32::try_from(pid).ok())
        .ok_or("active recorder has no valid recorder pid")?;
    let recorder = Process::open(recorder_pid, false)
        .map_err(|error| format!("recording controller unavailable: {error}"))?;
    signal_detach_request(&session_dir, performance_counter(), || {
        Event::open(name)?.set()
    })?;
    println!("Detach requested. Waiting for recorder finalization.");
    let mut watch = ProgressWatch::new(Instant::now());
    while !session_dir.join("completed.json").exists() {
        if recorder.handle.signaled()? {
            if session_dir.join("completed.json").exists() {
                break;
            }
            return Err(
                "recording controller exited before detach/finalization completed; spool retained"
                    .into(),
            );
        }
        if watch.stalled(
            Instant::now(),
            progress_stamp(&session_dir, recorder_activity(&recorder)),
        ) {
            return Err("detach/finalization stopped making progress; inspect the recorder console and retained spool".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let mut completed: Value = serde_json::from_slice(
        &fs::read(session_dir.join("completed.json")).map_err(|error| error.to_string())?,
    )
    .map_err(|error| error.to_string())?;
    if completed["unload_pending"] == true
        && completed["partial"] == false
        && completed["issues"].as_array().is_some_and(Vec::is_empty)
    {
        let observation = UnloadObservation {
            directory: session_dir.clone(),
            dll: PathBuf::from(
                active["dll"]
                    .as_str()
                    .ok_or("active recorder has no collector path")?,
            ),
            pid: active["game_pid"]
                .as_u64()
                .and_then(|pid| u32::try_from(pid).ok())
                .ok_or("active recorder has no valid game pid")?,
            process_start: active["process_start_time"]
                .as_u64()
                .ok_or("active recorder has no game start time")?,
            process_exited: false,
        };
        refresh_unload_completion(&session_dir, observation.observe())?;
        completed = read_status(&session_dir.join("completed.json"))
            .ok_or("saved session has no readable completion record")?;
    }
    if completed_detach(&completed)? {
        println!("Detached and finalized: {}", session_dir.display());
    } else {
        println!(
            "Game exited and replay finalized: {}",
            session_dir.display()
        );
    }
    Ok(())
}

const DETACH_STALL_TIMEOUT: Duration = DONE_STALL;
struct ProgressWatch {
    work: StampWatch<(
        Option<SystemTime>,
        Option<SystemTime>,
        Option<u64>,
        Option<u64>,
    )>,
    activity: Option<(u64, u64, u64)>,
    last_activity: Instant,
}
impl ProgressWatch {
    fn new(now: Instant) -> Self {
        Self {
            work: StampWatch::new(now),
            activity: None,
            last_activity: now,
        }
    }
    fn stalled(&mut self, now: Instant, stamp: ProgressStamp) -> bool {
        let previous = self.work.stamp;
        let advanced =
            |next: Option<SystemTime>, old: Option<SystemTime>| next.is_some() && next != old;
        let changed = advanced(stamp.collector, previous.0)
            || advanced(stamp.finalization, previous.1)
            || stamp
                .work
                .is_some_and(|work| previous.2.is_none_or(|old| work > old))
            || stamp
                .passes
                .is_some_and(|work| previous.3.is_none_or(|old| work > old));
        if changed {
            self.work.last_progress = now;
            self.last_activity = now;
        }
        self.work.stamp = (
            stamp.collector.or(previous.0),
            stamp.finalization.or(previous.1),
            stamp.work.or(previous.2),
            stamp.passes.or(previous.3),
        );
        if stamp.activity.is_some() && stamp.activity != self.activity {
            self.last_activity = now;
        }
        self.activity = stamp.activity;
        let quiet = now.duration_since(self.work.last_progress);
        quiet >= self.work.stall
            && (now.duration_since(self.last_activity) >= self.work.stall
                || quiet >= Duration::from_secs(10 * 60))
    }
}
#[derive(Default, PartialEq, Eq, Clone, Copy)]
struct ProgressStamp {
    collector: Option<SystemTime>,
    finalization: Option<SystemTime>,
    work: Option<u64>,
    passes: Option<u64>,
    activity: Option<(u64, u64, u64)>,
}
struct StampWatch<S> {
    last_progress: Instant,
    stamp: S,
    stall: Duration,
}
impl<S: Default + PartialEq> StampWatch<S> {
    fn new(now: Instant) -> Self {
        Self::with_stall(now, DETACH_STALL_TIMEOUT)
    }
    fn with_stall(now: Instant, stall: Duration) -> Self {
        Self {
            last_progress: now,
            stamp: S::default(),
            stall,
        }
    }
    fn stalled(&mut self, now: Instant, stamp: S) -> bool {
        if stamp != self.stamp {
            self.stamp = stamp;
            self.last_progress = now;
        }
        now.duration_since(self.last_progress) >= self.stall
    }
}
fn recorder_activity(recorder: &Process) -> Option<(u64, u64, u64)> {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::Threading::{GetProcessIoCounters, GetProcessTimes, IO_COUNTERS},
    };
    let mut times = [FILETIME::default(); 4];
    let [creation, exit, kernel, user] = &mut times;
    let mut io = IO_COUNTERS::default();
    if unsafe { GetProcessTimes(recorder.handle.0, creation, exit, kernel, user) } == 0
        || unsafe { GetProcessIoCounters(recorder.handle.0, &raw mut io) } == 0
    {
        return None;
    }
    let ticks =
        |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    Some((
        ticks(*kernel).saturating_add(ticks(*user)),
        io.ReadTransferCount,
        io.WriteTransferCount,
    ))
}

fn progress_stamp(directory: &Path, activity: Option<(u64, u64, u64)>) -> ProgressStamp {
    let metadata = |name| {
        history_requests::open_shared(&directory.join(name))
            .ok()?
            .metadata()
            .ok()
    };
    let modified = |name| metadata(name).and_then(|metadata| metadata.modified().ok());
    let finalization = modified("finalization-progress.json");
    let work = metadata("finalization-work").map(|metadata| metadata.len());
    let finalizing = finalization.is_some()
        || work.is_some()
        || directory.join("history-requests/detached").exists();
    ProgressStamp {
        collector: if finalizing {
            None
        } else {
            modified("status.json").max(modified(COLLECTOR_PROGRESS))
        },
        finalization,
        work,
        passes: metadata("finalization-pass-work").map(|metadata| metadata.len()),
        activity: if finalizing { activity } else { None },
    }
}

const COLLECTOR_PROGRESS: &str = "progress";
const READY_STALL: Duration = Duration::from_secs(180);
const LOAD_POLL: Duration = Duration::from_millis(100);
pub(crate) const LEFT_WHILE_CHECKING: &str = "game exited while content identity was being gathered";
pub(crate) const LEFT_BEFORE_A_CAMPAIGN: &str = "game exited before a campaign was loaded";

fn wait_for_loaded_campaign(process: &Process, control: &Control) -> Result<bool, String> {
    let base = process.image_base()?;
    crate::game_sites::locate(&process.path, base)?;
    let memory = ProcessMemory(&process.handle);
    let mut announced = false;
    loop {
        if process.handle.signaled()? {
            return Err(LEFT_BEFORE_A_CAMPAIGN.into());
        }
        if control.stopping() {
            return Ok(false);
        }
        if crate::clock::campaign_loaded(&memory, base) {
            return Ok(true);
        }
        if !announced {
            println!("Waiting for a campaign to load before attaching.");
            announced = true;
        }
        std::thread::sleep(LOAD_POLL);
    }
}
const DONE_STALL: Duration = Duration::from_secs(180);
const COLLECTOR_WAIT_CAP: Duration = Duration::from_secs(15 * 60);

type CollectorStamp = (Option<u64>, Option<SystemTime>);

fn collector_stamp(directory: &Path) -> CollectorStamp {
    (
        fs::metadata(directory.join(COLLECTOR_PROGRESS))
            .ok()
            .map(|metadata| metadata.len()),
        fs::metadata(directory.join("status.json"))
            .ok()
            .and_then(|metadata| metadata.modified().ok()),
    )
}

struct CollectorWait {
    started: Instant,
    watch: StampWatch<CollectorStamp>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WaitEnd {
    Stalled(Duration),
    Capped,
}

impl WaitEnd {
    fn describe(self, directory: &Path) -> String {
        let step = fs::read_to_string(directory.join(COLLECTOR_PROGRESS))
            .ok()
            .and_then(|text| last_step(&text))
            .unwrap_or_else(|| "none recorded".into());
        match self {
            Self::Stalled(stall) => format!(
                "after {} s without collector progress (last step: {step})",
                stall.as_secs()
            ),
            Self::Capped => format!(
                "after the {} s cap (last step: {step})",
                COLLECTOR_WAIT_CAP.as_secs()
            ),
        }
    }
}

impl CollectorWait {
    fn new(now: Instant, stall: Duration) -> Self {
        Self {
            started: now,
            watch: StampWatch::with_stall(now, stall),
        }
    }

    fn ended(&mut self, now: Instant, stamp: CollectorStamp) -> Option<WaitEnd> {
        if self.watch.stalled(now, stamp) {
            Some(WaitEnd::Stalled(self.watch.stall))
        } else if now.duration_since(self.started) >= COLLECTOR_WAIT_CAP {
            Some(WaitEnd::Capped)
        } else {
            None
        }
    }
}

fn steps(text: &str) -> impl Iterator<Item = (u64, &str)> {
    text.lines().filter_map(|line| {
        let (millis, step) = line.split_once(' ')?;
        Some((millis.parse().ok()?, step))
    })
}

fn last_step(text: &str) -> Option<String> {
    let (millis, step) = steps(text).last()?;
    Some(format!("{step} at {:.1} s", millis as f64 / 1000.0))
}

fn steps_between(text: &str, from: &str, to: &str) -> Option<String> {
    let all: Vec<(u64, &str)> = steps(text).collect();
    let first = all.iter().rposition(|(_, step)| *step == from)?;
    let last = first + all[first..].iter().position(|(_, step)| *step == to)?;
    let span = &all[first..=last];
    let mut durations: Vec<(u64, &str)> = span
        .windows(2)
        .map(|pair| (pair[1].0.saturating_sub(pair[0].0), pair[1].1))
        .collect();
    durations.sort_by_key(|&(millis, _)| std::cmp::Reverse(millis));
    let slowest: Vec<String> = durations
        .iter()
        .take(5)
        .map(|(millis, step)| format!("{step} {:.1} s", *millis as f64 / 1000.0))
        .collect();
    Some(format!(
        "took {:.1} s; slowest steps: {}",
        (span[span.len() - 1].0 - span[0].0) as f64 / 1000.0,
        slowest.join(", ")
    ))
}

fn step_summary(directory: &Path, from: &str, to: &str) -> Option<String> {
    steps_between(
        &fs::read_to_string(directory.join(COLLECTOR_PROGRESS)).ok()?,
        from,
        to,
    )
}

#[derive(Default)]
struct ProgressClock;

impl ProgressClock {
    #[inline]
    fn now(&self) -> Instant {
        self.fixed().unwrap_or_else(Instant::now)
    }

    #[inline]
    fn fixed(&self) -> Option<Instant> {
        None
    }
}

struct FinalizationProgress<'a> {
    directory: &'a Path,
    observe: &'a dyn Fn(u64),
    records: Cell<u64>,
    clock: ProgressClock,
    last_write: Cell<Instant>,
    warned: Cell<bool>,
    work_warned: Cell<bool>,
}
impl<'a> FinalizationProgress<'a> {
    fn new(directory: &'a Path, observe: &'a dyn Fn(u64)) -> Self {
        let progress = Self {
            directory,
            observe,
            records: Cell::new(0),
            clock: ProgressClock::default(),
            last_write: Cell::new(Instant::now()),
            warned: Cell::new(false),
            work_warned: Cell::new(false),
        };
        progress.publish();
        progress
    }
    fn advance(&self) {
        self.records.set(self.records.get().saturating_add(1));
        let now = self.clock.now();
        if now.duration_since(self.last_write.get()) >= Duration::from_secs(1) {
            self.last_write.set(now);
            self.publish();
            (self.observe)(self.records.get());
        }
    }
    fn publish(&self) {
        let work = self.directory.join("finalization-work");
        if let Err(error) = progress_io::work(&work, self.records.get())
            && !self.work_warned.replace(true)
        {
            eprintln!(
                "Finalization work signal unavailable at {}: {error}; the detach watch also follows recorder CPU and I/O.",
                work.display()
            );
        }
        let path = self.directory.join("finalization-progress.json");
        if let Err(error) = progress_io::publish(
            &path,
            &json!({"recorder_pid": std::process::id(), "records": self.records.get()}),
        ) && !self.warned.replace(true)
        {
            eprintln!(
                "Finalization progress unavailable at {}: {error}; replay finalization continues with the independent work signal.",
                path.display()
            );
        }
    }
}

fn scripted_map_capture(content: &GatheredContent) -> Result<Value, String> {
    match scripted_map_demand::read(&content.layers, &content.language) {
        Ok(demand) => Ok(demand),
        Err(error) if !content.withheld.is_empty() => {
            println!("Scripted map modes are captured in full, since a withheld mod keeps what they need from being read: {error}");
            Ok(json!({"victory_point": true, "sharing_roster": true, "all_controllers": true, "controller_states": []}))
        }
        Err(error) => Err(format!("scripted map capture demand: {error}")),
    }
}

fn order_notes(content: &GatheredContent) -> Value {
    let withheld = content.withheld.iter().map(|(index, reason)| {
        let layer = &content.layers.layers[*index];
        json!({
            "text": format!("mod {} is recorded without its game facts: {reason}", layer.display_name().unwrap_or(&layer.id)),
            "mods": [layer.id],
        })
    });
    content
        .order_notes
        .iter()
        .map(|note| match &note.layers {
            None => json!({"text": note.text, "whole": true}),
            Some(layers) => json!({"text": note.text, "dlc": layers.dlc, "mods": layers.mods}),
        })
        .chain(withheld)
        .collect()
}

fn mount_layers(content: &GatheredContent) -> Value {
    use content_reader_layers::content::MountLayer;
    content
        .mount_layers
        .iter()
        .map(|layer| match layer {
            Some(MountLayer::Dlc(id)) => json!({"dlc": id}),
            Some(MountLayer::Mod(id)) => json!({"mod": id}),
            None => Value::Null,
        })
        .collect()
}

const CONTENT_REFUSED: &str = "content verification failed";

fn collector_error(directory: &Path, error: &str) -> String {
    let error = error.trim();
    if error != CONTENT_REFUSED {
        return error.to_owned();
    }
    let content = read_status(&directory.join("content.json"));
    let Some(reason) = content
        .as_ref()
        .and_then(|content| content["verification"]["reason"].as_str())
    else {
        return format!("{CONTENT_REFUSED}; the reason could not be read");
    };
    let mut text = format!("{CONTENT_REFUSED}: {reason}");
    if let Some(difference) = content
        .as_ref()
        .map(|content| &content["mount_difference"])
        .filter(|difference| difference.is_object())
    {
        let folder = |key: &str| difference[key].as_str().unwrap_or("no folder").to_owned();
        let mount = difference["mount"]
            .as_u64()
            .map_or_else(|| "a mount".to_owned(), |mount| format!("mount {mount}"));
        text.push_str(&format!(
            "; {mount} {}: the game mounts {} and the session's content expects {}",
            difference["differs"].as_str().unwrap_or("differs"),
            folder("observed"),
            folder("expected"),
        ));
    }
    text
}

fn print_status(path: &Path) {
    if let Ok(bytes) = fs::read(path)
        && let Ok(value) = serde_json::from_slice::<Value>(&bytes)
    {
        if let Some((site, reason)) = destruction_refusal(&value) {
            eprintln!("EquipmentDestruction refusal site={site}: {reason}");
        }
        if let Some(panic) = value["worker_panic"].as_str() {
            eprintln!("Collector worker panic: {panic}");
        }
        if let Some(error) = value["error"]
            .as_str()
            .or_else(|| value["last_error"].as_str())
            .or_else(|| value["warning"].as_str())
        {
            let directory = path.parent().unwrap_or(Path::new(""));
            eprintln!("Collector: {}", collector_error(directory, error));
        }
        if let Some(stalled) = value["dropped_spool_stalled"].as_u64().filter(|&n| n > 0) {
            eprintln!("Collector: {stalled} hours dropped: spool stalled");
        }
        if value["hours"].as_u64().unwrap_or(0) == 0 {
            println!(
                "{}; waiting for the first recorded game hour.",
                value["state"].as_str().unwrap_or("Attached")
            );
            return;
        }
        let number = |key: &str| value[key].as_f64().unwrap_or(0.0);
        let frames = &value["acquisition_work"]["frames"];
        let behind = match (frames["in_flight"].as_u64(), frames["steady"].as_u64()) {
            (Some(in_flight), Some(steady)) if in_flight > steady => format!(
                ", falling behind by {in_flight} hours ({:.1} MB of frames)",
                frames["in_flight_bytes"].as_f64().unwrap_or(0.0) / 1e6
            ),
            _ => String::new(),
        };
        let truncated = value["truncated_hours"]
            .as_u64()
            .map_or_else(String::new, |hours| format!(", {hours} hours with a truncated table"));
        println!(
            "{}: {:.0} hours, last {:.3} ms, p95 {:.3} ms, {:.2} h/s, spool {:.1} MB, {:.0} dropped{truncated}{behind}",
            value["state"].as_str().unwrap_or("recording"),
            number("hours"),
            number("total_ns") / 1e6,
            number("p95_ns") / 1e6,
            number("hours_per_second"),
            number("spool_bytes") / 1e6,
            number("dropped_frames"),
        );
    } else {
        println!("Attached; waiting for the first recorded game hour.");
    }
}

fn destruction_refusal(status: &Value) -> Option<(u64, &str)> {
    let refusal = &status["equipment_destruction"]["refusal"];
    Some((refusal["site_index"].as_u64()?, refusal["reason"].as_str()?))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn collector_present(process: &Process, dll: &Path) -> Result<bool, String> {
    if process.handle.signaled()? {
        return Ok(false);
    }
    match process.has_module(dll) {
        Ok(present) => Ok(present),
        Err(_) if process.handle.signaled()? => Ok(false),
        Err(error) => Err(error),
    }
}

#[derive(Clone, Copy)]
struct CollectorPresence {
    process_exited: bool,
    collector_loaded: Option<bool>,
}
impl CollectorPresence {
    fn exited() -> Self {
        Self {
            process_exited: true,
            collector_loaded: Some(false),
        }
    }
    fn wait(process: Option<&Process>, dll: &Path) -> Self {
        wait_collector_absence(
            || Self::observe(process, dll),
            Instant::now,
            std::thread::sleep,
        )
    }
    fn observe(process: Option<&Process>, dll: &Path) -> Self {
        let Some(process) = process else {
            return Self::exited();
        };
        let collector_loaded = collector_present(process, dll).ok();
        if process.handle.signaled().unwrap_or(false) {
            Self::exited()
        } else {
            Self {
                process_exited: false,
                collector_loaded,
            }
        }
    }
}

const UNLOAD_WAIT: Duration = Duration::from_secs(10);
const UNLOAD_POLL: Duration = Duration::from_millis(100);

fn wait_collector_absence(
    mut refresh: impl FnMut() -> CollectorPresence,
    mut now: impl FnMut() -> Instant,
    mut sleep: impl FnMut(Duration),
) -> CollectorPresence {
    let deadline = now() + UNLOAD_WAIT;
    let mut presence = CollectorPresence {
        process_exited: false,
        collector_loaded: None,
    };
    loop {
        if now() >= deadline {
            return presence;
        }
        presence = refresh();
        if presence.process_exited || presence.collector_loaded == Some(false) {
            return presence;
        }
        let remaining = deadline.saturating_duration_since(now());
        if remaining.is_zero() {
            return presence;
        }
        sleep(remaining.min(UNLOAD_POLL));
    }
}

fn require_collector_absent(loaded: Option<bool>) -> Result<(), String> {
    if loaded == Some(false) {
        Ok(())
    } else {
        Err(COLLECTOR_LOADED.into())
    }
}

fn capture_result(
    directory: &Path,
    terminal: &TerminalOutcome,
    result: CaptureOutcome,
) -> Result<CaptureOutcome, String> {
    if terminal.issues.is_empty() {
        Ok(result)
    } else {
        Err(format!(
            "recording completion is partial: {}; session evidence retained at {}",
            terminal.issues.join("; "),
            directory.display()
        ))
    }
}

fn discarded_end(
    directory: &Path,
    target: &Path,
    terminal: &TerminalOutcome,
    requested_detach: bool,
    campaign: Option<&str>,
    result: CaptureOutcome,
) -> (Value, Result<CaptureOutcome, String>) {
    let mut completed = discarded_completion(terminal, requested_detach, campaign);
    let mut result = CaptureOutcome {
        discarded: true,
        ..result
    };
    if !terminal.issues.is_empty() {
        for issue in &terminal.issues {
            eprintln!("The discarded capture had failed: {issue}");
        }
        match keep_failure_report(directory, target, &completed) {
            Ok(report) => {
                println!("Failure report kept in {}.", report.display());
                completed["failure_report"] = json!(report);
                result.failure_report = Some(report);
            }
            Err(error) => {
                eprintln!("The failure report could not be kept: {error}");
                if let Some(warnings) = completed["warnings"].as_array_mut() {
                    warnings.push(json!(format!("the failure report could not be kept: {error}")));
                }
            }
        }
    }
    (completed, Ok(result))
}

pub(crate) const FAILURE_REPORTS: &str = "failure-reports";

const FAILURE_REPORTS_KEPT: usize = 5;

const DIAGNOSTICS: [&str; 8] = [
    "status.json",
    "bin/collector.error.txt",
    "collector-failure-detail.json",
    WITNESS_FILE_NAME,
    "recorder.log",
    COLLECTOR_PROGRESS,
    "content.json",
    "finalization-status.json",
];

fn keep_failure_report(
    directory: &Path,
    target: &Path,
    completed: &Value,
) -> Result<PathBuf, String> {
    let reports = target.join(FAILURE_REPORTS);
    let name = directory
        .file_name()
        .ok_or_else(|| failure_text(directory, "the session folder has no name"))?;
    let report = reports.join(name);
    fs::create_dir_all(&report).map_err(|error| failure_text(&report, error))?;
    for diagnostic in DIAGNOSTICS {
        let from = directory.join(diagnostic);
        let to = report.join(Path::new(diagnostic).file_name().unwrap_or(diagnostic.as_ref()));
        match fs::copy(&from, &to) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            copied => {
                copied.map_err(|error| failure_text(&from, error))?;
            }
        }
    }
    write_json(&report.join("completed.json"), completed)?;
    prune_failure_reports(&reports, FAILURE_REPORTS_KEPT)?;
    Ok(report)
}

fn prune_failure_reports(reports: &Path, kept: usize) -> Result<(), String> {
    let mut found = Vec::new();
    for entry in fs::read_dir(reports).map_err(|error| failure_text(reports, error))? {
        let entry = entry.map_err(|error| failure_text(reports, error))?;
        let path = entry.path();
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let written = fs::metadata(path.join("completed.json"))
            .or_else(|_| entry.metadata())
            .and_then(|metadata| metadata.modified())
            .map_err(|error| failure_text(&path, error))?;
        found.push((written, path));
    }
    found.sort();
    let excess = found.len().saturating_sub(kept);
    for (_, path) in found.into_iter().take(excess) {
        fs::remove_dir_all(&path).map_err(|error| failure_text(&path, error))?;
    }
    Ok(())
}

fn discarded_completion(
    terminal: &TerminalOutcome,
    requested_detach: bool,
    campaign: Option<&str>,
) -> Value {
    json!({
        "replays":[],"discarded":true,"discarded_campaign":campaign,
        "detach_requested":requested_detach,
        "cleanup_pending":true,
        "drain_complete":terminal.drain_complete,"capture_failed":terminal.capture_failed,
        "failure_code":terminal.witness.as_ref().map(|_| "allocation_failed"),
        "failed_hour":terminal.witness.as_ref().and_then(|witness| witness.failed_hour),
        "partial":!terminal.issues.is_empty(),"issues":terminal.issues,"warnings":terminal.warnings,
    })
}

fn finish_capture(
    directory: &Path,
    target: &Path,
    active: &Path,
    session: &SessionStart,
    dll: &Path,
    process_exited: bool,
    mut completed: Value,
    result: Result<CaptureOutcome, String>,
    stage: &dyn Fn(Stage<'_>),
    diagnostics: impl FnOnce() -> Option<Value>,
) -> Result<CaptureOutcome, String> {
    HistoryRequest::retire_session(directory, false, process_exited);
    note_restarts(directory, &mut completed);
    {
        let _lock = completion_lock(directory)?;
        completion_presence(
            directory,
            &mut completed,
            CollectorPresence {
                process_exited,
                collector_loaded: process_exited.then_some(false),
            },
            !process_exited,
        );
        replay_io::write_session_end(directory, target, "completed.json", &completed)?;
    }
    let _ = fs::remove_file(directory.join(WAITING_FILE));
    remove_active(active, directory)?;
    stage(Stage::Finished {
        result: result.as_ref().map_err(String::as_str),
    });
    if let Some(diagnostics) = diagnostics() {
        println!("Stop to save-ready: {diagnostics}");
        if let Err(error) = write_json(&directory.join("finalization-status.json"), &diagnostics) {
            eprintln!("Finalization diagnostics unavailable: {error}");
        }
    }
    stage(Stage::Unloading(UnloadObservation {
        directory: directory.to_path_buf(),
        dll: dll.to_path_buf(),
        pid: session.process_id,
        process_start: session.process_start_time,
        process_exited,
    }));
    result
}

fn note_restarts(directory: &Path, completed: &mut Value) {
    if let Some(restarts) = read_status(&directory.join(replay_io::RESTARTS_FILE)) {
        completed["recorder_restarts"] = restarts;
    }
}

#[derive(Debug)]
pub struct UnloadObservation {
    directory: PathBuf,
    dll: PathBuf,
    pid: u32,
    process_start: u64,
    process_exited: bool,
}

impl UnloadObservation {
    pub fn finish(self) -> Result<(), String> {
        let presence = self.observe();
        self.finish_with(presence)
    }

    fn observe(&self) -> CollectorPresence {
        if self.process_exited {
            CollectorPresence::exited()
        } else {
            wait_collector_absence(
                || match Process::open(self.pid, false) {
                    Ok(process) if process.start_time != self.process_start => {
                        CollectorPresence::exited()
                    }
                    Ok(process) => CollectorPresence::observe(Some(&process), &self.dll),
                    Err(_)
                        if windows::game_present(self.pid, self.process_start)
                            .is_ok_and(|present| !present) =>
                    {
                        CollectorPresence::exited()
                    }
                    Err(_) => CollectorPresence {
                        process_exited: false,
                        collector_loaded: None,
                    },
                },
                Instant::now,
                std::thread::sleep,
            )
        }
    }

    fn finish_with(self, presence: CollectorPresence) -> Result<(), String> {
        let discarded = refresh_unload_completion(&self.directory, presence)?;
        if presence.collector_loaded != Some(false) {
            return Err(COLLECTOR_UNLOAD_WARNING.into());
        }
        if discarded {
            discard_session(&self.directory)?;
        }
        Ok(())
    }
}

fn refresh_unload_completion(
    directory: &Path,
    presence: CollectorPresence,
) -> Result<bool, String> {
    HistoryRequest::retire_session(
        directory,
        presence.collector_loaded == Some(false),
        presence.process_exited,
    );
    let _lock = completion_lock(directory)?;
    let mut completed = read_status(&directory.join("completed.json"))
        .ok_or("saved session has no readable completion record")?;
    completion_presence(directory, &mut completed, presence, false);
    write_json(&directory.join("completed.json"), &completed)?;
    Ok(completed["discarded"] == true || completed["cleanup_pending"] == true)
}

const COLLECTOR_RESIDENT: &str = "bin/collector.resident.txt";

fn completion_presence(
    directory: &Path,
    completed: &mut Value,
    presence: CollectorPresence,
    pending: bool,
) {
    if !completed["warnings"].is_array() {
        completed["warnings"] = json!([]);
    }
    completed["warnings"].as_array_mut().unwrap().retain(|warning| {
        warning.as_str().is_none_or(|warning| {
            warning != COLLECTOR_UNLOAD_WARNING && !warning.starts_with("collector stays loaded")
        })
    });
    completed["detached"] =
        json!(!presence.process_exited && presence.collector_loaded == Some(false));
    completed["collector_loaded"] = json!(presence.collector_loaded);
    completed["process_exited"] = json!(presence.process_exited);
    completed["unload_pending"] = json!(pending);
    if !pending && presence.collector_loaded != Some(false) {
        let warning = match fs::read_to_string(directory.join(COLLECTOR_RESIDENT)) {
            Ok(resident) => format!("{}; quit the game before recording again", resident.trim()),
            Err(_) => COLLECTOR_UNLOAD_WARNING.into(),
        };
        completed["warnings"].as_array_mut().unwrap().push(json!(warning));
    }
}

fn publish_completion(
    directory: &Path,
    target: &Path,
    mut completed: Value,
    presence: CollectorPresence,
) -> Result<CollectorPresence, String> {
    HistoryRequest::retire_session(
        directory,
        presence.collector_loaded == Some(false),
        presence.process_exited,
    );
    completion_presence(directory, &mut completed, presence, false);
    replay_io::write_session_end(directory, target, "completed.json", &completed)?;
    if presence.collector_loaded != Some(false) {
        eprintln!("Collector warning: {COLLECTOR_UNLOAD_WARNING}");
    }
    Ok(presence)
}

fn collector_config(directory: &Path) -> Result<(Value, SessionStart), String> {
    let config: Value = serde_json::from_slice(
        &fs::read(directory.join("bin/collector.json")).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let bytes: Vec<u8> =
        serde_json::from_value(config["session_start"].clone()).map_err(|e| e.to_string())?;
    let mut decoder = replay_data::codec::Decoder::new(&bytes);
    let session = SessionStart::decode(&mut decoder).map_err(|e| e.to_string())?;
    decoder.finish().map_err(|e| e.to_string())?;
    Ok((config, session))
}

fn ensure_finalizable(directory: &Path) -> Result<(Option<Process>, SessionStart), String> {
    let (config, session) = collector_config(directory)?;
    if !windows::game_present(session.process_id, session.process_start_time)? {
        HistoryRequest::retire_session(directory, false, true);
        return Ok((None, session));
    }
    let process = match Process::open(session.process_id, false) {
        Ok(process) => process,
        Err(_) if !windows::game_present(session.process_id, session.process_start_time)? => {
            HistoryRequest::retire_session(directory, false, true);
            return Ok((None, session));
        }
        Err(error) => return Err(error),
    };
    if process.start_time != session.process_start_time {
        HistoryRequest::retire_session(directory, false, true);
        return Ok((None, session));
    }
    let done = config["done_event"]
        .as_str()
        .ok_or("collector configuration has no done event")?;
    let done = Event::open(done)
        .and_then(|event| event.handle.signaled())
        .unwrap_or(false);
    let collector_loaded = match collector_present(&process, &directory.join("bin/collector.dll")) {
        Ok(loaded) => Some(loaded),
        Err(_) if done => None,
        Err(error) => return Err(error),
    };
    if collector_loaded != Some(false) && !done {
        return Err("collector is still loaded without done; its spool may still change; use battleplan-cli dev detach or quit the game before finalizing".into());
    }
    let process_exited = process.handle.signaled()?;
    HistoryRequest::retire_session(directory, collector_loaded == Some(false), process_exited);
    if !process_exited && !done {
        if !directory.join("completed.json").is_file()
            && !replay_io::read_failure_witness(directory)?.is_some_and(|witness| {
                witness.session == session.id
                    && witness.process_start_time == session.process_start_time
            })
        {
            return Err(
                "live process has no completed detach witness; wait for its recorder or game exit"
                    .into(),
            );
        }
    }
    Ok((Some(process), session))
}

fn finalization_lock(output: &Path) -> Result<File, String> {
    exclusive_file(&output.join("finalize.lock"))
}

fn completion_lock(directory: &Path) -> Result<File, String> {
    exclusive_file(&directory.join("completion.lock"))
}

fn try_exclusive_file(path: &Path) -> Result<Option<File>, String> {
    use std::os::windows::fs::OpenOptionsExt;
    match fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(path)
    {
        Ok(file) => Ok(Some(file)),
        Err(error) if error.raw_os_error() == Some(32) => Ok(None),
        Err(error) => Err(failure_text(path, error)),
    }
}

fn exclusive_file(path: &Path) -> Result<File, String> {
    use std::os::windows::fs::OpenOptionsExt;
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        match fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(&path)
        {
            Ok(file) => return Ok(file),
            Err(error) if error.raw_os_error() == Some(32) && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(100))
            }
            Err(error) => {
                return Err(format!(
                    "output is busy recording/finalizing or unavailable: {}: {error}",
                    path.display()
                ));
            }
        }
    }
}

fn waiting_json(campaign: &str, unsaved: Option<&replay_io::Unsaved>) -> Value {
    json!({
        "campaign": campaign,
        "hours": unsaved.map(|unsaved| unsaved.hours),
        "first_hour": unsaved.and_then(|unsaved| unsaved.first_hour),
        "last_hour": unsaved.and_then(|unsaved| unsaved.last_hour),
    })
}

fn waits(target: &Path, campaign: &str) -> Option<Value> {
    match replay_io::unsaved(target, campaign) {
        Ok(unsaved) => unsaved.map(|unsaved| waiting_json(campaign, Some(&unsaved))),
        Err(error) => {
            eprintln!("Campaign {campaign} waits to be saved; its hours could not be read: {error}");
            Some(waiting_json(campaign, None))
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaitingCampaign {
    pub campaign: String,
    pub recovered: bool,
    pub target: PathBuf,
    pub hours: Option<u64>,
    pub first_hour: Option<i32>,
    pub last_hour: Option<i32>,
}

pub fn session_folders(output: &Path) -> Vec<PathBuf> {
    fs::read_dir(output.join("sessions"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .collect()
}

fn recover_before_attachment(output: &Path, target: &Path, game: (u32, u64)) -> Result<(), String> {
    let pass = end_sessions(output, Some(game));
    for error in &pass.errors {
        eprintln!("An earlier session could not be ended: {error}");
    }
    for session in &pass.unsettled {
        let of_this_game = collector_config(session)
            .is_ok_and(|(_, session)| (session.process_id, session.process_start_time) == game);
        if of_this_game && replay_io::written_campaigns(session).map_or(true, |written| !written.is_empty()) {
            return Err(failure_text(session, "its hours from this game are saved before more are recorded, and that isn't done yet"));
        }
    }
    for session in session_folders(output) {
        if replay_io::noted_discards(&session)?.is_empty() {
            continue;
        }
        let (config, _) = collector_config(&session)?;
        if replay_settings::recorder_settings::same_path(recording_folder(&config)?, target) {
            return Err(failure_text(&session, "a discard is pending in this recording folder; try again after recovery"));
        }
    }
    Ok(())
}

fn prepare_destination(target: &Path, session: Option<&Path>) -> Result<(), String> {
    if let Some(session) = session
        && !target.is_dir()
        && !replay_io::noted_discards(session)?.is_empty()
    {
        return Err(failure_text(target, "the recording folder for a pending discard is unavailable; journal retained"));
    }
    fs::create_dir_all(target).map_err(|error| failure_text(target, error))
}

pub fn end_abandoned_sessions(output: &Path) -> AbandonedPass {
    end_sessions(output, None)
}

fn end_sessions(output: &Path, claimed: Option<(u32, u64)>) -> AbandonedPass {
    register_installed_content(None, None, None);
    let mut pass = AbandonedPass::default();
    for session in session_folders(output) {
        match end_abandoned(output, &session, claimed) {
            Ok(Abandoned::Settled) => {}
            Ok(Abandoned::Busy) => pass.unsettled.push(session),
            Ok(Abandoned::Refused(why)) => pass.errors.push(failure_text(&session, why)),
            Err(error) => {
                pass.errors.push(failure_text(&session, error));
                pass.unsettled.push(session);
            }
        }
    }
    pass
}

#[derive(Debug, Default)]
pub struct AbandonedPass {
    pub errors: Vec<String>,
    pub unsettled: Vec<PathBuf>,
}

enum Abandoned {
    Settled,
    Busy,
    Refused(String),
}

fn end_abandoned(output: &Path, directory: &Path, claimed: Option<(u32, u64)>) -> Result<Abandoned, String> {
    let completed = directory.join("completed.json");
    let record = completed
        .is_file()
        .then(|| read_status(&completed))
        .flatten();
    let flag = |key: &str| record.as_ref().is_some_and(|record| record[key] == true);
    let (unload_pending, cleanup_pending) = (flag("unload_pending"), flag("cleanup_pending"));
    if cleanup_pending
        && !unload_pending
        && record
            .as_ref()
            .is_some_and(|record| record["collector_loaded"] == false)
    {
        return discard_session(directory).map(|()| Abandoned::Settled);
    }
    if !unload_pending && !cleanup_pending && completed.is_file() {
        return Ok(Abandoned::Settled);
    }
    if !directory.join("bin/collector.json").is_file() {
        return Ok(Abandoned::Settled);
    }
    let (config, session) = collector_config(directory)?;
    let ours = claimed == Some((session.process_id, session.process_start_time));
    let claim = if ours {
        None
    } else {
        windows::Claim::take(&game_claim(session.process_id, session.process_start_time))?
    };
    if !ours && claim.is_none() {
        return Ok(Abandoned::Settled);
    }
    let Some(presence) = collector_gone(directory, &session)? else {
        return Ok(if ours { Abandoned::Busy } else { Abandoned::Settled });
    };
    if unload_pending || cleanup_pending {
        return UnloadObservation {
            directory: directory.to_path_buf(),
            dll: directory.join("bin/collector.dll"),
            pid: session.process_id,
            process_start: session.process_start_time,
            process_exited: presence.process_exited,
        }
        .finish_with(presence)
        .map(|()| Abandoned::Settled);
    }
    end_session(output, directory, &config, &session, presence, None)
}

fn recording_folder(config: &Value) -> Result<&Path, String> {
    config["replay_dir"]
        .as_str()
        .filter(|folder| !folder.is_empty())
        .map(Path::new)
        .ok_or_else(|| "collector configuration has no recording folder".to_owned())
}

fn deciding_settings() -> Result<RecorderSettings, String> {
    RecorderSettings::load_from(&RecorderSettings::path())
        .map_err(|error| format!("the recorder's settings could not be read, and they decide which loads are kept: {error}"))
}

fn kept_by_settings(settings: &RecorderSettings, directory: &Path, campaign: &str) -> bool {
    settings.records_campaign(campaign)
        || replay_io::first_asked_for(directory)
            && replay_io::first_loaded_campaign(directory).is_none_or(|first| first == campaign)
}

fn undecided(directory: &Path, settings: &RecorderSettings) -> Result<Vec<String>, String> {
    let admissions = replay_io::session_admissions(directory)?.unwrap_or_default();
    let mut written = replay_io::written_campaigns(directory)?;
    written.retain(|campaign| {
        !admissions.loads.contains_key(campaign)
            && !admissions.refused.keys().any(|(refused, _)| refused == campaign)
            && kept_by_settings(settings, directory, campaign)
    });
    Ok(written)
}

fn belongs_elsewhere(output: &Path, target: &Path, settings: &RecorderSettings, undecided: &[String]) -> Option<String> {
    use replay_settings::recorder_settings::{NextLoad, same_path};
    let campaign = undecided.iter().find(|campaign| {
        let new_file = settings.campaigns.get(*campaign).is_some_and(|choice| choice.next == NextLoad::NewFile);
        new_file || !same_path(&settings.campaign_folder(output, campaign), target)
    })?;
    Some(format!("campaign {campaign} belongs in another recording, so nothing is decided about this session, and its hours stay in its folder"))
}

fn end_session(
    output: &Path,
    directory: &Path,
    config: &Value,
    session: &SessionStart,
    presence: CollectorPresence,
    restart: Option<&str>,
) -> Result<Abandoned, String> {
    let target = recording_folder(config)?.to_owned();
    prepare_destination(&target, Some(directory))?;
    let Some(_lock) = try_exclusive_file(&target.join("finalize.lock"))? else {
        return Ok(Abandoned::Busy);
    };
    let completion = completion_lock(directory)?;
    if directory.join("completed.json").is_file() {
        return Ok(Abandoned::Settled);
    }
    let terminal = terminal_outcome(
        directory,
        session.id,
        session.process_start_time,
        restart.is_some(),
        presence.process_exited,
        true,
    );
    if !terminal.recovery_allowed {
        return Ok(Abandoned::Refused(format!(
            "{}; recover it with battleplan-cli dev finalize",
            terminal.issues.join("; ")
        )));
    }
    if let Some(witness) = &terminal.witness {
        publish_failure_status(directory, witness)?;
    }
    let mut live = replay_io::Live::new(recorder_derive::writers);
    let mut admission = Admission::resume(directory, &target)?;
    if replay_io::session_admissions(directory)?.is_some() {
        let settings = deciding_settings()?;
        if let Some(why) = belongs_elsewhere(output, &target, &settings, &undecided(directory, &settings)?) {
            return Ok(Abandoned::Refused(why));
        }
        admission.check_journaled(&mut live, &|campaign, _| {
            if kept_by_settings(&settings, directory, campaign) {
                return Ok(());
            }
            println!("{}: the hours of campaign {campaign} go into no recording ({}).", directory.display(), Refusal::Off.as_str());
            Err(Refusal::Off)
        })?;
    }
    let mut spooled = replay_io::written_campaigns(directory)?;
    let admissions = replay_io::session_admissions(directory)?;
    let undecided = |campaign: &String| {
        admissions.as_ref().is_some_and(|admissions| {
            !admissions.loads.contains_key(campaign)
                && !admissions.refused.keys().any(|(refused, _)| refused == campaign)
        })
    };
    spooled.retain(|campaign| !undecided(campaign) || live.has_more_to_read(campaign));
    if let Some(campaign) = spooled.iter().find(|campaign| undecided(campaign)) {
        return Err(failure_text(directory, format!("whether the hours of campaign {campaign} are kept could not be decided yet")));
    }
    let noted = replay_io::noted_discards(directory)?;
    let expected: BTreeSet<_> = spooled
        .iter()
        .filter(|campaign| publishes(admissions.as_ref(), campaign) && !noted.contains(campaign))
        .cloned()
        .collect();
    let pending = directory.join(WAITING_FILE);
    let (listed, discarded) = if pending.try_exists().map_err(|error| failure_text(&pending, error))? {
        let record = read_status(&pending).ok_or_else(|| failure_text(&pending, "unreadable"))?;
        check_waiting_target(&pending, &record, &target)?;
        let listed = waiting_ids(&pending, &record)?;
        if let Some(campaign) = expected.difference(&listed).next() {
            return Err(failure_text(
                &pending,
                format!("waiting list omits campaign {campaign}; spool retained"),
            ));
        }
        (listed, record["discarded_campaign"].as_str().map(str::to_owned))
    } else {
        let listed: Vec<Value> = expected
            .iter()
            .map(|campaign| waiting_json(campaign, None))
            .collect();
        let discarded = noted
            .into_iter()
            .find(|campaign| publishes(admissions.as_ref(), campaign));
        replay_io::write_session_end(
            directory,
            &target,
            WAITING_FILE,
            &json!({
                "target":target,"waiting":listed,"recovered":true,"discarded_campaign":discarded,
            }),
        )?;
        (expected, discarded)
    };
    let mut waiting = Vec::new();
    if !listed.is_empty() {
        let settings = RecorderSettings::path();
        let finalized = replay_io::finalize_session_ahead(
            directory,
            &target,
            &|| Ok(()),
            live,
            replay_io::Naming {
                localisation: None,
                settings: &settings,
                report: None,
            },
            &|campaign| {
                if listed.contains(campaign) {
                    replay_io::Destination::Unsaved
                } else {
                    replay_io::Destination::Neither
                }
            },
        )?;
        if !finalized.errors.is_empty() {
            return Err(finalized.errors.join("; "));
        }
        for campaign in &listed {
            waiting.extend(waits(&target, campaign));
        }
    }
    let mut completed = json!({
        "replays":[],"target":target,"waiting":waiting,"recovered":true,
        "discarded_campaign":discarded,
        "nothing_recorded":spooled.is_empty() && listed.is_empty(),"detach_requested":restart.is_some(),
        "drain_complete":terminal.drain_complete,"capture_failed":terminal.capture_failed,
        "failure_code":terminal.witness.as_ref().map(|_| "allocation_failed"),
        "failed_hour":terminal.witness.as_ref().and_then(|witness| witness.failed_hour),
        "partial":!terminal.issues.is_empty(),"issues":terminal.issues,
        "warnings":terminal.warnings,"recorder_restart":restart,
    });
    note_restarts(directory, &mut completed);
    let nothing_recorded = completed["nothing_recorded"] == true;
    let discarding = nothing_recorded && presence.collector_loaded == Some(false);
    if discarding {
        completed["cleanup_pending"] = json!(true);
    }
    publish_completion(directory, &target, completed, presence)?;
    let _ = fs::remove_file(directory.join(WAITING_FILE));
    remove_active(&output.join("active.json"), directory)?;
    drop(completion);
    if discarding {
        discard_session(directory)?;
    }
    Ok(Abandoned::Settled)
}

fn collector_gone(
    directory: &Path,
    session: &SessionStart,
) -> Result<Option<CollectorPresence>, String> {
    if !game_alive(session)? {
        return Ok(Some(CollectorPresence::exited()));
    }
    if windows::collector_still_loading(session.process_id, session.process_start_time) {
        return Ok(None);
    }
    let Ok(process) = Process::open(session.process_id, false) else {
        return Ok(None);
    };
    let presence =
        CollectorPresence::observe(Some(&process), &directory.join("bin").join("collector.dll"));
    Ok((presence.collector_loaded == Some(false)).then_some(presence))
}

fn game_alive(session: &SessionStart) -> Result<bool, String> {
    if !windows::game_present(session.process_id, session.process_start_time)? {
        return Ok(false);
    }
    match Process::open(session.process_id, false) {
        Ok(process) => {
            Ok(process.start_time == session.process_start_time && !process.handle.signaled()?)
        }
        Err(_) => windows::game_present(session.process_id, session.process_start_time),
    }
}

const WAITING_FILE: &str = "waiting.json";

fn check_waiting_target(path: &Path, record: &Value, target: &Path) -> Result<(), String> {
    let folder = record["target"]
        .as_str()
        .ok_or_else(|| failure_text(path, "waiting list has no recording folder"))?;
    if !replay_settings::recorder_settings::same_path(Path::new(folder), target) {
        return Err(failure_text(
            path,
            format!("waiting hours belong to {folder}. Use that folder as --out."),
        ));
    }
    Ok(())
}

fn waiting_ids(path: &Path, record: &Value) -> Result<BTreeSet<String>, String> {
    let invalid = || failure_text(path, "invalid waiting list; spool retained");
    let mut listed = BTreeSet::new();
    for entry in record["waiting"].as_array().ok_or_else(invalid)? {
        let id = entry["campaign"]
            .as_str()
            .filter(|id| replay_data::witness::is_campaign_uuid(id.as_bytes()))
            .ok_or_else(invalid)?;
        if record["discarded_campaign"] == id {
            return Err(failure_text(path, format!("campaign {id} was discarded")));
        }
        listed.insert(id.to_owned());
    }
    Ok(listed)
}

fn waiting_record(session: &Path) -> PathBuf {
    let completed = session.join("completed.json");
    if completed.exists() {
        completed
    } else {
        session.join(WAITING_FILE)
    }
}

pub fn waiting_campaigns(session: &Path) -> Vec<WaitingCampaign> {
    let Some(completed) = read_status(&waiting_record(session)) else {
        return Vec::new();
    };
    let Some(target) = completed["target"].as_str().map(PathBuf::from) else {
        return Vec::new();
    };
    let hour = |value: &Value| value.as_i64().and_then(|hour| i32::try_from(hour).ok());
    completed["waiting"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            Some(WaitingCampaign {
                campaign: entry["campaign"].as_str()?.to_owned(),
                recovered: completed["recovered"] == true,
                target: target.clone(),
                hours: entry["hours"].as_u64(),
                first_hour: hour(&entry["first_hour"]),
                last_hour: hour(&entry["last_hour"]),
            })
        })
        .collect()
}

fn awaiting_finalization(session: &Path, campaign: &str) -> Result<bool, String> {
    Ok(!session.join("completed.json").is_file()
        && replay_io::written_campaigns(session)?.iter().any(|id| id == campaign))
}

fn unlist_waiting(session: &Path, campaign: &str) -> Result<(), String> {
    let _lock = completion_lock(session)?;
    if awaiting_finalization(session, campaign)? {
        return Ok(());
    }
    let path = waiting_record(session);
    let mut completed = read_status(&path).ok_or_else(|| failure_text(&path, "unreadable"))?;
    if let Some(waiting) = completed["waiting"].as_array_mut() {
        waiting.retain(|entry| entry["campaign"] != campaign);
    }
    write_json(&path, &completed)
}

fn waiting_target(session: &Path, campaign: &str) -> Result<PathBuf, String> {
    waiting_campaigns(session)
        .into_iter()
        .find(|waiting| waiting.campaign == campaign)
        .map(|waiting| waiting.target)
        .ok_or_else(|| {
            format!(
                "{campaign} is not waiting to be saved in {}",
                session.display()
            )
        })
}

pub fn waiting_folder(session: &Path, campaign: &str) -> Result<PathBuf, String> {
    waiting_target(session, campaign)
}

fn waiting_sessions(root: &Path, target: &Path, campaign: &str) -> Vec<PathBuf> {
    let mut sessions: Vec<_> = session_folders(root)
        .into_iter()
        .filter(|session| {
            waiting_campaigns(session)
                .iter()
                .any(|waiting| waiting.campaign == campaign && waiting.target == target)
        })
        .collect();
    sessions.sort();
    sessions
}

fn save_recording(
    root: &Path,
    target: &Path,
    campaign: &str,
    naming: replay_io::Naming<'_>,
) -> Result<PathBuf, String> {
    save_if_present(root, target, campaign, naming)?
        .ok_or_else(|| failure_text(target, format!("no recording of campaign {campaign}; nothing saved")))
}

fn save_if_present(
    root: &Path,
    target: &Path,
    campaign: &str,
    naming: replay_io::Naming<'_>,
) -> Result<Option<PathBuf>, String> {
    replay_io::with_packing(|| {
        let saved = replay_io::save_waiting(target, campaign, naming)?;
        if saved.is_some() {
            unlist_waiting_sessions(root, target, campaign, None)?;
        }
        Ok(saved)
    })
}

fn unlist_waiting_sessions(
    root: &Path,
    target: &Path,
    campaign: &str,
    current: Option<&Path>,
) -> Result<(), String> {
    for session in waiting_sessions(root, target, campaign)
        .into_iter()
        .filter(|session| Some(session.as_path()) != current)
    {
        unlist_waiting(&session, campaign)?;
    }
    Ok(())
}

fn publishes(admitted: Option<&replay_io::Admissions>, campaign: &str) -> bool {
    admitted.is_none_or(|admitted| admitted.loads.contains_key(campaign))
}

fn save_continued(
    root: &Path,
    target: &Path,
    written: &[String],
    admitted: Option<&replay_io::Admissions>,
    saves: &dyn Fn(&str) -> bool,
    naming: replay_io::Naming<'_>,
) -> (Vec<PathBuf>, BTreeMap<String, String>) {
    let (mut continued, mut blocked) = (Vec::new(), BTreeMap::new());
    for campaign in admitted
        .into_iter()
        .flat_map(|admitted| admitted.loads.keys())
        .filter(|campaign| !written.contains(campaign) && saves(campaign))
    {
        match save_if_present(root, target, campaign, naming) {
            Ok(saved) => continued.extend(saved),
            Err(error) => {
                blocked.insert(campaign.clone(), error);
            }
        }
    }
    (continued, blocked)
}

fn discard_unsaved(live: &mut replay_io::Live, root: &Path, session: &Path, target: &Path, campaign: &str) -> Result<(), String> {
    if live.discard(session, target, campaign, replay_io::Discarded::Unsaved)? {
        unlist_waiting_sessions(root, target, campaign, None)
    } else {
        discard_recording(root, target, campaign)
    }
}

fn discard_recording(root: &Path, target: &Path, campaign: &str) -> Result<(), String> {
    replay_io::discard_waiting(target, campaign)?;
    unlist_waiting_sessions(root, target, campaign, None)
}

fn root_of(session: &Path) -> Result<&Path, String> {
    session
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| failure_text(session, "not in a capture root"))
}

fn register_installed_content(
    game_dir: Option<PathBuf>,
    user_dir: Option<PathBuf>,
    cache_dir: Option<PathBuf>,
) {
    let fallback = (game_dir.is_none() || user_dir.is_none() || cache_dir.is_none())
        .then(|| installed_content().ok())
        .flatten();
    let game = game_dir
        .or_else(|| fallback.as_ref().map(|opts| opts.game_dir.clone()))
        .unwrap_or_default();
    let user = user_dir
        .or_else(|| fallback.as_ref().map(|opts| opts.user_dir.clone()))
        .unwrap_or_default();
    let cache = cache_dir
        .or_else(|| fallback.as_ref().map(|opts| opts.cache_dir.clone()))
        .unwrap_or_else(crate::directories::content_cache_directory);
    if !game.as_os_str().is_empty() || !user.as_os_str().is_empty() {
        content_reader_layers::set_install_dirs(game, user);
    }
    if !cache.as_os_str().is_empty() {
        content_reader_layers::set_hash_cache_dir(cache);
    }
}

fn installed_content() -> Result<content_reader_layers::ResolveOptions, String> {
    let store = SharedFolders::process()
        .map_err(|error| format!("the shared folders could not be located: {error}"))?;
    let shared = store
        .read()
        .map_err(|error| format!("the shared folders could not be read: {error}"))?;
    let user_dir = match shared.folders.user {
        Some(folder) => folder,
        None => resolve_user_directory()?,
    };
    let game_dir = crate::directories::default_game_directory()
        .map_err(|_| "Steam lists no the game installation".to_owned())?;
    Ok(content_reader_layers::ResolveOptions {
        game_dir,
        user_dir,
        cache_dir: crate::directories::content_cache_directory(),
    })
}

type InstallationKey = Result<(PathBuf, PathBuf), String>;
type SettingsStamp = Option<(SystemTime, u64)>;
type InstalledContent = Result<content_reader_layers::ResolveOptions, String>;

const NAMING_RETRY: Duration = Duration::from_secs(30);
const NAMING_RETRY_MAX: Duration = Duration::from_secs(600);

static INSTALLED_CONTENT: Mutex<Option<(SettingsStamp, Instant, InstalledContent)>> =
    Mutex::new(None);

fn cached_installed_content() -> InstalledContent {
    let stamp = SharedFolders::process().ok().and_then(|store| store.stamp());
    let now = Instant::now();
    let mut cached = locked(&INSTALLED_CONTENT);
    if let Some((known, checked, content)) = &*cached
        && *known == stamp
        && now.saturating_duration_since(*checked) < NAMING_RETRY
    {
        return content.clone();
    }
    let content = installed_content();
    *cached = Some((stamp, now, content.clone()));
    content
}

struct NamingStack {
    identity: replay_recording::identity::Identity,
    installation: InstallationKey,
    resolved: Option<content_reader_layers::ResolvedContent>,
    localisation: Option<Result<Localisation, String>>,
    retry: Option<(Instant, Duration)>,
}

impl NamingStack {
    fn load(&mut self, content: &InstalledContent, now: Instant) {
        if self.localisation.as_ref().is_some_and(Result::is_ok)
            || self
                .retry
                .is_some_and(|(checked, delay)| now.saturating_duration_since(checked) < delay)
        {
            return;
        }
        let loaded = (|| {
            if self.resolved.is_none() {
                let options = content.as_ref().map_err(String::clone)?;
                let resolved = content_reader_layers::resolve(&self.identity, options)
                    .and_then(content_reader_layers::ResolvedContent::exact)
                    .map_err(|error| error.to_string())?;
                self.resolved = Some(resolved);
            }
            content_reader_localisation::localisation::read(
                &self.resolved.as_ref().unwrap().layers,
                localisation_language(&self.identity.language),
            )
            .map_err(|error| error.to_string())
        })();
        self.retry = loaded.is_err().then(|| {
            (
                now,
                self.retry
                    .map_or(NAMING_RETRY, |(_, delay)| (delay * 2).min(NAMING_RETRY_MAX)),
            )
        });
        self.localisation = Some(loaded);
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct WaitingName {
    pub name: Option<String>,
    pub retry: bool,
}

pub struct WaitingNames {
    content: InstalledContent,
    installed: bool,
    stacks: Vec<NamingStack>,
}

impl WaitingNames {
    pub fn installed() -> Self {
        Self {
            installed: true,
            ..Self::new(cached_installed_content())
        }
    }

    pub fn installation_key() -> InstallationKey {
        cached_installed_content().map(|content| (content.game_dir, content.user_dir))
    }

    pub fn new(content: InstalledContent) -> Self {
        Self {
            content,
            installed: false,
            stacks: Vec::new(),
        }
    }

    pub fn predictions(&mut self, waiting: &[(PathBuf, String)]) -> Vec<WaitingName> {
        background_naming(|| {
            if self.installed {
                self.content = cached_installed_content();
            }
            let installation = self
                .content
                .as_ref()
                .map(|content| (content.game_dir.clone(), content.user_dir.clone()))
                .map_err(String::clone);
            let identities: Vec<_> = waiting
                .iter()
                .filter_map(|(session, _)| crate::controller::session_identity(session).ok())
                .collect();
            self.stacks.retain(|stack| {
                stack.installation == installation
                    && identities
                        .iter()
                        .any(|identity| stack.identity.same_content(identity))
            });
            waiting
                .iter()
                .map(|(session, campaign)| self.prediction(session, campaign))
                .collect()
        })
    }

    fn localisation(&mut self, session: &Path) -> Result<&Localisation, String> {
        if self.installed {
            self.content = cached_installed_content();
        }
        let mut identity = crate::controller::session_identity(session).map_err(|error| {
            format!(
                "{}: its content stack could not be read: {error}",
                session.display()
            )
        })?;
        match content_loaded(session) {
            Some(Some(loaded)) => {
                identity.verification = replay_recording::identity::Verification::Partial {
                    reason: content_reader_layers::content::UNPROVEN_LAYER.to_owned(),
                    launcher: identity.roster(),
                    memory: identity.roster(),
                    loaded,
                };
            }
            Some(None) => {}
            None => return Err(format!("{}: {NO_CONTENT_VERDICT}", session.display())),
        }
        let installation = self
            .content
            .as_ref()
            .map(|content| (content.game_dir.clone(), content.user_dir.clone()))
            .map_err(String::clone);
        let at = match self.stacks.iter().position(|known| {
            known.identity.same_content(&identity)
                && known.identity.verification.loaded() == identity.verification.loaded()
                && known.installation == installation
        }) {
            Some(at) => at,
            None => {
                self.stacks.push(NamingStack {
                    identity,
                    installation,
                    resolved: None,
                    localisation: None,
                    retry: None,
                });
                self.stacks.len() - 1
            }
        };
        let stack = &mut self.stacks[at];
        stack.load(&self.content, Instant::now());
        stack
            .localisation
            .as_ref()
            .unwrap()
            .as_ref()
            .map_err(String::clone)
    }

    pub fn name(&mut self, session: &Path, campaign: &str) -> Option<String> {
        self.prediction(session, campaign).name
    }

    pub(crate) fn prediction(&mut self, session: &Path, campaign: &str) -> WaitingName {
        let mut retry = true;
        let name = (|| {
            let target = waiting_target(session, campaign).ok()?;
            let settings = RecorderSettings::path();
            let localisation = self.localisation(session);
            let by_tag = AtomicBool::new(false);
            let report = |why: Option<&str>| by_tag.store(why.is_some(), Ordering::Relaxed);
            let naming = replay_io::Naming {
                localisation: localisation.as_ref().ok().copied(),
                settings: &settings,
                report: Some(&report),
            };
            let name = replay_io::waiting_name(&target, campaign, naming)?;
            retry = localisation.is_err() || by_tag.load(Ordering::Relaxed);
            Some(name)
        })();
        WaitingName { name, retry }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct SavedWaiting {
    pub recording: PathBuf,
    pub by_tag: Option<String>,
}

pub struct WaitingLock {
    session: PathBuf,
    campaign: String,
    target: PathBuf,
    _lock: File,
}

pub fn lock_waiting(session: &Path, campaign: &str) -> Result<WaitingLock, String> {
    let target = waiting_target(session, campaign)?;
    fs::create_dir_all(&target).map_err(|error| failure_text(&target, error))?;
    let lock = finalization_lock(&target)?;
    if awaiting_finalization(session, campaign)? {
        return Err(format!("Campaign {campaign} is still waiting for recovery. Try again once recovery finishes."));
    }
    if waiting_target(session, campaign)? != target {
        return Err(format!("{campaign} moved while BattlePlan Recorder waited to act on it; choose again"));
    }
    Ok(WaitingLock { session: session.to_owned(), campaign: campaign.to_owned(), target, _lock: lock })
}

impl WaitingLock {
    pub fn save(&self) -> Result<SavedWaiting, String> {
        save_waiting_with(self, &mut WaitingNames::installed())
    }

    pub fn discard(&self) -> Result<(), String> {
        discard_recording(root_of(&self.session)?, &self.target, &self.campaign)
    }
}

fn save_waiting_with(locked: &WaitingLock, names: &mut WaitingNames) -> Result<SavedWaiting, String> {
    let (session, campaign, target) = (&locked.session, locked.campaign.as_str(), &locked.target);
    replay_io::with_packing(|| {
        let localisation = names.localisation(session);
        if let Err(why) = &localisation {
            eprintln!("Countries are named by tag: {why}");
        }
        let settings = RecorderSettings::path();
        let refusal = Mutex::new(None::<String>);
        let report = |why: Option<&str>| {
            *refusal
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = why.map(str::to_owned);
        };
        let naming = replay_io::Naming {
            localisation: localisation.as_ref().ok().copied(),
            settings: &settings,
            report: Some(&report),
        };
        let recording = save_recording(root_of(session)?, target, campaign, naming)?;
        let by_tag = localisation.err().or_else(|| {
            refusal
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone()
        });
        Ok(SavedWaiting { recording, by_tag })
    })
}
