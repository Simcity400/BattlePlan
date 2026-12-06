use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use dataset::country_series::CountrySeries;
pub use dataset::live::{At, Frontier, Gap, Generation, LineId, Place, Reason, Recorded, Revision, Standing};
use dataset::stream::StreamDataset;
use dataset::{Dataset, Instance, Registration, State};
pub use replay_recording::columnar_frames::Recording;
use timeline::Quality;
use views::{Scope, Slice};

use crate::core::{Content, Delivery, Found, Request, Wanted};
pub use crate::on_reader::{Counts, OnReader};
pub use crate::windows::{Buckets, Coverage, Shut};
use crate::windows::{FromRecording, Line, Series, Stock};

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
pub struct WindowAsk {
    pub instance: Instance,
    pub at: At,
    pub scope: Scope,
}

#[derive(Clone, Debug)]
pub struct WindowAnswer {
    pub at: At,
    pub generation: u64,
    pub frontier: Option<i32>,
    pub first: i32,
    pub last: i32,
    pub shift: u32,
    pub coverage: Arc<[Coverage]>,
    pub slice: Slice,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub request: Request,
    pub instance: Instance,
    pub at: At,
}

#[derive(Clone, Debug)]
pub enum Reply {
    Table(Result<Answer, Refusal>),
    Window(Result<WindowAnswer, Refusal>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    Gap(Gap),
    Outside { first: i32, last: i32 },
    Beyond { through: i32 },
    Refused { name: &'static str, detail: Reason },
    Cancelled,
    Late,
    Superseded,
}

pub const NOT_LIVE: &str = "not read live";
pub const ANOTHER_LINE: &str = "another recording or line";
pub const UNREADABLE: &str = "unreadable";

const WINDOWS_KEPT: usize = 128;
const SPANS_KEPT: usize = 64;

pub type SeriesOf = fn(&Instance) -> Option<CountrySeries>;

#[derive(Clone, Copy)]
enum Route {
    Folded(&'static Dataset),
    Series(&'static StreamDataset, CountrySeries),
}

fn route(registered: fn(&str) -> Option<Registration>, series: SeriesOf, instance: &Instance) -> Option<Route> {
    let registration = registered(instance.name())?;
    dataset::live::serves(registration).map(Route::Folded).or_else(|| dataset::live::charted(registration, series(instance)).map(|(stream, series)| Route::Series(stream, series)))
}

pub fn serves(registered: fn(&str) -> Option<Registration>, series: SeriesOf, instance: &Instance, request: &Request) -> bool {
    match (route(registered, series, instance), &request.window) {
        (Some(Route::Folded(_) | Route::Series(..)), None) => true,
        (Some(Route::Series(..)), Some(scope)) => scope.log.is_none(),
        (Some(Route::Folded(_)), Some(_)) | (None, _) => false,
    }
}

fn refused(name: &'static str, detail: String) -> Refusal {
    Refusal::Refused { name, detail: Arc::from(detail) }
}

fn guarded_window<T>(instance: &Instance, hour: i32, work: impl FnOnce() -> Result<T, Refusal>) -> Result<T, Refusal> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)) {
        Ok(res) => res,
        Err(payload) => {
            let said = payload.downcast_ref::<&str>().map(|s| (*s).to_owned()).or_else(|| payload.downcast_ref::<String>().cloned()).unwrap_or_default();
            Err(refused(UNREADABLE, format!("{instance} could not be read at hour {hour}: its reader stopped: {said}")))
        }
    }
}

enum Source {
    Old(Arc<dyn Recorded>),
    Reader(Arc<OnReader>),
}

const LOGS_KEPT: usize = 64;

pub struct Live {
    source: Source,
    registered: fn(&str) -> Option<Registration>,
    series: SeriesOf,
    folded: Mutex<Vec<dataset::live::States>>,
    windows: Mutex<Vec<((Instance, u32), Stock)>>,
    spans: Mutex<Vec<((Revision, Instance, i32), (Arc<views::Window>, recorder_forms::windows::HistoryCursor))>>,
    logs: Mutex<Vec<((Revision, Instance, Scope), recorder_forms::windows::LogCursor)>>,
    raw_logs: Mutex<Vec<((Revision, Instance, Scope), crate::reader_windows::RawLogCursor)>>,
    work: Mutex<()>,
}

impl Live {
    pub fn new(recorded: Arc<dyn Recorded>, registered: fn(&str) -> Option<Registration>, series: SeriesOf) -> Self {
        Self { source: Source::Old(recorded), registered, series, folded: Mutex::new(Vec::new()), windows: Mutex::new(Vec::new()), spans: Mutex::new(Vec::new()), logs: Mutex::new(Vec::new()), raw_logs: Mutex::new(Vec::new()), work: Mutex::new(()) }
    }

