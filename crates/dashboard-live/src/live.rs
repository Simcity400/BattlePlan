use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use dataset::country_series::CountrySeries;
pub use dataset::live::{At, Frontier, Gap, Generation, LineId, Place, Reason, Revision, Standing};
use dataset::{ Instance, Registration, State};
use timeline::Quality;
use views::{Scope, Slice};

use crate::core::{Content, Delivery, Found, Request, Wanted};
use crate::given;
pub use crate::on_reader::{Counts, OnReader};
pub use crate::windows::{Buckets, Coverage, Shut};
use crate::windows::Stock;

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

const WINDOWS_KEPT: usize = 64;
const WINDOWS_BYTES_CAP: usize = 24 << 20;
const SPANS_KEPT: usize = 64;

pub type SeriesOf = fn(&Instance) -> Option<CountrySeries>;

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

const LOGS_KEPT: usize = 64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LiveMemory {
    pub followed_bytes: usize,
    pub formed_count: usize,
    pub formed_bytes: usize,
    pub scripted_bytes: usize,
    pub standings_bytes: usize,
    pub walks_kept: usize,
    pub windows_stocks: usize,
    pub windows_shut_buckets: usize,
    pub windows_shut_entries: usize,
    pub windows_shut_bytes: usize,
    pub windows_open_entries: usize,
    pub windows_open_bytes: usize,
    pub windows_kept_held: usize,
    pub windows_kept_bytes: usize,
    pub windows_cursor_bytes: usize,
    pub spans_count: usize,
    pub logs_count: usize,
    pub raw_logs_count: usize,
}

impl std::ops::AddAssign for LiveMemory {
    fn add_assign(&mut self, other: Self) {
        self.followed_bytes += other.followed_bytes;
        self.formed_count += other.formed_count;
        self.formed_bytes += other.formed_bytes;
        self.scripted_bytes += other.scripted_bytes;
        self.standings_bytes += other.standings_bytes;
        self.walks_kept += other.walks_kept;
        self.windows_stocks += other.windows_stocks;
        self.windows_shut_buckets += other.windows_shut_buckets;
        self.windows_shut_entries += other.windows_shut_entries;
        self.windows_shut_bytes += other.windows_shut_bytes;
        self.windows_open_entries += other.windows_open_entries;
        self.windows_open_bytes += other.windows_open_bytes;
        self.windows_kept_held += other.windows_kept_held;
        self.windows_kept_bytes += other.windows_kept_bytes;
        self.windows_cursor_bytes += other.windows_cursor_bytes;
        self.spans_count += other.spans_count;
        self.logs_count += other.logs_count;
        self.raw_logs_count += other.raw_logs_count;
    }
}

pub struct Live {
    on: Arc<OnReader>,
    registered: fn(&str) -> Option<Registration>,
    series: SeriesOf,
    windows: Mutex<Vec<((Instance, u32), Stock)>>,
    spans: Mutex<Vec<((Revision, Instance, i32), (Arc<views::Window>, recorder_forms::windows::HistoryCursor))>>,
    logs: Mutex<Vec<((Revision, Instance, Option<views::LogAsk>), recorder_forms::windows::LogCursor)>>,
    raw_logs: Mutex<Vec<((Revision, Instance, Option<views::LogAsk>), crate::reader_windows::RawLogCursor)>>,
}

impl Live {
    pub fn on_reader(on: Arc<OnReader>, registered: fn(&str) -> Option<Registration>, series: SeriesOf) -> Self {
        Self { on, registered, series, windows: Mutex::new(Vec::new()), spans: Mutex::new(Vec::new()), logs: Mutex::new(Vec::new()), raw_logs: Mutex::new(Vec::new()) }
    }

    pub fn apart(&self) -> Self {
        Self::on_reader(Arc::new(OnReader::new(self.on.reader().clone(), self.on.line().clone(), self.on.facts().clone())), self.registered, self.series)
    }

    pub fn reader(&self) -> &Arc<OnReader> {
        &self.on
    }

