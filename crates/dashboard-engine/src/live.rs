use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};

pub use dataset::live::{At, Frontier, Gap, Generation, LineId, Place, Reason, Recorded, Revision, Standing};
use dataset::{Dataset, Instance, Registration, State};
pub use replay_recording::columnar_frames::Recording;
use timeline::Quality;

use crate::core::{Content, Delivery, Found, Request, Wanted};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub instance: Instance,
    pub at: At,
    pub sort: Option<usize>,
    pub rows: Option<Range<usize>>,
}

#[derive(Clone, Debug)]
pub struct Answer {
    pub at: At,
    pub generation: u64,
    pub standing: Standing,
    pub sampled: Option<i32>,
    pub frontier: Option<i32>,
    pub state: Arc<State>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    Gap(Gap),
    Outside { first: i32, last: i32 },
    Beyond { through: i32 },
    Refused { name: &'static str, detail: Reason },
    Cancelled,
}

pub const NOT_LIVE: &str = "not read live";
pub const ANOTHER_LINE: &str = "another recording or line";
pub const UNREADABLE: &str = "unreadable";

enum Route {
    Folded(&'static Dataset),
}

fn route(registered: fn(&str) -> Option<Registration>, instance: &Instance) -> Option<Route> {
    registered(instance.name()).and_then(dataset::live::serves).map(Route::Folded)
}

pub fn serves(registered: fn(&str) -> Option<Registration>, instance: &Instance, request: &Request) -> bool {
    request.window.is_none() && route(registered, instance).is_some()
}

pub struct Live {
    recorded: Arc<dyn Recorded>,
    registered: fn(&str) -> Option<Registration>,
    folded: Mutex<Vec<dataset::live::States>>,
}

impl Live {
    pub fn new(recorded: Arc<dyn Recorded>, registered: fn(&str) -> Option<Registration>) -> Self {
        Self { recorded, registered, folded: Mutex::new(Vec::new()) }
    }

    pub fn recorded(&self) -> &Arc<dyn Recorded> {
        &self.recorded
    }

    pub fn at(&self, hour: i32) -> At {
        self.recorded.at(hour)
    }

    pub fn frontier(&self) -> Frontier {
        self.recorded.frontier()
    }

    pub fn answer(&self, asks: &[Ask], generation: &Generation) -> Vec<Result<Answer, Refusal>> {
        self.answered(asks, generation).into_iter().map(|(answer, _)| answer).collect()
    }