    pub fn on_reader(on: Arc<OnReader>, registered: fn(&str) -> Option<Registration>, series: SeriesOf) -> Self {
        Self { source: Source::Reader(on), registered, series, folded: Mutex::new(Vec::new()), windows: Mutex::new(Vec::new()), spans: Mutex::new(Vec::new()), logs: Mutex::new(Vec::new()), raw_logs: Mutex::new(Vec::new()), work: Mutex::new(()) }
    }

    pub fn apart(&self) -> Option<Self> {
        match &self.source {
            Source::Old(_) => None,
            Source::Reader(on) => Some(Self::on_reader(Arc::new(OnReader::new(on.reader().clone(), on.line().clone(), on.facts().clone())), self.registered, self.series)),
        }
    }

    pub fn recorded(&self) -> Option<&Arc<dyn Recorded>> {
        match &self.source {
            Source::Old(recorded) => Some(recorded),
            Source::Reader(_) => None,
        }
    }

    pub fn reader(&self) -> Option<&Arc<OnReader>> {
        match &self.source {
            Source::Old(_) => None,
            Source::Reader(on) => Some(on),
        }
    }

    pub fn at(&self, hour: i32) -> At {
        match &self.source {
            Source::Old(recorded) => recorded.at(hour),
            Source::Reader(on) => on.at(hour),
        }
    }

    pub fn frontier(&self) -> Frontier {
        match &self.source {
            Source::Old(recorded) => recorded.frontier(),
            Source::Reader(on) => on.frontier(),
        }
    }

    pub fn answer(&self, asks: &[Ask], generation: &Generation) -> Vec<Result<Answer, Refusal>> {
        self.answer_by(asks, generation, None)
    }

    pub fn answer_by(&self, asks: &[Ask], generation: &Generation, deadline: Option<Instant>) -> Vec<Result<Answer, Refusal>> {
        self.working(|| self.answered(asks, generation, deadline).into_iter().map(|(answer, _)| answer).collect())
    }

    fn working<T>(&self, work: impl FnOnce() -> T) -> T {
        match &self.source {
            Source::Old(_) => {
                let _working = self.work.lock().unwrap_or_else(PoisonError::into_inner);
                work()
            }
            Source::Reader(on) => on.scoped(work),
        }
    }

    fn answered(&self, asks: &[Ask], asked: &Generation, deadline: Option<Instant>) -> Vec<(Result<Answer, Refusal>, Option<Arc<State>>)> {
        match &self.source {
            Source::Old(recorded) => self.answered_old(recorded, asks, asked),
            Source::Reader(on) => on.answer(asks, asked, deadline, self.registered),
        }
    }

