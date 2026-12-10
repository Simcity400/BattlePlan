use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use dataset::stream::Kind;
use dataset::{Facts, Instance, Registration, Seed, State};
use recorder_forms::back::{self, Asked, Assembled, Followed, FormCache, Formed, FormedRead, Route, Rows, Work};
use recording::{ColumnId, Interest, Keys, Line, Reader, Revision, RunId};

use crate::live::{ANOTHER_LINE, Answer, Ask, At, Frontier, Generation, NOT_LIVE, Place, Refusal, UNREADABLE};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub batches: u64,
    pub hours_read: u64,
    pub hours_fed: u64,
    pub work: Work,
}

#[derive(Default)]
struct Counting {
    batches: AtomicU64,
    hours_read: AtomicU64,
    hours_fed: AtomicU64,
    work: Mutex<Work>,
}

const FOLLOWED_BYTES: usize = 3 << 20;
const FORMED_KEPT: usize = 16;
const FORMED_BYTES: usize = 2 << 20;
const FORMED_CACHE_BYTES: usize = 512 << 10;

struct KeptForm {
    instance: Instance,
    revision: Revision,
    run: RunId,
    hour: i32,
    state: Arc<State>,
    standing: crate::live::Standing,
    countries: Option<Arc<State>>,
    cache: Option<FormCache>,
    tick: u64,
    bytes: usize,
}

fn state_bytes(state: &State) -> usize {
    let rows = state.table.rows().len();
    let cells: usize = state.table.rows().iter().map(|r| r.cells.len()).sum();
    rows * 96 + cells * std::mem::size_of::<widget_data::model::Cell>()
}

#[derive(Default)]
struct Kept {
    tick: u64,
    followed: Vec<(Followed, u64, usize)>,
    formed: Vec<KeptForm>,
    countries: Option<(Revision, RunId, Arc<State>)>,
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
}

