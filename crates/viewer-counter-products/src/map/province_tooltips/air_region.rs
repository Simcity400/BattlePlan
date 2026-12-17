use job_priority::SpawnCarried as _;
use super::{Arg, Context, line};
use replay_data::{BranchId, Hour, rows::tables};
use replay_derive::air_region_derive as derive;
use replay_frame::frame::DecodedFrame;
use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
};
use viewer_foundation::tooltip_text::Tooltip;

pub trait RosterSamples {
    fn first_hour(&self, branch: BranchId, hour: Hour) -> Option<Hour>;
    fn eligible(&self, branch: BranchId, hour: Hour, slot: u32) -> Result<bool, String>;
}

pub trait Rosters {
    fn visiting_pass(
        &self,
        branch: BranchId,
        hour: Hour,
        slot: u32,
    ) -> Option<Result<Option<Hour>, String>>;
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Roster {
    listed: Vec<u64>,
    eligible: Vec<u64>,
}

impl Roster {
    fn set(bits: &mut Vec<u64>, slot: u32) {
        let (word, bit) = (slot as usize / 64, slot % 64);
        if bits.len() <= word {
            bits.resize(word + 1, 0);
        }
        bits[word] |= 1 << bit;
    }

    fn get(bits: &[u64], slot: u32) -> bool {
        bits.get(slot as usize / 64)
            .is_some_and(|word| word & (1 << (slot % 64)) != 0)
    }

    fn eligible(&self, slot: u32) -> Option<bool> {
        Self::get(&self.listed, slot).then(|| Self::get(&self.eligible, slot))
    }

    pub fn of(
        rows: &[replay_data::rows::AirDailyRosterRow],
        links: &[replay_data::rows::CountryLinkRow],
    ) -> Result<Self, String> {
        let mut roster = Self::default();
        for row in rows {
            let slot = links
                .binary_search_by_key(&row.country, |link| link.id)
                .map(|at| links[at].canonical_slot)
                .map_err(|_| format!("AirDailyRoster country {} has no CountryLink", row.country))?;
            Self::set(&mut roster.listed, slot);
            if row.eligible {
                Self::set(&mut roster.eligible, slot);
            }
        }
        Ok(roster)
    }

    fn bytes(&self) -> usize {
        (self.listed.capacity() + self.eligible.capacity()) * size_of::<u64>()
    }
}

type Sample = Result<Arc<Roster>, String>;

pub const SUPERSEDED: &str = "the air roster search was superseded";

pub struct Span {
    pub first: Hour,
    pub last: Hour,
    pub samples: Vec<(Hour, Result<Roster, String>)>,
}

pub trait SampleSource: Send + Sync {
    fn span(&self, branch: BranchId, hour: Hour, superseded: &dyn Fn() -> bool) -> Result<Span, String>;

    fn first_hour(&self, branch: BranchId, hour: Hour) -> Option<Hour>;
}

pub fn roster(decoded: &DecodedFrame) -> Result<Roster, String> {
    let rows = decoded
        .complete::<tables::AirDailyRoster>()
        .map_err(|error| error.to_string())?;
    let links = decoded
        .complete::<tables::CountryLinks>()
        .map_err(|error| error.to_string())?;
    Roster::of(rows, links)
}

const KEPT: usize = 8;

pub struct Sampler {
    source: Box<dyn SampleSource>,
    hours: Mutex<BTreeMap<(BranchId, Hour), Sample>>,
    spans: Mutex<VecDeque<(BranchId, Hour, Hour)>>,
    distinct: Mutex<HashSet<Arc<Roster>>>,
    blocks: AtomicUsize,
    reading: Mutex<()>,
}

impl Sampler {
    pub fn new(source: Box<dyn SampleSource>) -> Self {
        Self {
            source,
            hours: Mutex::default(),
            spans: Mutex::default(),
            distinct: Mutex::default(),
            blocks: AtomicUsize::new(0),
            reading: Mutex::default(),
        }
    }

