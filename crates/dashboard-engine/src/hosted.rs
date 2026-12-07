use std::any::Any;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use dataset::State;
use dataset::rows::Population;
use scene_marks::{Fades, Key, Node, Patch, Point, Rect, Scene};
use views::{Beside, Gain, Options, Program, Side, Slice, Stepping, View, WindowSide};
use dataset::log_read::Page;
use views::stamp::Stamp;
use widget_bars::{Bars, BarsModel, Bind};
use widget_core::body::Subject;
use widget_core::model::Valid;
use widget_core::{Body, CountryChip, Ctx, Family, FrameContent, Intent, Panel, TimeChip, Tooltip, ViewSwitch};

use crate::core::{Content, Decision, Reading, SourceId};
use crate::page::{Handled, Input, Placement};

pub type Model<P> = Valid<<<P as Projection>::Family as Family>::Model>;

pub type Spawn = Arc<dyn Fn(Box<dyn FnOnce() + Send>) + Send + Sync>;

pub type Carried = Box<dyn Any + Send>;

pub type Measure = Arc<dyn Fn(&mut dyn FnMut(&Ctx<'_>)) + Send + Sync>;

pub type Detached<M> = Arc<dyn Fn(&Options, &Content, &Beside<'_>, i32) -> Result<(M, Option<Carried>), String> + Send + Sync>;

pub(crate) const PENDING: &str = "A projection for this picture is being made off the frame thread";

const JOBS: usize = 2;

type Landed<M> = Arc<Mutex<Option<(Result<(M, Option<Carried>), String>, Work, u64)>>>;

struct Job<M> {
    content: Content,
    hour: i32,
    sides: Vec<Side>,
    landed: Landed<M>,
    cancel: Arc<AtomicBool>,
}

impl<M> Job<M> {
    fn landed(&self) -> bool {
        self.landed.lock().unwrap_or_else(PoisonError::into_inner).is_some()
    }

    fn is(&self, content: &Content, hour: i32, sides: &[Side]) -> bool {
        self.content.same(content) && self.hour == hour && self.sides.len() == sides.len() && self.sides.iter().zip(sides).all(|(a, b)| a.same(b))
    }
}

pub fn projector(threads: usize, wake: Arc<dyn Fn() + Send + Sync>) -> std::io::Result<Spawn> {
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads.max(1)).thread_name(|at| format!("projection {at}")).build().map_err(std::io::Error::other)?;
    Ok(Arc::new(move |job: Box<dyn FnOnce() + Send>| {
        let wake = Arc::clone(&wake);
        pool.spawn(move || {
            job();
            wake();
        });
    }))
}

pub trait Projection: 'static {
    type Family: Family<Model: Clone> + 'static;

    fn project(&mut self, options: &Options, content: &Content, beside: &Beside<'_>, hour: i32) -> Result<Model<Self>, String>;

    fn retuned(&mut self, view: &'static View, options: &Options) {
        let _ = (view, options);
    }

    fn stamps(&self) -> bool {
        false
    }

    fn stamp(&self, model: &mut Model<Self>, hour: i32) -> Result<(), String> {
        let _ = (model, hour);
        Err(NOT_RESTAMPED.to_owned())
    }

    fn steps(&self) -> bool {
        false
    }

    fn step(&mut self, options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Model<Self>, from: i32, gains: &[(i32, Gain)], hour: i32) -> Result<u64, String> {
        let _ = (options, slice, beside, model, from, gains, hour);
        Err(NOT_STEPPED.to_owned())
    }

    fn hour_only(&mut self, slice: &Slice, from: i32, gains: &[(i32, Gain)], hour: i32) -> bool {
        let _ = (slice, from, gains, hour);
        false
    }

    fn zoom(&self, state: &<Self::Family as Family>::State) -> Option<(i32, i32)> {
        let _ = state;
        None
    }

    fn rows(&self, state: &<Self::Family as Family>::State) -> Option<u32> {
        let _ = state;
        None
    }

    fn hover(&self, model: &<Self::Family as Family>::Model, state: &<Self::Family as Family>::State) -> Option<i32> {
        let _ = (model, state);
        None
    }

    fn exact(&self, state: &<Self::Family as Family>::State, hour: i32, read: Result<Model<Self>, widget_core::value::Reason>) -> Option<<Self::Family as Family>::State> {
        let _ = (state, hour, read);
        None
    }

    fn ready(&self, options: &Options, content: &Content, answered: &Beside<'_>) -> bool {
        let _ = (options, content, answered);
        true
    }

    fn detached(&self) -> Option<Detached<Model<Self>>> {
        None
    }

    fn absorb(&mut self, carried: Carried) {
        let _ = carried;
    }
}

fn gain_rows(gains: &[(i32, Gain)]) -> u64 {
    gains
        .iter()
        .map(|(_, gain)| match gain {
            Gain::Series(dataset::chart_read::Gain::Hour { changes, .. }) => changes.len() as u64,
            Gain::Series(dataset::chart_read::Gain::Closed { .. }) => 1,
            Gain::History { records, .. } => records.len() as u64,
            Gain::Log { entries, .. } => entries.len() as u64,
        })
        .sum()
}

fn window_rows(slice: &Slice, hour: i32) -> u64 {
    let through = hour.min(slice.through);
    let gains = slice.window.gains(None, through, gain_rows);
    match &slice.window.base {
        views::Base::Series(read) => {
            let closed: u64 = read.closed.iter().map(|b| b.len() as u64).sum();
            closed + read.entered.len() as u64 + gains
        }
        views::Base::History { .. } => gains,
        views::Base::Log(page) => page.rows.len() as u64 + gains,
    }
}

fn content_rows(content: &Content, hour: i32) -> u64 {
    match content {
        Content::Table(state) => state.table.len() as u64,
        Content::Window(slice) => window_rows(slice, hour),
    }
}

const NOT_RESTAMPED: &str = "This family's model is projected again for each hour";
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stepped {
    Done,
    Not,
    Off,
}

#[derive(Clone, Copy, Debug)]
struct Cost {
    ns: u64,
    hours: i32,
}

impl Cost {
    fn measured(held: Option<Cost>, ns: u64, hours: i32) -> Cost {
        let hours = hours.max(1);
        Cost { ns: held.map_or(ns, |held| ns.max(held.over(hours) / 4 * 3)), hours }
    }

    fn over(self, hours: i32) -> u64 {
        let scaled = u128::from(self.ns) * u128::from(hours.max(1).unsigned_abs()) / u128::from(self.hours.max(1).unsigned_abs());
        u64::try_from(scaled).unwrap_or(u64::MAX)
    }
}

const NOT_STEPPED: &str = "This family's model is projected again for each hour, not stepped";
const NOT_A_TABLE: &str = "This view reads a table at each hour, and its source answered a window";
const NOT_A_WINDOW: &str = "This view steps through a window, and its source answered a table";
pub(crate) const UNSIDED: &str = "A read beside this view's first read has not answered yet.";

#[derive(Clone, Debug, PartialEq)]
pub struct Sided {
    pub side: Side,
    pub hour: Option<i32>,
    pub next: Option<(Side, i32)>,
    pub refused: Option<Body>,
}

fn same_next(a: &Option<(Side, i32)>, b: &Option<(Side, i32)>) -> bool {
    match (a, b) {
        (Some((a, at)), Some((b, bt))) => at == bt && a.same(b),
        (None, None) => true,
        _ => false,
    }
}

#[derive(Clone, Debug)]
pub struct WindowSided {
    pub side: WindowSide,
    pub hour: Option<i32>,
    pub refused: Option<Body>,
}

fn table(content: &Content) -> Result<&State, String> {
    content.table().map(|state| &**state).ok_or_else(|| NOT_A_TABLE.to_owned())
}

pub struct At<F: Family>(pub views::PerHour<F::Model>);

impl<F: Family<Model: Clone> + 'static> Projection for At<F> {
    type Family = F;

    fn project(&mut self, options: &Options, content: &Content, beside: &Beside<'_>, hour: i32) -> Result<Valid<F::Model>, String> {
        let state = table(content)?;
        (self.0)(options, state, &dataset::rows::population(state), beside, hour)
    }

    fn detached(&self) -> Option<Detached<Valid<F::Model>>> {
        let program = self.0;
        Some(Arc::new(move |options, content, beside, hour| {
            let state = table(content)?;
            program(options, state, &dataset::rows::population(state), beside, hour).map(|model| (model, None))
        }))
    }
}

pub struct Stamped<F: Family>(pub views::PerHour<F::Model>);

impl<F: Family<Model: Clone + Stamp> + 'static> Projection for Stamped<F> {
    type Family = F;

    fn project(&mut self, options: &Options, content: &Content, beside: &Beside<'_>, hour: i32) -> Result<Valid<F::Model>, String> {
        let state = table(content)?;
        views::stamp::project(self.0, options, state, &dataset::rows::population(state), beside, hour)
    }

    fn stamps(&self) -> bool {
        true
    }

    fn stamp(&self, model: &mut Valid<F::Model>, hour: i32) -> Result<(), String> {
        views::stamp::stamp(model, hour)
    }

    fn detached(&self) -> Option<Detached<Valid<F::Model>>> {
        let program = self.0;
        Some(Arc::new(move |options, content, beside, hour| {
            let state = table(content)?;
            views::stamp::project(program, options, state, &dataset::rows::population(state), beside, hour).map(|model| (model, None))
        }))
    }
}

