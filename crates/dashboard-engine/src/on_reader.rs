use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use dataset::stream::Kind;
use dataset::{Facts, Instance, Registration, Seed, State};
use recorder_forms::back::{self, Asked, Assembled, Followed, Formed, Route, Rows, Work};
use recording::{ColumnId, Interest, Keys, Line, Reader, RunId};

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

const FOLLOWED_BYTES: usize = 128 << 20;

#[derive(Default)]
struct Kept {
    tick: u64,
    followed: Vec<(Followed, u64, usize)>,
}

pub struct OnReader {
    reader: Reader,
    line: Line,
    facts: Facts,
    asker: recording::Asker,
    tables: recording_facts::Scope,
    declared: Mutex<Vec<ColumnId>>,
    counting: Counting,
    walks: crate::walked::Walks,
    kept: Mutex<Kept>,
}

fn refused(name: &'static str, detail: String) -> Refusal {
    Refusal::Refused { name, detail: Arc::from(detail) }
}

pub(crate) fn refusal(refusal: recording::Refusal) -> Refusal {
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

pub(crate) enum Way {
    Rows,
    Form(&'static recorder_forms::decl::Decl),
    Series,
    Walked(&'static dataset::Dataset),
}

pub(crate) fn way(registration: Registration) -> Result<Way, Refusal> {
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
                Registration::Chain(dataset) => dataset.seed == Seed::HourBefore,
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
        let asker = reader.asker();
        let tables = recording_facts::Scope::of(&reader);
        Self { reader, line, facts, asker, tables, declared: Mutex::new(Vec::new()), counting: Counting::default(), walks: crate::walked::Walks::default(), kept: Mutex::new(Kept::default()) }
    }

    pub fn scoped<T>(&self, work: impl FnOnce() -> T) -> T {
        self.tables.run(work)
    }

    pub fn kept_bytes(&self) -> usize {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner).followed.iter().map(|(_, _, bytes)| *bytes).sum::<usize>()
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

    pub(crate) fn walks(&self) -> &crate::walked::Walks {
        &self.walks
    }

    pub(crate) fn stretches(&self) -> Vec<(u32, i32, i32)> {
        recording_facts::commands::stretches_of(&self.line)
    }

    pub(crate) fn reached(&self, hour: i32) -> Result<(), Refusal> {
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

    fn before(&self, hour: i32) -> Option<At> {
        self.line.stretches.iter().find(|stretch| stretch.first <= hour && hour <= stretch.last).filter(|stretch| stretch.first < hour).map(|_| self.at(hour - 1))
    }

    pub(crate) fn counted(&self, batches: u64, hours_read: u64, hours_fed: u64) {
        self.counting.batches.fetch_add(batches, Ordering::Relaxed);
        self.counting.hours_read.fetch_add(hours_read, Ordering::Relaxed);
        self.counting.hours_fed.fetch_add(hours_fed, Ordering::Relaxed);
    }

    pub(crate) fn declare(&self, registrations: &[Registration]) {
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

    pub(crate) fn answer(&self, asks: &[Ask], asked: &Generation, deadline: Option<Instant>, registered: fn(&str) -> Option<Registration>) -> Vec<Answered> {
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
        pre.follow(recording::Follow::Capped);
        let mut batch = self.reader.batch(asked);
        batch.follow(recording::Follow::Capped);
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
        let hours = planned.as_ref().map_or(1, |plan| plan.hours().max(1));
        let mut work = Work::default();
        let planned = planned.map(|mut plan| {
            if !plan.seeds() {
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
                Err(said) => Err(back::refused(UNREADABLE, format!("the hour before {hour} could not be read: its reader stopped: {said}"))),
            }
        });
        let formed: Vec<(usize, Result<Formed, recording::Refusal>)> = forms.iter().map(|&(position, decl, registration)| (position, back::plan_form(&mut batch, &self.reader, &self.line, &reading, decl, registration, &asks[at[position]].instance))).collect();
        self.counting.batches.fetch_add(1, Ordering::Relaxed);
        self.counting.hours_read.fetch_add(hours, Ordering::Relaxed);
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
        for (position, formed) in formed {
            let instance = &asks[at[position]].instance;
            out[position] = guarded(|| formed.and_then(|formed| formed.assemble(&mut answers, &self.reader, run, countries_state.as_deref(), &self.facts)).map_err(refusal)).unwrap_or_else(|said| Err(stopped(instance, hour, &said)));
        }
        for (position, dataset) in walked {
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
        let made = guarded(|| {
            let mut seeds = pre.run(deadline);
            plan.seed(&mut seeds, &self.reader, &self.facts, &mut work).map_err(refusal)?;
            let mut answers = batch.run(deadline);
            plan.assemble(&mut answers, &self.reader, asked, deadline, &self.facts, &mut work).map_err(|(refused_here, _)| refusal(refused_here))
        });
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

fn stopped(instance: &Instance, hour: i32, said: &str) -> Refusal {
    refused(UNREADABLE, format!("{instance} could not be read at hour {hour}: its reader stopped: {said}"))
}

#[cfg(test)]
#[path = "on_reader_tests.rs"]
mod tests;
