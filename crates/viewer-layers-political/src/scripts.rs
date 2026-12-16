
use viewer_layer_core::layers::{Carried, Inputs, Layer, Published, Rate, Retirement, RetirementFlag, Settling, Upstream, View};
use viewer_layer_core::playhead_host::{MapSide, OrdersPolicy, mirror::Mirrors, views::{Need, Pace, Reader as ViewReader, Views}};
use viewer_layer_core::vision::Vision;
use dashboard_text::triggers::World;
use playhead::Step;
use replay_data::{
    Hour,
    rows::{TableId, tables},
};
use replay_frame::frame::{DecodedFrame, discovering_fields};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};
use viewer_foundation::{perspective, tables::core};
use viewer_foundation::trigger_content::TriggerContent;
use viewer_raids::map::raids::{HourLayer, IconCache, RaidAssets, RaidIcons, RaidReport, cycle::Cycle, paths::HourPaths};
use viewer_runtime::landed::{self, Landed};

pub const NAME: &str = "scripts at the head";

pub const MUSIC_RATE: Rate = Rate::a_second(4);

const CATCH_UP: Duration = Duration::from_secs(120);

const CORE: [TableId; 4] = [TableId::Countries, TableId::CountryLinks, TableId::Provinces, TableId::States];

type Missed = Vec<(TableId, u64)>;

pub enum Clock {
    Machine(Instant),
    #[cfg(any(test, feature = "test-support"))]
    Stepped(Duration),
}

impl Default for Clock {
    fn default() -> Self {
        Self::Machine(Instant::now())
    }
}