    pub fn held(&self) -> (usize, usize, usize, usize) {
        let hours = self.hours.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let distinct = self.distinct.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let spans = self.spans.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        let bytes = hours.len() * (size_of::<(BranchId, Hour)>() + size_of::<Sample>()) + distinct.iter().map(|roster| roster.bytes() + size_of::<Roster>()).sum::<usize>();
        (hours.len(), spans, distinct.len(), bytes)
    }

    fn intern(&self, roster: Roster) -> Arc<Roster> {
        let mut distinct = self
            .distinct
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(held) = distinct.get(&roster) {
            return Arc::clone(held);
        }
        let roster = Arc::new(roster);
        distinct.insert(Arc::clone(&roster));
        roster
    }

    fn keep(&self, branch: BranchId, span: Span) {
        let mut hours = self.hours.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for (at, sample) in span.samples {
            hours.entry((branch, at)).or_insert_with(|| sample.map(|roster| self.intern(roster)));
        }
        let mut spans = self.spans.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        spans.push_back((branch, span.first, span.last));
        if spans.len() <= KEPT {
            return;
        }
        while spans.len() > KEPT {
            spans.pop_front();
        }
        hours.retain(|&(of, at), _| spans.iter().any(|&(branch, first, last)| branch == of && first <= at && at <= last));
        drop(hours);
        self.distinct
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .retain(|roster| Arc::strong_count(roster) > 1);
    }

    fn eligible(&self, branch: BranchId, hour: Hour, slot: u32, superseded: &dyn Fn() -> bool) -> Result<bool, String> {
        let held = || {
            self.hours
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&(branch, hour))
                .cloned()
        };
        let roster = match held() {
            Some(roster) => roster,
            None => {
                if superseded() {
                    return Err(SUPERSEDED.into());
                }
                let _reading = self.reading.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                match held() {
                    Some(roster) => roster,
                    None => {
                        self.blocks.fetch_add(1, Ordering::AcqRel);
                        let mut span = self.source.span(branch, hour, superseded)?;
                        if !span.samples.iter().any(|(at, _)| *at == hour) {
                            span.samples.push((hour, Err(format!("hour {hour} of branch {branch} is not recorded"))));
                            span.first = span.first.min(hour);
                            span.last = span.last.max(hour);
                        }
                        self.keep(branch, span);
                        held().unwrap_or_else(|| Err(format!("hour {hour} of branch {branch} is not recorded")))
                    }
                }
            }
        };
        roster?
            .eligible(slot)
            .ok_or_else(|| format!("the daily air roster at hour {hour} lacks country slot {slot}"))
    }
}

struct Asking<'a>(&'a Sampler, &'a dyn Fn() -> bool);

impl RosterSamples for Asking<'_> {
    fn first_hour(&self, branch: BranchId, hour: Hour) -> Option<Hour> {
        self.0.source.first_hour(branch, hour)
    }

    fn eligible(&self, branch: BranchId, hour: Hour, slot: u32) -> Result<bool, String> {
        self.0.eligible(branch, hour, slot, self.1)
    }
}

pub struct RosterHistory(Arc<Sampler>);

impl RosterHistory {
    pub fn of(sampler: Arc<Sampler>) -> Self {
        Self(sampler)
    }

    pub fn sampler(&self) -> &Arc<Sampler> {
        &self.0
    }

    pub fn visited(&self, branch: BranchId, pass: Hour, slot: u32) -> Result<bool, String> {
        let asking = Asking(&self.0, &|| false);
        let first = asking
            .first_hour(branch, pass)
            .ok_or_else(|| format!("branch {branch} is not recorded"))?;
        if pass <= first {
            return Ok(false);
        }
        derive::pass_visited(
            pass,
            asking.eligible(branch, pass - 1, slot)?,
            asking.eligible(branch, pass, slot)?,
        )
    }

    pub fn visiting_pass(&self, branch: BranchId, hour: Hour, slot: u32) -> Result<Option<Hour>, String> {
        visiting_pass(&Asking(&self.0, &|| false), branch, hour, slot)
    }
}