pub fn way(registration: Registration) -> Result<Way, Refusal> {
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
                Registration::Chain(dataset) => matches!(dataset.seed, Seed::Hour | Seed::HourBefore),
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
        Self { reader, line, facts, asker, tables, declared: Mutex::new(Vec::new()), standings: Mutex::new(Vec::new()), counting: Counting::default(), walks: crate::walked::Walks::default(), kept: Mutex::new(Kept::default()) }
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

    pub fn formed_stats(&self) -> (usize, usize) {
        let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let bytes: usize = kept.formed.iter().map(|entry| entry.bytes).sum();
        (kept.formed.len(), bytes)
    }

    pub fn release_inactive_caches(&self) {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.followed.clear();
        kept.formed.clear();
        kept.countries = None;
    }

    pub fn standings_bytes(&self) -> usize {
        let cache = self.standings.lock().unwrap_or_else(PoisonError::into_inner);
        cache.iter().map(|(_, s)| s.runs.capacity() * std::mem::size_of::<recording::StandingRun>()).sum()
    }

    fn take_kept(&self, asked: &[(Registration, &Instance)]) -> Vec<Option<Followed>> {
        let revision = self.reader.revision();
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.followed.retain(|(followed, ..)| followed.revision() == revision);
        asked.iter().map(|(_, instance)| kept.followed.iter().position(|(followed, ..)| followed.instance() == *instance).map(|at| kept.followed.swap_remove(at).0)).collect()
    }

    fn put_kept(&self, followed: Vec<Followed>) {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.tick += 1;
        let tick = kept.tick;
        for followed in followed {
            let bytes = followed.bytes();
            kept.followed.retain(|(held, ..)| held.instance() != followed.instance());
            kept.followed.push((followed, tick, bytes));
        }
        let mut held: usize = kept.followed.iter().map(|(_, _, bytes)| *bytes).sum();
        while held > FOLLOWED_BYTES {
            let Some(oldest) = kept.followed.iter().enumerate().filter(|(_, (_, used, _))| *used != tick).min_by_key(|(_, (_, used, _))| *used).map(|(at, _)| at) else { break };
            held -= kept.followed.swap_remove(oldest).2;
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

    fn walked(&self, dataset: &'static dataset::Dataset, instance: &Instance, hour: i32) -> Result<(Arc<State>, crate::live::Standing), Refusal> {
        let Some(stretch) = self.line.stretches.iter().find(|stretch| stretch.first <= hour && hour <= stretch.last) else {
            return Err(refused(UNREADABLE, format!("{instance} was asked at hour {hour}, outside every stretch of its line")));
        };
        self.reached(hour)?;
        self.walks.state(dataset, instance, &self.facts, (stretch.first, stretch.last), hour).map(|state| (state, crate::live::Standing::Complete)).map_err(|why| refused(UNREADABLE, why))
    }

    pub fn counts(&self) -> Counts {
        Counts {
            batches: self.counting.batches.load(Ordering::Relaxed),
            hours_read: self.counting.hours_read.load(Ordering::Relaxed),
            hours_fed: self.counting.hours_fed.load(Ordering::Relaxed),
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
    ) -> Result<Vec<dataset::log::Occurrence>, Refusal> {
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
        let generation = asked.load();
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
            let answered = self.hour(asks, &ways, &at, hour, asked, deadline);
            for (index, answer) in at.into_iter().zip(answered) {
                out[index] = Some((answer.map(|(state, standing)| Answer { at: asks[index].at, generation, standing, sampled: None, frontier: (frontier.live && hour == frontier.through).then_some(frontier.through), state }), None));
            }
        }
        out.into_iter().map(|answer| answer.unwrap_or_else(|| (Err(refused(UNREADABLE, "no answer was made".to_owned())), None))).collect()
    }

    fn hour(&self, asks: &[Ask], ways: &[Option<(Registration, Way)>], at: &[usize], hour: i32, asked: &Generation, deadline: Option<Instant>) -> Vec<Result<(Arc<State>, crate::live::Standing), Refusal>> {
        let reading = self.at(hour);
        let before = self.before(hour);
        let countries = back::countries();
        let countries_instance = countries.descriptor().instance(countries.descriptor().defaults());
        let mut rows: Vec<(Registration, &Instance)> = Vec::new();
        let mut positions: Vec<Option<usize>> = Vec::new();
        let mut forms: Vec<(usize, &'static recorder_forms::decl::Decl, Registration)> = Vec::new();
        let mut walked: Vec<(usize, &'static dataset::Dataset)> = Vec::new();
        let mut series: Vec<(usize, Registration)> = Vec::new();
        for (position, &index) in at.iter().enumerate() {
            match &ways[index] {
                Some((registration, Way::Rows)) => {
                    positions.push(Some(position));
                    rows.push((*registration, &asks[index].instance));
                }
                Some((registration, Way::Form(decl))) => forms.push((position, *decl, *registration)),
                Some((registration, Way::Series)) => series.push((position, *registration)),
                Some((_, Way::Walked(dataset))) => walked.push((position, *dataset)),
                None => {}
            }
        }
        if forms.iter().any(|&(_, decl, registration)| back::needs_countries(decl, registration)) {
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
        let planned = (!distinct.is_empty()).then(|| {
            let kept = self.take_kept(&distinct);
            let asked_rows = distinct.iter().zip(kept).map(|((registration, instance), kept)| Asked { registration: *registration, instance: (*instance).clone(), kept }).collect();
            Rows::plan(&mut pre, &mut batch, asked_rows, &self.facts, run, before.as_ref(), &reading)
        });
        let hours_read = planned.as_ref().map_or(1, |plan| plan.hours().max(1));
        let mut work = Work::default();
        let planned = planned.map(|mut plan| {
            if !plan.has_seeds() {
                return Ok(plan);
            }
            let mut seeds = pre.run(deadline);
            work.batches += 1;
            match guarded(|| plan.seed(&mut seeds, &self.reader, &self.facts, &mut work)) {
                Ok(Ok(())) => Ok(plan),
                Ok(Err(refusal)) => {
                    self.put_kept(plan.kept());
                    Err(refusal)
                }
                Err(said) => Err(before_stopped(hour, &said)),
            }
        });
        let formed: Vec<(usize, Result<Formed, recording::Refusal>)> = forms.iter().map(|&(position, decl, registration)| (position, back::plan_form(&mut batch, &self.reader, &self.line, &reading, decl, registration, &asks[at[position]].instance))).collect();
        self.counting.batches.fetch_add(1, Ordering::Relaxed);
        self.counting.hours_read.fetch_add(hours_read, Ordering::Relaxed);
        let mut answers = batch.run(deadline);
        let assembled = planned.map(|plan| {
            guarded(|| {
                let followed = match plan.map_err(refusal)?.assemble(&mut answers, &self.reader, asked, deadline, &self.facts, &mut work) {
                    Ok(followed) => followed,
                    Err((refused_here, kept)) => {
                        self.put_kept(kept);
                        return Err(refusal(refused_here));
                    }
                };
                let assembled: Vec<Assembled> = asked_at.iter().map(|&at| followed[at].assembled()).collect();
                self.put_kept(followed);
                Ok(assembled)
            })
        });
        self.counting.batches.fetch_add(work.batches, Ordering::Relaxed);
        self.counting.hours_fed.fetch_add(work.hours_fed, Ordering::Relaxed);
        *self.counting.work.lock().unwrap_or_else(PoisonError::into_inner) += work;
        let mut out: Vec<Result<(Arc<State>, crate::live::Standing), Refusal>> = at.iter().map(|_| Err(refused(UNREADABLE, format!("nothing was assembled at hour {hour}")))).collect();
        let mut countries_state: Option<Arc<State>> = None;
        let mut place = |position: Option<usize>, answer: Result<(Arc<State>, crate::live::Standing), Refusal>| match position {
            Some(position) => out[position] = answer,
            None => countries_state = answer.ok().map(|(state, _)| state),
        };
        match assembled {
            Some(Ok(Ok(assembled))) => {
                for ((made, (_, instance)), &position) in assembled.into_iter().zip(&rows).zip(&positions) {
                    place(position, shown(made, instance, hour));
                }
            }
            Some(Ok(Err(whole))) if rows.len() == 1 || matches!(whole, Refusal::Cancelled | Refusal::Late) => {
                for &position in &positions {
                    place(position, Err(whole.clone()));
                }
            }
            Some(Err(said)) if rows.len() == 1 => {
                for (&position, (_, instance)) in positions.iter().zip(&rows) {
                    place(position, Err(stopped(instance, hour, &said)));
                }
            }
            Some(_) => {
                for (&row, &position) in rows.iter().zip(&positions) {
                    place(position, self.alone(row, hour, run, before.as_ref(), &reading, asked, deadline));
                }
            }
            None => {}
        }
        type PendingForm = (Vec<usize>, Instance, FormedRead, Option<(Arc<State>, FormCache, i32)>, Option<Arc<State>>);
        let mut to_assemble: Vec<PendingForm> = Vec::new();
        {
            let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(now) = countries_state.take() {
                let reuse = kept.countries.as_ref().filter(|(rev, r, prev)| *rev == reading.revision && *r == run && back::countries_same_identities(prev, &now)).map(|(_, _, prev)| Arc::clone(prev));
                let held = match reuse {
                    Some(prev) => prev,
                    None => {
                        kept.countries = Some((reading.revision, run, Arc::clone(&now)));
                        now
                    }
                };
                countries_state = Some(held);
            }
            kept.formed.retain(|entry| entry.revision == reading.revision);
            kept.tick += 1;
            let tick = kept.tick;
            for (position, formed) in formed {
                let instance = &asks[at[position]].instance;
                match formed.and_then(|formed| formed.take(&mut answers)) {
                    Err(err) => out[position] = Err(refusal(err)),
                    Ok(read) => {
                        if let Some((positions, ..)) = to_assemble.iter_mut().find(|(_, queued, ..)| queued == instance) {
                            positions.push(position);
                            continue;
                        }
                        let standing = read.standing();
                        let mut prev_for_inc: Option<(Arc<State>, FormCache, i32)> = None;
                        let mut prev_state_for_dedup: Option<Arc<State>> = None;
                        let matched = kept.formed.iter_mut().find(|entry| {
                            entry.instance == *instance
                                && entry.run == run
                                && entry.standing == standing
                                && (!read.uses_identities() || !self.facts.identities.changes_in(entry.hour.min(hour), entry.hour.max(hour)))
                                && (!read.needs_countries()
                                    || match (&entry.countries, &countries_state) {
                                        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                                        (None, None) => true,
                                        _ => false,
                                    })
                        });
                        if let Some(entry) = matched {
                            if read.unchanged_since(entry.hour) {
                                entry.hour = hour;
                                entry.tick = tick;
                                out[position] = Ok((Arc::clone(&entry.state), entry.standing.clone()));
                                continue;
                            }
                            prev_state_for_dedup = Some(Arc::clone(&entry.state));
                            if read.attrs_unchanged_since(entry.hour)
                                && let Some(cache) = entry.cache.take()
                            {
                                prev_for_inc = Some((Arc::clone(&entry.state), cache, entry.hour));
                            }
                        }
                        to_assemble.push((vec![position], instance.clone(), read, prev_for_inc, prev_state_for_dedup));
                    }
                }
            }
        }
        if !to_assemble.is_empty() {
            let tables = self.tables;
            let countries_ref = countries_state.as_deref();
            let results = self.reader.spread(to_assemble, |(positions, instance, read, prev, prev_dedup)| {
                let needs = read.needs_countries();
                let res = tables
                    .run(|| {
                        guarded(|| match prev {
                            Some((prev_state, prev_cache, prev_hour)) => read.assemble_incremental(&prev_state, prev_cache, prev_hour, &self.reader, run, countries_ref, &self.facts).map_err(refusal),
                            None => read.assemble_with_cache(&self.reader, run, countries_ref, &self.facts).map_err(refusal),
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
                (positions, instance, needs, res)
            });
            let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
            kept.tick += 1;
            let tick = kept.tick;
            for (positions, instance, needs, res) in results {
                let res = match res {
                    Ok((state, cache, standing)) => {
                        let cached_countries = needs.then(|| countries_state.clone()).flatten();
                        let held_cache = (cache.bytes() <= FORMED_CACHE_BYTES).then_some(cache);
                        let bytes = state_bytes(&state);
                        if let Some(entry) = kept.formed.iter_mut().find(|entry| entry.instance == instance) {
                            entry.revision = reading.revision;
                            entry.run = run;
                            entry.hour = hour;
                            entry.state = Arc::clone(&state);
                            entry.standing = standing.clone();
                            entry.countries = cached_countries;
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
                                countries: cached_countries,
                                cache: held_cache,
                                tick,
                                bytes,
                            });
                        }
                        Ok((state, standing))
                    }
                    Err(err) => Err(err),
                };
                for &position in &positions {
                    out[position] = res.clone();
                }
            }
            let mut total_bytes: usize = kept.formed.iter().map(|e| e.bytes).sum();
            while kept.formed.len() > FORMED_KEPT || (kept.formed.len() > 1 && total_bytes > FORMED_BYTES) {
                let Some(oldest) = kept.formed.iter().enumerate().filter(|(_, e)| e.tick != tick).min_by_key(|(_, e)| e.tick).map(|(idx, _)| idx) else { break };
                total_bytes = total_bytes.saturating_sub(kept.formed.swap_remove(oldest).bytes);
            }
            let mut cache_bytes: usize = kept.formed.iter().filter_map(|e| e.cache.as_ref().map(FormCache::bytes)).sum();
            while cache_bytes > FORMED_CACHE_BYTES {
                let Some(oldest) = kept.formed.iter().enumerate().filter(|(_, e)| e.cache.is_some() && e.tick != tick).min_by_key(|(_, e)| e.tick).map(|(idx, _)| idx) else { break };
                if let Some(dropped) = kept.formed[oldest].cache.take() {
                    cache_bytes = cache_bytes.saturating_sub(dropped.bytes());
                }
            }
        }
        for &(position, dataset) in &walked {
            let instance = &asks[at[position]].instance;
            out[position] = guarded(|| self.walked(dataset, instance, hour)).unwrap_or_else(|said| Err(stopped(instance, hour, &said)));
        }
        for (position, registration) in series {
            let instance = &asks[at[position]].instance;
            out[position] = guarded(|| self.series(registration, instance, hour, asked)).unwrap_or_else(|said| Err(stopped(instance, hour, &said)));
        }
        out
    }

    fn series(&self, registration: Registration, instance: &Instance, hour: i32, asked: &Generation) -> Result<(Arc<State>, crate::live::Standing), Refusal> {
        let (form, name) = recorder_forms::windows::series_form(&self.reader, registration, instance).map_err(refusal)?;
        let timeline = recorder_forms::windows::series_timeline(&self.reader, &self.line, asked, &name, form, hour, hour).map_err(refusal)?;
        self.counted(2, 1, 0);
        let (_, _, state) = dataset::chart_read::walked_of(&timeline, hour, hour);
        Ok((views::series::state(instance.descriptor, &state), crate::live::Standing::Complete))
    }

    fn alone(&self, row: (Registration, &Instance), hour: i32, run: RunId, before: Option<&At>, reading: &At, asked: &Generation, deadline: Option<Instant>) -> Result<(Arc<State>, crate::live::Standing), Refusal> {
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
                plan.assemble(&mut answers, &self.reader, asked, deadline, &self.facts, &mut work).map_err(|(refused_here, _)| refusal(refused_here))
            }),
            Err(refused_here) => Ok(Err(refused_here)),
        };
        self.counted(2, 1 + u64::from(before.is_some()), work.hours_fed);
        match made {
            Ok(Ok(followed)) => {
                let made = followed.first().map(Followed::assembled);
                self.put_kept(followed);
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

#[cfg(test)]
#[path = "on_reader_tests.rs"]
mod tests;