impl Clock {
    fn now(&self) -> Duration {
        match self {
            Self::Machine(from) => from.elapsed(),
            #[cfg(any(test, feature = "test-support"))]
            Self::Stepped(at) => *at,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn step(&mut self, by: Duration) {
        match self {
            Self::Machine(_) => panic!("the machine's clock is not stepped"),
            Self::Stepped(at) => *at += by,
        }
    }
}

static RAIDS_LEARNED: std::sync::Mutex<Vec<Need>> = std::sync::Mutex::new(Vec::new());
static MUSIC_LEARNED: std::sync::Mutex<Vec<Need>> = std::sync::Mutex::new(Vec::new());

fn raids_learned() -> Vec<Need> {
    RAIDS_LEARNED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

fn music_learned() -> Vec<Need> {
    MUSIC_LEARNED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

fn remember_raids_learned(missed: &[(TableId, u64)]) {
    if missed.is_empty() {
        return;
    }
    let mut held = RAIDS_LEARNED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    joined(&mut held, missed.iter().copied());
}

fn remember_music_learned(missed: &[(TableId, u64)]) {
    if missed.is_empty() {
        return;
    }
    let mut held = MUSIC_LEARNED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    joined(&mut held, missed.iter().copied());
}

fn joined(needs: &mut Vec<Need>, missed: impl IntoIterator<Item = (TableId, u64)>) {
    for (table, fields) in missed {
        match needs.iter_mut().find(|need| need.table == table) {
            Some(need) => need.columns |= fields,
            None => needs.push(Need::columns(table, fields)),
        }
    }
    needs.sort_unstable_by_key(|need| need.table.index());
}

#[derive(Clone)]
pub struct Held {
    raids: Arc<RaidAssets>,
    triggers: Arc<TriggerContent>,
    audio: Option<Arc<viewer_audio::Content>>,
    deferred_audio: Option<Arc<std::sync::OnceLock<Option<Arc<viewer_audio::Content>>>>>,
    tables: Option<engine_executable::executable_tables::Tables>,
}

impl Held {
    pub fn new(raids: Arc<RaidAssets>, triggers: Arc<TriggerContent>, audio: Option<Arc<viewer_audio::Content>>, tables: Option<engine_executable::executable_tables::Tables>) -> Self {
        Self { raids, triggers, audio, deferred_audio: None, tables }
    }

    pub fn with_deferred_audio(
        mut self,
        deferred: Arc<std::sync::OnceLock<Option<Arc<viewer_audio::Content>>>>,
    ) -> Self {
        self.deferred_audio = Some(deferred);
        self
    }

    fn audio_content(&self) -> Option<&Arc<viewer_audio::Content>> {
        self.audio
            .as_ref()
            .or_else(|| self.deferred_audio.as_ref()?.get()?.as_ref())
    }
}

#[derive(Clone)]
pub struct Product {
    pub raids: Option<Arc<RaidIcons>>,
    pub notes: Option<(u32, Arc<Vec<String>>)>,
    pub music: Option<(Hour, Arc<viewer_audio::Chances>)>,
    pub hour: Hour,
    pub complete: bool,
    request: Request,
    viewer: Option<u32>,
    music_evaluated: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Request {
    revision: u64,
    seek: u64,
    schema: u64,
    shown: (bool, bool),
}

struct Job {
    frame: Arc<DecodedFrame>,
    choice: perspective::Choice,
    content: Held,
    raids: bool,
    music: bool,
    whole: bool,
    request: Request,
    viewer: Option<Option<u32>>,
    campaign: bool,
    independent: bool,
}

struct WaitJob {
    reader: Arc<ViewReader>,
    seen_pub: u64,
    choice: perspective::Choice,
    content: Held,
    raids: bool,
    music: bool,
    whole: bool,
    revision: u64,
    shown: (bool, bool),
    viewer: Option<Option<u32>>,
    campaign: bool,
    independent: bool,
}

enum Work {
    Evaluate(Box<Job>),
    WaitAndEvaluate(Box<WaitJob>),
    Free(Box<dyn Send>),
}

struct Done {
    product: Option<Product>,
    missed_raids: Missed,
    missed_music: Missed,
    ns: u64,
    request: Request,
    independent: bool,
}

struct Chain {
    request: Request,
    content: std::sync::Weak<RaidAssets>,
    country: perspective::Country,
    hour: Hour,
    cycle: Cycle,
    icons: IconCache,
}

struct Open {
    reader: Arc<ViewReader>,
    jobs: mpsc::Sender<Work>,
    done: landed::Receiver<Done>,
    busy: bool,
    seen: Option<(Arc<DecodedFrame>, Request)>,
    handed: bool,
    handed_whole: bool,
    evaluating: Option<Hour>,
}

impl Open {
    fn new(views: &Views, needs: &[Need]) -> io::Result<Self> {
        let reader = Arc::new(views.reader_at(NAME, needs, Pace::Ready));
        let (jobs, receive) = mpsc::channel::<Work>();
        let (send, done) = landed::channel();
        let progress = views.progress_notifier();
        let views = views.clone();
        std::thread::Builder::new().name(NAME.into()).spawn(move || {
            viewer_runtime::worker_priority::enter(viewer_runtime::worker_priority::Class::Kept);
            let mut evaluating = Evaluating::default();
            for work in receive {
                let mut job = match work {
                    Work::Evaluate(job) => job,
                    Work::WaitAndEvaluate(wait) => {
                        let next_pub = wait.reader.wait_newer(wait.seen_pub, Duration::from_millis(250));
                        let Some((frame, _, seek, schema)) = (next_pub != wait.seen_pub)
                            .then(|| wait.reader.newest_seek_with_schema())
                            .flatten()
                        else {
                            let stale = Request { revision: 0, seek: 0, schema: 0, shown: wait.shown };
                            if send.send(Done { product: None, missed_raids: Missed::new(), missed_music: Missed::new(), ns: 0, request: stale, independent: wait.independent }).is_err() {
                                return;
                            }
                            progress();
                            continue;
                        };
                        Box::new(Job {
                            frame,
                            choice: wait.choice,
                            content: wait.content,
                            raids: wait.raids,
                            music: wait.music,
                            whole: wait.whole,
                            request: Request { revision: wait.revision, seek, schema, shown: wait.shown },
                            viewer: wait.viewer,
                            campaign: wait.campaign,
                            independent: wait.independent,
                        })
                    }
                    Work::Free(held) => {
                        drop(held);
                        continue;
                    }
                };
                let prof_t0 = std::env::var_os("BATTLEPLAN_PROFILE_LIVE").map(|_| Instant::now());
                let started = Instant::now();
                let mut missed_raids = Missed::new();
                let mut missed_music = Missed::new();
                if job.campaign {
                    views.require_script_variables(Arc::make_mut(&mut job.frame));
                }
                let prof_t1 = prof_t0.map(|_| Instant::now());
                let tables = job.content.tables;
                let product = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    engine_executable::executable_tables::scope(tables, || {
                        evaluating.evaluate(&job, &mut missed_raids, &mut missed_music)
                    })
                }));
                if let (Some(t0), Some(t1)) = (prof_t0, prof_t1) {
                    let ms = t0.elapsed().as_secs_f64() * 1000.0;
                    if ms >= 5.0 {
                        let missed_names: Vec<TableId> = missed_raids
                            .iter()
                            .chain(missed_music.iter())
                            .map(|&(t, _)| t)
                            .collect();
                        eprintln!(
                            "[PROF scripts] {:.1}ms (req_vars={:.1} eval={:.1}) h={} raids={} music={} whole={} missed={} ({:?})",
                            ms,
                            t1.duration_since(t0).as_secs_f64() * 1000.0,
                            t1.elapsed().as_secs_f64() * 1000.0,
                            job.frame.hour,
                            job.raids,
                            job.music,
                            job.whole,
                            missed_raids.len() + missed_music.len(),
                            missed_names,
                        );
                    }
                }
                let product = product.unwrap_or_else(|_| {
                    evaluating.failed(&job);
                    missed_raids.clear();
                    missed_music.clear();
                    Some(Product {
                        raids: Some(Arc::new(RaidIcons { report: RaidReport { worker_failed: true, ..Default::default() }, ..Default::default() })),
                        notes: None,
                        music: None,
                        hour: job.frame.hour,
                        complete: true,
                        request: job.request,
                        viewer: job.viewer.flatten(),
                        music_evaluated: true,
                    })
                });
                let (request, independent, ns) = (job.request, job.independent, started.elapsed().as_nanos() as u64);
                drop(job);
                if send.send(Done { product, missed_raids, missed_music, ns, request, independent }).is_err() {
                    return;
                }
                progress();
            }
        })?;
        Ok(Self { reader, jobs, done, busy: false, seen: None, handed: false, handed_whole: false, evaluating: None })
    }

    fn free(&self, held: impl Send + 'static) {
        let _ = self.jobs.send(Work::Free(Box::new(held)));
    }

    fn see(&mut self, frame: Option<(Arc<DecodedFrame>, Request)>) {
        if let Some(old) = std::mem::replace(&mut self.seen, frame) {
            self.free(old);
        }
    }
}

fn learning<T>(missed: &mut Missed, read: impl FnOnce() -> T) -> T {
    let (value, tables) = discovering_fields(read);
    missed.extend(tables);
    value
}

fn raid_notes(frame: &DecodedFrame, ours: u32) -> Vec<String> {
    let mut out = viewer_foundation::tables::Limitations::default();
    if let Ok(raids) = frame.complete_fields::<tables::Raids>(replay_data::rows::mask::<replay_data::rows::RaidRow>(&["parent_slot", "phase"])) {
        let own: Vec<_> = raids.iter().filter(|raid| raid.parent_slot == ours && raid.phase != 5).collect();
        out.note_raid_arrows(own.len(), own.iter().filter(|raid| raid.phase == 4).count());
    }
    out.into_lines()
}

fn ours(frame: &DecodedFrame, choice: &perspective::Choice) -> io::Result<u32> {
    let links: BTreeMap<u32, u32> = core::<tables::CountryLinks>(frame)?.iter().map(|link| (link.id, link.canonical_slot)).collect();
    let tags: BTreeMap<u32, String> = core::<tables::Countries>(frame)?.iter().map(|country| (country.canonical_slot, String::from_utf8_lossy(&country.tag).into_owned())).collect();
    perspective::viewer(frame, &links, &tags, &choice.country).map(|(slot, _)| slot)
}

#[derive(Default)]
struct Evaluating {
    chain: Option<Chain>,
    memo: Memo,
    kept: Option<map_products::music_inputs::Kept>,
    failed: Option<u64>,
    name_indexes: dashboard_text::triggers::world::NameIndexes,
}

struct Memo(map_products::music_inputs::Memo);

impl Default for Memo {
    fn default() -> Self {
        Self(map_products::music_inputs::Memo::by_identity())
    }
}

impl Evaluating {
    fn failed(&mut self, job: &Job) {
        self.chain = None;
        self.kept = None;
        self.failed = Some(job.request.seek);
    }

    fn evaluate(&mut self, job: &Job, missed_raids: &mut Missed, missed_music: &mut Missed) -> Option<Product> {
        let frame: &DecodedFrame = &job.frame;
        let ours = if job.viewer == Some(None) {
            Err("the map's vision did not resolve a viewing country".to_owned())
        } else {
            learning(missed_raids, || ours(frame, &job.choice)).map_err(|error| error.to_string())
        };
        let viewer = ours.as_ref().ok().copied().or(job.viewer.flatten());
        let music = if job.music { self.music(job, ours.clone(), missed_music) } else { None };
        let (raids, notes, complete) = if job.raids {
            self.raids(job, ours, missed_raids)
        } else {
            self.chain = None;
            (None, None, true)
        };
        if !missed_raids.is_empty() || !missed_music.is_empty() {
            return None;
        }
        Some(Product { raids, notes, music, hour: frame.hour, complete, request: job.request, viewer, music_evaluated: job.music })
    }

    fn music(&mut self, job: &Job, ours: Result<u32, String>, missed: &mut Missed) -> Option<(Hour, Arc<viewer_audio::Chances>)> {
        let frame: &DecodedFrame = &job.frame;
        let audio = job.content.audio_content().filter(|audio| !audio.music.songs.is_empty());
        let (Some(audio), Ok(ours)) = (audio, ours) else {
            self.kept = None;
            return None;
        };
        let (chances, kept) = learning(missed, || {
            let world = World::read(frame, job.content.triggers.facts()).with_name_indexes(&self.name_indexes);
            self.memo.0.chances_kept(frame, audio, ours, &world)
        });
        if !missed.is_empty() {
            return None;
        }
        let at = kept.hour();
        self.kept = Some(kept);
        Some((at, Arc::new(chances)))
    }

    fn raids(&mut self, job: &Job, ours: Result<u32, String>, missed: &mut Missed) -> (Option<Arc<RaidIcons>>, Option<(u32, Arc<Vec<String>>)>, bool) {
        let frame: &DecodedFrame = &job.frame;
        let assets = &job.content.raids;
        let ours = match ours {
            Ok(ours) => ours,
            Err(error) => {
                if job.independent {
                    self.chain = None;
                }
                return unavailable_raids(frame, job.viewer.flatten().unwrap_or_default(), error);
            }
        };
        if self.failed == Some(job.request.seek) {
            if job.campaign {
                return unavailable_raids(frame, ours, "the Scripts worker failed during this seek".to_owned());
            }
            return (None, None, true);
        }
        let restart = self.chain.as_ref().is_none_or(|chain| {
            chain.request.seek != job.request.seek || (job.independent && chain.request != job.request)
                || !std::ptr::eq(chain.content.as_ptr(), Arc::as_ptr(assets)) || chain.country != job.choice.country || frame.hour < chain.hour
        });
        if restart {
            self.chain = Some(Chain { request: job.request, content: Arc::downgrade(assets), country: job.choice.country.clone(), hour: frame.hour, cycle: Cycle::new(frame.branch, ours), icons: IconCache::default() });
        }
        let prof_raids = std::env::var_os("BATTLEPLAN_PROFILE_LIVE").is_some();
        let t_r0 = prof_raids.then(Instant::now);
        let world = match learning(missed, || World::new(frame, assets.trigger_content.facts()).map(|w| w.with_name_indexes(&self.name_indexes))) {
            Ok(world) => world,
            Err(reason) => {
                if job.independent {
                    self.chain = None;
                }
                return unavailable_raids(frame, if job.campaign { ours } else { 0 }, reason.to_string());
            }
        };
        let t_r1 = prof_raids.then(Instant::now);
        let paths = learning(missed, || HourPaths::new(assets, frame));
        let t_r2 = prof_raids.then(Instant::now);
        let layer = learning(missed, || HourLayer::new(assets, &world, ours, &paths));
        let t_r3 = prof_raids.then(Instant::now);
        let chain = self.chain.as_mut().expect("started above");
        let mut cycle = match chain.cycle.clone() {
            cycle if cycle.ours() == ours && cycle.branch() == frame.branch => cycle,
            _ => Cycle::new(frame.branch, ours),
        };
        let mut t_begin_ms = 0.0f64;
        let mut t_step_ms = 0.0f64;
        let mut t_icons_ms = 0.0f64;
        let icons = learning(missed, || {
            let tb = prof_raids.then(Instant::now);
            if let Err(reason) = cycle.begin(assets, &layer.sweep) {
                cycle = Cycle::restarted(frame.branch, ours, reason);
                let _ = cycle.begin(assets, &layer.sweep);
            }
            if let Some(t) = tb {
                t_begin_ms = t.elapsed().as_secs_f64() * 1000.0;
            }
            let ts = prof_raids.then(Instant::now);
            if job.whole {
                cycle.step_all(&layer.sweep);
            } else {
                cycle.step(&layer.sweep);
            }
            if let Some(t) = ts {
                t_step_ms = t.elapsed().as_secs_f64() * 1000.0;
            }
            let ti = prof_raids.then(Instant::now);
            let res = layer.icons(&cycle, &mut chain.icons);
            if let Some(t) = ti {
                t_icons_ms = t.elapsed().as_secs_f64() * 1000.0;
            }
            res
        });
        let t_r4 = prof_raids.then(Instant::now);
        let notes = learning(missed, || raid_notes(frame, ours));
        if let (Some(t0), Some(t1), Some(t2), Some(t3), Some(t4)) = (t_r0, t_r1, t_r2, t_r3, t_r4) {
            let tot = t0.elapsed().as_secs_f64() * 1000.0;
            if tot >= 5.0 {
                eprintln!(
                    "[PROF raids-eval] {:.1}ms (world={:.1} paths={:.1} layer={:.1} begin={:.1} step={:.1} icons={:.1} notes={:.1}) h={} whole={}",
                    tot,
                    t1.duration_since(t0).as_secs_f64() * 1000.0,
                    t2.duration_since(t1).as_secs_f64() * 1000.0,
                    t3.duration_since(t2).as_secs_f64() * 1000.0,
                    t_begin_ms,
                    t_step_ms,
                    t_icons_ms,
                    t4.elapsed().as_secs_f64() * 1000.0,
                    frame.hour,
                    job.whole,
                );
            }
        }
        if !missed.is_empty() {
            chain.icons = IconCache::default();
            return (None, None, false);
        }
        let complete = cycle.complete();
        if job.independent && !cycle.withheld().is_empty() {
            self.chain = None;
        } else {
            chain.cycle = cycle;
            chain.hour = frame.hour;
        }
        (Some(Arc::new(icons)), Some((ours, Arc::new(notes))), complete)
    }
}

fn unavailable_raids(frame: &DecodedFrame, viewer: u32, reason: String) -> (Option<Arc<RaidIcons>>, Option<(u32, Arc<Vec<String>>)>, bool) {
    (Some(Arc::new(RaidIcons::unavailable(frame, viewer, reason))), None, true)
}

#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub evaluations: BTreeMap<u32, u64>,
    pub whole: BTreeMap<u32, u64>,
    pub rated: u64,
    pub rows_behind: u64,
    pub skipped: u64,
    pub learning: u64,
    pub stale: u64,
    pub waited: u64,
    pub ran_out: u64,
    pub opened: u64,
    pub closed: u64,
}

impl Stats {
    pub fn summary(&self) -> Value {
        let spread = |held: &BTreeMap<u32, u64>| {
            let total: u64 = held.values().sum();
            let at = |share: f64| {
                let wanted = (share * total as f64).ceil().max(1.0) as u64;
                let mut seen = 0;
                held.iter().find(|(_, count)| {
                    seen += **count;
                    seen >= wanted
                }).map(|(tenths, _)| f64::from(*tenths) / 10.0)
            };
            json!({"count": total, "ms_p50": at(0.5), "ms_p99": at(0.99), "ms_worst": held.keys().next_back().map(|tenths| f64::from(*tenths) / 10.0)})
        };
        json!({
            "evaluations": spread(&self.evaluations), "whole_cycle_evaluations": spread(&self.whole),
            "music_withheld_by_its_rate": self.rated, "rows_behind_a_waiting_settle": self.rows_behind, "rows_skipped": self.skipped, "discarded_learning": self.learning,
            "dropped_stale": self.stale, "settles_that_waited": self.waited, "waits_that_ran_out": self.ran_out,
            "opened": self.opened, "closed": self.closed,
        })
    }
}

pub struct Scripts {
    content: Held,
    views: Option<Views>,
    shown: (bool, bool),
    choice: perspective::Choice,
    base_needs: Vec<Need>,
    needs: Vec<Need>,
    use_learned: bool,
    open: Option<Open>,
    product: Option<Landed<Product>>,
    policy: OrdersPolicy,
    lag_after_first_picture: bool,
    viewer: Option<Option<u32>>,
    applied: Option<Hour>,
    asked_at: Option<Duration>,
    pub clock: Clock,
    epoch: u64,
    stats: Stats,
    retiring: RetirementFlag,
    #[cfg(any(test, feature = "test-support"))]
    fail_worker_start: bool,
    #[cfg(test)]
    block_catch_up: bool,
}

#[derive(Clone)]
pub struct Schema {
    reader: Arc<ViewReader>,
    version: u64,
    revision: u64,
    shown: (bool, bool),
}

impl std::fmt::Debug for Schema {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Schema").field("version", &self.version).field("revision", &self.revision).finish_non_exhaustive()
    }
}

