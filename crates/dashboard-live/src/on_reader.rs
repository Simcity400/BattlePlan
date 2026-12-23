use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use dataset::stream::Kind;
use dataset::{Facts, Instance, Registration, Seed, Shape, State, Unplaced};
use recorder_forms::back::{self, Asked, Assembled, Followed, FormCache, Formed, FormedRead, Route, Rows, Work};
use recorder_forms::rows::{FormRows, Prefixed};
use recording::{ColumnId, Interest, Keys, Line, Reader, Revision, RunId};

use crate::live::{ANOTHER_LINE, Answer, Ask, At, Frontier, Generation, NOT_LIVE, Place, Refusal, UNREADABLE};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub batches: u64,
    pub hours_read: u64,
    pub hours_fed: u64,
    pub tables_read: u64,
    pub forms_cached: u64,
    pub forms_incremental: u64,
    pub forms_full: u64,
    pub forms_by_rows: u64,
    pub form_rows_resolved: u64,
    pub work: Work,
}

#[derive(Default)]
struct Counting {
    batches: AtomicU64,
    hours_read: AtomicU64,
    hours_fed: AtomicU64,
    tables_read: AtomicU64,
    forms_cached: AtomicU64,
    forms_incremental: AtomicU64,
    forms_full: AtomicU64,
    forms_by_rows: AtomicU64,
    form_rows_resolved: AtomicU64,
    work: Mutex<Work>,
}

const FOLLOWED_BYTES: usize = 16 << 20;
const FORMED_KEPT: usize = 64;
const FORMED_BYTES: usize = 8 << 20;
const FORMED_CACHE_BYTES: usize = 2 << 20;
const WEAK_FORMED_CAP: usize = 32;
const WEAK_FOLLOWED_CAP: usize = 32;

struct KeptForm {
    instance: Instance,
    revision: Revision,
    run: RunId,
    hour: i32,
    state: Arc<State>,
    standing: crate::live::Standing,
    countries_digest: Option<[u8; 32]>,
    has_varying: bool,
    cache: Option<FormCache>,
    tick: u64,
    bytes: usize,
    picked: Option<Arc<Prefixed>>,
}

type RowsFiles = Mutex<HashMap<(String, recorder_forms::rows::MadeFrom), Option<Arc<FormRows>>>>;

struct WeakForm {
    instance: Instance,
    revision: Revision,
    run: RunId,
    hour: i32,
    state: std::sync::Weak<State>,
    standing: crate::live::Standing,
    countries_digest: Option<[u8; 32]>,
    has_varying: bool,
    tick: u64,
}

struct WeakFollowed {
    instance: Instance,
    revision: Revision,
    run: RunId,
    hour: i32,
    state: std::sync::Weak<State>,
    standing: crate::live::Standing,
    watched: Vec<(recording::TableId, u64)>,
    uses_identities: bool,
    tick: u64,
}

fn state_bytes(state: &State) -> usize {
    back::state_bytes(state)
}

struct WeakHeld<'a> {
    instance: &'a Instance,
    state: &'a Arc<State>,
    revision: Revision,
    run: RunId,
    hour: i32,
}

struct Kept {
    tick: u64,
    followed: Vec<(Followed, u64, usize)>,
    formed: Vec<KeptForm>,
    weak_formed: Vec<WeakForm>,
    weak_followed: Vec<WeakFollowed>,
    followed_cap: usize,
    formed_cap: usize,
    formed_cache_cap: usize,
}

impl Default for Kept {
    fn default() -> Self {
        Self {
            tick: 0,
            followed: Vec::new(),
            formed: Vec::new(),
            weak_formed: Vec::new(),
            weak_followed: Vec::new(),
            followed_cap: FOLLOWED_BYTES,
            formed_cap: FORMED_BYTES,
            formed_cache_cap: FORMED_CACHE_BYTES,
        }
    }
}

impl Kept {
    fn push_weak_formed(&mut self, entry: WeakForm) {
        self.weak_formed.retain(|held| held.instance != entry.instance && held.state.strong_count() > 0);
        while self.weak_formed.len() >= WEAK_FORMED_CAP {
            let Some(victim) = self.weak_formed.iter().enumerate().min_by_key(|(_, e)| e.tick).map(|(i, _)| i) else { break };
            self.weak_formed.swap_remove(victim);
        }
        self.weak_formed.push(entry);
    }

    fn advance_weak_followed(&mut self, held: &WeakHeld<'_>, hour: i32, tick: u64) -> bool {
        let Some(entry) = self.weak_followed.iter_mut().find(|e| {
            e.instance == *held.instance && std::ptr::eq(e.state.as_ptr(), Arc::as_ptr(held.state)) && e.revision == held.revision && e.run == held.run && e.hour == held.hour
        }) else {
            return false;
        };
        entry.hour = hour;
        entry.tick = tick;
        true
    }

    fn push_weak_followed(&mut self, entry: WeakFollowed) {
        self.weak_followed.retain(|held| held.instance != entry.instance && held.state.strong_count() > 0);
        while self.weak_followed.len() >= WEAK_FOLLOWED_CAP {
            let Some(victim) = self.weak_followed.iter().enumerate().min_by_key(|(_, e)| e.tick).map(|(i, _)| i) else { break };
            self.weak_followed.swap_remove(victim);
        }
        self.weak_followed.push(entry);
    }
}

type Table = Result<(Arc<State>, crate::live::Standing), Refusal>;

enum Whole {
    Making,
    Made(Arc<State>, crate::live::Standing),
    Refused,
}

struct Shared {
    instance: Instance,
    hour: i32,
    whole: Mutex<Whole>,
    settled: std::sync::Condvar,
}

enum Joined {
    Whole(Arc<State>, crate::live::Standing),
    Refused,
    Cancelled,
    Late,
}

const ASKED_STILL: std::time::Duration = std::time::Duration::from_millis(2);

impl Shared {
    fn settle(&self, whole: Whole) {
        let mut held = self.whole.lock().unwrap_or_else(PoisonError::into_inner);
        if matches!(*held, Whole::Making) {
            *held = whole;
            self.settled.notify_all();
        }
    }

    fn joined(&self, asked: &Generation, generation: u64, deadline: Option<Instant>) -> Joined {
        let mut held = self.whole.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if asked.load() != generation {
                return Joined::Cancelled;
            }
            match &*held {
                Whole::Made(state, standing) => return Joined::Whole(Arc::clone(state), standing.clone()),
                Whole::Refused => return Joined::Refused,
                Whole::Making if deadline.is_some_and(|deadline| Instant::now() >= deadline) => return Joined::Late,
                Whole::Making => {}
            }
            held = self.settled.wait_timeout(held, ASKED_STILL).unwrap_or_else(PoisonError::into_inner).0;
        }
    }
}

struct Made {
    instance: Instance,
    state: std::sync::Weak<State>,
    standing: crate::live::Standing,
    hours: Vec<(i32, i32)>,
}

impl Made {
    fn covers(&self, hour: i32) -> bool {
        self.hours.partition_point(|&(first, _)| first <= hour).checked_sub(1).is_some_and(|at| hour <= self.hours[at].1)
    }

    fn cover(&mut self, hour: i32) {
        if self.covers(hour) {
            return;
        }
        let at = self.hours.partition_point(|&(first, _)| first <= hour);
        let after = at > 0 && self.hours[at - 1].1 + 1 == hour;
        let before = self.hours.get(at).is_some_and(|&(first, _)| first == hour + 1);
        match (after, before) {
            (true, true) => self.hours[at - 1].1 = self.hours.remove(at).1,
            (true, false) => self.hours[at - 1].1 = hour,
            (false, true) => self.hours[at].0 = hour,
            (false, false) => self.hours.insert(at, (hour, hour)),
        }
    }
}

#[derive(Default)]
struct Wholes {
    making: Vec<Arc<Shared>>,
    made: Vec<Made>,
}

impl Wholes {
    fn made(&mut self, instance: &Instance, hour: i32, state: &Arc<State>, standing: &crate::live::Standing) {
        self.made.retain(|held| held.state.strong_count() > 0);
        if let Some(held) = self.made.iter_mut().find(|held| held.instance == *instance && held.standing == *standing && std::ptr::eq(held.state.as_ptr(), Arc::as_ptr(state))) {
            held.cover(hour);
            return;
        }
        self.made.push(Made { instance: instance.clone(), state: Arc::downgrade(state), standing: standing.clone(), hours: vec![(hour, hour)] });
    }
}

struct Making<'a> {
    on: &'a OnReader,
    wholes: Vec<(usize, Arc<Shared>)>,
}

impl Making<'_> {
    fn settle(&self, answered: &[(usize, Table)]) {
        let mut held = self.on.wholes();
        for (index, shared) in &self.wholes {
            if let Some((_, Ok((state, standing)))) = answered.iter().find(|(at, _)| at == index) {
                held.made(&shared.instance, shared.hour, state, standing);
                shared.settle(Whole::Made(Arc::clone(state), standing.clone()));
            }
        }
    }
}

impl Drop for Making<'_> {
    fn drop(&mut self) {
        self.on.wholes().making.retain(|held| !self.wholes.iter().any(|(_, shared)| Arc::ptr_eq(shared, held)));
        self.wholes.iter().for_each(|(_, shared)| shared.settle(Whole::Refused));
    }
}