    fn answered(&self, asks: &[Ask], asked: &Generation) -> Vec<(Result<Answer, Refusal>, Option<Arc<State>>)> {
        let generation = asked.load();
        let mut out: Vec<Option<(Result<Answer, Refusal>, Option<Arc<State>>)>> = asks.iter().map(|_| None).collect();
        let here = self.recorded.at(0);
        let mut hours: Vec<i32> = Vec::new();
        for (slot, ask) in out.iter_mut().zip(asks) {
            let refused = |name, detail: String| Some((Err(Refusal::Refused { name, detail: Arc::from(detail) }), None));
            if (ask.at.revision, ask.at.line) != (here.revision, here.line) {
                *slot = refused(ANOTHER_LINE, format!("{} was asked of another recording or line than the one opened", ask.instance));
                continue;
            }
            match (route(self.registered, &ask.instance), self.recorded.place(ask.at.hour)) {
                (None, _) => *slot = refused(NOT_LIVE, format!("{} is not read live at an hour", ask.instance)),
                (_, Place::Outside { first, last }) => *slot = Some((Err(Refusal::Outside { first, last }), None)),
                (_, Place::Beyond { through }) => *slot = Some((Err(Refusal::Beyond { through }), None)),
                (Some(Route::Folded(_)), Place::Recorded { .. } | Place::Gap(_)) => hours.push(ask.at.hour),
            }
        }
        hours.sort_unstable();
        hours.dedup();
        for hour in hours {
            let at: Vec<usize> = (0..asks.len()).filter(|&at| out[at].is_none() && asks[at].at.hour == hour).collect();
            if asked.load() != generation {
                at.iter().for_each(|&at| out[at] = Some((Err(Refusal::Cancelled), None)));
                continue;
            }
            let folded: Vec<(&'static Dataset, &Instance)> = at
                .iter()
                .filter_map(|&at| match route(self.registered, &asks[at].instance) {
                    Some(Route::Folded(dataset)) => Some((dataset, &asks[at].instance)),
                    None => None,
                })
                .collect();
            let gap = match self.recorded.place(hour) {
                Place::Gap(gap) => Some(gap),
                Place::Recorded { .. } | Place::Outside { .. } | Place::Beyond { .. } => None,
            };
            let frontier = self.recorded.frontier();
            for (&index, read) in at.iter().zip(self.state_at(&folded, hour)) {
                out[index] = Some(match (read, &gap) {
                    (Ok(read), Some(gap)) => (Err(Refusal::Gap(gap.clone())), Some(read.state)),
                    (Ok(read), None) => {
                        let frontier = (frontier.live && hour == frontier.through).then_some(frontier.through);
                        (Ok(Answer { at: asks[index].at, generation, standing: read.standing, sampled: None, frontier, state: read.state }), None)
                    }
                    (Err(why), _) => (Err(Refusal::Refused { name: UNREADABLE, detail: Arc::from(why) }), None),
                });
            }
        }
        out.into_iter().map(|answer| answer.unwrap_or_else(|| (Err(Refusal::Refused { name: UNREADABLE, detail: Arc::from("no answer was made") }), None))).collect()
    }

    fn state_at(&self, asked: &[(&'static Dataset, &Instance)], hour: i32) -> Vec<Result<dataset::live::Read, String>> {
        if asked.is_empty() {
            return Vec::new();
        }
        let mut states = self.folded.lock().unwrap_or_else(PoisonError::into_inner).pop().unwrap_or_else(|| dataset::live::States::new(self.recorded.stretches().to_vec(), self.recorded.facts().clone()));
        let mut out = Vec::new();
        self.recorded.scoped(&mut || out = states.at(self.recorded.recording(), asked, hour));
        self.folded.lock().unwrap_or_else(PoisonError::into_inner).push(states);
        out
    }

    pub fn deliver(&self, asks: &[(Instance, Request)], wanted: &Wanted) -> Vec<Delivery> {
        let mut hours: Vec<(u64, i32)> = asks.iter().filter(|(_, request)| wanted.wants(request)).map(|(_, request)| (request.generation, request.hour)).collect();
        hours.sort_unstable();
        hours.dedup();
        let mut out = Vec::new();
        for (generation, hour) in hours.into_iter().rev() {
            let held: Vec<&(Instance, Request)> = asks.iter().filter(|(_, request)| request.generation == generation && request.hour == hour && wanted.wants(request)).collect();
            if held.is_empty() {
                continue;
            }
            let questions: Vec<Ask> = held.iter().map(|(instance, _)| Ask { instance: instance.clone(), at: self.at(hour), sort: None, rows: None }).collect();
            let answered = self.answered(&questions, &Generation::new(generation));
            out.extend(held.into_iter().zip(answered).filter_map(|((_, request), (answer, gapped))| found(answer, gapped, hour).map(|found| Delivery { request: request.clone(), found })));
        }
        out
    }
}

fn found(answer: Result<Answer, Refusal>, gapped: Option<Arc<State>>, hour: i32) -> Option<Found> {
    match answer {
        Ok(Answer { at, state, .. }) => Some(Found::Reading { shows: at.hour, quality: Quality::Exact, content: Content::Table(state) }),
        Err(Refusal::Gap(gap)) => Some(match gapped {
            Some(state) => Found::Reading { shows: hour, quality: Quality::Exact, content: Content::Table(state) },
            None => Found::Failed(gap.reason.to_string()),
        }),
        Err(Refusal::Outside { .. }) => Some(Found::Outside),
        Err(Refusal::Beyond { through }) => Some(Found::Failed(format!("Hours after {through} are not recorded yet"))),
        Err(Refusal::Refused { detail, .. }) => Some(Found::Failed(detail.to_string())),
        Err(Refusal::Cancelled) => None,
    }
}