impl Schema {
    pub fn current(&self) -> bool {
        self.reader.schema_version() == self.version
    }
}

impl PartialEq for Schema {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.reader, &other.reader) && self.version == other.version && self.revision == other.revision && self.shown == other.shown
    }
}

#[cfg(test)]
fn blocking_catch_up(scripts: &Scripts) -> bool {
    scripts.block_catch_up
}

#[cfg(not(test))]
fn blocking_catch_up(_scripts: &Scripts) -> bool {
    false
}

impl Scripts {
    #[cfg(any(test, feature = "test-support"))]
    pub fn fail_worker_start_for_test(mut self) -> Self {
        self.fail_worker_start = true;
        self
    }

    pub fn for_first_picture(mut self, policy: OrdersPolicy) -> Self {
        self.lag_after_first_picture = policy.may_lag();
        self
    }

    fn campaign(&self) -> bool {
        self.lag_after_first_picture || self.policy.may_lag()
    }

    pub fn same_request(held: &View, asked: &View) -> bool {
        let (raids, sound) = Self::shown_in(asked);
        Self::matches_request(held, &asked.perspective, raids, sound)
    }

    pub fn matches_request(held: &View, perspective: &perspective::Choice, raids: bool, sound: bool) -> bool {
        let shown = Self::shown_in(held);
        shown == (raids, sound) && (shown == (false, false) || &held.perspective == perspective)
    }