type Key = (BranchId, Hour, u32);
type Answer = Result<Option<Hour>, String>;

#[derive(Default)]
struct Demand {
    latest: Option<Key>,
    searching: Option<Key>,
    closed: bool,
}

struct Shared {
    samples: Arc<Sampler>,
    superseded: Box<dyn Fn() -> bool + Send + Sync>,
    answers: Mutex<BTreeMap<Key, Answer>>,
    demand: Arc<(Mutex<Demand>, Condvar)>,
    generation: AtomicU64,
    answered: (Mutex<()>, Condvar),
    stopped: Mutex<Option<String>>,
    wake: Box<dyn Fn() + Send + Sync>,
}

impl Shared {
    fn run_one(&self) -> bool {
        let key = {
            let (demand, _) = &*self.demand;
            let mut demand = demand
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if demand.closed {
                return false;
            }
            match demand.latest {
                Some(key) => {
                    demand.searching = Some(key);
                    key
                }
                None => return true,
            }
        };
        let (branch, hour, slot) = key;
        let answer = visiting_pass(&self.asking(), branch, hour, slot);
        let (demand, _) = &*self.demand;
        let mut demand = demand
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        demand.searching = None;
        if demand.closed {
            return false;
        }
        if answer.as_ref().err().map(String::as_str) == Some(SUPERSEDED) {
            return true;
        }
        self.keep(key, answer);
        if demand.latest == Some(key) {
            demand.latest = None;
        }
        drop(demand);
        self.advance();
        true
    }

    fn asking(&self) -> Asking<'_> {
        Asking(&self.samples, &*self.superseded)
    }

    fn answer(&self, key: Key) -> Option<Answer> {
        self.answers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&key)
            .cloned()
    }

    fn keep(&self, key: Key, answer: Answer) {
        let mut answers = self
            .answers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        answers.retain(|&(branch, _, slot), _| (branch, slot) != (key.0, key.2));
        answers.insert(key, answer);
    }

    fn launched(&self, spawned: std::io::Result<()>) -> Result<(), String> {
        spawned.map_err(|error| {
            let reason = format!("the air roster worker failed to start: {error}");
            *self
                .stopped
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(reason.clone());
            self.advance();
            reason
        })
    }

    fn advance(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        {
            let (gate, signal) = &self.answered;
            let _held = gate
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            signal.notify_all();
        }
        (self.wake)();
    }
}

struct Exit(Arc<Shared>);
impl Drop for Exit {
    fn drop(&mut self) {
        let closed = self
            .0
            .demand
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .closed;
        if closed {
            return;
        }
        *self
            .0
            .stopped
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(
            if std::thread::panicking() {
                "the air roster worker panicked"
            } else {
                "the air roster worker stopped"
            }
            .into(),
        );
        self.0.advance();
    }
}

pub struct PassRosters {
    shared: Arc<Shared>,
    started: AtomicBool,
    spawn: bool,
}

impl PassRosters {
    pub fn of(sampler: Arc<Sampler>, wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self::with_sampler(sampler, wake, true)
    }

    fn with_sampler(
        samples: Arc<Sampler>,
        wake: impl Fn() + Send + Sync + 'static,
        spawn: bool,
    ) -> Self {
        let demand: Arc<(Mutex<Demand>, Condvar)> = Arc::default();
        let superseded = {
            let demand = Arc::clone(&demand);
            move || {
                let demand = demand
                    .0
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                demand.closed || demand.latest != demand.searching
            }
        };
        Self {
            shared: Arc::new(Shared {
                samples,
                superseded: Box::new(superseded),
                answers: Mutex::default(),
                demand,
                generation: AtomicU64::new(0),
                answered: Default::default(),
                stopped: Mutex::default(),
                wake: Box::new(wake),
            }),
            started: AtomicBool::new(false),
            spawn,
        }
    }

    pub fn sampler(&self) -> &Arc<Sampler> {
        &self.shared.samples
    }

    pub fn generation(&self) -> u64 {
        self.shared.generation.load(Ordering::Acquire)
    }