pub struct Steps<F: Family> {
    pub stepping: Stepping<F::Model>,
    pub zoom: fn(&F::State) -> Option<(i32, i32)>,
    pub hover: fn(&F::Model, &F::State) -> Option<i32>,
    pub exact: fn(&F::State, i32, Result<F::Model, widget_core::value::Reason>) -> Option<F::State>,
}

impl<F: Family> Steps<F> {
    pub fn new(stepping: Stepping<F::Model>) -> Self {
        Steps { stepping, zoom: |_| None, hover: |_, _| None, exact: |_, _, _| None }
    }
}

impl<F: Family<Model: Clone> + 'static> Projection for Steps<F> {
    type Family = F;

    fn project(&mut self, options: &Options, content: &Content, beside: &Beside<'_>, hour: i32) -> Result<Valid<F::Model>, String> {
        let slice = content.slice().ok_or_else(|| NOT_A_WINDOW.to_owned())?;
        (self.stepping.project)(options, slice, beside, hour)
    }

    fn steps(&self) -> bool {
        true
    }

    fn step(&mut self, options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<F::Model>, from: i32, gains: &[(i32, Gain)], hour: i32) -> Result<u64, String> {
        let _ = from;
        (self.stepping.step)(options, slice, beside, model, gains, hour)?;
        Ok(gain_rows(gains))
    }

    fn zoom(&self, state: &F::State) -> Option<(i32, i32)> {
        (self.zoom)(state)
    }

    fn hover(&self, model: &F::Model, state: &F::State) -> Option<i32> {
        (self.hover)(model, state)
    }

    fn exact(&self, state: &F::State, hour: i32, read: Result<Model<Self>, widget_core::value::Reason>) -> Option<F::State> {
        (self.exact)(state, hour, read.map(Valid::into_model))
    }

    fn detached(&self) -> Option<Detached<Valid<F::Model>>> {
        let project = self.stepping.project;
        Some(Arc::new(move |options, content, beside, hour| {
            let slice = content.slice().ok_or_else(|| NOT_A_WINDOW.to_owned())?;
            project(options, slice, beside, hour).map(|model| (model, None))
        }))
    }
}

pub struct Logs {
    program: views::log::LogProgram,
    stamped: bool,
    page: Option<(Arc<views::Window>, Page)>,
}

impl Logs {
    pub fn new(program: views::log::LogProgram) -> Self {
        Logs { program, stamped: false, page: None }
    }

    pub fn stamped(program: views::log::LogProgram) -> Self {
        Logs { program, stamped: true, page: None }
    }