    fn shown_in(view: &View) -> (bool, bool) {
        (view.graphics.counter(view.graphics.raid_icons), view.sound)
    }

    pub fn new(held: Held) -> Self {
        use replay_data::rows::{
            BuildingRow, CountryBuildingResourceRow, LexicalTokenRow, ProjectRow,
            ResearchTechnologyRow, StateBaseResourceRow, TechnologyDefinitionRow, mask,
        };
        let mut needs = Vec::new();
        joined(&mut needs, [
            (TableId::LocalPlayer, u64::MAX),
            (TableId::RaidPathDistances, u64::MAX),
            (TableId::RaidCountries, u64::MAX),
            (TableId::RaidCountryInputs, u64::MAX),
            (TableId::RaidTargetStatuses, u64::MAX),
            (TableId::Raids, u64::MAX),
            (TableId::RaidPlayerAllowedTypes, u64::MAX),
            (TableId::RaidTargets, u64::MAX),
            (TableId::RaidCooldowns, u64::MAX),
            (TableId::RaidAirSites, u64::MAX),
            (TableId::CountryCommandPower, u64::MAX),
            (TableId::Nukes, u64::MAX),
            (TableId::CompletedFocuses, u64::MAX),
            (TableId::ScriptFlags, u64::MAX),
            (TableId::GlobalSavedEventTargets, u64::MAX),
            (TableId::FactionMembers, u64::MAX),
            (TableId::ResourceDefinitions, u64::MAX),
            (TableId::StateDynamicModifiers, u64::MAX),
            (TableId::WarRelations, u64::MAX),
            (TableId::StateResourceInputs, u64::MAX),
            (TableId::StateResources, u64::MAX),
            (TableId::SliceReads, u64::MAX),
            (TableId::ScriptVariables, u64::MAX),
            (TableId::ScriptVariableNames, u64::MAX),
            (TableId::LexicalTokens, mask::<LexicalTokenRow>(&["literal"])),
            (TableId::StateBuildings, mask::<BuildingRow>(&["level", "healthy_level"])),
            (TableId::StateBaseResources, mask::<StateBaseResourceRow>(&["amount"])),
            (TableId::CountryBuildingResources, mask::<CountryBuildingResourceRow>(&["building", "count", "resource", "amount"])),
            (TableId::Projects, mask::<ProjectRow>(&["definition_id", "completed"])),
            (TableId::TechnologyDefinitions, mask::<TechnologyDefinitionRow>(&["id"])),
            (TableId::ResearchTechnologies, mask::<ResearchTechnologyRow>(&["classifier"])),
        ]);
        let mut scripts = Self::with(held, needs);
        scripts.use_learned = true;
        scripts
    }