    pub fn at(&self, hour: i32) -> At {
        self.on.at(hour)
    }

    pub fn frontier(&self) -> Frontier {
        self.on.frontier()
    }

    pub fn answer(&self, asks: &[Ask], generation: &Generation) -> Vec<Result<Answer, Refusal>> {
        self.answer_by(asks, generation, None)
    }

    pub fn answer_by(&self, asks: &[Ask], generation: &Generation, deadline: Option<Instant>) -> Vec<Result<Answer, Refusal>> {
        self.on.scoped(|| self.on.answer(asks, generation, deadline, self.registered).into_iter().zip(asks).map(|((answer, _), ask)| given::table(&ask.instance, answer)).collect())
    }

    fn take_stock(&self, instance: &Instance, shift: u32, span_first: i32) -> Stock {
        let mut held = self.windows.lock().unwrap_or_else(PoisonError::into_inner);
        let mut stock = held.iter().position(|((kept, at), _)| kept == instance && *at == shift).map(|at| held.remove(at).1).unwrap_or_default();
        if let Some((_, src_shift, src)) = held
            .iter()
            .filter(|((kept, at), _)| kept == instance && *at < shift)
            .max_by_key(|((_, at), _)| *at)
            .map(|((kept, at), s)| (kept, *at, s))
        {
            stock.coarsen_from(src, src_shift, shift, span_first);
        }
        stock
    }

    pub fn kept_held(&self) -> usize {
        self.windows.lock().unwrap_or_else(PoisonError::into_inner).iter().map(|(_, stock)| stock.kept_held()).sum()
    }

    pub fn release_inactive_caches(&self) {
        self.on.release_inactive_caches();
        for (_, stock) in self.windows.lock().unwrap_or_else(PoisonError::into_inner).iter_mut() {
            stock.drop_active_state();
        }
        self.spans.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.logs.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.raw_logs.lock().unwrap_or_else(PoisonError::into_inner).clear();
        dataset::closed::clear_decompressed_cache();
    }

    pub fn clear_all_caches(&self) {
        self.on.clear_all_caches();
        self.windows.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.spans.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.logs.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.raw_logs.lock().unwrap_or_else(PoisonError::into_inner).clear();
        dataset::closed::clear_decompressed_cache();
    }

    pub fn memory(&self) -> LiveMemory {
        let (formed_count, formed_bytes) = self.on.formed_stats();
        let mut out = LiveMemory {
            followed_bytes: self.on.kept_bytes(),
            formed_count,
            formed_bytes,
            scripted_bytes: self.on.scripted_bytes(),
            standings_bytes: self.on.standings_bytes(),
            walks_kept: self.on.walking().kept,
            spans_count: self.spans.lock().unwrap_or_else(PoisonError::into_inner).len(),
            logs_count: self.logs.lock().unwrap_or_else(PoisonError::into_inner).len(),
            raw_logs_count: self.raw_logs.lock().unwrap_or_else(PoisonError::into_inner).len(),
            ..LiveMemory::default()
        };
        let windows = self.windows.lock().unwrap_or_else(PoisonError::into_inner);
        out.windows_stocks = windows.len();
        for (_, stock) in windows.iter() {
            let mem = stock.memory();
            out.windows_shut_buckets += mem.shut_buckets;
            out.windows_shut_entries += mem.shut_entries;
            out.windows_shut_bytes += mem.shut_bytes;
            out.windows_open_entries += mem.open_entries;
            out.windows_open_bytes += mem.open_bytes;
            out.windows_kept_held += mem.kept_held;
            out.windows_kept_bytes += mem.kept_bytes;
            out.windows_cursor_bytes += mem.cursor_bytes;
        }
        out
    }

