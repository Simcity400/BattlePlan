use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use dataset::stream::Kind;
use dataset::{Facts, Instance, Registration, Seed, State};
use recorder_forms::back::{self, Assembled, Formed, Route, Rows};
use recording::{ColumnId, Interest, Keys, Line, Reader, RunId};

use crate::live::{ANOTHER_LINE, Answer, Ask, At, Frontier, Generation, NOT_LIVE, Place, Refusal, UNREADABLE};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub batches: u64,
    pub hours_read: u64,
    pub hours_fed: u64,
}

#[derive(Default)]
struct Counting {
    batches: AtomicU64,
    hours_read: AtomicU64,
    hours_fed: AtomicU64,
}

pub struct OnReader {
    reader: Reader,
    line: Line,
    facts: Facts,
    asker: recording::Asker,
    declared: Mutex<Vec<ColumnId>>,
    counting: Counting,
    walks: crate::walked::Walks,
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
    }
}

pub(crate) enum Way {
    Rows,
    Form(&'static recorder_forms::decl::Decl),
    Walked(&'static dataset::Dataset),
}

pub(crate) fn way(registration: Registration) -> Result<Way, Refusal> {
    match back::route(registration) {
        Route::Unwritten(why) => Err(refusal(back::unwritten(registration, why))),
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
        Self { reader, line, facts, asker, declared: Mutex::new(Vec::new()), counting: Counting::default(), walks: crate::walked::Walks::default() }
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
        Counts { batches: self.counting.batches.load(Ordering::Relaxed), hours_read: self.counting.hours_read.load(Ordering::Relaxed), hours_fed: self.counting.hours_fed.load(Ordering::Relaxed) }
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
                Place::Gap(gap) => *slot = Some((Err(Refusal::Gap(gap)), self.gapped(registration, &way, &ask.instance, ask.at.hour))),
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

    fn gapped(&self, registration: Registration, way: &Way, instance: &Instance, hour: i32) -> Option<Arc<State>> {
        match (way, registration) {
            (Way::Rows, Registration::Chain(_)) => back::gapped(registration, instance, &self.facts, hour),
            (Way::Rows, Registration::Stream(_)) => back::gapped_readings(registration, instance, &self.facts, hour).map(|held| views::series::state(instance.descriptor, &held)),
            (Way::Form(_) | Way::Walked(_), _) => None,
        }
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
        for (position, &index) in at.iter().enumerate() {
            match &ways[index] {
                Some((registration, Way::Rows)) => {
                    positions.push(Some(position));
                    rows.push((*registration, &asks[index].instance));
                }
                Some((registration, Way::Form(decl))) => forms.push((position, *decl, *registration)),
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
        let mut batch = self.reader.batch(asked);
        let planned = (!rows.is_empty()).then(|| Rows::plan(&mut batch, &self.reader, &rows, &self.facts, before.as_ref(), &reading));
        let formed: Vec<(usize, Result<Formed, recording::Refusal>)> = forms.iter().map(|&(position, decl, registration)| (position, back::plan_form(&mut batch, &self.reader, &self.line, &reading, decl, registration, &asks[at[position]].instance))).collect();
        self.counting.batches.fetch_add(1, Ordering::Relaxed);
        self.counting.hours_read.fetch_add(1 + u64::from(before.is_some() && planned.is_some()), Ordering::Relaxed);
        let mut answers = batch.run(deadline);
        let assembled: Option<Result<Vec<Assembled>, recording::Refusal>> = planned.map(|plan| {
            self.counting.hours_fed.fetch_add(u64::from(plan.hours()), Ordering::Relaxed);
            plan.assemble(&mut answers, &self.facts)
        });
        let mut out: Vec<Result<(Arc<State>, crate::live::Standing), Refusal>> = at.iter().map(|_| Err(refused(UNREADABLE, format!("nothing was assembled at hour {hour}")))).collect();
        let mut countries_state: Option<Arc<State>> = None;
        match assembled {
            Some(Ok(assembled)) => {
                for ((made, (_, instance)), position) in assembled.into_iter().zip(&rows).zip(&positions) {
                    let answer = match made {
                        Assembled::Table { state, standing } => Ok((state, standing)),
                        Assembled::Readings { held, standing } => Ok((views::series::state(instance.descriptor, &held), standing)),
                        Assembled::Fault(why) => Err(refused(UNREADABLE, format!("{instance} could not be read at hour {hour}: {why}"))),
                    };
                    match position {
                        Some(position) => out[*position] = answer,
                        None => countries_state = answer.ok().map(|(state, _)| state),
                    }
                }
            }
            Some(Err(refused_here)) => {
                let refused_here = refusal(refused_here);
                for position in positions.iter().flatten() {
                    out[*position] = Err(refused_here.clone());
                }
            }
            None => {}
        }
        let run = back::place_run(&self.reader, &self.line, hour).unwrap_or(RunId(0));
        for (position, formed) in formed {
            out[position] = formed.and_then(|formed| formed.assemble(&mut answers, &self.reader, run, countries_state.as_deref(), &self.facts)).map_err(refusal);
        }
        for (position, dataset) in walked {
            out[position] = self.walked(dataset, &asks[at[position]].instance, hour);
        }
        out
    }
}

#[cfg(test)]
#[path = "on_reader_tests.rs"]
mod tests;