    pub fn with(content: Held, mut needs: Vec<Need>) -> Self {
        joined(&mut needs, CORE.iter().map(|&table| (table, 0)));
        joined(&mut needs, [(TableId::Clock, replay_data::rows::mask::<replay_data::rows::ClockRow>(&["hour", "speed", "seed"]))]);
        Self {
            content,
            views: None,
            shown: (false, false),
            choice: perspective::Choice::default(),
            base_needs: needs.clone(),
            needs,
            use_learned: false,
            open: None,
            product: None,
            policy: OrdersPolicy::Bounded,
            lag_after_first_picture: false,
            viewer: None,
            applied: None,
            asked_at: None,
            clock: Clock::default(),
            epoch: 0,
            stats: Stats::default(),
            retiring: RetirementFlag::default(),
            #[cfg(any(test, feature = "test-support"))]
            fail_worker_start: false,
            #[cfg(test)]
            block_catch_up: false,
        }
    }

    pub fn product(&self) -> Option<&Product> {
        self.landed_product().map(|product| &**product)
    }

    pub fn schema(&self) -> Option<Schema> {
        let open = self.open.as_ref()?;
        Some(Schema { reader: Arc::clone(&open.reader), version: open.reader.schema_version(), revision: self.epoch, shown: self.shown })
    }

    fn landed_product(&self) -> Option<&Landed<Product>> {
        self.product.as_ref().filter(|product| {
            !self.policy.may_lag() || (self.request_current(product.request)
                && self.viewer.is_none_or(|viewer| product.viewer == viewer))
        })
    }

    fn request_current(&self, request: Request) -> bool {
        self.open.as_ref().is_some_and(|open| {
            request.revision == self.epoch && request.seek == open.reader.source_seek()
                && request.schema == open.reader.schema_version() && request.shown == self.shown
        })
    }

    fn exact_product(&self, hour: Hour) -> bool {
        self.product.as_ref().is_some_and(|product| self.answers_exactly(product, hour))
    }

    fn answers_exactly(&self, product: &Product, hour: Hour) -> bool {
        self.request_current(product.request) && self.viewer.is_none_or(|viewer| product.viewer == viewer)
            && product.hour == hour && product.complete
            && (!self.shown.1 || product.music_evaluated)
            && (!self.shown.0 || product.raids.is_some())
    }

    pub fn raids(&self, branch: replay_data::BranchId, ours: u32) -> Option<Landed<Arc<RaidIcons>>> {
        let product = self.landed_product()?;
        let icons = product.raids.clone().filter(|icons| match icons.built_for {
            Some((built, _, country)) => (built, country) == (branch, ours),
            None => icons.report.worker_failed,
        })?;
        Some(product.as_ref().map(|_| icons))
    }

    pub fn notes(&self, ours: u32) -> Option<Arc<Vec<String>>> {
        self.product()?.notes.as_ref().filter(|(country, _)| *country == ours).map(|(_, notes)| Arc::clone(notes))
    }

    pub fn music_at(&self) -> Option<(Hour, Arc<viewer_audio::Chances>)> {
        self.product()?.music.clone()
    }

    pub fn landed_music(&self) -> Option<Landed<Arc<viewer_audio::Chances>>> {
        let product = self.landed_product()?;
        let (_, music) = product.music.as_ref()?;
        Some(product.as_ref().map(|_| Arc::clone(music)))
    }

    pub fn stats(&self) -> &Stats {
        &self.stats
    }

    pub fn needs(&self) -> &[Need] {
        &self.needs
    }