    pub fn wait_beyond(&self, generation: u64) {
        let (gate, signal) = &self.shared.answered;
        let mut held = gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while self.generation() <= generation {
            held = signal
                .wait(held)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    fn start(&self) -> Result<(), String> {
        if !self.spawn || self.started.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        let shared = Arc::clone(&self.shared);
        let spawned = std::thread::Builder::new()
            .name("air roster history".into())
            .spawn_carried(move || {
                let _exit = Exit(Arc::clone(&shared));
                viewer_runtime::worker_priority::lowest_priority();
                loop {
                    {
                        let (demand, signal) = &*shared.demand;
                        let mut held = demand
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        while held.latest.is_none() && !held.closed {
                            held = signal
                                .wait(held)
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                        }
                    }
                    if !shared.run_one() {
                        return;
                    }
                }
            })
            .map(drop);
        self.shared.launched(spawned)
    }
}

impl Drop for PassRosters {
    fn drop(&mut self) {
        let (demand, signal) = &*self.shared.demand;
        demand
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .closed = true;
        signal.notify_all();
    }
}

impl Rosters for PassRosters {
    fn visiting_pass(
        &self,
        branch: BranchId,
        hour: Hour,
        slot: u32,
    ) -> Option<Result<Option<Hour>, String>> {
        let key = (branch, hour, slot);
        if let Some(answer) = self.shared.answer(key) {
            return Some(answer);
        }
        if let Some(reason) = self
            .shared
            .stopped
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
        {
            return Some(Err(reason));
        }
        if let Err(reason) = self.start() {
            return Some(Err(reason));
        }
        let (demand, signal) = &*self.shared.demand;
        let mut demand = demand
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(answer) = self.shared.answer(key) {
            return Some(answer);
        }
        if demand.latest != Some(key) {
            demand.latest = Some(key);
            signal.notify_all();
        }
        None
    }
}

const KEYS: [(u32, &str, &str); 9] = [
    (
        0,
        "AIR_VIEW_DAMAGE_TO_BUILDINGS_BY_US",
        "AIR_VIEW_DAMAGE_TO_BUILDINGS_BY_ENEMY",
    ),
    (
        1,
        "AIR_VIEW_DAMAGE_TO_SHIPS_BY_US",
        "AIR_VIEW_DAMAGE_TO_SHIPS_BY_ENEMY",
    ),
    (
        2,
        "AIR_VIEW_DAMAGE_TO_DIVISIONS_BY_US",
        "AIR_VIEW_DAMAGE_TO_DIVISIONS_BY_ENEMY",
    ),
    (
        3,
        "AIR_VIEW_DAMAGE_DISRUPTED_PLANES_BY_US",
        "AIR_VIEW_DAMAGE_DISRUPTED_PLANES_BY_ENEMY",
    ),
    (
        4,
        "AIR_VIEW_DAMAGE_FROM_PLANES_BY_US",
        "AIR_VIEW_DAMAGE_FROM_PLANES_BY_ENEMY",
    ),
    (
        5,
        "AIR_VIEW_DAMAGE_FROM_AA_BY_US",
        "AIR_VIEW_DAMAGE_FROM_AA_BY_ENEMY",
    ),
    (
        6,
        "AIR_VIEW_DAMAGE_TO_LOGISTICS_BY_US",
        "AIR_VIEW_DAMAGE_TO_LOGISTICS_BY_ENEMY",
    ),
    (
        7,
        "AIR_VIEW_DAMAGE_TO_RAILWAY_GUNS_BY_US",
        "AIR_VIEW_DAMAGE_TO_RAILWAY_GUNS_BY_ENEMY",
    ),
    (
        10,
        "AIR_VIEW_DAMAGE_FROM_TRAINS_BY_US",
        "AIR_VIEW_DAMAGE_FROM_TRAINS_BY_ENEMY",
    ),
];

fn fixed_round(value: i64) -> i32 {
    let biased = if value < 0 {
        value.wrapping_sub(50_000)
    } else {
        value.wrapping_add(50_000)
    };
    (biased / 100_000) as i32
}

fn value(context: &Context<'_>, item: derive::Item) -> Result<String, String> {
    let text = match item.cause {
        0 | 1 | 2 | 6 | 7 => content_reader_parser::fixed5::fixed5_to_string(item.amount, 2),
        3 => context.loc(
            "AIRWING_DISRUPTED_VAL",
            &[("VAL", Arg::Fixed5(item.amount))],
        )?,
        _ => fixed_round(item.amount).to_string(),
    };
    let colour = if item.ours() { 'G' } else { 'R' };
    Ok(format!("\u{11}{colour}{text}\u{11}!"))
}

fn item_line(context: &Context<'_>, item: derive::Item) -> Result<String, String> {
    let (_, ours, theirs) = KEYS
        .iter()
        .find(|(cause, _, _)| *cause == item.cause)
        .ok_or_else(|| {
            format!(
                "no strategic air view tooltip for damage cause {}",
                item.cause
            )
        })?;
    let label = context.loc(if item.ours() { ours } else { theirs }, &[])?;
    let label = label.split('\n').next().unwrap_or_default().to_owned();
    Ok(format!("{label}: {}", value(context, item)?))
}

fn retained<'a>(
    context: &'a Context<'_>,
    rows: &'a [replay_data::rows::AirRegionCombatRow],
) -> Result<Option<derive::Retained<'a>>, String> {
    let Some(region) = context
        .content
        .region_of
        .get(&(context.province.id))
        .copied()
    else {
        return Ok(None);
    };
    let ours = context.vision.ours();
    let Some(row) = rows
        .iter()
        .find(|row| row.region == region && context.slot(row.country) == Ok(ours))
    else {
        return Ok(None);
    };
    let timeout = *context
        .content
        .province_hover
        .air_log_timeout
        .as_ref()
        .map_err(Clone::clone)?;
    let Some(pass) = context
        .rosters
        .visiting_pass(context.frame.branch, context.frame.hour, ours)
    else {
        return Ok(None);
    };
    Ok(Some(derive::retained_through(row, pass?, timeout)))
}