    fn put_stock(&self, instance: Instance, shift: u32, stock: Stock) {
        let mut held = self.windows.lock().unwrap_or_else(PoisonError::into_inner);
        held.retain(|((kept, at), _)| !(*kept == instance && *at == shift));
        for ((kept, _), other) in held.iter_mut() {
            if *kept == instance {
                other.drop_active_state();
            }
        }
        held.push(((instance, shift), stock));
        while held.len() > WINDOWS_KEPT {
            held.remove(0);
        }
        let mut total_bytes: usize = held.iter().map(|(_, s)| s.memory().total_bytes()).sum();
        while held.len() > 1 && total_bytes > WINDOWS_BYTES_CAP {
            let evicted = held.remove(0).1;
            total_bytes = total_bytes.saturating_sub(evicted.memory().total_bytes());
        }
    }

    pub fn windows(&self, asks: &[WindowAsk], generation: &Generation) -> Vec<Result<WindowAnswer, Refusal>> {
        self.on.scoped(|| self.windowed(asks, generation))
    }

    pub fn serves(&self, instance: &Instance, request: &Request) -> bool {
        match &request.window {
            None => (self.registered)(instance.name()).is_some_and(|registration| crate::on_reader::way(registration).is_ok()),
            Some(scope) => crate::reader_windows::windowed(self.registered, self.series, instance, scope).is_ok(),
        }
    }

    fn windowed(&self, asks: &[WindowAsk], generation: &Generation) -> Vec<Result<WindowAnswer, Refusal>> {
        self.windowed_for(asks, generation, generation.load())
    }