    fn close(&mut self) -> Option<std::thread::JoinHandle<()>> {
        let product = self.product.take();
        let closing = self.open.take().and_then(|open| {
            self.stats.closed += 1;
            std::thread::Builder::new().name("scripts closing".into()).spawn(move || {
                viewer_runtime::worker_priority::enter(viewer_runtime::worker_priority::Class::Kept);
                drop((open, product));
            }).ok()
        });
        self.asked_at = None;
        self.epoch += 1;
        closing
    }

    fn show(&mut self, product: Option<Landed<Product>>) {
        if let Some(old) = std::mem::replace(&mut self.product, product) {
            match &self.open {
                Some(open) => open.free(old),
                None => drop(old),
            }
        }
    }

    fn ensure_open(&mut self) {
        if let Err(error) = self.open_worker() {
            eprintln!("The map's scripts at the head are refused: {error}");
        }
    }

    fn sync_needs_for_shown(&mut self) {
        if !self.use_learned {
            return;
        }
        let mut next = self.base_needs.clone();
        if self.shown.0 {
            joined(&mut next, raids_learned().into_iter().map(|need| (need.table, need.columns)));
        }
        if self.shown.1 {
            joined(&mut next, music_learned().into_iter().map(|need| (need.table, need.columns)));
        }
        self.needs = next;
    }

    fn open_worker(&mut self) -> io::Result<()> {
        if self.open.is_some() || self.shown == (false, false) {
            return Ok(());
        }
        #[cfg(any(test, feature = "test-support"))]
        if self.fail_worker_start {
            return Err(io::Error::other("fixture refused the Scripts worker"));
        }
        if self.views.is_none() {
            return Ok(());
        }
        self.sync_needs_for_shown();
        let views = self.views.as_ref().expect("checked");
        self.open = Some(Open::new(views, &self.needs)?);
        self.stats.opened += 1;
        Ok(())
    }

    fn receive(&mut self) {
        while let Some(done) = self.open.as_ref().and_then(|open| open.done.try_recv().ok()) {
            let _ = self.take(done);
        }
    }

    fn take(&mut self, done: Landed<Done>) -> bool {
        let Some(open) = &mut self.open else { return false };
        (open.busy, open.evaluating) = (false, None);
        if done.request.revision != self.epoch || (self.policy.may_lag() && !self.request_current(done.request)) {
            self.stats.stale += 1;
            return false;
        }
        if self.policy.may_lag() && !done.independent
            && done.product.as_ref().is_some_and(|product| !self.answers_exactly(product, product.hour))
        {
            let open = self.open.as_mut().expect("held above");
            (open.handed, open.handed_whole) = (false, false);
            self.stats.stale += 1;
            return false;
        }
        let tenths = (done.ns / 100_000) as u32;
        if done.product.is_some() {
            *self.stats.evaluations.entry(tenths).or_default() += 1;
            self.show(Some(done.map(|done| done.product.expect("checked"))));
            return false;
        }
        let done = done.into_inner();
        *self.stats.evaluations.entry(tenths).or_default() += 1;
        self.stats.learning += 1;
        remember_raids_learned(&done.missed_raids);
        remember_music_learned(&done.missed_music);
        joined(&mut self.needs, done.missed_raids);
        joined(&mut self.needs, done.missed_music);
        let open = self.open.as_mut().expect("held above");
        open.reader.declare_only_needs(&self.needs);
        open.see(None);
        (open.handed, open.handed_whole) = (false, false);
        true
    }

    fn ask_rows(&mut self) {
        if let Some(open) = &self.open {
            open.reader.ready();
        }
    }

    fn music_due(&mut self, whole: bool) -> bool {
        if !self.shown.1 {
            return false;
        }
        let now = self.clock.now();
        if !whole && self.asked_at.is_some_and(|asked| now.saturating_sub(asked) < MUSIC_RATE.interval()) {
            self.stats.rated += 1;
            return false;
        }
        self.asked_at = Some(now);
        true
    }

    fn offer(&mut self, whole: bool) {
        let Some(open) = self.open.as_mut() else { return };
        let Some((frame, _, seek, schema)) = open.reader.newest_seek_with_schema() else { return };
        let request = Request { revision: self.epoch, seek, schema, shown: self.shown };
        let independent = self.policy.may_lag();
        if independent && (seek != open.reader.source_seek() || schema != open.reader.schema_version()) {
            return;
        }
        if !open.seen.as_ref().is_some_and(|(seen, at)| Arc::ptr_eq(seen, &frame) && (!independent || *at == request)) {
            if open.seen.is_some() && !open.handed {
                self.stats.skipped += 1;
            }
            open.see(Some((Arc::clone(&frame), request)));
            (open.handed, open.handed_whole) = (false, false);
        }
        if open.busy || (open.handed && (!whole || open.handed_whole)) {
            return;
        }
        let campaign = self.campaign();
        let music = self.music_due(whole);
        let open = self.open.as_mut().expect("held above");
        let job = Job { frame, choice: self.choice.clone(), content: self.content.clone(), raids: self.shown.0, music, whole, request, viewer: self.viewer, campaign, independent };
        if open.jobs.send(Work::Evaluate(Box::new(job))).is_ok() {
            (open.busy, open.handed, open.handed_whole) = (true, true, whole);
            open.evaluating = open.seen.as_ref().map(|(frame, _)| frame.hour);
        }
    }