enum Share {
    Beside(usize),
    Making(Arc<Shared>),
    Made(Arc<State>, crate::live::Standing),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reads {
    Shown,
    Ahead,
}

fn by_tag_alone(rows: &str) -> bool {
    rows.strip_suffix('#').is_some_and(|tag| !tag.contains('#'))
}

fn from_the_country(key: &str) -> Option<&str> {
    let named = |part: &str| part.split('/').next().is_some_and(|first| first.contains('#'));
    std::iter::once(key).chain(key.split_once('/').map(|(_, rest)| rest)).find(|part| named(part))
}

fn of_one_country(whole: &State, asked: &Instance) -> Option<Arc<State>> {
    let rows = asked.rows()?;
    if whole.population.breakdown.is_some() {
        return None;
    }
    if whole.population != widget_data::missing::Population::default() && asked.descriptor.shape != Shape::Countries(Unplaced::OfNoCountry) {
        return None;
    }
    let mut table = widget_data::model::Table::new(whole.table.columns().to_vec());
    for row in whole.table.rows() {
        if from_the_country(row.key.as_str())?.starts_with(rows) {
            table.push(row.key.clone(), row.cells.clone()).ok()?;
        }
    }
    (!table.rows().is_empty()).then(|| Arc::new(State { table, missing: whole.missing.clone(), population: whole.population.clone() }))
}

pub struct OnReader {
    reader: Reader,
    line: Line,
    facts: Facts,
    asker: recording::Asker,
    tables: recording_facts::Scope,
    declared: Mutex<Vec<ColumnId>>,
    standings: Mutex<Vec<((Revision, recording::TableId), Arc<recording::Standings>)>>,
    counting: Counting,
    walks: crate::walked::Walks,
    kept: Mutex<Kept>,
    wholes: Mutex<Wholes>,
    rows: Arc<RowsFiles>,
    rows_in: Option<std::path::PathBuf>,
    run_carries: Arc<recorder_forms::run_carry::RunCarryCache>,
    monthly: Arc<recorder_forms::monthly::MonthlyCache>,
    release_gen: AtomicU64,
}

fn refused(name: &'static str, detail: String) -> Refusal {
    Refusal::Refused { name, detail: Arc::from(detail) }
}

pub fn refusal(refusal: recording::Refusal) -> Refusal {
    match refusal {
        recording::Refusal::Gap(gap) => Refusal::Gap(gap),
        recording::Refusal::Outside { first, last } => Refusal::Outside { first, last },
        recording::Refusal::Beyond { through } => Refusal::Beyond { through },
        recording::Refusal::Refused { name, detail } => Refusal::Refused { name, detail },
        recording::Refusal::Cancelled => Refusal::Cancelled,
        recording::Refusal::Late => Refusal::Late,
        recording::Refusal::Superseded => Refusal::Superseded,
    }
}

pub enum Way {
    Rows,
    Form(&'static recorder_forms::decl::Decl),
    Series,
    Walked(&'static dataset::Dataset),
    Monthly,
}

pub fn way(registration: Registration) -> Result<Way, Refusal> {
    if recorder_forms::monthly::is_monthly(registration.name()) {
        return Ok(Way::Monthly);
    }
    match back::route(registration) {
        Route::Unwritten(why) => Err(refusal(back::unwritten(registration, why))),
        Route::Form(_) if matches!(registration, Registration::Stream(stream) if stream.kind == Kind::Series) => Ok(Way::Series),
        Route::Form(decl) => Ok(Way::Form(decl)),
        Route::Walked => match registration {
            Registration::Chain(dataset) => Ok(Way::Walked(dataset)),
            Registration::Stream(_) => Err(refused(NOT_LIVE, format!("{} is not read live at an hour", registration.name()))),
        },
        Route::Rows => {
            let served = match registration {
                Registration::Chain(dataset) => matches!(dataset.seed, Seed::Hour | Seed::HourBefore | Seed::RunCarried),
                Registration::Stream(dataset) => dataset.seed == Seed::HourBefore && dataset.kind == Kind::Series,
            };
            if !served {
                return Err(refused(NOT_LIVE, format!("{} is not read live at an hour", registration.name())));
            }
            back::assembles(registration).map_err(refusal)?;
            Ok(Way::Rows)
        }
    }
}

type Answered = (Result<Answer, Refusal>, Option<Arc<State>>);

impl OnReader {
    pub fn new(reader: Reader, line: Line, facts: Facts) -> Self {
        let asker = reader.kept_asker();
        let tables = recording_facts::Scope::of(&reader);
        Self {
            reader,
            line,
            facts,
            asker,
            tables,
            declared: Mutex::new(Vec::new()),
            standings: Mutex::new(Vec::new()),
            counting: Counting::default(),
            walks: crate::walked::Walks::default(),
            kept: Mutex::new(Kept::default()),
            wholes: Mutex::new(Wholes::default()),
            rows: Arc::new(RowsFiles::default()),
            rows_in: None,
            run_carries: Arc::new(recorder_forms::run_carry::RunCarryCache::default()),
            monthly: Arc::new(recorder_forms::monthly::MonthlyCache::default()),
            release_gen: AtomicU64::new(0),
        }
    }

    pub fn keeping_rows_in(self, folder: Option<std::path::PathBuf>) -> Self {
        Self { rows_in: folder, ..self }
    }

    pub fn told_in(&self) -> Option<std::path::PathBuf> {
        let dir = self.rows_in.as_deref().filter(|_| !self.facts.definitions.is_unsound())?;
        Some(recorder_forms::local_cache::dir_told(&self.reader, dir, &self.facts))
    }

    pub fn keeping_rows_of(self, other: &OnReader) -> Self {
        Self {
            rows: Arc::clone(&other.rows),
            rows_in: other.rows_in.clone(),
            run_carries: Arc::clone(&other.run_carries),
            monthly: Arc::clone(&other.monthly),
            ..self
        }
    }

    pub fn standings(&self, table: recording::TableId, from: i32, through: i32, generation: &Generation) -> Result<recording::Standings, recording::Refusal> {
        let rev = self.reader.revision();
        let full = {
            let cache = self.standings.lock().unwrap_or_else(PoisonError::into_inner);
            cache.iter().find(|((r, t), _)| *r == rev && *t == table).map(|(_, s)| Arc::clone(s))
        };
        let full = match full {
            Some(s) => s,
            None => {
                let Some(span) = self.span() else {
                    return Ok(recording::Standings { table, runs: Vec::new() });
                };
                let mut batch = self.reader.batch(generation);
                let slot = batch.standings(&self.line, table, span.first()..=span.last());
                let fetched = Arc::new(batch.run(None).take(slot)?);
                let mut cache = self.standings.lock().unwrap_or_else(PoisonError::into_inner);
                cache.retain(|((r, t), _)| *r == rev && *t != table);
                cache.push(((rev, table), Arc::clone(&fetched)));
                fetched
            }
        };
        let runs = full
            .runs
            .iter()
            .filter(|run| run.last >= from && run.first <= through)
            .map(|run| recording::StandingRun { first: run.first.max(from), last: run.last.min(through), stood: run.stood.clone() })
            .collect();
        Ok(recording::Standings { table, runs })
    }

    pub fn scoped<T>(&self, work: impl FnOnce() -> T) -> T {
        self.tables.run(work)
    }

    pub fn kept_bytes(&self) -> usize {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner).followed.iter().map(|(_, _, bytes)| *bytes).sum::<usize>()
    }

    pub(crate) fn formed_stats(&self) -> (usize, usize) {
        let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let bytes: usize = kept.formed.iter().map(|entry| entry.bytes + entry.cache.as_ref().map_or(0, FormCache::bytes)).sum();
        (kept.formed.len(), bytes)
    }

    pub fn release_inactive_caches(&self) {
        self.release_gen.fetch_add(1, Ordering::AcqRel);
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.followed.clear();
        kept.followed.shrink_to_fit();
        kept.formed.clear();
        kept.formed.shrink_to_fit();
        kept.weak_formed.clear();
        kept.weak_formed.shrink_to_fit();
        kept.weak_followed.clear();
        kept.weak_followed.shrink_to_fit();
        drop(kept);
        self.walks.clear_walks();
        self.run_carries.clear();
        self.monthly.clear();
        self.facts.scripted.release_caches();
    }

    fn picked(&self, decl: &'static recorder_forms::decl::Decl, registration: Registration, instance: &Instance, prefix: &str) -> Option<Arc<Prefixed>> {
        let held = self.kept.lock().unwrap_or_else(PoisonError::into_inner).formed.iter().find(|entry| entry.instance == *instance).and_then(|entry| entry.picked.clone());
        held.or_else(|| self.form_rows(decl, registration, instance)?.prefixed(prefix).ok().map(Arc::new))
    }

    pub fn rows_kept(&self, instance: &Instance) -> Option<bool> {
        let name = recorder_forms::form_name(instance);
        let made_from = recorder_forms::rows::made_from(&self.reader, &name);
        self.rows.lock().unwrap_or_else(PoisonError::into_inner).get(&(name, made_from)).map(Option::is_some)
    }

    fn form_rows(&self, decl: &'static recorder_forms::decl::Decl, registration: Registration, instance: &Instance) -> Option<Arc<FormRows>> {
        let name = recorder_forms::form_name(instance);
        let made_from = recorder_forms::rows::made_from(&self.reader, &name);
        let key = (name, made_from);
        let mut held = self.rows.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(kept) = held.get(&key) {
            return kept.clone();
        }
        let dir = self.rows_in.as_deref()?;
        let forms = back::form_ids(&self.reader, registration, &key.0).ok()?;
        let kept = recorder_forms::rows::held(&self.reader, &Generation::new(0), &self.line, forms, decl, registration, &key.0, dir).map(Arc::new);
        held.insert(key, kept.clone());
        kept
    }

    pub fn clear_all_caches(&self) {
        self.release_inactive_caches();
        self.standings.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    pub fn standings_bytes(&self) -> usize {
        let cache = self.standings.lock().unwrap_or_else(PoisonError::into_inner);
        cache.iter().map(|(_, s)| s.runs.capacity() * std::mem::size_of::<recording::StandingRun>()).sum()
    }

    pub fn scripted_bytes(&self) -> usize {
        self.facts.scripted.cache_bytes()
    }

    fn take_kept(&self, asked: &[(Registration, &Instance)]) -> Vec<Option<Followed>> {
        let revision = self.reader.revision();
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.followed.retain(|(followed, ..)| followed.revision() == revision);
        asked.iter().map(|(_, instance)| kept.followed.iter().position(|(followed, ..)| followed.instance() == *instance).map(|at| kept.followed.swap_remove(at).0)).collect()
    }

    fn put_kept(&self, followed: Vec<Followed>, gen_before: u64) {
        let items = followed.into_iter().map(|f| (f, None)).collect();
        self.put_kept_with_weak(items, gen_before);
    }

    fn put_kept_with_weak(&self, followed: Vec<(Followed, Option<(Arc<State>, crate::live::Standing)>)>, gen_before: u64) {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        if self.release_gen.load(Ordering::Acquire) != gen_before {
            return;
        }
        kept.tick += 1;
        let tick = kept.tick;
        let cap = kept.followed_cap;
        for (followed, weak_info) in followed {
            let bytes = followed.bytes();
            kept.followed.retain(|(held, ..)| held.instance() != followed.instance());
            if bytes <= cap {
                kept.weak_followed.retain(|held| held.instance != *followed.instance());
                kept.followed.push((followed, tick, bytes));
            } else if followed.pure_snapshot()
                && let Some((watched, uses_identities)) = followed.watched_columns()
                && let Some((state, standing)) = weak_info
            {
                kept.push_weak_followed(WeakFollowed {
                    instance: followed.instance().clone(),
                    revision: followed.revision(),
                    run: followed.run(),
                    hour: followed.hour(),
                    state: Arc::downgrade(&state),
                    standing,
                    watched,
                    uses_identities,
                    tick,
                });
            }
        }
        let mut held: usize = kept.followed.iter().map(|(_, _, bytes)| *bytes).sum();
        while held > cap {
            let victim = kept
                .followed
                .iter()
                .enumerate()
                .filter(|(_, (_, used, _))| *used != tick)
                .min_by_key(|(_, (_, used, _))| *used)
                .map(|(at, _)| at)
                .or_else(|| kept.followed.iter().enumerate().max_by_key(|(_, (_, _, bytes))| *bytes).map(|(at, _)| at));
            let Some(at) = victim else { break };
            let (evicted, _, evicted_bytes) = kept.followed.swap_remove(at);
            held = held.saturating_sub(evicted_bytes);
            if evicted.pure_snapshot()
                && let Some((watched, uses_identities)) = evicted.watched_columns()
                && let Assembled::Table { state, standing } = evicted.assembled()
                && Arc::strong_count(&state) > 1
            {
                kept.push_weak_followed(WeakFollowed {
                    instance: evicted.instance().clone(),
                    revision: evicted.revision(),
                    run: evicted.run(),
                    hour: evicted.hour(),
                    state: Arc::downgrade(&state),
                    standing,
                    watched,
                    uses_identities,
                    tick,
                });
            }
        }
    }

    pub fn reader(&self) -> &Reader {
        &self.reader
    }

    pub fn line(&self) -> &Line {
        &self.line
    }

    pub fn facts(&self) -> &Facts {
        &self.facts
    }

    pub fn walking(&self) -> crate::walked::Walking {
        self.walks.walking()
    }

    pub fn walks(&self) -> &crate::walked::Walks {
        &self.walks
    }

    pub fn stretches(&self) -> Vec<(u32, i32, i32)> {
        recording_facts::commands::stretches_of(&self.line)
    }

    pub fn reached(&self, hour: i32) -> Result<(), Refusal> {
        let Some(stretch) = self.line.stretches.iter().find(|stretch| stretch.first <= hour && hour <= stretch.last) else { return Ok(()) };
        if !self.reader.branches().runs.get(stretch.run.0 as usize).is_some_and(|run| run.live) {
            return Ok(());
        }
        let through = self.facts.commands.covered_through().unwrap_or(stretch.first - 1).max(stretch.first - 1);
        if hour > through { Err(Refusal::Beyond { through }) } else { Ok(()) }
    }

    fn walked(&self, dataset: &'static dataset::Dataset, instance: &Instance, hour: i32, asked: &Generation, generation: u64) -> Result<(Arc<State>, crate::live::Standing), Refusal> {
        let Some(stretch) = self.line.stretches.iter().find(|stretch| stretch.first <= hour && hour <= stretch.last) else {
            return Err(refused(UNREADABLE, format!("{instance} was asked at hour {hour}, outside every stretch of its line")));
        };
        self.reached(hour)?;
        let range = if dataset.seed == dataset::Seed::BranchStart {
            let span = self.span().expect("the requested hour belongs to this line");
            (span.first(), span.last())
        } else {
            (stretch.first, stretch.last)
        };
        match self.walks.state_until(dataset, instance, &self.facts, range, hour, || asked.load() != generation) {
            Ok(Some(state)) => Ok((state, crate::live::Standing::Complete)),
            Ok(None) => Err(Refusal::Cancelled),
            Err(why) => Err(refused(UNREADABLE, why)),
        }
    }

    pub fn counts(&self) -> Counts {
        Counts {
            batches: self.counting.batches.load(Ordering::Relaxed),
            hours_read: self.counting.hours_read.load(Ordering::Relaxed),
            hours_fed: self.counting.hours_fed.load(Ordering::Relaxed),
            tables_read: self.counting.tables_read.load(Ordering::Relaxed),
            forms_cached: self.counting.forms_cached.load(Ordering::Relaxed),
            forms_incremental: self.counting.forms_incremental.load(Ordering::Relaxed),
            forms_full: self.counting.forms_full.load(Ordering::Relaxed),
            forms_by_rows: self.counting.forms_by_rows.load(Ordering::Relaxed),
            form_rows_resolved: self.counting.form_rows_resolved.load(Ordering::Relaxed),
            work: *self.counting.work.lock().unwrap_or_else(PoisonError::into_inner),
        }
    }

    pub fn at(&self, hour: i32) -> At {
        At { revision: self.reader.revision(), line: self.line.id, hour }
    }

    pub fn frontier(&self) -> Frontier {
        self.reader.frontier(&self.line)
    }

    pub fn place(&self, hour: i32) -> Place {
        self.reader.place(&self.line, hour)
    }

    pub fn span(&self) -> Option<timeline::Span> {
        let first = self.line.stretches.first()?.first;
        let last = self.line.stretches.last()?.last;
        timeline::Span::new(first, last)
    }

    pub fn scan_log_index_filtered(
        &self,
        registration: Registration,
        instance: &Instance,
        hour: i32,
        keep_col: usize,
        keep: impl Fn(&widget_data::model::Cell) -> bool,
    ) -> Result<Option<Vec<dataset::log::Occurrence>>, Refusal> {
        let Route::Form(decl) = back::route(registration) else {
            return Err(refused(NOT_LIVE, format!("{} has no stored log form", registration.name())));
        };
        let form = recorder_forms::windows::log_form(&self.reader, decl, registration, instance, &self.facts).map_err(refusal)?;
        self.scoped(|| recorder_forms::windows::scan_index_filtered(&self.reader, &self.line, &Generation::new(0), &form, hour, keep_col, keep).map_err(refusal))
    }

    fn before(&self, hour: i32) -> Option<At> {
        self.line.stretches.iter().find(|stretch| stretch.first <= hour && hour <= stretch.last).filter(|stretch| stretch.first < hour).map(|_| self.at(hour - 1))
    }

    pub fn counted(&self, batches: u64, hours_read: u64, hours_fed: u64) {
        self.counting.batches.fetch_add(batches, Ordering::Relaxed);
        self.counting.hours_read.fetch_add(hours_read, Ordering::Relaxed);
        self.counting.hours_fed.fetch_add(hours_fed, Ordering::Relaxed);
    }

    pub fn declare(&self, registrations: &[Registration]) {
        let columns = back::columns_of(registrations);
        let mut declared = self.declared.lock().unwrap_or_else(PoisonError::into_inner);
        if columns.iter().all(|column| declared.binary_search(column).is_ok()) {
            return;
        }
        declared.extend(columns);
        declared.sort_unstable();
        declared.dedup();
        let wanted: Vec<Interest> = declared.iter().map(|&column| Interest { column, keys: Keys::All }).collect();
        self.asker.declare(&self.line, &wanted);
    }

    pub fn answer(&self, asks: &[Ask], asked: &Generation, deadline: Option<Instant>, registered: fn(&str) -> Option<Registration>) -> Vec<Answered> {
        self.answer_for(asks, (asked, asked.load()), deadline, Reads::Shown, registered)
    }

    pub(crate) fn answer_for(&self, asks: &[Ask], (asked, generation): (&Generation, u64), deadline: Option<Instant>, reads: Reads, registered: fn(&str) -> Option<Registration>) -> Vec<Answered> {
        let here = self.at(0);
        let frontier = self.frontier();
        let mut out: Vec<Option<Answered>> = asks.iter().map(|_| None).collect();
        let mut hours: Vec<i32> = Vec::new();
        let mut ways: Vec<Option<(Registration, Way)>> = asks.iter().map(|_| None).collect();
        for ((slot, ask), held) in out.iter_mut().zip(asks).zip(&mut ways) {
            if (ask.at.revision, ask.at.line) != (here.revision, here.line) {
                *slot = Some((Err(refused(ANOTHER_LINE, format!("{} was asked of another recording or line than the one opened", ask.instance))), None));
                continue;
            }
            let Some(registration) = registered(ask.instance.name()) else {
                *slot = Some((Err(refused(NOT_LIVE, format!("{} is not read live at an hour", ask.instance))), None));
                continue;
            };
            let way = match way(registration) {
                Ok(way) => way,
                Err(refusal) => {
                    *slot = Some((Err(refusal), None));
                    continue;
                }
            };
            match self.place(ask.at.hour) {
                Place::Outside { first, last } => *slot = Some((Err(Refusal::Outside { first, last }), None)),
                Place::Beyond { through } => *slot = Some((Err(Refusal::Beyond { through }), None)),
                Place::Gap(gap) => *slot = Some((Err(Refusal::Gap(gap)), None)),
                Place::Recorded { .. } => {
                    hours.push(ask.at.hour);
                    *held = Some((registration, way));
                }
            }
        }
        hours.sort_unstable();
        hours.dedup();
        for hour in hours {
            let at: Vec<usize> = (0..asks.len()).filter(|&index| out[index].is_none() && asks[index].at.hour == hour).collect();
            if asked.load() != generation {
                at.iter().for_each(|&index| out[index] = Some((Err(Refusal::Cancelled), None)));
                continue;
            }
            let (making, shares) = self.start(asks, &ways, &at, hour, reads);
            let answer = |at: Vec<usize>| -> Vec<(usize, Table)> {
                let answered = if at.is_empty() { Vec::new() } else { self.hour(asks, &ways, &at, hour, asked, generation, deadline) };
                at.into_iter().zip(answered).collect()
            };
            let mut answered = answer(at.into_iter().filter(|index| shares.iter().all(|(narrow, _)| narrow != index)).collect());
            making.settle(&answered);
            drop(making);
            let mut alone = Vec::new();
            for (index, share) in shares {
                let joined = match share {
                    _ if asked.load() != generation => Joined::Cancelled,
                    Share::Beside(whole) => match answered.iter().find(|(at, _)| *at == whole) {
                        Some((_, Ok((state, standing)))) => Joined::Whole(Arc::clone(state), standing.clone()),
                        _ => Joined::Refused,
                    },
                    Share::Making(shared) => shared.joined(asked, generation, deadline),
                    Share::Made(state, standing) => Joined::Whole(state, standing),
                };
                match joined {
                    Joined::Whole(state, standing) => match of_one_country(&state, &asks[index].instance) {
                        Some(state) => answered.push((index, Ok((state, standing)))),
                        None => alone.push(index),
                    },
                    Joined::Refused => alone.push(index),
                    Joined::Cancelled => answered.push((index, Err(Refusal::Cancelled))),
                    Joined::Late => answered.push((index, Err(Refusal::Late))),
                }
            }
            if asked.load() == generation {
                answered.extend(answer(alone));
            } else {
                answered.extend(alone.into_iter().map(|index| (index, Err(Refusal::Cancelled))));
            }
            for (index, answer) in answered {
                out[index] = Some((answer.map(|(state, standing)| Answer { at: asks[index].at, generation, standing, sampled: None, frontier: (frontier.live && hour == frontier.through).then_some(frontier.through), state }), None));
            }
        }
        out.into_iter().map(|answer| answer.unwrap_or_else(|| (Err(refused(UNREADABLE, "no answer was made".to_owned())), None))).collect()
    }

    fn wholes(&self) -> std::sync::MutexGuard<'_, Wholes> {
        self.wholes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn making(&self) -> usize {
        self.wholes().making.len()
    }

    fn start(&self, asks: &[Ask], ways: &[Option<(Registration, Way)>], at: &[usize], hour: i32, reads: Reads) -> (Making<'_>, Vec<(usize, Share)>) {
        let from_rows = || at.iter().copied().filter(move |&index| matches!(ways[index], Some((_, Way::Rows))));
        let may_wait = rayon::current_thread_index().is_none();
        let mut held = self.wholes();
        let shares = from_rows()
            .filter(|&index| asks[index].instance.rows().is_some_and(by_tag_alone) && matches!(asks[index].instance.descriptor.shape, Shape::Countries(_)))
            .filter_map(|index| {
                let whole = asks[index].instance.without_rows();
                if let Some(beside) = from_rows().find(|&other| asks[other].instance == whole) {
                    return Some((index, Share::Beside(beside)));
                }
                if let Some((state, standing)) = held.made.iter().filter(|made| made.instance == whole && made.covers(hour)).find_map(|made| Some((made.state.upgrade()?, made.standing.clone()))) {
                    return Some((index, Share::Made(state, standing)));
                }
                let shared = held.making.iter().find(|shared| may_wait && shared.hour == hour && shared.instance == whole)?;
                Some((index, Share::Making(Arc::clone(shared))))
            })
            .collect();
        let wholes: Vec<(usize, Arc<Shared>)> = from_rows()
            .filter(|&index| asks[index].instance.rows().is_none())
            .map(|index| (index, Arc::new(Shared { instance: asks[index].instance.clone(), hour, whole: Mutex::new(Whole::Making), settled: std::sync::Condvar::new() })))
            .collect();
        if reads == Reads::Shown {
            held.making.extend(wholes.iter().map(|(_, shared)| Arc::clone(shared)));
        }
        (Making { on: self, wholes }, shares)
    }

    fn hour(&self, asks: &[Ask], ways: &[Option<(Registration, Way)>], at: &[usize], hour: i32, asked: &Generation, generation: u64, deadline: Option<Instant>) -> Vec<Table> {
        let gen_before = self.release_gen.load(Ordering::Acquire);
        let reading = self.at(hour);
        let before = self.before(hour);
        let countries = back::countries();
        let countries_instance = countries.descriptor().instance(countries.descriptor().defaults());
        let mut rows: Vec<(Registration, &Instance)> = Vec::new();
        let mut positions: Vec<Option<usize>> = Vec::new();
        let mut forms: Vec<(usize, &'static recorder_forms::decl::Decl, Registration)> = Vec::new();
        let mut walked: Vec<(usize, &'static dataset::Dataset)> = Vec::new();
        let mut series: Vec<(usize, Registration)> = Vec::new();
        let mut monthly: Vec<(usize, Registration)> = Vec::new();
        for (position, &index) in at.iter().enumerate() {
            match &ways[index] {
                Some((registration, Way::Rows)) => {
                    positions.push(Some(position));
                    rows.push((*registration, &asks[index].instance));
                }
                Some((registration, Way::Form(decl))) => forms.push((position, *decl, *registration)),
                Some((registration, Way::Series)) => series.push((position, *registration)),
                Some((_, Way::Walked(dataset))) => walked.push((position, *dataset)),
                Some((registration, Way::Monthly)) => monthly.push((position, *registration)),
                None => {}
            }
        }
        let need_countries = forms.iter().any(|&(_, decl, registration)| back::needs_countries(decl, registration));
        if need_countries {
            positions.push(None);
            rows.push((countries, &countries_instance));
        }
        let registrations: Vec<Registration> = rows.iter().map(|(registration, _)| *registration).collect();
        self.declare(&registrations);
        let run = back::place_run(&self.reader, &self.line, hour).unwrap_or(RunId(0));
        let mut pre = self.reader.batch(asked);
        pre.follow(recording::Follow::Own);
        let mut batch = self.reader.batch(asked);
        batch.follow(recording::Follow::Own);
        let mut distinct: Vec<(Registration, &Instance)> = Vec::with_capacity(rows.len());
        let mut asked_at: Vec<usize> = Vec::with_capacity(rows.len());
        for &(registration, instance) in &rows {
            match distinct.iter().position(|(_, held)| *held == instance) {
                Some(at) => asked_at.push(at),
                None => {
                    asked_at.push(distinct.len());
                    distinct.push((registration, instance));
                }
            }
        }
        let mut kept_folds = if distinct.is_empty() { Vec::new() } else { self.take_kept(&distinct) };
        let mut weak_hits: Vec<Option<(Arc<State>, crate::live::Standing)>> = vec![None; distinct.len()];
        if !distinct.is_empty() {
            struct WeakCand {
                idx: usize,
                prev_hour: i32,
                watched: Vec<(recording::TableId, u64)>,
                state: Arc<State>,
                standing: crate::live::Standing,
            }
            let weak_cands: Vec<WeakCand> = {
                let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
                kept.weak_followed.retain(|e| e.revision == reading.revision && e.state.strong_count() > 0);
                let mut cands = Vec::new();
                for (idx, (_, instance)) in distinct.iter().enumerate() {
                    if kept_folds[idx].is_some() {
                        continue;
                    }
                    if let Some(entry) = kept.weak_followed.iter().find(|e| {
                        e.instance == **instance
                            && e.run == run
                            && (!e.uses_identities || !self.facts.identities.changes_in(e.hour.min(hour), e.hour.max(hour)))
                    }) && let Some(state) = entry.state.upgrade()
                    {
                        cands.push(WeakCand {
                            idx,
                            prev_hour: entry.hour,
                            watched: entry.watched.clone(),
                            state,
                            standing: entry.standing.clone(),
                        });
                    }
                }
                cands
            };
            if !weak_cands.is_empty() {
                let mut probe = self.reader.batch(asked);
                probe.follow(recording::Follow::Own);
                let asks_probe: Vec<_> = weak_cands
                    .iter()
                    .map(|cand| {
                        let (low, high) = if cand.prev_hour <= hour { (cand.prev_hour, hour) } else { (hour, cand.prev_hour) };
                        let from = At { revision: reading.revision, line: self.line.id, hour: low };
                        let to = At { revision: reading.revision, line: self.line.id, hour: high };
                        probe.table_changes(&from, &to, &cand.watched)
                    })
                    .collect();
                let mut probe_answers = probe.run(deadline);
                let mut advanced: Vec<(usize, i32)> = Vec::new();
                for (cand, ask) in weak_cands.into_iter().zip(asks_probe) {
                    if let Ok(changes) = probe_answers.take(ask)
                        && cand.watched.iter().all(|(table, _)| table.recorded().is_some_and(|rec| changes.changed_fields(rec) == Some(0)))
                    {
                        weak_hits[cand.idx] = Some((cand.state, cand.standing));
                        advanced.push((cand.idx, cand.prev_hour));
                    }
                }
                if !advanced.is_empty() {
                    let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
                    if self.release_gen.load(Ordering::Acquire) == gen_before {
                        kept.tick += 1;
                        let tick = kept.tick;
                        for (idx, from) in advanced {
                            let Some((state, _)) = &weak_hits[idx] else { continue };
                            kept.advance_weak_followed(&WeakHeld { instance: distinct[idx].1, state, revision: reading.revision, run, hour: from }, hour, tick);
                        }
                    }
                }
            }
        }
        let active_distinct: Vec<usize> = (0..distinct.len()).filter(|&idx| weak_hits[idx].is_none()).collect();
        let split_countries = if need_countries && active_distinct.len() > 1 {
            active_distinct.iter().copied().find(|&idx| *distinct[idx].1 == countries_instance)
        } else {
            None
        };
        let active_other: Vec<usize> = active_distinct.iter().copied().filter(|&idx| Some(idx) != split_countries).collect();
        let countries_plan = split_countries.map(|c_idx| {
            let (registration, instance) = distinct[c_idx];
            let kept = kept_folds[c_idx].take();
            let c_asked = vec![Asked { registration, instance: instance.clone(), kept }];
            Rows::plan(&mut pre, &mut batch, c_asked, &self.facts, run, before.as_ref(), &reading)
        });
        let other_plan = (!active_other.is_empty()).then(|| {
            let o_asked = active_other
                .iter()
                .map(|&idx| {
                    let (registration, instance) = distinct[idx];
                    let kept = kept_folds[idx].take();
                    Asked { registration, instance: instance.clone(), kept }
                })
                .collect();
            Rows::plan(&mut pre, &mut batch, o_asked, &self.facts, run, before.as_ref(), &reading)
        });
        let hours_read = countries_plan.as_ref().map_or(1, |p| p.hours().max(1)).max(other_plan.as_ref().map_or(1, |p| p.hours().max(1)));
        let mut work = Work::default();
        let any_seeds = countries_plan.as_ref().is_some_and(Rows::has_seeds) || other_plan.as_ref().is_some_and(Rows::has_seeds);
        let mut seeds_answers = if any_seeds {
            work.batches += 1;
            Some(pre.run(deadline))
        } else {
            None
        };
        let countries_plan = countries_plan.map(|mut plan| {
            if !plan.has_seeds() {
                return Ok(plan);
            }
            let seeds = seeds_answers.as_mut().expect("seeded above");
            match guarded(|| plan.seed(seeds, &self.reader, &self.facts, &mut work)) {
                Ok(Ok(())) => Ok(plan),
                Ok(Err(refusal)) => {
                    self.put_kept(plan.kept(), gen_before);
                    Err(refusal)
                }
                Err(said) => Err(before_stopped(hour, &said)),
            }
        });
        let other_plan = other_plan.map(|mut plan| {
            if !plan.has_seeds() {
                return Ok(plan);
            }
            let seeds = seeds_answers.as_mut().expect("seeded above");
            match guarded(|| plan.seed(seeds, &self.reader, &self.facts, &mut work)) {
                Ok(Ok(())) => Ok(plan),
                Ok(Err(refusal)) => {
                    self.put_kept(plan.kept(), gen_before);
                    Err(refusal)
                }
                Err(said) => Err(before_stopped(hour, &said)),
            }
        });
        let formed: Vec<(usize, Result<Formed, recording::Refusal>)> = forms
            .iter()
            .map(|&(position, decl, registration)| {
                let ask = &asks[at[position]];
                let picked = ask.instance.rows().and_then(|prefix| self.picked(decl, registration, &ask.instance, prefix));
                (position, back::plan_form(&mut batch, &self.reader, &self.line, &reading, decl, registration, &ask.instance, picked))
            })
            .collect();
        let planned_tables = countries_plan.as_ref().and_then(|r| r.as_ref().ok()).map_or(0, Rows::tables_planned)
            + other_plan.as_ref().and_then(|r| r.as_ref().ok()).map_or(0, Rows::tables_planned)
            + formed.iter().filter(|(_, f)| f.is_ok()).count() as u64;
        let need_batch = countries_plan.is_some() || other_plan.is_some() || !formed.is_empty();
        let (countries_ready, other_ready, mut formed_reads) = if need_batch {
            self.counting.batches.fetch_add(1, Ordering::Relaxed);
            self.counting.hours_read.fetch_add(hours_read, Ordering::Relaxed);
            self.counting.tables_read.fetch_add(planned_tables, Ordering::Relaxed);
            work.tables_read += planned_tables;
            let warm_land = at.iter().any(|&i| {
                matches!(
                    asks[i].instance.descriptor.name,
                    "land.army" | "land.leaders" | "land.leader-career"
                )
            });
            let warm_prod_icons = at.iter().any(|&i| {
                matches!(
                    asks[i].instance.descriptor.name,
                    "production.designs"
                        | "production.stockpile"
                        | "production.produced-models"
                        | "production.lines"
                )
            });
            let warm_scripted = at.iter().any(|&i| {
                matches!(
                    asks[i].instance.descriptor.name,
                    "production.lines" | "politics.focus" | "politics.active-ideas"
                )
            });
            if warm_land || warm_prod_icons || warm_scripted {
                let defs = Arc::clone(&self.facts.definitions);
                let scripted = self.facts.scripted.clone();
                let has_leaders = at.iter().any(|&i| asks[i].instance.descriptor.name == "land.leaders");
                let _ = std::thread::Builder::new().name("dash-warm-defs".into()).spawn(move || {
                    std::thread::scope(|s| {
                        let t_land = warm_land.then(|| {
                            s.spawn(|| {
                                std::thread::scope(|ls| {
                                    let t1 = ls.spawn(|| {
                                        let _ = defs.leader_trait(0);
                                    });
                                    let t2 = has_leaders.then(|| {
                                        ls.spawn(|| {
                                            let _ = defs.gui_icon_sprite("unitleader_trait_tree_window", "skill_bg");
                                        })
                                    });
                                    let t3 = has_leaders.then(|| {
                                        ls.spawn(|| {
                                            for icon in [
                                                "leader_stat_attack_bg",
                                                "leader_stat_defense_bg",
                                                "leader_stat_planning_bg",
                                                "leader_stat_logistics_bg",
                                            ] {
                                                let _ = defs.gui_icon_sprite("armyleaderentry", icon);
                                            }
                                        })
                                    });
                                    let _ = defs.sub_unit("");
                                    let _ = t1.join();
                                    if let Some(t) = t2 { let _ = t.join(); }
                                    if let Some(t) = t3 { let _ = t.join(); }
                                });
                            })
                        });
                        let t_prod = warm_prod_icons.then(|| {
                            s.spawn(|| {
                                defs.warm_pictures();
                            })
                        });
                        if warm_scripted {
                            scripted.warm();
                        }
                        if let Some(t) = t_land { let _ = t.join(); }
                        if let Some(t) = t_prod { let _ = t.join(); }
                    });
                });
            }
            let mut answers = batch.run(deadline);
            let countries_ready = countries_plan.map(|plan| match plan {
                Ok(plan) => match plan.take(&mut answers) {
                    Ok(ready) => Ok(ready),
                    Err((refused_here, kept)) => {
                        self.put_kept(kept, gen_before);
                        Err(refusal(refused_here))
                    }
                },
                Err(err) => Err(refusal(err)),
            });
            let other_ready = other_plan.map(|plan| match plan {
                Ok(plan) => match plan.take(&mut answers) {
                    Ok(ready) => Ok(ready),
                    Err((refused_here, kept)) => {
                        self.put_kept(kept, gen_before);
                        Err(refusal(refused_here))
                    }
                },
                Err(err) => Err(refusal(err)),
            });
            let formed_reads = Some(formed.into_iter().map(|(position, f)| (position, f.and_then(|f| f.take(&mut answers)))).collect());
            drop(answers);
            (countries_ready, other_ready, formed_reads)
        } else {
            (None, None, Some(Vec::new()))
        };

        let mut out: Vec<Result<(Arc<State>, crate::live::Standing), Refusal>> = at.iter().map(|_| Err(refused(UNREADABLE, format!("nothing was assembled at hour {hour}")))).collect();
        let mut countries_state: Option<Arc<State>> = distinct
            .iter()
            .enumerate()
            .find(|(_, (_, inst))| **inst == countries_instance)
            .and_then(|(idx, _)| weak_hits[idx].as_ref().map(|(state, _)| Arc::clone(state)));
        struct LazyCountries {
            state: Mutex<Option<(Option<Arc<State>>, Option<[u8; 32]>)>>,
            ready: std::sync::Condvar,
        }
        impl LazyCountries {
            fn new() -> Self {
                Self { state: Mutex::new(None), ready: std::sync::Condvar::new() }
            }
            fn resolve(&self, countries: Option<Arc<State>>) {
                let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                if guard.is_none() {
                    let digest = countries.as_deref().map(back::countries_identity_digest);
                    *guard = Some((countries, digest));
                    self.ready.notify_all();
                }
            }
            fn wait_state(&self) -> Option<Arc<State>> {
                let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                while guard.is_none() {
                    guard = self.ready.wait(guard).unwrap_or_else(PoisonError::into_inner);
                }
                guard.as_ref().and_then(|(s, _)| s.clone())
            }
            fn wait_digest(&self) -> Option<[u8; 32]> {
                let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                while guard.is_none() {
                    guard = self.ready.wait(guard).unwrap_or_else(PoisonError::into_inner);
                }
                guard.as_ref().and_then(|(_, d)| *d)
            }
        }
        struct ResolveOnDrop<'a>(&'a LazyCountries);
        impl Drop for ResolveOnDrop<'_> {
            fn drop(&mut self) {
                self.0.resolve(None);
            }
        }
        let run_forms = |formed_reads: Vec<(usize, Result<FormedRead, recording::Refusal>)>, countries_state: &mut Option<Arc<State>>, lazy_countries: Option<&LazyCountries>| -> Vec<(usize, Result<(Arc<State>, crate::live::Standing), Refusal>)> {
            let mut form_out: Vec<(usize, Result<(Arc<State>, crate::live::Standing), Refusal>)> = Vec::new();
            type PendingForm = (Vec<usize>, Instance, FormedRead, Option<(Arc<State>, FormCache, i32)>, Option<Arc<State>>, Option<Arc<Prefixed>>);
            let mut to_assemble: Vec<PendingForm> = Vec::new();
            let mut countries_digest = countries_state.as_deref().map(back::countries_identity_digest);
            {
                let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
                kept.formed.retain(|entry| entry.revision == reading.revision);
                kept.weak_formed.retain(|entry| entry.revision == reading.revision && entry.state.strong_count() > 0);
                kept.tick += 1;
                let tick = kept.tick;
                for (position, read) in formed_reads {
                    let instance = &asks[at[position]].instance;
                    match read {
                        Err(err) => form_out.push((position, Err(refusal(err)))),
                        Ok(read) => {
                            if let Some((positions, ..)) = to_assemble.iter_mut().find(|(_, queued, ..)| queued == instance) {
                                positions.push(position);
                                continue;
                            }
                            let standing = read.standing();
                            let mut prev_for_inc: Option<(Arc<State>, FormCache, i32)> = None;
                            let mut prev_state_for_dedup: Option<Arc<State>> = None;
                            if lazy_countries.is_none() {
                                let by_rows = read.picked().is_some();
                                let matched = kept.formed.iter_mut().find(|entry| {
                                    entry.instance == *instance
                                        && entry.picked.is_some() == by_rows
                                        && entry.run == run
                                        && entry.standing == standing
                                        && (!read.uses_identities() || !self.facts.identities.changes_in(entry.hour.min(hour), entry.hour.max(hour)))
                                        && (!read.needs_countries() || entry.countries_digest == countries_digest)
                                });
                                if let Some(entry) = matched {
                                    if (!entry.has_varying || entry.hour == hour) && read.unchanged_since(entry.hour) {
                                        entry.hour = hour;
                                        entry.tick = tick;
                                        self.counting.forms_cached.fetch_add(1, Ordering::Relaxed);
                                        form_out.push((position, Ok((Arc::clone(&entry.state), entry.standing.clone()))));
                                        continue;
                                    }
                                    prev_state_for_dedup = Some(Arc::clone(&entry.state));
                                    if let Some(cache) = entry.cache.take() {
                                        prev_for_inc = Some((Arc::clone(&entry.state), cache, entry.hour));
                                    }
                                } else if let Some(weak) = kept.weak_formed.iter_mut().find(|entry| {
                                    !by_rows
                                        && entry.instance == *instance
                                        && entry.run == run
                                        && entry.standing == standing
                                        && (!entry.has_varying || entry.hour == hour)
                                        && (!read.uses_identities() || !self.facts.identities.changes_in(entry.hour.min(hour), entry.hour.max(hour)))
                                        && (!read.needs_countries() || entry.countries_digest == countries_digest)
                                        && read.unchanged_since(entry.hour)
                                }) && let Some(state) = weak.state.upgrade()
                                {
                                    weak.hour = hour;
                                    weak.tick = tick;
                                    self.counting.forms_cached.fetch_add(1, Ordering::Relaxed);
                                    form_out.push((position, Ok((state, weak.standing.clone()))));
                                    continue;
                                }
                            }
                            let picked = read.picked();
                            to_assemble.push((vec![position], instance.clone(), read, prev_for_inc, prev_state_for_dedup, picked));
                        }
                    }
                }
            }
            if !to_assemble.is_empty() {
                let tables = self.tables;
                let countries_ref = countries_state.as_deref();
                let results = self.reader.spread(to_assemble, |(positions, instance, read, prev, prev_dedup, picked)| {
                    let needs = read.needs_countries();
                    let res = tables
                        .run(|| {
                            guarded(|| match prev {
                                Some((prev_state, prev_cache, prev_hour)) => read.assemble_incremental(&prev_state, prev_cache, prev_hour, &self.reader, run, countries_ref, &self.facts).map_err(refusal),
                                None => match lazy_countries {
                                    Some(lazy) => read.assemble_with_cache_lazy(&self.reader, run, back::CountriesSource::Lazy(&|| lazy.wait_state()), &self.facts).map_err(refusal),
                                    None => read.assemble_with_cache(&self.reader, run, countries_ref, &self.facts).map_err(refusal),
                                },
                            })
                        })
                        .unwrap_or_else(|said| Err(stopped(&instance, hour, &said)))
                        .map(|(state, cache, standing)| {
                            let state = match prev_dedup {
                                Some(prev) if prev.as_ref() == state.as_ref() => prev,
                                _ => state,
                            };
                            (state, cache, standing)
                        });
                    (positions, instance, needs, res, picked)
                });
                if let Some(lazy) = lazy_countries {
                    countries_digest = lazy.wait_digest();
                }
                let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
                let allow_commit = self.release_gen.load(Ordering::Acquire) == gen_before;
                let formed_cap = kept.formed_cap;
                let formed_cache_cap = kept.formed_cache_cap;
                kept.tick += 1;
                let tick = kept.tick;
                for (positions, instance, needs, res, picked) in results {
                    let res = match res {
                        Ok((state, cache, standing)) => {
                            if cache.last_incremental() {
                                self.counting.forms_incremental.fetch_add(1, Ordering::Relaxed);
                            } else {
                                self.counting.forms_full.fetch_add(1, Ordering::Relaxed);
                            }
                            self.counting.form_rows_resolved.fetch_add(cache.last_rows_resolved(), Ordering::Relaxed);
                            self.counting.forms_by_rows.fetch_add(u64::from(picked.is_some()), Ordering::Relaxed);
                            if allow_commit {
                                let digest = needs.then_some(countries_digest).flatten();
                                let has_varying = cache.has_varying();
                                let held_cache = (cache.bytes() <= formed_cache_cap).then_some(cache);
                                let bytes = state_bytes(&state);
                                if bytes <= formed_cap {
                                    kept.weak_formed.retain(|entry| entry.instance != instance);
                                    if let Some(entry) = kept.formed.iter_mut().find(|entry| entry.instance == instance) {
                                        entry.picked = picked;
                                        entry.revision = reading.revision;
                                        entry.run = run;
                                        entry.hour = hour;
                                        entry.state = Arc::clone(&state);
                                        entry.standing = standing.clone();
                                        entry.countries_digest = digest;
                                        entry.has_varying = has_varying;
                                        entry.cache = held_cache;
                                        entry.tick = tick;
                                        entry.bytes = bytes;
                                    } else {
                                        kept.formed.push(KeptForm {
                                            instance,
                                            revision: reading.revision,
                                            run,
                                            hour,
                                            state: Arc::clone(&state),
                                            standing: standing.clone(),
                                            countries_digest: digest,
                                            has_varying,
                                            cache: held_cache,
                                            tick,
                                            bytes,
                                            picked,
                                        });
                                    }
                                } else if instance.rows().is_none() {
                                    kept.formed.retain(|entry| entry.instance != instance);
                                    kept.push_weak_formed(WeakForm {
                                        instance,
                                        revision: reading.revision,
                                        run,
                                        hour,
                                        state: Arc::downgrade(&state),
                                        standing: standing.clone(),
                                        countries_digest: digest,
                                        has_varying,
                                        tick,
                                    });
                                }
                            }
                            Ok((state, standing))
                        }
                        Err(err) => Err(err),
                    };
                    for &position in &positions {
                        form_out.push((position, res.clone()));
                    }
                }
                if allow_commit {
                    let mut total_bytes: usize = kept.formed.iter().map(|e| e.bytes).sum();
                    while kept.formed.len() > FORMED_KEPT || total_bytes > formed_cap {
                        let victim = kept
                            .formed
                            .iter()
                            .enumerate()
                            .filter(|(_, e)| e.tick != tick)
                            .min_by_key(|(_, e)| e.tick)
                            .map(|(idx, _)| idx)
                            .or_else(|| kept.formed.iter().enumerate().max_by_key(|(_, e)| e.bytes).map(|(idx, _)| idx));
                        let Some(idx) = victim else { break };
                        let evicted = kept.formed.swap_remove(idx);
                        total_bytes = total_bytes.saturating_sub(evicted.bytes);
                        if evicted.instance.rows().is_none() && Arc::strong_count(&evicted.state) > 1 {
                            kept.push_weak_formed(WeakForm {
                                instance: evicted.instance,
                                revision: evicted.revision,
                                run: evicted.run,
                                hour: evicted.hour,
                                state: Arc::downgrade(&evicted.state),
                                standing: evicted.standing,
                                countries_digest: evicted.countries_digest,
                                has_varying: evicted.has_varying,
                                tick: evicted.tick,
                            });
                        }
                    }
                    let mut cache_bytes: usize = kept.formed.iter().filter_map(|e| e.cache.as_ref().map(FormCache::bytes)).sum();
                    while cache_bytes > formed_cache_cap {
                        let victim = kept
                            .formed
                            .iter()
                            .enumerate()
                            .filter(|(_, e)| e.cache.is_some() && e.tick != tick)
                            .min_by_key(|(_, e)| e.tick)
                            .map(|(idx, _)| idx)
                            .or_else(|| {
                                kept.formed
                                    .iter()
                                    .enumerate()
                                    .filter_map(|(idx, e)| e.cache.as_ref().map(|c| (idx, c.bytes())))
                                    .max_by_key(|&(_, bytes)| bytes)
                                    .map(|(idx, _)| idx)
                            });
                        let Some(idx) = victim else { break };
                        if let Some(dropped) = kept.formed[idx].cache.take() {
                            cache_bytes = cache_bytes.saturating_sub(dropped.bytes());
                        }
                    }
                }
            }
            form_out
        };

        let other_indices: Vec<usize> = (0..rows.len())
            .filter(|&i| weak_hits[asked_at[i]].is_none() && Some(asked_at[i]) != split_countries)
            .collect();
        let other_local: Vec<usize> = other_indices
            .iter()
            .map(|&i| active_other.iter().position(|&d| d == asked_at[i]).expect("active other distinct"))
            .collect();
        let carry_ctx = recorder_forms::run_carry::RunCarryContext {
            line: &self.line,
            cache: &self.run_carries,
            cache_dir: self.rows_in.as_deref(),
        };
        let run_other = |ready: Result<recorder_forms::back::ReadyRows<'_>, Refusal>, local_work: &mut Work| {
            guarded(|| {
                let followed = match ready?.run_with(&self.reader, asked, deadline, &self.facts, Some(&carry_ctx), local_work) {
                    Ok(followed) => followed,
                    Err((refused_here, kept)) => {
                        self.put_kept(kept, gen_before);
                        return Err(refusal(refused_here));
                    }
                };
                let distinct_assembled: Vec<Assembled> = followed.iter().map(Followed::assembled).collect();
                let assembled: Vec<Assembled> = other_local.iter().map(|&at| match &distinct_assembled[at] {
                    Assembled::Table { state, standing } => Assembled::Table { state: Arc::clone(state), standing: standing.clone() },
                    Assembled::Readings { held, standing } => Assembled::Readings { held: held.clone(), standing: standing.clone() },
                    Assembled::Fault(why) => Assembled::Fault(why.clone()),
                }).collect();
                let with_weak = followed
                    .into_iter()
                    .zip(distinct_assembled)
                    .map(|(f, a)| {
                        let weak = match a {
                            Assembled::Table { state, standing } => Some((state, standing)),
                            _ => None,
                        };
                        (f, weak)
                    })
                    .collect();
                self.put_kept_with_weak(with_weak, gen_before);
                Ok(assembled)
            })
        };

        let run_walked = |items: Vec<(usize, &'static dataset::Dataset)>| -> Vec<(usize, Result<(Arc<State>, crate::live::Standing), Refusal>)> {
            if items.len() > 1 {
                self.reader.spread(items, |(position, dataset)| {
                    let instance = &asks[at[position]].instance;
                    let res = guarded(|| self.walked(dataset, instance, hour, asked, generation)).unwrap_or_else(|said| Err(stopped(instance, hour, &said)));
                    (position, res)
                })
            } else {
                items
                    .into_iter()
                    .map(|(position, dataset)| {
                        let instance = &asks[at[position]].instance;
                        let res = guarded(|| self.walked(dataset, instance, hour, asked, generation)).unwrap_or_else(|said| Err(stopped(instance, hour, &said)));
                        (position, res)
                    })
                    .collect()
            }
        };
        let run_series = |items: Vec<(usize, Registration)>| -> Vec<(usize, Result<(Arc<State>, crate::live::Standing), Refusal>)> {
            if items.len() > 1 {
                self.reader.spread(items, |(position, registration)| {
                    let instance = &asks[at[position]].instance;
                    let res = guarded(|| self.series(registration, instance, hour, asked)).unwrap_or_else(|said| Err(stopped(instance, hour, &said)));
                    (position, res)
                })
            } else {
                items
                    .into_iter()
                    .map(|(position, registration)| {
                        let instance = &asks[at[position]].instance;
                        let res = guarded(|| self.series(registration, instance, hour, asked)).unwrap_or_else(|said| Err(stopped(instance, hour, &said)));
                        (position, res)
                    })
                    .collect()
            }
        };
        let run_monthly = |items: Vec<(usize, Registration)>| -> Vec<(usize, Result<(Arc<State>, crate::live::Standing), Refusal>)> {
            let eval = |(position, registration): (usize, Registration)| {
                let instance = &asks[at[position]].instance;
                let res = guarded(|| {
                    recorder_forms::monthly::answer(
                        &self.reader,
                        &self.line,
                        &self.monthly,
                        self.rows_in.as_deref(),
                        &self.facts,
                        registration,
                        instance,
                        hour,
                        asked,
                    )
                    .map_err(refusal)
                })
                .unwrap_or_else(|said| Err(stopped(instance, hour, &said)));
                (position, res)
            };
            if items.len() > 1 {
                self.reader.spread(items, eval)
            } else {
                items.into_iter().map(eval).collect()
            }
        };

        let overlap_forms = formed_reads.as_ref().is_some_and(|r| !r.is_empty()) && (other_ready.is_some() || countries_ready.is_some()) && (!need_countries || split_countries.is_some() || countries_state.is_some());
        let has_rows_or_forms = other_ready.is_some() || countries_ready.is_some() || formed_reads.as_ref().is_some_and(|r| !r.is_empty());
        let use_scope = overlap_forms
            || (!walked.is_empty() && (has_rows_or_forms || !series.is_empty() || !monthly.is_empty()))
            || (!series.is_empty() && (has_rows_or_forms || !monthly.is_empty()))
            || (!monthly.is_empty() && has_rows_or_forms);
        let (countries_assembled, other_assembled, other_work, form_results, walked_results, series_results, monthly_results) = if use_scope {
            let walked_items = std::mem::take(&mut walked);
            let series_items = std::mem::take(&mut series);
            let monthly_items = std::mem::take(&mut monthly);
            let (indep_forms, dep_forms): (Vec<_>, Vec<_>) = if overlap_forms {
                formed_reads
                    .take()
                    .unwrap_or_default()
                    .into_iter()
                    .partition(|(_, read)| !read.as_ref().is_ok_and(FormedRead::needs_countries))
            } else {
                (Vec::new(), Vec::new())
            };
            let (cold_dep_forms, warm_dep_forms): (Vec<_>, Vec<_>) = if !dep_forms.is_empty() && countries_state.is_none() && countries_ready.is_some() {
                let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
                dep_forms.into_iter().partition(|(position, read)| {
                    let Ok(read) = read else { return false };
                    let instance = &asks[at[*position]].instance;
                    let standing = read.standing();
                    let has_cached = kept.formed.iter().any(|e| e.revision == reading.revision && e.instance == *instance && e.run == run && e.standing == standing)
                        || kept.weak_formed.iter().any(|e| e.revision == reading.revision && e.instance == *instance && e.run == run && e.standing == standing && e.state.strong_count() > 0);
                    !has_cached
                })
            } else {
                (Vec::new(), dep_forms)
            };
            let lazy_countries = LazyCountries::new();
            let lazy_ref = &lazy_countries;
            let tables = self.tables;
            std::thread::scope(|scope| {
                let t_walked = (!walked_items.is_empty()).then(|| {
                    scope.spawn(|| tables.run(|| run_walked(walked_items)))
                });
                let t_series = (!series_items.is_empty()).then(|| {
                    scope.spawn(|| tables.run(|| run_series(series_items)))
                });
                let t_monthly = (!monthly_items.is_empty()).then(|| {
                    scope.spawn(|| tables.run(|| run_monthly(monthly_items)))
                });
                let t_other = other_ready.map(|ready| {
                    scope.spawn(|| {
                        let mut local_work = Work::default();
                        let res = tables.run(|| run_other(ready, &mut local_work));
                        (res, local_work)
                    })
                });
                let t_indep = (!indep_forms.is_empty()).then(|| {
                    scope.spawn(|| {
                        let mut no_countries = None;
                        tables.run(|| run_forms(indep_forms, &mut no_countries, None))
                    })
                });
                let t_cold_dep = (!cold_dep_forms.is_empty()).then(|| {
                    scope.spawn(|| {
                        let mut no_countries = None;
                        tables.run(|| run_forms(cold_dep_forms, &mut no_countries, Some(lazy_ref)))
                    })
                });
                let c_answer = {
                    let _resolve_guard = ResolveOnDrop(lazy_ref);
                    let c_res = countries_ready.map(|ready| {
                        guarded(|| {
                            let followed = match ready?.run(&self.reader, asked, deadline, &self.facts, &mut work) {
                                Ok(followed) => followed,
                                Err((refused_here, kept)) => {
                                    self.put_kept(kept, gen_before);
                                    return Err(refusal(refused_here));
                                }
                            };
                            let assembled = followed.into_iter().next().map(|f| {
                                let a = f.assembled();
                                let weak = match &a {
                                    Assembled::Table { state, standing } => Some((Arc::clone(state), standing.clone())),
                                    _ => None,
                                };
                                self.put_kept_with_weak(vec![(f, weak)], gen_before);
                                a
                            });
                            Ok(assembled)
                        })
                    });
                    let c_answer = match c_res {
                        Some(Ok(Ok(Some(made)))) => Some(shown(made, &countries_instance, hour)),
                        Some(Ok(Err(whole))) => Some(Err(whole)),
                        Some(Err(said)) => Some(Err(stopped(&countries_instance, hour, &said))),
                        _ => None,
                    };
                    if let Some(Ok((state, _))) = &c_answer {
                        countries_state = Some(Arc::clone(state));
                    }
                    lazy_ref.resolve(countries_state.clone());
                    c_answer
                };
                let form_out = if overlap_forms {
                    let mut out = if warm_dep_forms.is_empty() {
                        Vec::new()
                    } else {
                        run_forms(warm_dep_forms, &mut countries_state, None)
                    };
                    if let Some(handle) = t_cold_dep {
                        out.extend(handle.join().unwrap_or_default());
                    }
                    if let Some(handle) = t_indep {
                        out.extend(handle.join().unwrap_or_default());
                    }
                    Some(out)
                } else {
                    None
                };
                let (o_res, o_work) = match t_other {
                    Some(handle) => {
                        let (res, local_work) = handle.join().unwrap_or_else(|_| (Err("row assembly panicked".into()), Work::default()));
                        (Some(res), local_work)
                    }
                    None => (None, Work::default()),
                };
                let w_out = t_walked.map(|h| h.join().unwrap_or_default()).unwrap_or_default();
                let s_out = t_series.map(|h| h.join().unwrap_or_default()).unwrap_or_default();
                let m_out = t_monthly.map(|h| h.join().unwrap_or_default()).unwrap_or_default();
                (c_answer, o_res, o_work, form_out, w_out, s_out, m_out)
            })
        } else {
            let o_res = other_ready.map(|ready| run_other(ready, &mut work));
            (None, o_res, Work::default(), None, Vec::new(), Vec::new(), Vec::new())
        };
        work += other_work;
        self.counting.batches.fetch_add(work.batches, Ordering::Relaxed);
        self.counting.hours_fed.fetch_add(work.hours_fed, Ordering::Relaxed);
        *self.counting.work.lock().unwrap_or_else(PoisonError::into_inner) += work;
        let mut place = |position: Option<usize>, answer: Result<(Arc<State>, crate::live::Standing), Refusal>| match position {
            Some(position) => out[position] = answer,
            None => countries_state = answer.ok().map(|(state, _)| state),
        };
        for (i, &position) in positions.iter().enumerate() {
            if let Some((state, standing)) = &weak_hits[asked_at[i]] {
                place(position, Ok((Arc::clone(state), standing.clone())));
            }
        }
        if let Some(c_idx) = split_countries
            && let Some(c_answer) = countries_assembled
        {
            for (&at_distinct, &position) in asked_at.iter().zip(&positions) {
                if at_distinct == c_idx {
                    place(position, c_answer.clone());
                }
            }
        }
        match other_assembled {
            Some(Ok(Ok(assembled))) => {
                for (made, &i) in assembled.into_iter().zip(&other_indices) {
                    place(positions[i], shown(made, rows[i].1, hour));
                }
            }
            Some(Ok(Err(whole))) if other_indices.len() == 1 || matches!(whole, Refusal::Cancelled | Refusal::Late) => {
                for &i in &other_indices {
                    place(positions[i], Err(whole.clone()));
                }
            }
            Some(Err(said)) if other_indices.len() == 1 => {
                for &i in &other_indices {
                    place(positions[i], Err(stopped(rows[i].1, hour, &said)));
                }
            }
            Some(_) => {
                for &i in &other_indices {
                    place(positions[i], self.alone(rows[i], hour, run, before.as_ref(), &reading, asked, deadline, gen_before, Some(&carry_ctx)));
                }
            }
            None => {}
        }
        let form_results = form_results.unwrap_or_else(|| run_forms(formed_reads.take().unwrap_or_default(), &mut countries_state, None));
        for (position, res) in form_results {
            out[position] = res;
        }
        for (position, res) in walked_results {
            out[position] = res;
        }
        if !walked.is_empty() {
            for (position, res) in run_walked(walked) {
                out[position] = res;
            }
        }
        for (position, res) in series_results {
            out[position] = res;
        }
        if !series.is_empty() {
            for (position, res) in run_series(series) {
                out[position] = res;
            }
        }
        for (position, res) in monthly_results {
            out[position] = res;
        }
        if !monthly.is_empty() {
            for (position, res) in run_monthly(monthly) {
                out[position] = res;
            }
        }
        out
    }

    fn series(&self, registration: Registration, instance: &Instance, hour: i32, asked: &Generation) -> Result<(Arc<State>, crate::live::Standing), Refusal> {
        if !recorder_forms::is_stored_instance(instance) {
            let warmup = if instance.name() == "production.produced" {
                match instance.params.get("measure").unwrap_or("day") {
                    "week" => 7 * 24 + 7 * 24 + 1,
                    "month" => 31 * 24 + 7 * 24 + 1,
                    "total" => 0,
                    _ => 24 + 7 * 24 + 1,
                }
            } else {
                0
            };
            let expected = asked.load();
            let Some(timeline) = recorder_forms::series_rows::timeline_with_warmup(
                &self.reader,
                &self.line,
                asked,
                registration,
                instance,
                &self.facts,
                hour,
                hour,
                warmup,
                expected,
            )
            .map_err(refusal)?
            else {
                return Err(Refusal::Cancelled);
            };
            self.counted(2, 1, 0);
            let (_, _, state) = dataset::chart_read::walked_of(&timeline, hour, hour);
            return Ok((views::series::state(instance.descriptor, &state), crate::live::Standing::Complete));
        }
        let (form, name) = recorder_forms::windows::series_form(&self.reader, registration, instance).map_err(refusal)?;
        let timeline = recorder_forms::windows::series_timeline(&self.reader, &self.line, asked, &name, form, hour, hour).map_err(refusal)?;
        self.counted(2, 1, 0);
        let (_, _, state) = dataset::chart_read::walked_of(&timeline, hour, hour);
        Ok((views::series::state(instance.descriptor, &state), crate::live::Standing::Complete))
    }

    #[expect(clippy::too_many_arguments, reason = "single-row fallback carries its planning context, carry context and cache release generation")]
    fn alone(
        &self,
        row: (Registration, &Instance),
        hour: i32,
        run: RunId,
        before: Option<&At>,
        reading: &At,
        asked: &Generation,
        deadline: Option<Instant>,
        gen_before: u64,
        carries: Option<&recorder_forms::run_carry::RunCarryContext<'_>>,
    ) -> Result<(Arc<State>, crate::live::Standing), Refusal> {
        let mut pre = self.reader.batch(asked);
        let mut batch = self.reader.batch(asked);
        let asked_row = vec![Asked { registration: row.0, instance: row.1.clone(), kept: None }];
        let mut plan = Rows::plan(&mut pre, &mut batch, asked_row, &self.facts, run, before, reading);
        let mut work = Work::default();
        let seeded = if plan.has_seeds() {
            let mut seeds = pre.run(deadline);
            guarded(|| plan.seed(&mut seeds, &self.reader, &self.facts, &mut work).map_err(refusal)).unwrap_or_else(|said| Err(refusal(before_stopped(hour, &said))))
        } else {
            Ok(())
        };
        let made = match seeded {
            Ok(()) => guarded(|| {
                let mut answers = batch.run(deadline);
                plan.take(&mut answers)
                    .and_then(|ready| ready.run_with(&self.reader, asked, deadline, &self.facts, carries, &mut work))
                    .map_err(|(refused_here, _)| refusal(refused_here))
            }),
            Err(refused_here) => Ok(Err(refused_here)),
        };
        self.counted(2, 1 + u64::from(before.is_some()), work.hours_fed);
        match made {
            Ok(Ok(followed)) => {
                let made = followed.first().map(Followed::assembled);
                let with_weak = followed
                    .into_iter()
                    .enumerate()
                    .map(|(i, f)| {
                        let weak = (i == 0).then(|| match made.as_ref() {
                            Some(Assembled::Table { state, standing }) => Some((Arc::clone(state), standing.clone())),
                            _ => None,
                        }).flatten();
                        (f, weak)
                    })
                    .collect();
                self.put_kept_with_weak(with_weak, gen_before);
                made.map_or_else(|| Err(refused(UNREADABLE, format!("nothing was assembled at hour {hour}"))), |made| shown(made, row.1, hour))
            }
            Ok(Err(refusal)) => Err(refusal),
            Err(said) => Err(stopped(row.1, hour, &said)),
        }
    }
}

fn shown(made: Assembled, instance: &Instance, hour: i32) -> Result<(Arc<State>, crate::live::Standing), Refusal> {
    match made {
        Assembled::Table { state, standing } => Ok((state, standing)),
        Assembled::Readings { held, standing } => Ok((views::series::state(instance.descriptor, &held), standing)),
        Assembled::Fault(why) => Err(refused(UNREADABLE, format!("{instance} could not be read at hour {hour}: {why}"))),
    }
}

fn guarded<T>(work: impl FnOnce() -> T) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).map_err(|payload| payload.downcast_ref::<&str>().map(|said| (*said).to_owned()).or_else(|| payload.downcast_ref::<String>().cloned()).unwrap_or_default())
}

fn before_stopped(hour: i32, said: &str) -> recording::Refusal {
    back::refused(UNREADABLE, format!("the hour before {hour} could not be read: its reader stopped: {said}"))
}

fn stopped(instance: &Instance, hour: i32, said: &str) -> Refusal {
    refused(UNREADABLE, format!("{instance} could not be read at hour {hour}: its reader stopped: {said}"))
}