fn visiting_pass(
    samples: &dyn RosterSamples,
    branch: BranchId,
    hour: Hour,
    slot: u32,
) -> Result<Option<Hour>, String> {
    let first = samples
        .first_hour(branch, hour)
        .ok_or_else(|| format!("branch {branch} is not recorded"))?;
    derive::visiting_pass(hour, first, |pass| {
        derive::pass_visited(
            pass,
            samples.eligible(branch, pass - 1, slot)?,
            samples.eligible(branch, pass, slot)?,
        )
    })
}

pub(super) fn append(context: &Context<'_>, out: &mut Tooltip) {
    let rows = match context.frame.complete::<tables::AirRegionCombat>() {
        Ok(rows) => rows,
        Err(e) => return line(out, "air region statistics", 0, Err(e.to_string())),
    };
    let state = match retained(context, rows) {
        Ok(Some(state)) => state,
        Ok(None) => return,
        Err(reason) => return line(out, "air region statistics", 0, Err(reason)),
    };
    for (enemy, header) in [
        (false, "AIR_VIEW_SHOW_OUR_MISSIONS"),
        (true, "AIR_VIEW_SHOW_ENEMY_MISSIONS"),
    ] {
        let grids = match derive::grids(state, context.frame.hour, enemy) {
            Ok(grids) => grids,
            Err(reason) => {
                line(out, "air region statistics", 0, Err(reason.into()));
                continue;
            }
        };
        if grids.air.is_empty() && grids.ground.is_empty() {
            continue;
        }
        line(
            out,
            "air region statistics header",
            0,
            context
                .loc(header, &[])
                .map(|text| text.split('\n').next().unwrap_or_default().to_owned()),
        );
        for item in grids.air.into_iter().chain(grids.ground) {
            line(
                out,
                "air region statistics line",
                1,
                item_line(context, item),
            );
        }
    }
}
