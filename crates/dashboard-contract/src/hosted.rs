use std::any::Any;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use scene_marks::{Fades, Key, Point, Rect};
use views::{Options, Side, View, WindowSide};
use widget_core::frame::Changing;
use widget_core::panel::PanelView;
use widget_core::{Body, Button, CountryChip, Ctx, Intent, Mods, Nav, Tooltip, ViewSwitch};

use crate::core::{Content, Decision, Reading, SourceId, TimeBind};

pub type Spawn = Arc<dyn Fn(Box<dyn FnOnce() + Send>) + Send + Sync>;

pub type Carried = Box<dyn Any + Send>;

pub type Measure = Arc<dyn Fn(&mut dyn FnMut(&Ctx<'_>)) + Send + Sync>;

pub type Detached<M> = Arc<dyn Fn(&Options, &Content, &views::Beside<'_>, i32) -> Result<(M, Option<Carried>), views::Blocked> + Send + Sync>;
pub const UNSIDED: &str = "A read beside this view's first read has not answered yet.";

static PROJECTORS: OnceLock<Mutex<Vec<Weak<rayon::ThreadPool>>>> = OnceLock::new();

pub fn broadcast_projectors(work: &(dyn Fn() + Sync)) {
    let Some(pools) = PROJECTORS.get() else {
        return;
    };
    let live: Vec<Arc<rayon::ThreadPool>> = {
        let mut guard = pools.lock().unwrap_or_else(PoisonError::into_inner);
        guard.retain(|weak| weak.strong_count() > 0);
        guard.iter().filter_map(Weak::upgrade).collect()
    };
    for pool in live {
        pool.broadcast(|_| work());
    }
}

pub fn spawn_broadcast_projectors(work: fn()) {
    let Some(pools) = PROJECTORS.get() else {
        return;
    };
    let live: Vec<Arc<rayon::ThreadPool>> = {
        let mut guard = pools.lock().unwrap_or_else(PoisonError::into_inner);
        guard.retain(|weak| weak.strong_count() > 0);
        guard.iter().filter_map(Weak::upgrade).collect()
    };
    for pool in live {
        pool.spawn_broadcast(move |_| work());
    }
}

pub fn projector(threads: usize, wake: Arc<dyn Fn() + Send + Sync>) -> std::io::Result<Spawn> {
    let pool = Arc::new(rayon::ThreadPoolBuilder::new().num_threads(threads.max(1)).thread_name(|at| format!("projection {at}")).build().map_err(std::io::Error::other)?);
    PROJECTORS
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(Arc::downgrade(&pool));
    Ok(Arc::new(move |job: Box<dyn FnOnce() + Send>| {
        let wake = Arc::clone(&wake);
        pool.spawn(move || {
            job();
            engine_allocation::collect();
            wake();
        });
    }))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sided {
    pub side: Side,
    pub hour: Option<i32>,
    pub next: Option<(Side, i32)>,
    pub refused: Option<Body>,
}

#[derive(Clone, Debug)]
pub struct WindowSided {
    pub side: WindowSide,
    pub hour: Option<i32>,
    pub refused: Option<Body>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Presentation {
    pub title: Option<String>,
    pub short: Option<String>,
    pub icon: Option<widget_core::Art>,
    pub icon_ink: Option<scene_marks::Color>,
    pub country: Option<CountryChip>,
    pub views: Option<ViewSwitch>,
    pub measure: Option<String>,
    pub measure_flag: Option<widget_core::Art>,
    pub window: Option<String>,
    pub zoom: u16,
    pub editing: bool,
    pub time_static: bool,
    pub footers: bool,
    pub table: Option<widget_models::table::Saved>,
    pub exported: Option<widget_core::Exported>,
    pub expand: Option<widget_core::Expand>,
    pub expand_key: Option<String>,
    pub counted: Option<widget_core::frame::Scope>,
    pub campaign: Option<String>,
    pub root: Vec<String>,
    pub drill: Vec<String>,
    pub folded: Vec<String>,
    pub pane: bool,
    pub over_time: Option<&'static str>,
    pub dated: bool,
    pub room: Option<u32>,
}

impl Presentation {
    pub fn zoom_scale(&self) -> f32 {
        f32::from(self.zoom) / 100.0
    }
}

pub const DETACHED_JOBS: usize = 2;
pub const KEPT_JOBS: usize = 2 * DETACHED_JOBS;
const INLINE_BUDGET_NS: u64 = 400_000;

#[derive(Clone, Copy, Debug)]
pub struct Cost {
    ns: u64,
    hours: i32,
}

impl Cost {
    pub fn measured(held: Option<Cost>, ns: u64, hours: i32) -> Cost {
        let hours = hours.max(1);
        Cost { ns: held.map_or(ns, |held| ns.max(held.over(hours) / 4 * 3)), hours }
    }

    pub fn over(self, hours: i32) -> u64 {
        let scaled = u128::from(self.ns) * u128::from(hours.max(1).unsigned_abs()) / u128::from(self.hours.max(1).unsigned_abs());
        u64::try_from(scaled).unwrap_or(u64::MAX)
    }

    pub fn fits_inline(self, room: u64) -> bool {
        self.ns <= room.min(INLINE_BUDGET_NS)
    }
}

impl Default for Presentation {
    fn default() -> Self {
        Self { title: None, short: None, icon: None, icon_ink: None, country: None, views: None, measure: None, measure_flag: None, window: None, zoom: 100, editing: false, time_static: false, footers: true, table: None, exported: None, expand: None, expand_key: None, counted: None, campaign: None, root: Vec::new(), drill: Vec::new(), folded: Vec::new(), pane: false, over_time: None, dated: false, room: None }
    }
}

#[derive(Clone, Copy)]
pub struct Showing<'a> {
    pub placement: &'a Placement,
    pub presentation: &'a Presentation,
    pub time: TimeBind,
    pub hour: Option<i32>,
    pub answered: bool,
    pub own: &'a Body,
}

impl<'a> Showing<'a> {
    pub fn body(&self) -> &'a Body {
        if self.answered || matches!(self.own, Body::UpdatingAnalytics { .. }) { self.own } else { &Body::Waiting }
    }
}

pub trait Hosted: Send {
    fn placement(&self) -> &Placement;

    fn source(&self) -> SourceId;

    fn place(&mut self, rect: Rect, source: SourceId);

    fn sides(&self) -> &[SourceId];

    fn set_sides(&mut self, sides: Vec<SourceId>);

    fn set_views(&mut self, views: Option<ViewSwitch>);

    fn presentation(&self) -> &Presentation;

    fn say_changes(&mut self, time: TimeBind);

    fn set_changing(&mut self, changing: Vec<Changing>);

    fn set_presentation(&mut self, presentation: Presentation);

    fn showing(&self, time: TimeBind) -> Showing<'_>;

    fn leave(self: Box<Self>, time: TimeBind, now: i32) -> Option<Box<dyn Hosted>>;

    fn follow(&mut self, before: Option<Box<dyn Hosted>>);

    fn succeed(&mut self, old: &dyn Hosted);

    fn clock(&mut self, now: i32);

    fn stand(&mut self);

    fn stands(&self) -> bool;

    fn set_analytics_updating(&mut self, updating: Option<(Option<String>, String)>);

    fn retune(&mut self, options: views::Options);

    fn held(&self) -> Vec<widget_core::HeldOption>;

    fn names_countries(&self) -> bool;

    fn drawn_view(&self) -> Option<widget_core::ViewDrawn>;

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

    fn quiet(&mut self, quiet: bool);

    fn waited_long(&self) -> bool;

    fn awaits(&self) -> Option<i32>;

    fn takes(&self, reading: &Reading) -> bool;

    fn apply(&mut self, decision: Decision) -> bool;

    fn settled(&self, decision: &Decision) -> bool;

    fn rebuild(&mut self, cx: &Ctx<'_>, fades: Fades) -> bool;

    fn pose(&mut self, cx: &Ctx<'_>, clock: widget_core::Clock, fades: Fades) -> bool;

    fn input(&mut self, cx: &Ctx<'_>, input: Input) -> Handled;

    fn shown(&self) -> Option<Shown>;

    fn view(&self) -> &dyn PanelView;

    fn view_mut(&mut self) -> &mut dyn PanelView;

    fn own_view_mut(&mut self) -> &mut dyn PanelView;

    fn own_panel(&self) -> &dyn Any;

    fn tooltip(&self) -> Option<Tooltip>;

    fn wants(&self) -> &[(std::sync::Arc<str>, scene_marks::ArtSize)];

    fn lookahead(&self) -> Option<i32>;

    fn fraction(&self) -> f32;

    fn work(&self) -> Work;

    fn zoom(&self) -> Option<(i32, i32)>;

    fn rows(&self) -> Option<u32>;

    fn hover_hour(&self) -> Option<i32>;

    fn hover_read(&mut self, hour: i32, read: Result<&Content, widget_core::value::Reason>);

    fn exact(&self, hour: i32, next: Option<i32>) -> Option<Outstanding>;

    fn panel(&self) -> &dyn Any;

    fn shows(&self) -> Option<(Content, i32)>;
}

pub trait PanelControls: Sync {
    fn present(&self, panel: &mut dyn Any, current: &Presentation, presentation: &Presentation);
    fn folded(&self, panel: &dyn Any) -> Option<Vec<String>>;
    fn lanes_shown(&self, panel: &dyn Any) -> Option<usize>;
    fn table_menu(&self, panel: &dyn Any) -> Option<widget_models::table::Menu>;
    fn table_saved(&self, panel: &dyn Any) -> Option<widget_models::table::Saved>;
    fn column_resize_cursor(&self, panel: &dyn Any) -> bool;
    fn hovered_table_detail(&self, panel: &dyn Any) -> Option<(Arc<str>, Arc<str>, u64, Option<i32>)>;
    fn chart_stats(&self, panel: &dyn Any) -> Option<(usize, u64)>;
    fn diagnostic(&self, panel: &dyn Any) -> Option<(&'static str, Arc<str>, i32)>;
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

    pub fn plus(self, more: Self) -> Self {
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

pub type HostFactory = fn(Placement, SourceId) -> Box<dyn Hosted>;

static HOST_FACTORY: OnceLock<(HostFactory, &'static dyn PanelControls)> = OnceLock::new();

pub fn register_host(factory: HostFactory, controls: &'static dyn PanelControls) {
    let _ = HOST_FACTORY.set((factory, controls));
}

fn installed() -> &'static (HostFactory, &'static dyn PanelControls) {
    HOST_FACTORY.get().expect("widget host factory was not registered; install the widget families at app startup")
}

pub fn make_host(placement: Placement, source: SourceId) -> Box<dyn Hosted> {
    (installed().0)(placement, source)
}

pub fn controls() -> &'static dyn PanelControls {
    installed().1
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    Move(Point),
    Leave,
    Press(Point, Button),
    Release(Point, Button),
    Wheel { at: Point, delta: Point, step: widget_core::Step },
    Key { nav: Nav, mods: Mods, time_ms: u64 },
    Tab { back: bool },
    Focus(bool),
    Opened(Option<widget_core::FrameControl>),
}

pub struct Placement {
    pub key: u64,
    pub view: &'static View,
    pub options: Options,
    pub rect: Rect,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Handled {
    pub intents: Vec<Intent>,
    pub used: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outstanding {
    Answer(i32),
    Side(i32),
    NextPose(i32),
    Picture(i32),
    Failed(String),
}

pub fn now() -> u64 {
    platform::meter::precise_thread_ns()
}