    fn catch_up(&mut self, settling: Settling) -> io::Result<()> {
        let Some(hour) = self.applied else { return Ok(()) };
        if self.shown == (false, false) {
            return Ok(());
        }
        self.stats.waited += 1;
        let blocking = blocking_catch_up(self);
        let until = (!blocking).then(|| Instant::now() + settling.waiting(CATCH_UP));
        let ran_out = |why: String, stats: &mut Stats| {
            stats.ran_out += 1;
            if settling.strict() { Err(io::Error::other(why)) } else { Ok(()) }
        };
        let music = self.shown.1;
        let independent = self.policy.may_lag();
        let campaign = self.campaign();
        loop {
            if self.retiring.requested() {
                return Err(io::Error::from(io::ErrorKind::Interrupted));
            }
            let whole = if campaign { self.exact_product(hour) } else { self.product.as_ref().is_some_and(|product| {
                self.open.as_ref().is_some_and(|open| product.request.schema == open.reader.schema_version())
                    && product.hour == hour
                    && product.complete
                    && (!music || product.music.as_ref().is_some_and(|(at, _)| *at == hour))
            }) };
            if whole && (independent || !self.open.as_ref().is_some_and(|open| open.busy)) {
                return Ok(());
            }
            let Some(open) = &mut self.open else { return Ok(()) };
            let left = until.map(|until| until.saturating_duration_since(Instant::now()));
            if left.is_some_and(|left| left.is_zero()) {
                return ran_out(format!("The {NAME} layer did not reach hour {hour} in {CATCH_UP:?}"), &mut self.stats);
            }
            if open.busy {
                let poll = left.map_or(RetirementFlag::POLL, |left| left.min(RetirementFlag::POLL));
                let done = match open.done.recv_timeout(poll) {
                    Ok(done) => done,
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        (open.busy, open.evaluating) = (false, None);
                        return Err(io::Error::other(format!("The {NAME} layer's worker stopped before answering for hour {hour}")));
                    }
                };
                self.take(done);
                continue;
            }
            let Some(frame) = open.reader.frame() else {
                self.ask_rows();
                return Ok(());
            };
            if frame.hour != hour {
                self.stats.rows_behind += 1;
                self.ask_rows();
                return Ok(());
            }
            self.offer(true);
            if !self.open.as_ref().is_some_and(|open| open.busy) {
                return Ok(());
            }
        }
    }

    fn resolve_viewer(&mut self, upstream: &Upstream<'_>) {
        if !self.campaign() {
            return;
        }
        self.set_viewer(upstream.get::<Vision>().map(Vision::ours));
    }

    fn set_viewer(&mut self, viewer: Option<Option<u32>>) {
        if self.viewer != viewer {
            self.viewer = viewer;
            if let Some(open) = &mut self.open {
                (open.handed, open.handed_whole) = (false, false);
            }
        }
    }
}

impl Layer for Scripts {
    fn retirement(&self) -> Option<Retirement> {
        self.campaign().then(|| self.retiring.handle())
    }