    fn answered_old(&self, recorded: &Arc<dyn Recorded>, asks: &[Ask], asked: &Generation) -> Vec<(Result<Answer, Refusal>, Option<Arc<State>>)> {
        let generation = asked.load();
        let mut out: Vec<Option<(Result<Answer, Refusal>, Option<Arc<State>>)>> = asks.iter().map(|_| None).collect();
        let here = recorded.at(0);
        let mut hours: Vec<i32> = Vec::new();
        for (slot, ask) in out.iter_mut().zip(asks) {
            if (ask.at.revision, ask.at.line) != (here.revision, here.line) {
                *slot = Some((Err(refused(ANOTHER_LINE, format!("{} was asked of another recording or line than the one opened", ask.instance))), None));
                continue;
            }
            match (route(self.registered, self.series, &ask.instance), recorded.place(ask.at.hour)) {
                (None, _) => *slot = Some((Err(refused(NOT_LIVE, format!("{} is not read live at an hour", ask.instance))), None)),
                (_, Place::Outside { first, last }) => *slot = Some((Err(Refusal::Outside { first, last }), None)),
                (_, Place::Beyond { through }) => *slot = Some((Err(Refusal::Beyond { through }), None)),
                (Some(_), Place::Recorded { .. } | Place::Gap(_)) => hours.push(ask.at.hour),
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
            let routed: Vec<(usize, Route)> = at.iter().filter_map(|&at| route(self.registered, self.series, &asks[at].instance).map(|route| (at, route))).collect();
            let folded: Vec<(usize, &'static Dataset)> = routed
                .iter()
                .filter_map(|&(at, route)| match route {
                    Route::Folded(dataset) => Some((at, dataset)),
                    Route::Series(..) => None,
                })
                .collect();
            let gap = match recorded.place(hour) {
                Place::Gap(gap) => Some(gap),
                Place::Recorded { .. } | Place::Outside { .. } | Place::Beyond { .. } => None,
            };
            let frontier = recorded.frontier();
            let publish = |index: usize, read: Result<dataset::live::Read, String>| match (read, &gap) {
                (Ok(read), Some(gap)) => (Err(Refusal::Gap(gap.clone())), Some(read.state)),
                (Ok(read), None) => {
                    let frontier = (frontier.live && hour == frontier.through).then_some(frontier.through);
                    (Ok(Answer { at: asks[index].at, generation, standing: read.standing, sampled: None, frontier, state: read.state }), None)
                }
                (Err(why), _) => (Err(refused(UNREADABLE, why)), None),
            };
            let reads: Vec<(&'static Dataset, &Instance)> = folded.iter().map(|&(at, dataset)| (dataset, &asks[at].instance)).collect();
            for (&(index, _), read) in folded.iter().zip(self.state_at(recorded, &reads, hour)) {
                out[index] = Some(publish(index, read));
            }
            for &(index, route) in &routed {
                if let Route::Series(stream, _) = route {
                    out[index] = Some(publish(index, self.series_at(recorded, stream, &asks[index].instance, hour)));
                }
            }
        }
        out.into_iter().map(|answer| answer.unwrap_or_else(|| (Err(refused(UNREADABLE, "no answer was made".to_owned())), None))).collect()
    }

    fn state_at(&self, recorded: &Arc<dyn Recorded>, asked: &[(&'static Dataset, &Instance)], hour: i32) -> Vec<Result<dataset::live::Read, String>> {
        if asked.is_empty() {
            return Vec::new();
        }
        let mut states = self.folded.lock().unwrap_or_else(PoisonError::into_inner).pop().unwrap_or_else(|| dataset::live::States::new(recorded.stretches().to_vec(), recorded.facts().clone()));
        let mut out = Vec::new();
        recorded.scoped(&mut || out = states.at(recorded.recording(), asked, hour));
        self.folded.lock().unwrap_or_else(PoisonError::into_inner).push(states);
        out
    }

    fn series_at(&self, recorded: &Arc<dyn Recorded>, stream: &'static StreamDataset, instance: &Instance, hour: i32) -> Result<dataset::live::Read, String> {
        let mut out = Err(format!("{instance} could not be read at hour {hour}"));
        recorded.scoped(&mut || {
            out = dataset::live::walk(recorded.recording(), recorded.stretches(), recorded.facts(), stream, instance, hour, hour)
                .map(|walked| dataset::live::Read { state: views::series::state(instance.descriptor, &walked.state), standing: walked.standing })
                .map_err(|why| format!("{instance} could not be read at hour {hour}: {why}"));
        });
        out
    }

    fn take_stock(&self, instance: &Instance, shift: u32, _span_first: i32) -> Stock {
        let mut held = self.windows.lock().unwrap_or_else(PoisonError::into_inner);
        held.iter().position(|((kept, at), _)| kept == instance && *at == shift).map(|at| held.remove(at).1).unwrap_or_default()
    }

    #[cfg(test)]
    pub(crate) fn kept_held(&self) -> usize {
        self.windows.lock().unwrap_or_else(PoisonError::into_inner).iter().map(|(_, stock)| stock.kept_held()).sum()
    }

    fn put_stock(&self, instance: Instance, shift: u32, stock: Stock) {
        let mut held = self.windows.lock().unwrap_or_else(PoisonError::into_inner);
        held.retain(|((kept, at), _)| !(*kept == instance && *at == shift));
        held.push(((instance, shift), stock));
        if held.len() > WINDOWS_KEPT {
            held.remove(0);
        }
    }

    pub fn windows(&self, asks: &[WindowAsk], generation: &Generation) -> Vec<Result<WindowAnswer, Refusal>> {
        self.working(|| self.windowed(asks, generation))
    }

    fn windowed(&self, asks: &[WindowAsk], generation: &Generation) -> Vec<Result<WindowAnswer, Refusal>> {
        match &self.source {
            Source::Old(recorded) => self.windowed_old(recorded, asks, generation),
            Source::Reader(on) => self.windowed_reader(on, asks, generation),
        }
    }

    pub fn serves(&self, instance: &Instance, request: &Request) -> bool {
        match &self.source {
            Source::Old(_) => serves(self.registered, self.series, instance, request),
            Source::Reader(_) => match &request.window {
                None => (self.registered)(instance.name()).is_some_and(|registration| crate::on_reader::way(registration).is_ok()),
                Some(scope) => crate::reader_windows::windowed(self.registered, self.series, instance, scope).is_ok(),
            },
        }
    }

    fn windowed_reader(&self, on: &Arc<OnReader>, asks: &[WindowAsk], generation: &Generation) -> Vec<Result<WindowAnswer, Refusal>> {
        use crate::reader_windows::{FromReader, Windowed};
        let started = generation.load();
        let here = on.at(0);
        let going = || generation.load() == started;
        asks.iter()
            .map(|ask| {
                if (ask.at.revision, ask.at.line) != (here.revision, here.line) {
                    return Err(refused(ANOTHER_LINE, format!("{} was asked of another recording or line than the one opened", ask.instance)));
                }
                let windowed = crate::reader_windows::windowed(self.registered, self.series, &ask.instance, &ask.scope)?;
                match on.place(ask.at.hour) {
                    Place::Outside { first, last } => return Err(Refusal::Outside { first, last }),
                    Place::Beyond { through } => return Err(Refusal::Beyond { through }),
                    Place::Recorded { .. } | Place::Gap(_) => {}
                }
                if !going() {
                    return Err(Refusal::Cancelled);
                }
                let Some(span) = on.span() else {
                    return Err(refused(UNREADABLE, format!("{} was asked of a line with no hours", ask.instance)));
                };
                let charted = match windowed {
                    Windowed::Walked(dataset) => {
                        let (_, _, shift) = crate::windows::shape(span, &ask.scope, ask.at.hour);
                        let mut stock = self.take_stock(&ask.instance, shift, span.first());
                        let mut source = crate::reader_windows::FromWalk { on, dataset, instance: &ask.instance, span };
                        let charted = match crate::windows::chart(&mut source, &ask.instance, &ask.scope, ask.at.hour, &mut stock, &going) {
                            Ok(Some(charted)) => Ok(charted),
                            Ok(None) => Err(Refusal::Cancelled),
                            Err(why) => Err(refused(UNREADABLE, why)),
                        };
                        self.put_stock(ask.instance.clone(), shift, stock);
                        charted
                    }
                    Windowed::Chart(series) => {
                        let cells = crate::reader_windows::Cells::of(series, &ask.instance).map_err(|why| refused(UNREADABLE, why))?;
                        let (_, _, shift) = crate::windows::shape(span, &ask.scope, ask.at.hour);
                        let mut stock = self.take_stock(&ask.instance, shift, span.first());
                        let mut cursor = stock.reader_cursor.take();
                        let mut source = FromReader { on, cells, generation, span, cursor: &mut cursor };
                        let charted = match crate::windows::chart(&mut source, &ask.instance, &ask.scope, ask.at.hour, &mut stock, &going) {
                            Ok(Some(charted)) => Ok(charted),
                            Ok(None) => Err(Refusal::Cancelled),
                            Err(why) => Err(refused(UNREADABLE, why)),
                        };
                        stock.reader_cursor = cursor;
                        self.put_stock(ask.instance.clone(), shift, stock);
                        charted
                    }
                    Windowed::Form(registration) => {
                        let (form, name) = crate::reader_windows::series_form(on, registration, &ask.instance)?;
                        let (_, _, shift) = crate::windows::shape(span, &ask.scope, ask.at.hour);
                        let mut stock = self.take_stock(&ask.instance, shift, span.first());
                        let mut cursor = stock.form_cursor.take();
                        let mut source = crate::reader_windows::FromForm { on, name, form, generation, span, cursor: &mut cursor };
                        let charted = match crate::windows::chart(&mut source, &ask.instance, &ask.scope, ask.at.hour, &mut stock, &going) {
                            Ok(Some(charted)) => Ok(charted),
                            Ok(None) => Err(Refusal::Cancelled),
                            Err(why) => Err(refused(UNREADABLE, why)),
                        };
                        stock.form_cursor = cursor;
                        self.put_stock(ask.instance.clone(), shift, stock);
                        charted
                    }
                    Windowed::Log(decl, registration) => guarded_window(&ask.instance, ask.at.hour, || {
                        let prev = {
                            let mut logs = self.logs.lock().unwrap_or_else(PoisonError::into_inner);
                            logs.retain(|((rev, ..), _)| *rev == ask.at.revision);
                            logs.iter().position(|((_, inst, sc), _)| *inst == ask.instance && *sc == ask.scope).map(|at| logs.remove(at).1)
                        };
                        let res = crate::reader_windows::log(on, decl, registration, &ask.instance, &ask.scope, ask.at.hour, generation, span, prev.as_ref());
                        match res {
                            Ok((charted, cursor)) => {
                                let mut logs = self.logs.lock().unwrap_or_else(PoisonError::into_inner);
                                logs.retain(|((rev, inst, sc), _)| *rev == ask.at.revision && !(*inst == ask.instance && *sc == ask.scope));
                                logs.push(((ask.at.revision, ask.instance.clone(), ask.scope.clone()), cursor));
                                if logs.len() > LOGS_KEPT {
                                    logs.remove(0);
                                }
                                Ok(charted)
                            }
                            Err(err) => {
                                if let Some(prev) = prev {
                                    let mut logs = self.logs.lock().unwrap_or_else(PoisonError::into_inner);
                                    logs.push(((ask.at.revision, ask.instance.clone(), ask.scope.clone()), prev));
                                }
                                Err(err)
                            }
                        }
                    }),
                    Windowed::Raw(registration) => guarded_window(&ask.instance, ask.at.hour, || {
                        let prev = {
                            let mut logs = self.raw_logs.lock().unwrap_or_else(PoisonError::into_inner);
                            logs.retain(|((rev, ..), _)| *rev == ask.at.revision);
                            logs.iter().position(|((_, inst, sc), _)| *inst == ask.instance && *sc == ask.scope).map(|at| logs.remove(at).1)
                        };
                        let res = crate::reader_windows::raw_log(on, registration, &ask.instance, &ask.scope, ask.at.hour, generation, span, prev.as_ref());
                        match res {
                            Ok((charted, cursor)) => {
                                let mut logs = self.raw_logs.lock().unwrap_or_else(PoisonError::into_inner);
                                logs.retain(|((rev, inst, sc), _)| *rev == ask.at.revision && !(*inst == ask.instance && *sc == ask.scope));
                                logs.push(((ask.at.revision, ask.instance.clone(), ask.scope.clone()), cursor));
                                if logs.len() > LOGS_KEPT {
                                    logs.remove(0);
                                }
                                Ok(charted)
                            }
                            Err(err) => {
                                if let Some(prev) = prev {
                                    let mut logs = self.raw_logs.lock().unwrap_or_else(PoisonError::into_inner);
                                    logs.push(((ask.at.revision, ask.instance.clone(), ask.scope.clone()), prev));
                                }
                                Err(err)
                            }
                        }
                    }),
                    Windowed::Spans(registration) => guarded_window(&ask.instance, ask.at.hour, || {
                        let (first, last, shift) = crate::windows::shape(span, &ask.scope, ask.at.hour);
                        let (hit, prev) = {
                            let mut spans = self.spans.lock().unwrap_or_else(PoisonError::into_inner);
                            spans.retain(|((rev, ..), _)| *rev == ask.at.revision);
                            if let Some(at) = spans.iter().position(|((_, inst, from), _)| *inst == ask.instance && *from == first) {
                                if spans[at].1.0.through() >= last {
                                    (Some(Arc::clone(&spans[at].1.0)), None)
                                } else {
                                    (None, Some(spans.remove(at).1))
                                }
                            } else {
                                (None, None)
                            }
                        };
                        let window = match hit {
                            Some(window) => window,
                            None => {
                                let (window, cursor) = crate::reader_windows::history_window(on, registration, &ask.instance, first, last, prev, generation)?;
                                let mut spans = self.spans.lock().unwrap_or_else(PoisonError::into_inner);
                                spans.retain(|((rev, inst, from), _)| *rev == ask.at.revision && !(*inst == ask.instance && *from == first));
                                spans.push(((ask.at.revision, ask.instance.clone(), first), (Arc::clone(&window), cursor)));
                                if spans.len() > SPANS_KEPT {
                                    spans.remove(0);
                                }
                                window
                            }
                        };
                        Ok(crate::windows::Charted { first, last, shift, slice: Slice { window, through: last }, coverage: Vec::new() })
                    }),
                };
                let charted = match charted {
                    Err(_) if !going() => return Err(Refusal::Cancelled),
                    other => other?,
                };
                let frontier = on.frontier();
                Ok(WindowAnswer {
                    at: ask.at,
                    generation: started,
                    frontier: (frontier.live && charted.last >= frontier.through).then_some(frontier.through),
                    first: charted.first,
                    last: charted.last,
                    shift: charted.shift,
                    coverage: Arc::from(charted.coverage),
                    slice: charted.slice,
                })
            })
            .collect()
    }

    fn windowed_old(&self, recorded: &Arc<dyn Recorded>, asks: &[WindowAsk], generation: &Generation) -> Vec<Result<WindowAnswer, Refusal>> {
        let started = generation.load();
        let here = recorded.at(0);
        let going = || generation.load() == started;
        asks.iter()
            .map(|ask| {
                if (ask.at.revision, ask.at.line) != (here.revision, here.line) {
                    return Err(refused(ANOTHER_LINE, format!("{} was asked of another recording or line than the one opened", ask.instance)));
                }
                let Some(Route::Series(stream, series)) = route(self.registered, self.series, &ask.instance).filter(|_| ask.scope.log.is_none()) else {
                    return Err(refused(NOT_LIVE, format!("{} is not read live as a window", ask.instance)));
                };
                match recorded.place(ask.at.hour) {
                    Place::Outside { first, last } => return Err(Refusal::Outside { first, last }),
                    Place::Beyond { through } => return Err(Refusal::Beyond { through }),
                    Place::Recorded { .. } | Place::Gap(_) => {}
                }
                if !going() {
                    return Err(Refusal::Cancelled);
                }
                let series = Series::of(stream, &series, &ask.instance);
                let span = recorded.span();
                let (_, _, shift) = crate::windows::shape(span, &ask.scope, ask.at.hour);
                let mut stock = self.take_stock(&ask.instance, shift, span.first());
                let mut charted = Err(Refusal::Cancelled);
                recorded.scoped(&mut || {
                    let line = Line { recording: recorded.recording(), stretches: recorded.stretches(), span, facts: recorded.facts() };
                    let mut source = FromRecording { line, series: &series };
                    charted = match crate::windows::chart(&mut source, &ask.instance, &ask.scope, ask.at.hour, &mut stock, &going) {
                        Ok(Some(charted)) => Ok(charted),
                        Ok(None) => Err(Refusal::Cancelled),
                        Err(why) => Err(refused(UNREADABLE, why)),
                    };
                });
                self.put_stock(ask.instance.clone(), shift, stock);
                let charted = charted?;
                let frontier = recorded.frontier();
                Ok(WindowAnswer {
                    at: ask.at,
                    generation: started,
                    frontier: (frontier.live && charted.last >= frontier.through).then_some(frontier.through),
                    first: charted.first,
                    last: charted.last,
                    shift: charted.shift,
                    coverage: Arc::from(charted.coverage),
                    slice: charted.slice,
                })
            })
            .collect()
    }

    pub fn found(&self, instance: &Instance, request: &Request) -> Option<Found> {
        let (at, generation) = (self.at(request.hour), Generation::new(request.generation));
        self.working(|| match &request.window {
            Some(scope) => windowed_found(self.windowed(&[WindowAsk { instance: instance.clone(), at, scope: scope.clone() }], &generation).remove(0), request.hour),
            None => {
                let (answer, gapped) = self.answered(&[Ask { instance: instance.clone(), at, sort: None, rows: None }], &generation, None).remove(0);
                found(answer, gapped, request.hour)
            }
        })
    }

    pub fn ask(&self, questions: &[Question], generation: &Generation) -> Vec<Reply> {
        self.working(|| {
            let tables: Vec<Ask> = questions.iter().filter(|q| q.request.window.is_none()).map(|q| Ask { instance: q.instance.clone(), at: q.at, sort: None, rows: None }).collect();
            let mut tables = self.answered(&tables, generation, None).into_iter().map(|(answer, _)| answer);
            questions
                .iter()
                .map(|q| match &q.request.window {
                    None => Reply::Table(tables.next().unwrap_or(Err(Refusal::Cancelled))),
                    Some(scope) => Reply::Window(self.windowed(&[WindowAsk { instance: q.instance.clone(), at: q.at, scope: scope.clone() }], generation).remove(0)),
                })
                .collect()
        })
    }

    pub fn deliver(&self, asks: &[(Instance, Request)], wanted: &Wanted) -> Vec<Delivery> {
        if !asks.iter().any(|(_, request)| wanted.wants(request)) {
            return Vec::new();
        }
        self.working(|| self.delivered(asks, wanted))
    }

    fn delivered(&self, asks: &[(Instance, Request)], wanted: &Wanted) -> Vec<Delivery> {
        let mut hours: Vec<(u64, i32)> = asks.iter().filter(|(_, request)| wanted.wants(request)).map(|(_, request)| (request.generation, request.hour)).collect();
        hours.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        hours.dedup();
        let mut out = Vec::new();
        for (generation, hour) in hours {
            let held: Vec<&(Instance, Request)> = asks.iter().filter(|(_, request)| request.generation == generation && request.hour == hour && wanted.wants(request)).collect();
            if held.is_empty() {
                continue;
            }
            let (windowed, at_hour): (Vec<&(Instance, Request)>, Vec<&(Instance, Request)>) = held.into_iter().partition(|(_, request)| request.window.is_some());
            if !at_hour.is_empty() {
                let questions: Vec<Ask> = at_hour.iter().map(|(instance, _)| Ask { instance: instance.clone(), at: self.at(hour), sort: None, rows: None }).collect();
                let answered = self.answered(&questions, &Generation::new(generation), None);
                out.extend(at_hour.into_iter().zip(answered).filter_map(|((_, request), (answer, gapped))| found(answer, gapped, hour).map(|found| Delivery { request: request.clone(), found })));
            }
            if windowed.len() > 1
                && let Source::Reader(on) = &self.source
            {
                let mut groups: Vec<(Instance, Vec<&(Instance, Request)>)> = Vec::new();
                for item in windowed {
                    if let Some(group) = groups.iter_mut().find(|(inst, _)| inst == &item.0) {
                        group.1.push(item);
                    } else {
                        groups.push((item.0.clone(), vec![item]));
                    }
                }
                let results = on.reader().spread(groups, |(_, items)| {
                    let mut local = Vec::with_capacity(items.len());
                    for (instance, request) in items {
                        let Some(scope) = request.window.clone().filter(|_| wanted.wants(request)) else { continue };
                        let answer = self.windowed(&[WindowAsk { instance: instance.clone(), at: self.at(hour), scope }], &Generation::new(generation)).remove(0);
                        if let Some(found) = windowed_found(answer, request.hour) {
                            local.push(Delivery { request: request.clone(), found });
                        }
                    }
                    local
                });
                for local in results {
                    out.extend(local);
                }
            } else {
                for (instance, request) in windowed {
                    let Some(scope) = request.window.clone().filter(|_| wanted.wants(request)) else { continue };
                    let answer = self.windowed(&[WindowAsk { instance: instance.clone(), at: self.at(hour), scope }], &Generation::new(generation)).remove(0);
                    out.extend(windowed_found(answer, request.hour).map(|found| Delivery { request: request.clone(), found }));
                }
            }
        }
        out
    }
}

fn found(answer: Result<Answer, Refusal>, gapped: Option<Arc<State>>, hour: i32) -> Option<Found> {
    match answer {
        Ok(Answer { at, state, .. }) => Some(Found::Reading { shows: at.hour, quality: Quality::Exact, content: Content::Table(state) }),
        Err(Refusal::Gap(gap)) => Some(match gapped {
            Some(state) => Found::Reading { shows: hour, quality: Quality::Exact, content: Content::Table(state) },
            None => Found::Gap(gap),
        }),
        Err(refusal) => refusal_found(refusal),
    }
}

fn windowed_found(answer: Result<WindowAnswer, Refusal>, hour: i32) -> Option<Found> {
    match answer {
        Ok(answer) => Some(Found::Reading { shows: hour, quality: Quality::Exact, content: Content::Window(answer.slice) }),
        Err(refusal) => refusal_found(refusal),
    }
}

pub(crate) fn refusal_found(refusal: Refusal) -> Option<Found> {
    match refusal {
        Refusal::Gap(gap) => Some(Found::Gap(gap)),
        Refusal::Outside { .. } => Some(Found::Outside),
        Refusal::Beyond { through } => Some(Found::Failed(format!("Hours after {through} are not recorded yet"))),
        Refusal::Refused { name: crate::reader_windows::NOT_OVER_TIME, detail } => Some(Found::NotOverTime(detail.to_string())),
        Refusal::Refused { name: recorder_forms::back::NOT_IN_FORMAT | recorder_forms::back::NAMES_UNRESOLVED | recorder_forms::windows::FILTER_NOT_STORED | crate::reader_windows::OUTPUT_NOT_STORED, detail } => Some(Found::NotShown(detail.to_string())),
        Refusal::Refused { detail, .. } => Some(Found::Failed(detail.to_string())),
        Refusal::Cancelled | Refusal::Late | Refusal::Superseded => None,
    }
}

#[cfg(test)]
mod superseded_tests {
    use super::{Refusal, refusal_found};

    #[test]
    fn a_read_of_a_rewritten_revision_shows_no_error_and_waits_for_the_newest() {
        assert!(refusal_found(Refusal::Superseded).is_none(), "the dashboard keeps its picture and asks again: no error sentence");
        assert!(refusal_found(Refusal::Late).is_none(), "as it does for a late answer");
        assert_eq!(crate::on_reader::refusal(recording::Refusal::Superseded), Refusal::Superseded, "the reader's refusal reaches the dashboard by name");
    }
}