    fn windowed_for(&self, asks: &[WindowAsk], generation: &Generation, started: u64) -> Vec<Result<WindowAnswer, Refusal>> {
        use crate::reader_windows::{FromReader, Windowed};
        let on = &self.on;
        let here = on.at(0);
        let going = || generation.load() == started;
        let eval = |ask: &WindowAsk| -> Result<WindowAnswer, Refusal> {
                let prof_t0 = Instant::now();
                if !going() {
                    return Err(Refusal::Cancelled);
                }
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
                        let mut source = crate::reader_windows::FromWalk { on, dataset, instance: &ask.instance, span, generation, expected: started };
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
                        let mut log_key = ask.scope.log.clone();
                        if let Some(log) = log_key.as_mut().filter(|log| log.feed_kinds.is_some()) {
                            log.offset = 0;
                            log.feed_country = None;
                        }
                        let cacheable = log_key.as_ref().is_some_and(|log| log.offset == 0);
                        let prev = if cacheable {
                            let mut logs = self.logs.lock().unwrap_or_else(PoisonError::into_inner);
                            logs.retain(|((rev, ..), _)| *rev == ask.at.revision);
                            logs.iter().position(|((_, inst, lk), _)| *inst == ask.instance && *lk == log_key).map(|at| logs.remove(at).1)
                        } else {
                            None
                        };
                        let res = crate::reader_windows::log(on, decl, registration, &ask.instance, &ask.scope, ask.at.hour, generation, span, prev.as_ref());
                        match res {
                            Ok((charted, cursor)) => {
                                if cacheable {
                                    let mut logs = self.logs.lock().unwrap_or_else(PoisonError::into_inner);
                                    logs.retain(|((rev, inst, lk), _)| *rev == ask.at.revision && !(*inst == ask.instance && *lk == log_key));
                                    logs.push(((ask.at.revision, ask.instance.clone(), log_key), cursor));
                                    if logs.len() > LOGS_KEPT {
                                        logs.remove(0);
                                    }
                                }
                                Ok(charted)
                            }
                            Err(err) => {
                                if let Some(prev) = prev {
                                    let mut logs = self.logs.lock().unwrap_or_else(PoisonError::into_inner);
                                    logs.push(((ask.at.revision, ask.instance.clone(), log_key), prev));
                                }
                                Err(err)
                            }
                        }
                    }),
                    Windowed::Raw(registration) => guarded_window(&ask.instance, ask.at.hour, || {
                        let log_key = ask.scope.log.clone();
                        let cacheable = log_key.as_ref().is_some_and(|log| log.offset == 0);
                        let prev = if cacheable {
                            let mut logs = self.raw_logs.lock().unwrap_or_else(PoisonError::into_inner);
                            logs.retain(|((rev, ..), _)| *rev == ask.at.revision);
                            logs.iter().position(|((_, inst, lk), _)| *inst == ask.instance && *lk == log_key).map(|at| logs.remove(at).1)
                        } else {
                            None
                        };
                        let res = crate::reader_windows::raw_log(on, registration, &ask.instance, &ask.scope, ask.at.hour, generation, span, prev.as_ref());
                        match res {
                            Ok((charted, cursor)) => {
                                if cacheable {
                                    let mut logs = self.raw_logs.lock().unwrap_or_else(PoisonError::into_inner);
                                    logs.retain(|((rev, inst, lk), _)| *rev == ask.at.revision && !(*inst == ask.instance && *lk == log_key));
                                    logs.push(((ask.at.revision, ask.instance.clone(), log_key), cursor));
                                    if logs.len() > LOGS_KEPT {
                                        logs.remove(0);
                                    }
                                }
                                Ok(charted)
                            }
                            Err(err) => {
                                if let Some(prev) = prev {
                                    let mut logs = self.raw_logs.lock().unwrap_or_else(PoisonError::into_inner);
                                    logs.push(((ask.at.revision, ask.instance.clone(), log_key), prev));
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
                                    let entry = spans.remove(at);
                                    let found = Arc::clone(&entry.1.0);
                                    spans.push(entry);
                                    (Some(found), None)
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
                let prof_ms = prof_t0.elapsed().as_secs_f64() * 1000.0;
                if prof_ms >= 5.0 && std::env::var_os("BATTLEPLAN_PROFILE_LIVE").is_some() {
                    eprintln!("[PROF win] {:.1}ms inst={} h={} shift={} log={} span={:?}", prof_ms, ask.instance, ask.at.hour, charted.shift, ask.scope.log.is_some(), (charted.first, charted.last));
                }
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
        };
        if asks.len() <= 1 {
            return asks.iter().map(eval).collect();
        }
        // Group asks by instance so distinct instances ALWAYS run in parallel even when two
        // widgets ask for the same instance (e.g. production.construction-log), and deduplicate
        // identical (instance, at, scope) asks within each group.
        let mut groups: Vec<(Instance, Vec<usize>)> = Vec::new();
        for (idx, ask) in asks.iter().enumerate() {
            if let Some((_, indices)) = groups.iter_mut().find(|(inst, _)| *inst == ask.instance) {
                indices.push(idx);
            } else {
                groups.push((ask.instance.clone(), vec![idx]));
            }
        }
        let group_results: Vec<Vec<(usize, Result<WindowAnswer, Refusal>)>> = if groups.len() > 1 {
            on.reader().spread(groups, |(_, indices)| {
                on.scoped(|| {
                    let mut done: Vec<(usize, Result<WindowAnswer, Refusal>)> = Vec::with_capacity(indices.len());
                    for idx in indices {
                        let ask = &asks[idx];
                        let dup = done.iter().find(|&&(prev_idx, _)| asks[prev_idx].at == ask.at && asks[prev_idx].scope == ask.scope);
                        let res = match dup {
                            Some((_, prev)) => prev.clone(),
                            None => eval(ask),
                        };
                        done.push((idx, res));
                    }
                    done
                })
            })
        } else {
            groups
                .into_iter()
                .map(|(_, indices)| {
                    let mut done: Vec<(usize, Result<WindowAnswer, Refusal>)> = Vec::with_capacity(indices.len());
                    for idx in indices {
                        let ask = &asks[idx];
                        let dup = done.iter().find(|&&(prev_idx, _)| asks[prev_idx].at == ask.at && asks[prev_idx].scope == ask.scope);
                        let res = match dup {
                            Some((_, prev)) => prev.clone(),
                            None => eval(ask),
                        };
                        done.push((idx, res));
                    }
                    done
                })
                .collect()
        };
        let mut out: Vec<Option<Result<WindowAnswer, Refusal>>> = (0..asks.len()).map(|_| None).collect();
        for group in group_results {
            for (idx, res) in group {
                out[idx] = Some(res);
            }
        }
        out.into_iter().map(|opt| opt.unwrap_or(Err(Refusal::Cancelled))).collect()
    }

    pub fn found(&self, instance: &Instance, request: &Request) -> Option<Found> {
        let (at, generation) = (self.at(request.hour), Generation::new(request.generation));
        self.on.scoped(|| match &request.window {
            Some(scope) => windowed_found(instance, self.windowed(&[WindowAsk { instance: instance.clone(), at, scope: scope.clone() }], &generation).remove(0), request.hour),
            None => {
                let (answer, gapped) = self.on.answer(&[Ask { instance: instance.clone(), at, sort: None, rows: None }], &generation, None, self.registered).remove(0);
                found(instance, answer, gapped, request.hour)
            }
        })
    }

    pub fn ask(&self, questions: &[Question], generation: &Generation) -> Vec<Reply> {
        self.on.scoped(|| {
            let tables: Vec<Ask> = questions.iter().filter(|q| q.request.window.is_none()).map(|q| Ask { instance: q.instance.clone(), at: q.at, sort: None, rows: None }).collect();
            let mut tables = self.on.answer(&tables, generation, None, self.registered).into_iter().map(|(answer, _)| answer);
            questions
                .iter()
                .map(|q| match &q.request.window {
                    None => Reply::Table(given::table(&q.instance, tables.next().unwrap_or(Err(Refusal::Cancelled)))),
                    Some(scope) => Reply::Window(given::window(&q.instance, self.windowed(&[WindowAsk { instance: q.instance.clone(), at: q.at, scope: scope.clone() }], generation).remove(0))),
                })
                .collect()
        })
    }

    pub fn deliver(&self, asks: &[(Instance, Request)], wanted: &Wanted) -> Vec<Delivery> {
        if !asks.iter().any(|(_, request)| wanted.wants(request)) {
            return Vec::new();
        }
        self.on.scoped(|| self.delivered(asks, wanted))
    }

    fn delivered(&self, asks: &[(Instance, Request)], wanted: &Wanted) -> Vec<Delivery> {
        let mut hours: Vec<(u64, i32)> = asks.iter().filter(|(_, request)| wanted.wants(request)).map(|(_, request)| (request.generation, request.hour)).collect();
        hours.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        hours.dedup();
        let mut out = Vec::new();
        for (generation, hour) in hours {
            let (cancel_gen, expected) = if generation == 0 { (wanted.lifetime(), 0) } else { (wanted.generation(), generation) };
            if cancel_gen.load() != expected {
                continue;
            }
            let held: Vec<&(Instance, Request)> = asks.iter().filter(|(_, request)| request.generation == generation && request.hour == hour && wanted.wants(request)).collect();
            if held.is_empty() {
                continue;
            }
            let (windowed, at_hour): (Vec<&(Instance, Request)>, Vec<&(Instance, Request)>) = held.into_iter().partition(|(_, request)| request.window.is_some());
            if !at_hour.is_empty() && cancel_gen.load() == expected {
                let questions: Vec<Ask> = at_hour.iter().map(|(instance, _)| Ask { instance: instance.clone(), at: self.at(hour), sort: None, rows: None }).collect();
                let answered = self.on.answer_for(&questions, cancel_gen, expected, None, self.registered);
                out.extend(at_hour.into_iter().zip(answered).filter_map(|((instance, request), (answer, gapped))| found(instance, answer, gapped, hour).map(|found| Delivery { request: request.clone(), found })));
            }
            if windowed.len() > 1 {
                let mut groups: Vec<(Instance, Scope, Vec<&(Instance, Request)>)> = Vec::new();
                for item in windowed {
                    let Some(scope) = item.1.window.clone().filter(|_| wanted.wants(&item.1)) else { continue };
                    if let Some(group) = groups.iter_mut().find(|(inst, held_scope, _)| inst == &item.0 && *held_scope == scope) {
                        group.2.push(item);
                    } else {
                        groups.push((item.0.clone(), scope, vec![item]));
                    }
                }
                let results = self.on.reader().spread(groups, |(instance, scope, items)| {
                    if cancel_gen.load() != expected {
                        return Vec::new();
                    }
                    let answer = self.windowed_for(&[WindowAsk { instance: instance.clone(), at: self.at(hour), scope }], cancel_gen, expected).remove(0);
                    let Some(found) = windowed_found(&instance, answer, items[0].1.hour) else {
                        return Vec::new();
                    };
                    items
                        .into_iter()
                        .filter(|(_, request)| wanted.wants(request))
                        .map(|(_, request)| Delivery { request: request.clone(), found: found.clone() })
                        .collect()
                });
                for local in results {
                    out.extend(local);
                }
            } else {
                for (instance, request) in windowed {
                    if cancel_gen.load() != expected {
                        break;
                    }
                    let Some(scope) = request.window.clone().filter(|_| wanted.wants(request)) else { continue };
                    let answer = self.windowed_for(&[WindowAsk { instance: instance.clone(), at: self.at(hour), scope }], cancel_gen, expected).remove(0);
                    out.extend(windowed_found(instance, answer, request.hour).map(|found| Delivery { request: request.clone(), found }));
                }
            }
        }
        out
    }
}

fn found(instance: &Instance, answer: Result<Answer, Refusal>, gapped: Option<Arc<State>>, hour: i32) -> Option<Found> {
    let gapped = match given::gapped(instance, gapped) {
        Ok(gapped) => gapped,
        Err(refusal) => return refusal_found(refusal),
    };
    match given::table(instance, answer) {
        Ok(Answer { at, state, .. }) => Some(Found::Reading { shows: at.hour, quality: Quality::Exact, content: Content::Table(state) }),
        Err(Refusal::Gap(gap)) => Some(match gapped {
            Some(state) => Found::Reading { shows: hour, quality: Quality::Exact, content: Content::Table(state) },
            None => Found::Gap(gap),
        }),
        Err(refusal) => refusal_found(refusal),
    }
}

fn windowed_found(instance: &Instance, answer: Result<WindowAnswer, Refusal>, hour: i32) -> Option<Found> {
    match given::window(instance, answer) {
        Ok(answer) => Some(Found::Reading { shows: hour, quality: Quality::Exact, content: Content::Window(answer.slice) }),
        Err(refusal) => refusal_found(refusal),
    }
}

pub fn refusal_found(refusal: Refusal) -> Option<Found> {
    match refusal {
        Refusal::Gap(gap) => Some(Found::Gap(gap)),
        Refusal::Outside { .. } => Some(Found::Outside),
        Refusal::Beyond { through } => Some(Found::Failed(format!("Hours after {through} are not recorded yet"))),
        Refusal::Refused { name: crate::reader_windows::NOT_OVER_TIME, detail } => Some(Found::NotOverTime(detail.to_string())),
        Refusal::Refused { name: recorder_forms::back::NOT_IN_FORMAT | recorder_forms::back::NAMES_UNRESOLVED | recorder_forms::windows::FILTER_NOT_STORED | crate::reader_windows::OUTPUT_NOT_STORED | crate::given::NOT_GIVEN, detail } => Some(Found::NotShown(detail.to_string())),
        Refusal::Refused { name: recorder_forms::back::NOT_CURRENT, detail } => Some(Found::NotUpToDate(detail.to_string())),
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
        let unread = Refusal::Refused { name: crate::given::NOT_GIVEN, detail: std::sync::Arc::from("politics.power-spending?currency=political is not given by this recording format yet") };
        assert!(matches!(refusal_found(unread), Some(super::Found::NotShown(_))), "a fact this format does not give is what the recording cannot show, its query kept for Details, never a load failure");
    }
}