    fn name(&self) -> &'static str {
        NAME
    }

    fn placed(&mut self, _view: &View) -> Option<u64> {
        Some(0)
    }

    fn inputs_changed(&self) -> bool {
        self.content.deferred_audio.as_ref().is_some_and(|slot| slot.get().is_some())
    }

    fn inputs(&mut self, view: &View, inputs: &mut Inputs<'_>) -> io::Result<()> {
        let shown = Self::shown_in(view);
        let campaign = self.campaign();
        let audio_arrived = self.inputs_changed();
        if audio_arrived {
            self.content.audio = self.content.audio_content().cloned();
            self.content.deferred_audio = None;
        }
        let music_arrived = audio_arrived && shown.1 && self.content.audio.as_ref().is_some_and(|audio| !audio.music.songs.is_empty());
        if music_arrived || (shown != (false, false) && view.perspective != self.choice) || (campaign && shown != self.shown) {
            self.choice = view.perspective.clone();
            self.show(None);
            self.epoch += 1;
            if campaign || music_arrived {
                self.asked_at = None;
            }
            if let Some(open) = &mut self.open {
                (open.handed, open.handed_whole) = (false, false);
            }
        }
        if shown != self.shown {
            self.shown = shown;
            self.show(None);
            if self.use_learned {
                self.sync_needs_for_shown();
                if let Some(open) = &mut self.open {
                    open.reader.declare_only_needs(&self.needs);
                    open.see(None);
                    (open.handed, open.handed_whole) = (false, false);
                }
            }
        }
        if shown == (false, false) {
            drop(self.close());
            return Ok(());
        }
        if campaign {
            self.open_worker().map_err(|error| io::Error::other(format!("could not start the Scripts worker: {error}")))?;
        } else {
            self.ensure_open();
        }
        inputs.table(TableId::Countries, true)
    }

    fn views(&mut self, store: &viewer_layer_core::playhead_host::views::Store) -> io::Result<()> {
        self.views = Some(store.handle());
        Ok(())
    }

    fn compose(&mut self, mirrors: &Mirrors) -> io::Result<()> {
        self.applied = mirrors.get(TableId::Countries).and_then(|mirror| mirror.head()).or(self.applied);
        self.show(None);
        self.epoch += 1;
        self.asked_at = None;
        if let Some(open) = &mut self.open {
            (open.handed, open.handed_whole) = (false, false);
        }
        if self.shown != (false, false) {
            let can_start = self.open.as_ref().is_some_and(|open| !open.busy);
            if can_start {
                let independent = self.policy.may_lag();
                let seen_pub = self.open.as_ref().expect("checked above").reader.published();
                let ready_now = self.open.as_ref().expect("checked above").reader.newest_seek_with_schema().is_some_and(|(frame, _, seek, _)| {
                    Some(frame.hour) == self.applied
                        && (!independent || seek == self.open.as_ref().expect("checked above").reader.source_seek())
                });
                if ready_now {
                    self.offer(true);
                } else if self.views.as_ref().is_some_and(Views::is_posting) {
                    let campaign = self.campaign();
                    let music = self.music_due(true);
                    let open = self.open.as_mut().expect("checked above");
                    let wait = WaitJob {
                        reader: Arc::clone(&open.reader),
                        seen_pub,
                        choice: self.choice.clone(),
                        content: self.content.clone(),
                        raids: self.shown.0,
                        music,
                        whole: true,
                        revision: self.epoch,
                        shown: self.shown,
                        viewer: self.viewer,
                        campaign,
                        independent,
                    };
                    if open.jobs.send(Work::WaitAndEvaluate(Box::new(wait))).is_ok() {
                        (open.busy, open.handed, open.handed_whole) = (true, true, true);
                        open.evaluating = self.applied;
                    }
                }
            }
        }
        Ok(())
    }

    fn apply(&mut self, step: &Step, _mirrors: &Mirrors) {
        self.applied = Some(step.last());
    }

    fn made_at(&self, head: Hour) -> bool {
        self.shown == (false, false) || if self.campaign() { self.exact_product(head) } else { self.product.as_ref().is_some_and(|product| {
            self.open.as_ref().is_some_and(|open| product.request.schema == open.reader.schema_version())
                && product.hour == head
                && product.complete
        }) }
    }

    fn behind_bound(&self) -> u32 {
        Rate::a_publication().behind()
    }

    fn lags_while_playing(&self) -> bool {
        self.policy.may_lag()
    }

    fn lags_at_playing_end(&self) -> bool {
        false
    }

    fn first_picture_shown(&mut self, _view: &View) -> bool {
        if std::mem::take(&mut self.lag_after_first_picture) {
            self.policy = OrdersPolicy::MayLag;
        }
        false
    }

    fn ask(&mut self, mirrors: &Mirrors, upstream: &Upstream<'_>) -> io::Result<bool> {
        self.ask_settling(mirrors, upstream, Settling::Step { late: false })
    }

    fn ask_settling(&mut self, _mirrors: &Mirrors, upstream: &Upstream<'_>, settling: Settling) -> io::Result<bool> {
        if self.shown == (false, false) {
            return Ok(false);
        }
        self.ensure_open();
        self.resolve_viewer(upstream);
        self.receive();
        if self.applied.is_none_or(|hour| !self.made_at(hour)) {
            self.offer(settling.waits() || self.product.is_none());
        }
        self.ask_rows();
        Ok(true)
    }

    fn join(&mut self, _mirrors: &Mirrors, upstream: &Upstream<'_>, settling: Settling) -> io::Result<()> {
        if self.shown == (false, false) {
            return Ok(());
        }
        self.ensure_open();
        self.resolve_viewer(upstream);
        self.receive();
        if settling.waits() {
            if !self.policy.may_lag() && self.applied.is_none_or(|hour| !self.made_at(hour)) {
                self.offer(true);
            }
            self.catch_up(settling)?;
            self.ask_rows();
        }
        Ok(())
    }

    fn settle(&mut self, mirrors: &Mirrors, settling: Settling) -> io::Result<()> {
        self.settle_with(mirrors, &Upstream::new(&[]), settling)
    }

    fn settle_with(&mut self, mirrors: &Mirrors, upstream: &Upstream<'_>, settling: Settling) -> io::Result<()> {
        self.ask_settling(mirrors, upstream, settling)?;
        self.join(mirrors, upstream, settling)
    }

    fn carried(&self) -> Carried {
        Carried { entities: usize::from(self.open.is_some() && self.product().is_some_and(|product| !product.complete)) }
    }

    fn published(&self) -> Published {
        if self.campaign() && self.shown == (false, false) {
            return Published::Current;
        }
        if self.policy.may_lag() {
            return match (self.product(), self.applied) {
                (Some(product), Some(hour)) if product.hour == hour => Published::Current,
                (Some(product), _) => Published::Cadence(product.hour),
                (None, _) => Published::Nothing,
            };
        }
        let Some(open) = &self.open else {
            return self.product.as_ref().map_or(Published::Nothing, |product| Published::Cadence(product.hour));
        };
        let seen = open.seen.as_ref().map(|(frame, _)| frame.hour);
        match (&self.product, seen) {
            (Some(product), Some(seen)) if product.hour >= seen => Published::Current,
            (Some(_), Some(seen)) if open.busy && open.evaluating == Some(seen) => Published::Current,
            (Some(product), _) => Published::Cadence(product.hour),
            (None, _) => Published::Nothing,
        }
    }

    fn held(&self) -> usize {
        self.needs.capacity() * std::mem::size_of::<Need>()
            + self.product.as_ref().map_or(0, |product| {
                product.raids.as_ref().map_or(0, |icons| icons.icons.capacity() * 256)
                    + product.notes.as_ref().map_or(0, |(_, notes)| notes.iter().map(String::capacity).sum::<usize>())
                    + product.music.as_ref().map_or(0, |(_, music)| music.weights.capacity() * 16 + music.refusals.iter().map(String::capacity).sum::<usize>())
            })
    }

    fn any(&self) -> &dyn std::any::Any {
        self
    }
}

pub fn drawn<'a>(side: viewer_layer_core::playhead_host::LayerParts<'a>) -> Option<&'a Scripts> {
    side.drawn::<Scripts>(NAME)
}

pub fn raids(side: viewer_layer_core::playhead_host::LayerParts<'_>, branch: replay_data::BranchId, ours: u32) -> Option<Landed<Arc<RaidIcons>>> {
    drawn(side)?.raids(branch, ours)
}

pub fn notes(side: &MapSide<impl viewer_layer_core::playhead_host::PlaybackProducts>, ours: u32) -> Option<Arc<Vec<String>>> {
    drawn(side.layer_parts())?.notes(ours)
}

pub fn music(side: &MapSide<impl viewer_layer_core::playhead_host::PlaybackProducts>) -> Option<Landed<Arc<viewer_audio::Chances>>> {
    drawn(side.layer_parts())?.landed_music()
}

pub fn summary(side: &MapSide<impl viewer_layer_core::playhead_host::PlaybackProducts>) -> Value {
    let Some(layer) = side.parts().and_then(|(_, layers)| layers.iter().find_map(|layer| layer.any().downcast_ref::<Scripts>())) else { return Value::Null };
    json!({
        "stats": layer.stats().summary(),
        "music_rate_a_second": MUSIC_RATE.makings_a_second(),
        "music_hour": layer.product().and_then(|product| product.music.as_ref().map(|(hour, _)| *hour)),
        "tables": layer.needs().iter().map(|need| format!("{:?}", need.table)).collect::<Vec<_>>(),
        "hour": layer.product().map(|product| product.hour),
        "cycle_complete": layer.product().map(|product| product.complete),
        "held": Layer::held(layer),
    })
}

#[cfg(test)]
mod tests;