    fn table(&self, options: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Model<Self>, String> {
        log_table(&self.program, self.stamped, options, page, beside, hour)
    }
}

fn log_table(program: &views::log::LogProgram, stamped: bool, options: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Model<Logs>, String> {
    if stamped {
        views::log::stamped(program.project, options, page, beside, hour)
    } else {
        (program.project)(options, page, beside, hour)
    }
}

impl Projection for Logs {
    type Family = widget_table::TableFamily;

    fn project(&mut self, options: &Options, content: &Content, beside: &Beside<'_>, hour: i32) -> Result<Model<Self>, String> {
        let slice = content.slice().ok_or_else(|| NOT_A_WINDOW.to_owned())?;
        let options = views::log::options_for(&self.program, options, beside)?;
        let page = views::log::page(slice, hour)?;
        let model = self.table(&options, &page, beside, hour);
        self.page = Some((Arc::clone(&slice.window), page));
        model
    }

    fn stamps(&self) -> bool {
        self.stamped
    }

    fn stamp(&self, model: &mut Model<Self>, hour: i32) -> Result<(), String> {
        if !self.stamped {
            return Err(NOT_RESTAMPED.to_owned());
        }
        views::stamp::stamp(model, hour)
    }

    fn steps(&self) -> bool {
        true
    }

    fn hour_only(&mut self, slice: &Slice, from: i32, gains: &[(i32, Gain)], hour: i32) -> bool {
        if !self.stamped {
            return false;
        }
        let through = hour.min(slice.through);
        let Some((window, page)) = self.page.as_mut() else { return false };
        if !Arc::ptr_eq(window, &slice.window) || page.hour < from || page.hour > through {
            return false;
        }
        let fresh = &gains[gains.partition_point(|(at, _)| *at <= page.hour)..];
        if !views::log::still(page, fresh, through) {
            return false;
        }
        page.hour = through;
        true
    }

    fn step(&mut self, options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Model<Self>, from: i32, gains: &[(i32, Gain)], hour: i32) -> Result<u64, String> {
        let options = views::log::options_for(&self.program, options, beside)?;
        let through = hour.min(slice.through);
        let held = self.page.take().filter(|(window, page)| Arc::ptr_eq(window, &slice.window) && page.hour >= from && page.hour <= through);
        let (page, read) = match held {
            Some((_, page)) => {
                let fresh = &gains[gains.partition_point(|(at, _)| *at <= page.hour)..];
                (views::log::step(&page, fresh, through)?, gain_rows(fresh))
            }
            None => (views::log::page(slice, hour)?, window_rows(slice, hour)),
        };
        let rows = read + page.rows.len() as u64;
        *model = self.table(&options, &page, beside, hour)?;
        self.page = Some((Arc::clone(&slice.window), page));
        Ok(rows)
    }

    fn rows(&self, state: &widget_table::TableState) -> Option<u32> {
        state.seen.map(offset_for)
    }

    fn ready(&self, options: &Options, content: &Content, answered: &Beside<'_>) -> bool {
        content.slice().is_none_or(|slice| views::log::ready(&self.program, options, slice, answered))
    }

    fn detached(&self) -> Option<Detached<Model<Self>>> {
        let (program, stamped) = (self.program, self.stamped);
        Some(Arc::new(move |options, content, beside, hour| {
            let slice = content.slice().ok_or_else(|| NOT_A_WINDOW.to_owned())?;
            let options = views::log::options_for(&program, options, beside)?;
            let page = views::log::page(slice, hour)?;
            let model = log_table(&program, stamped, &options, &page, beside, hour)?;
            Ok((model, Some(Box::new((Arc::clone(&slice.window), page)) as Carried)))
        }))
    }

    fn absorb(&mut self, carried: Carried) {
        if let Ok(page) = carried.downcast::<(Arc<views::Window>, Page)>() {
            self.page = Some(*page);
        }
    }
}

pub(crate) fn offset_for(seen: u64) -> u32 {
    let step = u64::from(views::log::ROWS / 4).max(1);
    u32::try_from((seen / step).saturating_sub(1) * step).unwrap_or(u32::MAX)
}

#[derive(Clone)]
pub enum BuiltProgram {
    Bind(Box<Bind>),
    PerHour(views::PerHour<BarsModel>),
    Stamped(views::PerHour<BarsModel>),
}

impl BuiltProgram {
    pub fn of(view: &View, options: &Options) -> Self {
        match view.program {
            Program::Bars(bind) => BuiltProgram::Bind(Box::new(bind(options))),
            Program::BarsAt(program) => BuiltProgram::PerHour(program),
            Program::Stamped(views::Stamped::Bars(program)) => BuiltProgram::Stamped(program),
            _ => BuiltProgram::PerHour(|_, _, _, _, _| Err(NOT_BARS.to_owned())),
        }
    }
}

const NOT_BARS: &str = "This view is not a bars view";

pub fn model(built: &BuiltProgram, options: &Options, state: &State, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, String> {
    projected(built, options, state, &dataset::rows::population(state), beside, hour)
}

fn projected(built: &BuiltProgram, options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, String> {
    match built {
        BuiltProgram::Bind(bind) => {
            let Population { refused, unplaced, breakdown } = population.clone();
            let followed = bind.followed.is_some().then(|| views::common::followed((**bind).clone(), options, beside));
            widget_bars::project_population(followed.as_ref().unwrap_or(&**bind), &state.table, &widget_bars::Population { refused, unplaced, breakdown }, hour).map_err(|e| e.to_string())
        }
        BuiltProgram::PerHour(program) => program(options, state, population, beside, hour),
        BuiltProgram::Stamped(program) => views::stamp::project(*program, options, state, population, beside, hour),
    }
}

impl Projection for BuiltProgram {
    type Family = Bars;

    fn retuned(&mut self, view: &'static View, options: &Options) {
        *self = BuiltProgram::of(view, options);
    }

    fn project(&mut self, options: &Options, content: &Content, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, String> {
        let state = table(content)?;
        projected(self, options, state, &dataset::rows::population(state), beside, hour)
    }

    fn stamps(&self) -> bool {
        matches!(self, BuiltProgram::Bind(_) | BuiltProgram::Stamped(_))
    }

    fn stamp(&self, model: &mut Valid<BarsModel>, hour: i32) -> Result<(), String> {
        views::stamp::stamp(model, hour)
    }

    fn detached(&self) -> Option<Detached<Valid<BarsModel>>> {
        let built = self.clone();
        Some(Arc::new(move |options, content, beside, hour| {
            let state = table(content)?;
            projected(&built, options, state, &dataset::rows::population(state), beside, hour).map(|model| (model, None))
        }))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Presentation {
    pub title: Option<String>,
    pub icon: Option<widget_core::Art>,
    pub country: Option<CountryChip>,
    pub views: Option<ViewSwitch>,
    pub measure: Option<String>,
    pub window: Option<String>,
    pub zoom: u16,
    pub editing: bool,
    pub time_static: bool,
    pub table: Option<widget_table::Saved>,
    pub exported: Option<widget_core::Exported>,
    pub root: Vec<String>,
    pub drill: Vec<String>,
    pub folded: Vec<String>,
}

impl Default for Presentation {
    fn default() -> Self {
        Self { title: None, icon: None, country: None, views: None, measure: None, window: None, zoom: 100, editing: false, time_static: false, table: None, exported: None, root: Vec::new(), drill: Vec::new(), folded: Vec::new() }
    }
}

pub trait Hosted: Send {
    fn placement(&self) -> &Placement;

    fn source(&self) -> SourceId;

    fn place(&mut self, rect: Rect, source: SourceId);

    fn reset_source(&mut self, source: SourceId);

    fn sides(&self) -> &[SourceId];

    fn set_sides(&mut self, sides: Vec<SourceId>);

    fn set_views(&mut self, views: Option<ViewSwitch>);

    fn set_presentation(&mut self, presentation: Presentation);

    fn retune(&mut self, options: views::Options);

    fn drilled(&self) -> Option<(Vec<String>, String)>;

    fn folded(&self) -> Option<Vec<String>>;

    fn held(&self) -> Vec<widget_core::HeldOption>;

    fn moved(&self) -> Option<&str>;

    fn drilling(&self) -> widget_core::Drilling;

    fn set_drilling(&mut self, drilling: widget_core::Drilling);

    fn activate(&mut self, cx: &Ctx<'_>, key: Key) -> Vec<Intent>;

    fn beside(&mut self, at: usize, side: Sided);

    fn beside_window(&mut self, at: usize, side: WindowSided);

    fn offer(&mut self, reading: &Reading);

    fn set_spawn(&mut self, spawn: Option<Spawn>);

    fn set_measure(&mut self, measure: Option<Measure>);

    fn set_room(&mut self, ns: u64);

    fn in_flight(&self) -> bool;

    fn waiting(&self) -> bool;

    fn takes(&self, reading: &Reading) -> bool;

    fn apply(&mut self, decision: Decision) -> bool;

    fn settled(&self, decision: &Decision) -> bool;

    fn late(&mut self, frames: u64) -> bool;

    fn rebuild(&mut self, cx: &Ctx<'_>, fades: Fades) -> bool;

    fn pose(&mut self, cx: &Ctx<'_>, clock: widget_core::Clock, fades: Fades) -> bool;

    fn patch(&mut self) -> Patch;

    fn due(&self) -> Option<f32>;

    fn input(&mut self, cx: &Ctx<'_>, input: Input) -> Handled;

    fn body(&self) -> &Body;

    fn shown(&self) -> Option<Shown>;

    fn frame(&self) -> &FrameContent;

    fn scene(&self) -> &Scene;

    fn semantics(&self) -> Vec<Node>;

    fn drawn(&self) -> Vec<widget_core::Drawn>;

    fn tooltip(&self) -> Option<Tooltip>;

    fn wants(&self) -> &[(std::sync::Arc<str>, scene_marks::ArtSize)];

    fn lookahead(&self) -> Option<i32>;

    fn fraction(&self) -> f32;

    fn work(&self) -> Work;

    fn zoom(&self) -> Option<(i32, i32)>;

    fn rows(&self) -> Option<u32>;

    fn hover_hour(&self) -> Option<i32>;

    fn hover_read(&mut self, hour: i32, read: Result<&Content, widget_core::value::Reason>);

    fn exact(&self, hour: i32, next: Option<i32>) -> Option<crate::page::Outstanding>;

    fn panel(&self) -> &dyn Any;

    #[cfg(test)]
    fn shows(&self) -> Option<(Content, i32)>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    Hour(i32),
    Fixed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    pub projected: u64,
    pub stepped: u64,
    pub cloned: u64,
    pub projections: u64,
    pub rows_projected: u64,
    pub rows_stepped: u64,
    pub rows_labeled: u64,
    pub restamped: u64,
    pub retimed: u64,
    pub rebuilt: u64,
    pub applied: u64,
    pub offers: u64,
    pub posed: u64,
}

impl Work {
    pub fn rows_visited(self) -> u64 {
        self.rows_projected + self.rows_stepped + self.rows_labeled
    }

    pub fn delta(self, before: Self) -> Self {
        Self {
            projected: self.projected - before.projected,
            stepped: self.stepped - before.stepped,
            cloned: self.cloned - before.cloned,
            projections: self.projections - before.projections,
            rows_projected: self.rows_projected - before.rows_projected,
            rows_stepped: self.rows_stepped - before.rows_stepped,
            rows_labeled: self.rows_labeled - before.rows_labeled,
            restamped: self.restamped - before.restamped,
            retimed: self.retimed - before.retimed,
            rebuilt: self.rebuilt - before.rebuilt,
            applied: self.applied - before.applied,
            offers: self.offers - before.offers,
            posed: self.posed - before.posed,
        }
    }

    fn plus(self, more: Self) -> Self {
        Self {
            projected: self.projected + more.projected,
            stepped: self.stepped + more.stepped,
            cloned: self.cloned + more.cloned,
            projections: self.projections + more.projections,
            rows_projected: self.rows_projected + more.rows_projected,
            rows_stepped: self.rows_stepped + more.rows_stepped,
            rows_labeled: self.rows_labeled + more.rows_labeled,
            restamped: self.restamped + more.restamped,
            retimed: self.retimed + more.retimed,
            rebuilt: self.rebuilt + more.rebuilt,
            applied: self.applied + more.applied,
            offers: self.offers + more.offers,
            posed: self.posed + more.posed,
        }
    }
}

struct Kept<M> {
    content: Content,
    shows: i32,
    rank: (i32, u8),
    generation: u64,
    model: Option<M>,
}

pub(crate) struct Widget<P: Projection> {
    placement: Placement,
    source: SourceId,
    sides: Vec<SourceId>,
    side_index: Vec<(bool, usize)>,
    reads: Vec<views::Read>,
    beside: Vec<Side>,
    beside_at: Vec<Option<i32>>,
    beside_next: Vec<Option<(Side, i32)>>,
    start_sides: Vec<bool>,
    window_reads: Vec<views::Read>,
    window_beside: Vec<WindowSide>,
    window_at: Vec<Option<i32>>,
    refused: Vec<Option<Body>>,
    pictured: Option<i32>,
    projection: P,
    panel: Panel<P::Family>,
    kept: Option<Kept<Model<P>>>,
    offered: bool,
    drawn: Option<(Content, i32, Option<Content>)>,
    next_ready: Option<(Content, i32, Vec<Side>)>,
    spare: Option<Model<P>>,
    spare_at: Option<(Content, i32)>,
    retiring: Option<(Content, i32)>,
    restamped: bool,
    ahead_stamped: bool,
    retimed: bool,
    work: Work,
    decision: Option<Decision>,
    presented: Option<u64>,
    cut: bool,
    lookahead: Option<i32>,
    posed: f32,
    failed: Option<String>,
    next_failed: Option<String>,
    presentation: Presentation,
    spawn: Option<Spawn>,
    measure: Option<Measure>,
    room: u64,
    projected: Option<Cost>,
    stepped: Option<Cost>,
    jobs: Vec<Job<Model<P>>>,
    pending: bool,
    waited: bool,
    options: Options,
}

pub(crate) fn subject(view: &View) -> Subject {
    Subject { subject: view.title.to_lowercase(), things: "rows".into(), loading_label: None, pinned: false }
}

pub(crate) fn frame(view: &View, chip: Option<TimeChip>, presentation: &Presentation) -> FrameContent {
    let time = chip.map(|chip| if presentation.time_static { chip.as_static() } else { chip });
    let exported = presentation.exported;
    FrameContent {
        title: presentation.title.clone().unwrap_or_else(|| view.title.to_owned()),
        icon: presentation.icon.clone(),
        summary: None,
        country: presentation.country.clone(),
        views: presentation.views.clone().filter(|_| exported.is_none()),
        time: time.filter(|_| exported.is_none()),
        editing: presentation.editing && exported.is_none(),
        measure: presentation.measure.clone().filter(|_| exported.is_none()),
        busy: false,
        window: presentation.window.clone(),
        back: None,
        exported,
    }
}

#[expect(clippy::too_many_arguments, reason = "a projection's inputs, whether it runs on the frame thread or off it: its table sides and its companion window sides")]
fn project_with<M>(
    view: &View,
    options: &Options,
    (reads, sides): (&[views::Read], &[Side]),
    (window_reads, windows): (&[views::Read], &[WindowSide]),
    steps: bool,
    content: &Content,
    hour: i32,
    project: impl FnOnce(&Options, &Content, &Beside<'_>, i32) -> Result<M, String>,
) -> (Result<M, String>, Work) {
    let beside = Beside::with_windows(reads, sides, window_reads, windows);
    let series = view.reads.first().is_some_and(|read| read.dataset.shape == dataset::Shape::Series);
    let mut work = Work { projections: 1, ..Work::default() };
    if series && !steps && let Some(state) = content.table() {
        work.rows_projected += content_rows(content, hour);
        work.rows_labeled += state.table.len() as u64;
        let labeled = Content::Table(views::series::label_state(state, &beside));
        return (project(options, &labeled, &beside, hour), work);
    }
    let Some(kept) = content.slice().and_then(|slice| slice.window.kept()) else {
        work.rows_projected += content_rows(content, hour);
        return (project(options, content, &beside, hour), work);
    };
    let (visits, rows) = kept.tally();
    let model = project(options, content, &beside, hour);
    let (after, read) = kept.tally();
    work.rows_projected += if after > visits { read.saturating_sub(rows) } else { content_rows(content, hour) };
    (model, work)
}

#[expect(clippy::too_many_arguments, reason = "projecting a hosted widget passes both table sides and companion window sides into Beside")]
fn project_into<P: Projection>(
    placement: &Placement,
    options: &Options,
    reads: &[views::Read],
    projection: &mut P,
    work: &mut Work,
    content: &Content,
    hour: i32,
    sides: &[Side],
    window_reads: &[views::Read],
    windows: &[WindowSide],
) -> Result<Model<P>, String> {
    let steps = projection.steps();
    let (model, done) = project_with(placement.view, options, (reads, sides), (window_reads, windows), steps, content, hour, |options, content, beside, hour| projection.project(options, content, beside, hour));
    *work = work.plus(done);
    model
}

impl<P: Projection> Widget<P>
where
    Self: Send,
    Model<P>: Send,
    <P::Family as Family>::State: Send,
{
    pub(crate) fn boxed(projection: P, placement: Placement, source: SourceId) -> Box<dyn Hosted> {
        let size = (placement.rect.width(), placement.rect.height());
        let presentation = Presentation::default();
        let panel = Panel::new(frame(placement.view, None, &presentation), subject(placement.view), size);
        let all_reads = placement.view.sides();
        let starts = placement.view.starts();
        let mut start_sides = Vec::new();
        let mut reads = Vec::new();
        let mut window_reads = Vec::new();
        let mut side_index = Vec::with_capacity(all_reads.len());
        for read in all_reads {
            if matches!(read.dataset.shape, dataset::Shape::Log | dataset::Shape::History) {
                side_index.push((true, window_reads.len()));
                window_reads.push(read);
            } else {
                side_index.push((false, reads.len()));
                start_sides.push(starts.get(side_index.len() - 1).copied().unwrap_or(false));
                reads.push(read);
            }
        }
        let count = reads.len();
        let wcount = window_reads.len();
        let beside = vec![Side::Without(Arc::from(UNSIDED)); count];
        let window_beside = vec![WindowSide::Without(Arc::from(UNSIDED)); wcount];
        let options = placement.options.clone();
        Box::new(Widget {
            options,
            placement,
            source,
            sides: Vec::new(),
            side_index,
            reads,
            beside,
            beside_at: vec![None; count],
            beside_next: vec![None; count],
            start_sides,
            window_reads,
            window_beside,
            window_at: vec![None; wcount],
            refused: vec![None; count + wcount],
            pictured: None,
            projection,
            panel,
            kept: None,
            offered: false,
            drawn: None,
            next_ready: None,
            spare: None,
            spare_at: None,
            retiring: None,
            restamped: false,
            ahead_stamped: false,
            retimed: false,
            work: Work::default(),
            decision: None,
            presented: None,
            cut: false,
            lookahead: None,
            posed: 0.0,
            failed: None,
            next_failed: None,
            presentation,
            spawn: None,
            measure: None,
            room: u64::MAX,
            projected: None,
            stepped: None,
            jobs: Vec::new(),
            pending: false,
            waited: false,
        })
    }

    fn projected(&mut self, ns: u64, content: &Content, hour: i32) {
        let hours = content.slice().map_or(1, |slice| hour.saturating_sub(slice.window.first).saturating_add(1));
        self.projected = Some(Cost::measured(self.projected, ns, hours));
    }

    fn off_frame(&self) -> bool {
        self.spawn.is_some() && self.projection.detached().is_some()
    }

    fn fresh(&mut self, content: &Content, hour: i32, sides: Vec<Side>) -> Result<Model<P>, String> {
        self.fresh_or_off(content, hour, sides, false)
    }

    fn fresh_or_off(&mut self, content: &Content, hour: i32, sides: Vec<Side>, off: bool) -> Result<Model<P>, String> {
        let fits = !off && (self.room == u64::MAX || self.projected.is_some_and(|cost| cost.ns <= self.room.min(400_000)));
        let detached = self.spawn.as_ref().filter(|_| !fits).and_then(|spawn| self.projection.detached().map(|detached| (Arc::clone(spawn), detached)));
        let Some((spawn, detached)) = detached else {
            let began = crate::page::now();
            let model = project_into(&self.placement, &self.options, &self.reads, &mut self.projection, &mut self.work, content, hour, &sides, &self.window_reads, &self.window_beside);
            self.projected(crate::page::now().saturating_sub(began), content, hour);
            return model;
        };
        if let Some(at) = self.jobs.iter().position(|job| job.is(content, hour, &sides)) {
            let landed = self.jobs[at].landed.lock().unwrap_or_else(PoisonError::into_inner).take();
            return match landed {
                Some((model, work, cost)) => {
                    self.jobs.remove(at);
                    self.projected(cost, content, hour);
                    self.work = self.work.plus(work);
                    model.map(|(model, carried)| {
                        if let Some(carried) = carried {
                            self.projection.absorb(carried);
                        }
                        model
                    })
                }
                None => Err(PENDING.to_owned()),
            };
        }
        let landed: Landed<Model<P>> = Arc::new(Mutex::new(None));
        let cancel = Arc::new(AtomicBool::new(false));
        let (view, options, reads, steps) = (self.placement.view, self.options.clone(), self.reads.clone(), self.projection.steps());
        let (window_reads, windows) = (self.window_reads.clone(), self.window_beside.clone());
        let (job_content, job_sides, job_landed, job_cancel) = (content.clone(), sides.clone(), Arc::clone(&landed), Arc::clone(&cancel));
        let measure = self.measure.clone().map(|m| (m, self.panel.measuring()));
        spawn(Box::new(move || {
            if job_cancel.load(Ordering::Relaxed) {
                return;
            }
            let began = crate::page::now();
            let (model, work) = project_with(view, &options, (&reads, &job_sides), (&window_reads, &windows), steps, &job_content, hour, |options, content, beside, hour| detached(options, content, beside, hour));
            let cost = crate::page::now().saturating_sub(began);
            if let (Some((m, panel)), Ok((model, _))) = (&measure, &model) {
                m(&mut |cx| panel.measure(model, cx));
            }
            *job_landed.lock().unwrap_or_else(PoisonError::into_inner) = Some((model, work, cost));
        }));
        self.jobs.push(Job { content: content.clone(), hour, sides, landed, cancel });
        if self.jobs.len() > JOBS {
            self.jobs.remove(0).cancel.store(true, Ordering::Relaxed);
        }
        Err(PENDING.to_owned())
    }

    fn main(&mut self, content: &Content, hour: i32) -> Result<Model<P>, String> {
        self.main_or_off(content, hour, false)
    }

    fn main_or_off(&mut self, content: &Content, hour: i32, off: bool) -> Result<Model<P>, String> {
        let model = self.fresh_or_off(content, hour, self.beside.clone(), off);
        self.pending |= model.as_ref().err().is_some_and(|why| why == PENDING);
        model
    }

    fn landed(&self) -> bool {
        self.jobs.iter().any(Job::landed)
    }

    fn sync_drill(&mut self) {
        let drilling = self.panel.drilling();
        let drilled = views::Drilled { path: drilling.path(), root: drilling.root.len(), label: drilling.label.clone() };
        let options = self.placement.options.drilled(Some(drilled)).remembering(&drilling.kept);
        if options == self.options {
            return;
        }
        self.options = options;
        self.drop_jobs();
        self.offered = true;
        self.drawn = None;
        self.spare = None;
        self.spare_at = None;
        self.next_ready = None;
        if let Some(kept) = self.kept.as_mut() {
            kept.model = None;
        }
    }

    fn framed(&self, chip: Option<TimeChip>) -> FrameContent {
        let mut content = frame(self.placement.view, chip, &self.presentation);
        if self.presentation.title.is_none()
            && let Some(title) = self.panel.root_title()
        {
            content.title = title;
        }
        content
    }

    fn drop_jobs(&mut self) {
        for job in self.jobs.drain(..) {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }

    fn unchanged(&self, decision: &Decision) -> (Body, TimeChip, Option<u64>) {
        (self.panel.body().clone(), self.panel.frame().time.unwrap_or(decision.chip), None)
    }

    fn unmoved(&self, held: &Decision, next: &Decision) -> bool {
        let reading = matches!(self.panel.frame().time.map(TimeChip::unwrapped), Some(TimeChip::Reading { .. }));
        held.body == next.body
            && held.chip == next.chip
            && held.now == next.now
            && held.next == next.next
            && held.hour == next.hour
            && held.next_hour == next.next_hour
            && held.generation == next.generation
            && held.behind == next.behind
            && held.playback == next.playback
            && (held.at == next.at || !reading)
    }

    fn unbound(&self) -> Option<Body> {
        let choice = self.placement.view.prompt(&self.placement.options)?;
        Some(Body::Choose { choice })
    }

    fn consistent(&self, hour: i32) -> bool {
        self.beside_at.iter().zip(&self.start_sides).all(|(at, start)| *start || at.is_none_or(|at| at == hour)) && self.window_at.iter().all(|at| at.is_none_or(|at| at == hour))
    }

    fn ready(&self, content: &Content) -> bool {
        let answered = |at: &Option<i32>| at.is_some();
        let reads: Vec<views::Read> = self.reads.iter().zip(&self.beside_at).filter(|(_, at)| answered(at)).map(|(read, _)| *read).collect();
        let sides: Vec<Side> = self.beside.iter().zip(&self.beside_at).filter(|(_, at)| answered(at)).map(|(side, _)| side.clone()).collect();
        let wreads: Vec<views::Read> = self.window_reads.iter().zip(&self.window_at).filter(|(_, at)| answered(at)).map(|(read, _)| *read).collect();
        let wsides: Vec<WindowSide> = self.window_beside.iter().zip(&self.window_at).filter(|(_, at)| answered(at)).map(|(side, _)| side.clone()).collect();
        self.projection.ready(&self.options, content, &Beside::with_windows(&reads, &sides, &wreads, &wsides))
    }

    fn next_sides(&self, hour: i32) -> Option<Vec<Side>> {
        self.beside.iter().zip(&self.beside_at).zip(&self.beside_next).zip(&self.start_sides).map(|(((side, at), next), start)| match (at, next) {
            (_, _) if *start => Some(side.clone()),
            (None, _) => Some(side.clone()),
            (Some(at), _) if *at == hour => Some(side.clone()),
            (Some(_), Some((next, at))) if *at == hour => Some(next.clone()),
            (Some(_), _) => None,
        }).collect()
    }


    fn refused_beside(&self, reason: &str) -> Option<Body> {
        self.refused.iter().flatten().find(|body| matches!(body, Body::NotShown { detail } | Body::NotOverTime { detail } if reason.contains(detail.as_str()))).cloned()
    }

    fn clear(&mut self) {
        self.panel.clear_model();
        self.pictured = None;
        self.drawn = None;
        self.next_ready = None;
        self.spare = None;
        self.spare_at = None;
        self.lookahead = None;
    }

    fn keep_drawn(&mut self, decision: &Decision, built: &mut bool) -> (Body, TimeChip, Option<u64>) {
        match self.kept.as_ref().map(|k| (k.content.clone(), k.shows, k.generation)) {
            Some((state, shows, _)) if !self.consistent(shows) || !self.ready(&state) => self.hold(decision),
            Some((state, shows, generation)) => match self.draw(&state, shows, None) {
                Ok(b) => {
                    *built = b;
                    (Body::Held { since: shows }, TimeChip::Held { hour: shows }, Some(generation))
                }
                Err(why) if why == PENDING => self.unchanged(decision),
                Err(_) => {
                    self.kept = None;
                    self.clear();
                    (Body::Waiting, TimeChip::Reading { hour: decision.at, spinner: true }, None)
                }
            },
            None => {
                self.clear();
                match decision.body {
                    Body::Held { .. } => (Body::Waiting, TimeChip::Reading { hour: decision.at, spinner: true }, None),
                    _ => (decision.body.clone(), decision.chip, None),
                }
            }
        }
    }

    fn hold(&mut self, decision: &Decision) -> (Body, TimeChip, Option<u64>) {
        match self.pictured.filter(|_| self.panel.model().is_some()) {
            Some(at) => (Body::Held { since: at }, TimeChip::Held { hour: at }, None),
            None => {
                self.clear();
                (Body::Waiting, TimeChip::Reading { hour: decision.at, spinner: true }, None)
            }
        }
    }

    fn step_quietly(&mut self, target: &Slice, hour: i32) -> Option<Result<(), String>> {
        if !self.projection.stamps() || self.panel.model().is_none() {
            return None;
        }
        let from = self.drawn.as_ref().filter(|(c, h, _)| *h <= hour && c.slice().is_some_and(|s| target.follows(s)))?.1;
        let projection = &mut self.projection;
        if !target.gains(from, |gains| projection.hour_only(target, from, gains, hour)) {
            return None;
        }
        if self.panel.retime(hour, None) {
            self.lookahead = None;
            self.retimed = true;
            self.work.retimed += 1;
            return Some(Ok(()));
        }
        let mut model = self.panel.model()?.clone();
        self.work.cloned += 1;
        Some(self.projection.stamp(&mut model, hour).map(|()| {
            self.retiring = self.drawn.as_ref().map(|(c, h, _)| (c.clone(), *h));
            self.restamped = true;
            self.work.restamped += 1;
            self.set_model(model, None);
        }))
    }

    fn step_to(&mut self, state: &Content, hour: i32) -> Stepped {
        let Some(target) = state.slice() else { return Stepped::Not };
        if let Some(quiet) = self.step_quietly(target, hour) {
            return quiet.map_or(Stepped::Not, |()| Stepped::Done);
        }
        let fits = |at: Option<&(Content, i32)>| at.is_some_and(|(c, h)| *h <= hour && c.slice().is_some_and(|s| target.follows(s)));
        let (mut model, from) = match (self.spare.take(), self.spare_at.take()) {
            (Some(spare), Some(at)) if fits(Some(&at)) => (spare, at.1),
            _ => {
                let Some(drawn) = self.drawn.as_ref().filter(|(c, h, _)| fits(Some(&(c.clone(), *h)))).map(|(_, h, _)| *h) else { return Stepped::Not };
                let Some(model) = self.panel.model().cloned() else { return Stepped::Not };
                self.work.cloned += 1;
                (model, drawn)
            }
        };
        let hours = hour.saturating_sub(from);
        if self.off_frame() && self.stepped.or(self.projected).is_some_and(|cost| cost.over(hours) > self.room) {
            return Stepped::Off;
        }
        let began = crate::page::now();
        let beside = Beside::with_windows(&self.reads, &self.beside, &self.window_reads, &self.window_beside);
        let projection = &mut self.projection;
        let options = &self.options;
        let work = &mut self.work;
        let stepped = target.gains(from, |gains| {
            let rows = projection.step(options, target, &beside, &mut model, from, gains, hour)?;
            work.rows_stepped += rows;
            Ok::<(), String>(())
        });
        self.stepped = Some(Cost::measured(self.stepped, crate::page::now().saturating_sub(began), hours));
        match stepped {
            Ok(()) => {
                self.retiring = self.drawn.as_ref().map(|(c, h, _)| (c.clone(), *h));
                self.restamped = true;
                self.work.stepped += 1;
                self.set_model(model, None);
                Stepped::Done
            }
            Err(_) => Stepped::Not,
        }
    }

    fn draw_stepped(&mut self, state: &Content, hour: i32) -> Result<bool, String> {
        let hour = state.slice().map_or(hour, |s| hour.min(s.through));
        if self.drawn.as_ref().is_some_and(|(s, h, _)| s.same(state) && *h == hour) {
            return Ok(false);
        }
        let stepped = self.step_to(state, hour);
        if stepped == Stepped::Done {
            self.drawn = Some((state.clone(), hour, None));
            self.pictured = Some(hour);
            return Ok(false);
        }
        self.spare = None;
        self.spare_at = None;
        let fresh = self.kept.as_mut().filter(|k| k.content.same(state) && k.shows == hour).and_then(|k| k.model.take());
        let main = match fresh {
            Some(main) => main,
            None => self.main_or_off(state, hour, stepped == Stepped::Off)?,
        };
        self.work.projected += 1;
        self.set_model(main, None);
        self.drawn = Some((state.clone(), hour, None));
        self.pictured = Some(hour);
        Ok(true)
    }

    fn retime(&mut self, state: &Content, hour: i32, next: Option<(&Content, i32)>) -> bool {
        if !self.ahead_stamped {
            return false;
        }
        let ahead = match next {
            None => None,
            Some((n, h)) => {
                let unmoved = n.same(state) && self.next_sides(h).is_some_and(|sides| sides.iter().zip(&self.beside).all(|(a, b)| a.same(b)));
                if !unmoved {
                    return false;
                }
                Some(h)
            }
        };
        if !self.panel.retime(hour, ahead) {
            return false;
        }
        self.lookahead = ahead;
        self.next_failed = None;
        self.drawn = Some((state.clone(), hour, next.map(|(n, _)| n.clone())));
        self.pictured = Some(hour);
        self.retimed = true;
        self.work.retimed += 1;
        true
    }

    fn set_model(&mut self, model: Model<P>, next: Option<(Model<P>, i32)>) {
        self.lookahead = next.as_ref().map(|(_, hour)| *hour);
        self.panel.set_model(model, next.map(|(m, _)| m));
    }

    fn draw(&mut self, state: &Content, hour: i32, next: Option<(&Content, i32)>) -> Result<bool, String> {
        if self.projection.steps() {
            return self.draw_stepped(state, hour);
        }
        let next_state = next.map(|(n, _)| n);
        let restamp = match &self.drawn {
            Some((s, h, n)) if s.same(state) => {
                let same_next = match (n, next_state) {
                    (Some(a), Some(b)) => a.same(b),
                    (None, None) => true,
                    _ => false,
                };
                if *h == hour && same_next && self.lookahead == next.map(|(_, h)| h) {
                    return Ok(false);
                }
                (*h == hour || self.projection.stamps()) && self.panel.model().is_some()
            }
            _ => false,
        };
        if restamp && self.projection.stamps() && self.retime(state, hour, next) {
            return Ok(false);
        }
        let stamp = |projection: &P, mut model: Model<P>, at: i32| projection.stamp(&mut model, at).is_ok().then_some(model);
        let reused = if restamp { self.spare.take().or_else(|| self.panel.model().cloned()) } else { None };
        let stamped = reused.and_then(|current| if self.projection.stamps() { stamp(&self.projection, current, hour) } else { Some(current) });
        let (main, built) = match stamped {
            Some(current) => {
                self.restamped = true;
                self.work.restamped += 1;
                (current, false)
            }
            None => {
                self.spare = None;
                let fresh = self.kept.as_mut().filter(|k| k.content.same(state) && k.shows == hour).and_then(|k| k.model.take());
                let from_next = fresh.or_else(|| {
                    let matches = self.next_ready.as_ref().is_some_and(|(nc, nh, ns)| {
                        *nh == hour && nc.same(state) && ns.len() == self.beside.len() && ns.iter().zip(&self.beside).all(|(a, b)| a.same(b))
                    });
                    matches.then(|| self.panel.next().cloned()).flatten()
                });
                let main = match from_next {
                    Some(main) => main,
                    None => self.main(state, hour)?,
                };
                self.work.projected += 1;
                (main, true)
            }
        };
        let mut ahead_stamped = true;
        self.next_failed = None;
        let mut next_model = None;
        let mut next_ready = None;
        if let Some((n, h)) = next {
            ahead_stamped = false;
            if let Some(sides) = self.next_sides(h) {
                let unmoved = self.projection.stamps() && n.same(state) && sides.iter().zip(&self.beside).all(|(a, b)| a.same(b));
                match if unmoved { stamp(&self.projection, main.clone(), h) } else { None } {
                    Some(model) => {
                        ahead_stamped = true;
                        next_ready = Some((n.clone(), h, sides));
                        next_model = Some((model, h));
                    }
                    None => match self.fresh(n, h, sides.clone()) {
                        Ok(model) => {
                            next_ready = Some((n.clone(), h, sides));
                            next_model = Some((model, h));
                        }
                        Err(why) if why == PENDING => {}
                        Err(why) => self.next_failed = Some(why),
                    },
                }
            }
        }
        self.ahead_stamped = ahead_stamped;
        self.next_ready = next_ready;
        self.set_model(main, next_model);
        self.drawn = Some((state.clone(), hour, next_state.cloned()));
        self.pictured = Some(hour);
        Ok(built)
    }
}

impl<P: Projection> Hosted for Widget<P>
where
    Self: Send,
    Model<P>: Send,
    <P::Family as Family>::State: Send,
{
    fn placement(&self) -> &Placement {
        &self.placement
    }

    fn source(&self) -> SourceId {
        self.source
    }

    fn place(&mut self, rect: Rect, source: SourceId) {
        self.placement.rect = rect;
        self.source = source;
        self.panel.resize((rect.width(), rect.height()));
    }

    fn reset_source(&mut self, source: SourceId) {
        self.drop_jobs();
        self.source = source;
        self.kept = None;
        self.decision = None;
        self.drawn = None;
        self.next_ready = None;
        self.spare = None;
        self.spare_at = None;
        self.retiring = None;
        self.presented = None;
        self.offered = true;
    }

    fn sides(&self) -> &[SourceId] {
        &self.sides
    }

    fn set_sides(&mut self, sides: Vec<SourceId>) {
        self.sides = sides;
    }

    fn set_views(&mut self, views: Option<ViewSwitch>) {
        if self.presentation.views != views {
            let mut next = self.presentation.clone();
            next.views = views;
            self.set_presentation(next);
        }
    }

    fn retune(&mut self, options: views::Options) {
        self.projection.retuned(self.placement.view, &options);
        self.placement.options = options;
        self.sync_drill();
    }

    fn set_presentation(&mut self, presentation: Presentation) {
        if self.presentation != presentation {
            if presentation.table != self.presentation.table
                && let Some(saved) = &presentation.table
                && let Some(table) = (&mut self.panel as &mut dyn Any).downcast_mut::<Panel<widget_table::TableFamily>>()
            {
                let state = table.state().with_saved(saved);
                table.set_state(state);
            }
            if presentation.folded != self.presentation.folded {
                if let Some(card) = (&mut self.panel as &mut dyn Any).downcast_mut::<Panel<widget_card::Card>>()
                    && card.state().saved() != presentation.folded
                {
                    let state = card.state().with_saved(&presentation.folded);
                    card.set_state(state);
                }
                if let Some(meter) = (&mut self.panel as &mut dyn Any).downcast_mut::<Panel<widget_meter::Meters>>()
                    && meter.state().saved() != presentation.folded
                {
                    let state = meter.state().with_saved(&presentation.folded);
                    meter.set_state(state);
                }
            }
            self.panel.set_zoom(f32::from(presentation.zoom) / 100.0);
            if presentation.root != self.presentation.root {
                self.panel.set_root(&presentation.root);
            }
            if presentation.drill != self.presentation.drill {
                self.panel.hold_drill(&presentation.drill);
            }
            self.presentation = presentation;
            self.panel.set_frame(self.framed(self.panel.frame().time));
            self.sync_drill();
        }
    }

    fn folded(&self) -> Option<Vec<String>> {
        let any = &self.panel as &dyn Any;
        any.downcast_ref::<Panel<widget_card::Card>>().map(|card| card.state().saved()).or_else(|| any.downcast_ref::<Panel<widget_meter::Meters>>().map(|meter| meter.state().saved()))
    }

    fn drilled(&self) -> Option<(Vec<String>, String)> {
        self.panel.drilled_root()
    }

    fn drilling(&self) -> widget_core::Drilling {
        self.panel.drilling().clone()
    }

    fn held(&self) -> Vec<widget_core::HeldOption> {
        self.panel.held_options()
    }

    fn moved(&self) -> Option<&str> {
        self.panel.belongs_to()
    }

    fn set_drilling(&mut self, drilling: widget_core::Drilling) {
        self.panel.set_drilling(drilling);
        self.sync_drill();
    }

    fn activate(&mut self, cx: &Ctx<'_>, key: Key) -> Vec<Intent> {
        self.panel.activate(cx, key)
    }

    fn beside(&mut self, at: usize, sided: Sided) {
        let Some(&(false, idx)) = self.side_index.get(at) else { return };
        let Some(held) = self.beside.get_mut(idx) else { return };
        self.refused[at] = sided.refused;
        let moved = self.beside_at[idx] != sided.hour || !same_next(&self.beside_next[idx], &sided.next);
        self.beside_at[idx] = sided.hour;
        self.beside_next[idx] = sided.next;
        if held.same(&sided.side) {
            self.offered |= moved;
            return;
        }
        *held = sided.side;
        self.offered = true;
        self.drawn = None;
        self.spare = None;
        self.spare_at = None;
        if let Some(kept) = self.kept.as_mut() {
            kept.model = None;
        }
    }

    fn beside_window(&mut self, at: usize, sided: WindowSided) {
        let Some(&(true, idx)) = self.side_index.get(at) else { return };
        let Some(held) = self.window_beside.get_mut(idx) else { return };
        self.refused[at] = sided.refused;
        let moved = self.window_at[idx] != sided.hour;
        self.window_at[idx] = sided.hour;
        if held.same(&sided.side) {
            self.offered |= moved;
            return;
        }
        let stepped = self.projection.steps()
            && sided.side.follows(held)
            && matches!(held, WindowSide::Read(prev) if self.pictured.is_none_or(|h| prev.through >= h));
        *held = sided.side;
        self.offered = true;
        if !stepped {
            self.drawn = None;
            self.spare = None;
            self.spare_at = None;
            if let Some(kept) = self.kept.as_mut() {
                kept.model = None;
            }
        }
    }

    fn takes(&self, reading: &Reading) -> bool {
        let better = self.kept.as_ref().is_none_or(|k| reading.generation > k.generation || reading.generation == k.generation && reading.rank() > k.rank);
        better && self.placement.view.unbound(&self.placement.options).is_none()
    }

    fn set_spawn(&mut self, spawn: Option<Spawn>) {
        if spawn.is_none() {
            self.drop_jobs();
        }
        self.spawn = spawn;
    }

    fn set_measure(&mut self, measure: Option<Measure>) {
        self.measure = measure;
    }

    fn set_room(&mut self, ns: u64) {
        self.room = ns;
    }

    fn in_flight(&self) -> bool {
        !self.jobs.is_empty() && !self.landed()
    }

    fn waiting(&self) -> bool {
        self.waited
    }

    fn offer(&mut self, reading: &Reading) {
        if !self.takes(reading) {
            return;
        }
        let shown = |content: &Content| self.kept.as_ref().is_some_and(|k| k.content.same(content)) || self.drawn.as_ref().is_some_and(|(drawn, _, _)| drawn.same(content));
        let restamp = self.projection.stamps() && shown(&reading.content);
        let ready_next = self.next_ready.as_ref().is_some_and(|(nc, nh, ns)| {
            *nh == reading.shows && nc.same(&reading.content) && ns.len() == self.beside.len() && ns.iter().zip(&self.beside).all(|(a, b)| a.same(b))
        });
        let model = if restamp || ready_next || self.projection.steps() || !self.consistent(reading.shows) || !self.ready(&reading.content) {
            None
        } else {
            match self.fresh(&reading.content, reading.shows, self.beside.clone()) {
                Ok(model) => Some(model),
                Err(why) if why == PENDING => None,
                Err(_) => return,
            }
        };
        self.kept = Some(Kept { content: reading.content.clone(), shows: reading.shows, rank: reading.rank(), generation: reading.generation, model });
        self.offered = true;
        self.work.offers += 1;
    }

    fn apply(&mut self, decision: Decision) -> bool {
        let landed = self.landed();
        if !std::mem::take(&mut self.offered) && !landed && self.decision.as_ref().is_some_and(|held| self.unmoved(held, &decision)) {
            self.decision = Some(decision);
            return false;
        }
        self.pending = false;
        let mut built = false;
        self.failed = None;
        let next = decision.next.clone().map(|n| (n, decision.next_hour.unwrap_or(decision.hour)));
        let (body, chip, generation) = if let Some(choose) = self.unbound() {
            self.clear();
            (choose, decision.chip, None)
        } else {
            match (&decision.body, &decision.now) {
                (Body::Picture | Body::Held { .. }, Some(now)) if !self.consistent(decision.hour) || !self.ready(now) => self.hold(&decision),
                (Body::Picture, Some(now)) => match self.draw(&now.clone(), decision.hour, next.as_ref().map(|(n, h)| (n, *h))) {
                    Ok(b) => {
                        built = b;
                        if let Some(generation) = decision.generation.filter(|_| self.kept.as_ref().is_none_or(|k| !k.content.same(now))) {
                            self.kept = Some(Kept { content: now.clone(), shows: decision.hour, rank: (decision.hour, 2), generation, model: None });
                        }
                        (Body::Picture, decision.chip, decision.generation)
                    }
                    Err(reason) if reason == PENDING => self.unchanged(&decision),
                    Err(reason) => {
                        self.clear();
                        let body = self.refused_beside(&reason).unwrap_or_else(|| Body::NotRecorded { reason: Some(reason.clone()), span: None });
                        self.failed = Some(reason);
                        (body, decision.chip, decision.generation)
                    }
                },
                (Body::Held { since }, Some(now)) if decision.behind && decision.generation.is_some_and(|newer| self.kept.as_ref().is_none_or(|k| newer > k.generation)) => {
                    let (since, generation) = (*since, decision.generation);
                    match self.draw(&now.clone(), since, None) {
                        Ok(b) => {
                            built = b;
                            self.kept = generation.map(|generation| Kept { content: now.clone(), shows: since, rank: (since, 2), generation, model: None });
                            (Body::Held { since }, TimeChip::Held { hour: since }, generation)
                        }
                        Err(why) if why == PENDING => self.unchanged(&decision),
                        Err(_) => self.keep_drawn(&decision, &mut built),
                    }
                }
                (Body::NotRecorded { .. } | Body::OutsideRecording { .. } | Body::Failed { .. } | Body::Unavailable { .. } | Body::NotOverTime { .. } | Body::NotShown { .. }, _) => {
                    self.clear();
                    (decision.body.clone(), decision.chip, decision.generation)
                }
                _ => self.keep_drawn(&decision, &mut built),
            }
        };
        self.waited = std::mem::take(&mut self.pending);
        if self.waited {
            return built;
        }
        self.jobs.retain(|job| !job.landed());
        if let Some(generation) = generation {
            self.kept.take_if(|k| k.generation < generation);
            if self.presented != Some(generation) {
                self.cut |= self.presented.is_none() || self.panel.hour().is_none();
                self.presented = Some(generation);
            }
        }
        let frame = self.framed(Some(chip));
        let retimed = std::mem::take(&mut self.retimed);
        if !retimed || self.panel.body() != &body || self.panel.frame() != &frame {
            self.work.applied += 1;
        }
        self.panel.set_body(body);
        self.panel.set_frame(frame);
        self.panel.set_playback(decision.playback);
        self.decision = Some(decision);
        built
    }

    fn settled(&self, decision: &Decision) -> bool {
        !self.offered && !self.landed() && self.decision.as_ref().is_some_and(|held| self.unmoved(held, decision))
    }

    fn late(&mut self, frames: u64) -> bool {
        let dots = Body::Loading { label: widget_core::body::LoadingLabel::Loading, label_shown: false };
        if frames < crate::page::HOLD_FRAMES || self.panel.body() == &dots {
            return false;
        }
        self.lookahead = None;
        self.offered = true;
        self.panel.set_body(dots);
        true
    }

    fn rebuild(&mut self, cx: &Ctx<'_>, fades: Fades) -> bool {
        let _provisional = self.beside_at.iter().any(Option::is_none).then(unheld::hush);
        let rebuilt = self.panel.rebuild(cx, if self.cut { Fades::NONE } else { fades });
        self.work.rebuilt += u64::from(rebuilt);
        rebuilt
    }

    fn pose(&mut self, cx: &Ctx<'_>, clock: widget_core::Clock, fades: Fades) -> bool {
        let cut = std::mem::take(&mut self.cut);
        let displaced = self.panel.recycle();
        let restamped = std::mem::take(&mut self.restamped);
        if restamped {
            self.spare = displaced;
            self.spare_at = self.retiring.take();
        }
        let settle = if cut { fades.enter.max(fades.exit) } else { 0.0 };
        let pose = widget_core::Clock { dt: clock.dt + settle, fraction: if self.lookahead.is_some() { clock.fraction } else { 0.0 }, reset: cut || clock.reset, ..clock };
        self.posed = pose.fraction;
        self.work.posed += u64::from(self.panel.pose(cx, &pose));
        self.panel.set_jump_hours(cx.tokens.followers.rank_cue.jump_hour_count);
        if self.panel.take_kept_moved() {
            self.sync_drill();
        }
        restamped
    }

    fn patch(&mut self) -> Patch {
        self.panel.patch()
    }

    fn due(&self) -> Option<f32> {
        self.panel.due()
    }

    fn input(&mut self, cx: &Ctx<'_>, input: Input) -> Handled {
        let rect = self.placement.rect;
        let local = |at: Point| Point::new(at.x - rect.x0, at.y - rect.y0);
        let before = self.panel.state().clone();
        let captured = match input {
            Input::Press(at, button) | Input::Release(at, button) => button == widget_core::Button::Primary && self.panel.over(local(at)).is_some(),
            _ => false,
        };
        let intents = match input {
            Input::Move(at) => self.panel.pointer_move(cx, local(at)),
            Input::Leave => self.panel.pointer_leave(cx),
            Input::Press(at, button) => self.panel.press(cx, local(at), button),
            Input::Release(at, button) => self.panel.release(cx, local(at), button),
            Input::Wheel { at, delta } => self.panel.wheel(cx, local(at), delta),
            Input::Key { nav, mods, time_ms } => self.panel.key(cx, nav, mods, time_ms),
            Input::Focus(on) => self.panel.focus(cx, on),
        };
        let drilled = self.options.clone();
        self.sync_drill();
        let used = captured || !intents.is_empty() || *self.panel.state() != before || self.options != drilled;
        Handled { intents, used }
    }

    fn body(&self) -> &Body {
        self.panel.body()
    }

    fn shown(&self) -> Option<Shown> {
        let decision = self.decision.as_ref().filter(|_| matches!(self.panel.body(), Body::Picture))?;
        Some(match decision.chip {
            TimeChip::Live { .. } => Shown::Hour(decision.hour),
            _ => Shown::Fixed,
        })
    }

    fn frame(&self) -> &FrameContent {
        self.panel.frame()
    }

    fn scene(&self) -> &Scene {
        self.panel.scene()
    }

    fn semantics(&self) -> Vec<Node> {
        self.panel.semantics()
    }

    fn drawn(&self) -> Vec<widget_core::Drawn> {
        self.panel.drawn()
    }

    fn tooltip(&self) -> Option<Tooltip> {
        let rect = self.placement.rect;
        self.panel.tooltip().map(|tip| Tooltip { anchor: Rect::new(tip.anchor.x0 + rect.x0, tip.anchor.y0 + rect.y0, tip.anchor.x1 + rect.x0, tip.anchor.y1 + rect.y0), ..tip })
    }

    fn wants(&self) -> &[(std::sync::Arc<str>, scene_marks::ArtSize)] {
        &self.panel.picture().wants.art
    }

    fn lookahead(&self) -> Option<i32> {
        self.lookahead
    }

    fn fraction(&self) -> f32 {
        self.posed
    }

    fn work(&self) -> Work {
        self.work
    }

    fn zoom(&self) -> Option<(i32, i32)> {
        self.projection.zoom(self.panel.state())
    }

    fn rows(&self) -> Option<u32> {
        self.projection.rows(self.panel.state())
    }

    fn hover_hour(&self) -> Option<i32> {
        self.projection.hover(self.panel.model()?, self.panel.state())
    }

    fn hover_read(&mut self, hour: i32, read: Result<&Content, widget_core::value::Reason>) {
        let read = match read {
            Ok(content) => {
                let options = self.placement.options.unranked();
                let projection = &mut self.projection;
                let (model, done) = project_with(self.placement.view, &options, (&self.reads, &self.beside), (&self.window_reads, &self.window_beside), projection.steps(), content, hour, |options, content, beside, hour| projection.project(options, content, beside, hour));
                self.work = self.work.plus(done);
                match model {
                    Ok(model) => Ok(model),
                    Err(_) => return,
                }
            }
            Err(why) => Err(why),
        };
        if let Some(state) = self.projection.exact(self.panel.state(), hour, read) {
            self.panel.set_state(state);
        }
    }

    fn exact(&self, hour: i32, next: Option<i32>) -> Option<crate::page::Outstanding> {
        use crate::page::Outstanding;
        if self.decision.as_ref().is_none_or(|decision| decision.hour != hour) {
            return Some(Outstanding::Picture(hour));
        }
        match self.panel.body() {
            Body::Picture => match next.filter(|_| !self.projection.steps()) {
                Some(next) if self.lookahead != Some(next) => Some(self.next_failed.clone().map_or(Outstanding::NextPose(next), Outstanding::Failed)),
                _ => None,
            },
            Body::Failed { failure, .. } => Some(Outstanding::Failed(failure.reason.clone().unwrap_or_else(|| failure.detail.clone()))),
            Body::Waiting | Body::Loading { .. } | Body::Held { .. } => Some(Outstanding::Picture(hour)),
            _ => self.failed.clone().map(Outstanding::Failed),
        }
    }

    #[cfg(test)]
    fn shows(&self) -> Option<(Content, i32)> {
        self.drawn.as_ref().map(|(c, h, _)| (c.clone(), *h))
    }

    fn panel(&self) -> &dyn Any {
        &self.panel
    }
}
