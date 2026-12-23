use std::sync::{Arc, OnceLock};

use scene_marks::{Fades, Patch, Rect};
use dataset::{Instance, Shape};
use views::{Options, Scope, Side, View, ViewError, WindowSide};
use widget_core::body::{Action, Pick, Retry};
use widget_core::{Body, Ctx, Intent};

use crate::cadence::Clock;
use crate::core::{Content, Decision, Delivered, Delivery, Engine, Exact, Found, Missing, Pose, Posed, Reading, Request, SourceId, TimeBind, Wanted};
use crate::hosted::{Hosted, Sided, Spawn, WindowSided};
pub use crate::hosted::{Handled, Input, Outstanding, Placement, now};
use crate::live::{At, Question, Refusal, Reply};
use crate::store::Read;
use rayon::iter::{IntoParallelIterator, ParallelIterator};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageFrame {
    pub requests: Vec<Request>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameStats {
    pub requests: usize,
    pub delivered: usize,
    pub models: usize,
    pub rebuilt: usize,
    pub patch_bytes: usize,
    pub restamps: usize,
    pub retimes: u64,
    pub placements_visited: usize,
    pub placements_touched: usize,
    pub projections: u64,
    pub stepped: u64,
    pub rows_projected: u64,
    pub rows_stepped: u64,
    pub rows_labeled: u64,
    pub side_decisions: usize,
    pub due_scans: usize,
    pub refilters: usize,
    pub refilter_moves: usize,
    pub model_ns: u64,
    pub build_ns: u64,
    pub admitted: usize,
    pub deferred: usize,
    pub updated: usize,
}

impl FrameStats {
    pub fn rows_visited(self) -> u64 {
        self.rows_projected + self.rows_stepped + self.rows_labeled
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Participant {
    Read { at: At, next: Option<At>, fraction: f32 },
    Absent { hour: i32, missing: Missing },
}

impl Participant {
    fn sides(self, widget: &dyn Hosted) -> &[SourceId] {
        match self {
            Self::Read { .. } => widget.sides(),
            Self::Absent { .. } => &[],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rejected {
    NotAsked,
    Kind,
    Another { asked: At, answered: At },
    Generation { asked: u64, answered: u64 },
    Late,
    Superseded,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExactState {
    Settled,
    Outstanding(Vec<(u64, Outstanding)>),
    Cancelled,
}

pub(crate) const ONE_SOURCE_TWO_HOURS: &str = "Two widgets of this export frame read one source at different hours";

struct Exactly {
    generation: u64,
    playing: bool,
    participants: Vec<(u64, Participant)>,
    asked: Vec<Question>,
    cancelled: bool,
    conflict: Vec<(u64, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Hovered {
    key: u64,
    hour: i32,
    source: SourceId,
    given: bool,
}

struct HeldSide {
    sided: Sided,
    raw_now: Side,
    raw_next: Option<Side>,
}

pub struct Page {
    exactly: Option<Exactly>,
    hovers: Vec<Hovered>,
    engine: Engine,
    widgets: Vec<Box<dyn Hosted>>,
    times: Vec<TimeBind>,
    due: Vec<(SourceId, Reading)>,
    hidden: std::collections::HashSet<u64>,
    reduced: bool,
    sides: Vec<(SourceId, HeldSide)>,
    window_sides: Vec<(SourceId, WindowSided)>,
    refilter_all: bool,
    budget: u64,
    now: i32,
    stacks: Vec<Vec<usize>>,
    frames: u64,
    pending: Vec<(u64, u64)>,
    snapping: Vec<u64>,
    costs: Vec<(u64, u64)>,
    admitted_at: Vec<(u64, u64)>,
    spawn: Option<Spawn>,
    measure: Option<crate::hosted::Measure>,
    analytics_updating: Option<(Option<String>, String)>,
}

fn back_pick(placement: &Placement, previous: Option<&dyn Hosted>) -> Option<Pick> {
    let pick = placement.options.back_pick()?;
    if let Some(old) = previous
        && std::ptr::eq(old.placement().view, placement.view)
        && let Body::Blocked { ask, .. } = old.view().body()
        && ask.rows.iter().any(|row| row.pick.option == pick.option)
        && let Some(key) = old.placement().options.row(&pick.option)
        && old.placement().options.same_but(&placement.options, &pick.option)
    {
        return Some(Pick::new(&pick.option, key, &pick.label));
    }
    Some(pick)
}

pub fn scope(view: &View, options: &Options, instance: &Instance, rect: Rect) -> Option<Scope> {
    let trailing = view.program.trailing(options)?;
    let px = match instance.descriptor.shape {
        Shape::History | Shape::Log => 0,
        Shape::Series | Shape::Table | Shape::Countries(_) => 1u32 << rect.width().max(1.0).log2().round().clamp(0.0, 30.0) as u32,
    };
    let log = view.program.log().map(|program| views::LogAsk {
        offset: 0,
        limit: views::log::ROWS,
        filter: views::log::asked(&program, view.options, options, &views::Beside::NONE),
        shallow: false,
        feed_kinds: (view.kind == "event-feed").then(|| {
            view.options.iter().map(|spec| spec.name).filter(|&name| views::table::kinds::section(name).is_some() && options.toggle(name)).collect()
        }),
        sift: views::log::sifted(&program, options, &views::Beside::NONE),
    });
    Some(Scope { trailing, px, zoom: None, log })
}

type Sourced = (Instance, Option<Scope>, Vec<Instance>);

fn kept_scope(scope: Scope, zoom: Option<(i32, i32)>, rows: Option<u32>, held: Option<Scope>) -> Scope {
    let held = held.and_then(|held| held.log).map(|ask| (ask.filter, ask.sift));
    let log = scope.log.map(|ask| match held {
        Some((filter, sift)) => {
            let sift = if sift.unranked() == ask.sift.unranked() { sift } else { ask.sift.clone() };
            views::LogAsk { offset: rows.unwrap_or(ask.offset), filter, sift, ..ask }
        }
        None => views::LogAsk { offset: rows.unwrap_or(ask.offset), ..ask },
    });
    Scope { zoom, log, ..scope }
}

fn effective_zoom(time: TimeBind, zoom: Option<(i32, i32)>) -> Option<(i32, i32)> {
    match time {
        TimeBind::Range { from, to } => Some(zoom.map_or((from, to), |(a, z)| (a.max(from), z.min(to)))),
        _ => zoom,
    }
}

fn bound_scope(scope: Scope, time: TimeBind, zoom: Option<(i32, i32)>, rows: Option<u32>, held: Option<Scope>) -> Scope {
    let trailing = match time {
        TimeBind::Campaign | TimeBind::Range { .. } => None,
        TimeBind::Follow | TimeBind::Pin(_) => scope.trailing,
    };
    kept_scope(Scope { trailing, ..scope }, effective_zoom(time, zoom), rows, held)
}

fn sides_bound<'a>(time: TimeBind, starts: &'a [bool], campaigns: &'a [bool]) -> impl Fn(usize) -> TimeBind + 'a {
    move |at| {
        if campaigns.get(at).copied().unwrap_or(false) {
            TimeBind::Campaign
        } else if let TimeBind::Range { from, .. } = time && starts.get(at).copied().unwrap_or(false) {
            TimeBind::Range { from, to: from }
        } else {
            time
        }
    }
}

fn side_scope(instance: &Instance, options: &Options) -> Option<Scope> {
    match instance.descriptor.shape {
        Shape::Table | Shape::Countries(_) | Shape::Series => None,
        Shape::History => Some(Scope { trailing: None, px: 0, zoom: None, log: None }),
        Shape::Log => {
            if instance.descriptor.name == "production.construction-log" {
                let filter = views::log::country(instance.descriptor, "country", options, "country")
                    .filter(|f| !f.values().is_empty());
                let limit = if filter.is_some() { u32::MAX } else { 0 };
                Some(Scope { trailing: None, px: 0, zoom: None, log: Some(views::LogAsk { offset: 0, limit, filter, shallow: true, feed_kinds: None, sift: Default::default() }) })
            } else {
                Some(Scope { trailing: None, px: 0, zoom: None, log: Some(views::LogAsk { offset: 0, limit: u32::MAX, filter: None, shallow: true, feed_kinds: None, sift: Default::default() }) })
            }
        }
    }
}

fn source_of(placement: &Placement) -> Result<Sourced, ViewError> {
    placement.view.hosted()?;
    let mut sources = placement.view.sources(&placement.options)?.into_iter();
    let instance = sources.next().ok_or(ViewError::Dataset("no dataset"))?;
    let scope = scope(placement.view, &placement.options, &instance, placement.rect);
    Ok((instance, scope, sources.collect()))
}

const OUTSIDE: &str = "The hour is outside the recording";
const UNREASONED: &str = "The recording gives no reason";

fn refusal(body: &Body) -> Option<Body> {
    matches!(body, Body::NotOverTime { .. } | Body::NotShown { .. } | Body::NotUpToDate { .. }).then(|| body.clone())
}

fn side(decision: &Decision) -> Option<Sided> {
    let at = Some(decision.hour);
    let without = |why: widget_core::missing::Missing| Some(Sided { side: Side::Without(why), hour: at, next: None, refused: refusal(&decision.body) });
    match &decision.body {
        Body::Picture | Body::Held { .. } => decision.now.as_ref().and_then(Content::table).map(|state| {
            let next = decision.next.as_ref().and_then(Content::table).zip(decision.next_hour).map(|(state, hour)| (Side::Read(Arc::clone(state)), hour));
            Sided { side: Side::Read(Arc::clone(state)), hour: at, next, refused: None }
        }),
        Body::NotRecorded { reason, .. } => without(reason.clone().unwrap_or_else(|| UNREASONED.into())),
        Body::OutsideRecording { .. } => without(OUTSIDE.into()),
        Body::Unavailable { message } => without(message.into()),
        Body::NotOverTime { detail } | Body::NotShown { detail } => without(detail.into()),
        Body::NotUpToDate { reason } => without(reason.into()),
        Body::Failed { failure, .. } => without(failure.reason.as_deref().unwrap_or(&failure.detail).into()),
        _ => None,
    }
}

fn window_side(decision: &Decision) -> Option<WindowSided> {
    let at = Some(decision.hour);
    let without = |why: widget_core::missing::Missing| Some(WindowSided { side: WindowSide::Without(why), hour: at, refused: refusal(&decision.body) });
    match &decision.body {
        Body::Picture | Body::Held { .. } => decision.now.as_ref().and_then(Content::slice).map(|slice| WindowSided { side: WindowSide::Read(slice.clone()), hour: at, refused: None }),
        Body::NotRecorded { reason, .. } => without(reason.clone().unwrap_or_else(|| UNREASONED.into())),
        Body::OutsideRecording { .. } => without(OUTSIDE.into()),
        Body::NotOverTime { detail } | Body::NotShown { detail } => without(detail.into()),
        Body::NotUpToDate { reason } => without(reason.into()),
        Body::Failed { failure, .. } => without(failure.reason.as_deref().unwrap_or(&failure.detail).into()),
        _ => None,
    }
}

static UPDATE_POOL: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();

fn update_pool() -> Option<&'static rayon::ThreadPool> {
    UPDATE_POOL
        .get_or_init(|| {
            let threads = job_priority::usable_processors().saturating_sub(1).clamp(2, 4);
            rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .thread_name(|at| format!("page-update {at}"))
                .start_handler(|_| job_priority::frame_thread())
                .build()
                .ok()
        })
        .as_ref()
}

pub fn broadcast_workers(work: fn()) {
    crate::hosted::broadcast_projectors(&work);
    if let Some(Some(pool)) = UPDATE_POOL.get() {
        pool.broadcast(|_| work());
    }
    crate::retire::run_if_started(work);
}

pub fn spawn_broadcast_workers(work: fn()) {
    crate::hosted::spawn_broadcast_projectors(work);
    if let Some(Some(pool)) = UPDATE_POOL.get() {
        pool.spawn_broadcast(move |_| work());
    }
    crate::retire::spawn_if_started(work);
}

impl Page {
    pub fn new(placements: Vec<Placement>, extent: timeline::Span) -> Result<Self, ViewError> {
        let mut engine = Engine::new();
        engine.set_extent(extent);
        let mut page = Self { exactly: None, hovers: Vec::new(), engine, widgets: Vec::new(), times: Vec::new(), due: Vec::new(), hidden: std::collections::HashSet::new(), reduced: false, sides: Vec::new(), window_sides: Vec::new(), refilter_all: true, budget: u64::MAX, now: 0, stacks: Vec::new(), frames: 0, pending: Vec::new(), snapping: Vec::new(), costs: Vec::new(), admitted_at: Vec::new(), spawn: None, measure: None, analytics_updating: None };
        page.arrange(placements)?;
        Ok(page)
    }

    pub fn arrange(&mut self, placements: Vec<Placement>) -> Result<(), ViewError> {
        let sources = placements.iter().map(source_of).collect::<Result<Vec<_>, _>>()?;
        let old_times = std::mem::take(&mut self.times);
        self.stacks.clear();
        let mut old: Vec<Option<(Box<dyn Hosted>, TimeBind)>> = std::mem::take(&mut self.widgets).into_iter().zip(old_times).map(Some).collect();
        for (placement, (instance, scope, beside)) in placements.into_iter().zip(sources) {
            let same = old.iter_mut().find(|w| w.as_ref().is_some_and(|(w, _)| w.placement().key == placement.key)).and_then(Option::take);
            let switched = |w: &Box<dyn Hosted>| w.placement().view.kind == placement.view.kind && w.placement().view.view != placement.view.view;
            let carried = same.as_ref().filter(|(w, _)| switched(w)).map(|(w, _)| w.drilling()).filter(|d| !d.is_rooted() && !d.steps.is_empty());
            let back = back_pick(&placement, same.as_ref().map(|(w, _)| w.as_ref()));
            let (kept, left) = match same {
                Some((w, time)) if std::ptr::eq(w.placement().view, placement.view) && w.placement().options.same_but(&placement.options, widget_core::legend_toggle::OPTION) && !w.stands() => (Some((w, time)), None),
                Some((w, time)) if w.placement().view.kind == placement.view.kind => (None, w.leave(time, self.now)),
                _ => (None, None),
            };
            let (mut widget, time) = match kept {
                Some((mut widget, time)) => {
                    if widget.placement().options != placement.options {
                        widget.retune(placement.options.clone());
                    }
                    let zoom = widget.zoom();
                    let rows = widget.rows();
                    let held = self.engine.scope(widget.source());
                    let source = self.engine.source_bound(instance, scope.map(|s| bound_scope(s, time, zoom, rows, held)), time);
                    let moved = source != widget.source();
                    widget.place(placement.rect, source);
                    if let Some(reading) = self.engine.held(source).filter(|_| moved && !self.hidden.contains(&placement.key)) {
                        widget.offer(reading);
                    }
                    (widget, time)
                }
                None => {
                    let time = TimeBind::Follow;
                    let source = self.engine.source_bound(instance, scope, time);
                    let hidden = self.hidden.contains(&placement.key);
                    let mut widget = self.host(placement, source);
                    widget.own_view_mut().set_back_pick(back);
                    widget.follow(left);
                    if let Some(drilling) = carried {
                        widget.set_drilling(drilling);
                    }
                    if let Some(reading) = self.engine.held(source).filter(|_| !hidden) {
                        widget.offer(reading);
                    }
                    (widget, time)
                }
            };
            let (starts, campaigns) = (widget.placement().view.starts(), widget.placement().view.campaigns());
            let side_options = &widget.placement().options;
            let bind = sides_bound(time, &starts, &campaigns);
            let sides: Vec<SourceId> = beside
                .into_iter()
                .enumerate()
                .map(|(at, instance)| {
                    let scope = side_scope(&instance, side_options);
                    self.engine.source_bound(instance, scope, bind(at))
                })
                .collect();
            widget.set_sides(sides);
            self.widgets.push(widget);
            self.times.push(time);
        }
        let keys: Vec<u64> = self.widgets.iter().map(|w| w.placement().key).collect();
        self.hidden.retain(|key| keys.contains(key));
        self.pending.retain(|(key, _)| keys.contains(key));
        self.costs.retain(|(key, _)| keys.contains(key));
        self.admitted_at.retain(|(key, _)| keys.contains(key));
        self.refilter_all = true;
        self.settle();
        Ok(())
    }

    fn settle(&mut self) {
        let unseen: Vec<SourceId> = self.engine.live().filter(|&source| !self.widgets.iter().any(|w| w.source() == source || w.sides().contains(&source)) && !self.hovers.iter().any(|h| h.source == source)).collect();
        for source in unseen {
            self.engine.release(source);
        }
        let engine = &self.engine;
        self.due.retain(|(source, _)| engine.is_live(*source));
        self.hush();
    }

    pub fn place(&mut self, widget: usize, rect: Rect) {
        let source = self.widgets[widget].source();
        let placement = self.widgets[widget].placement();
        let time = self.times[widget];
        let zoom = self.widgets[widget].zoom();
        let rows = self.widgets[widget].rows();
        let scope = scope(placement.view, &placement.options, self.engine.instance(source), rect).map(|s| bound_scope(s, time, zoom, rows, self.engine.scope(source)));
        self.resource(widget, rect, scope);
    }

    fn resource(&mut self, widget: usize, rect: Rect, scope: Option<Scope>) {
        let source = self.widgets[widget].source();
        let time = self.times[widget];
        if scope == self.engine.scope(source) {
            self.widgets[widget].place(rect, source);
            return;
        }
        let instance = self.engine.instance(source).clone();
        let moved = self.engine.source_bound(instance, scope, time);
        self.widgets[widget].place(rect, moved);
        let shown = !self.hidden.contains(&self.widgets[widget].placement().key);
        if let Some(reading) = self.engine.held(moved).filter(|_| shown) {
            self.widgets[widget].offer(reading);
        }
        self.refilter_all = true;
        self.settle();
    }

    pub fn set_time(&mut self, widget: usize, time: TimeBind) {
        if self.times[widget] == time {
            return;
        }
        let old_time = std::mem::replace(&mut self.times[widget], time);
        let old_source = self.widgets[widget].source();
        let instance = self.engine.instance(old_source).clone();
        let rect = self.widgets[widget].placement().rect;
        let zoom = self.widgets[widget].zoom();
        let rows = self.widgets[widget].rows();
        let placement = self.widgets[widget].placement();
        let scope = scope(placement.view, &placement.options, &instance, rect).map(|s| bound_scope(s, time, zoom, rows, self.engine.scope(old_source)));
        let next_source = self.engine.source_bound(instance, scope, time);
        let side_instances: Vec<Instance> = self.widgets[widget].sides().iter().map(|&s| self.engine.instance(s).clone()).collect();
        let (starts, campaigns) = (self.widgets[widget].placement().view.starts(), self.widgets[widget].placement().view.campaigns());
        let side_options = self.widgets[widget].placement().options.clone();
        let bind = sides_bound(time, &starts, &campaigns);
        let next_sides: Vec<SourceId> = side_instances
            .into_iter()
            .enumerate()
            .map(|(at, inst)| {
                let scope = side_scope(&inst, &side_options);
                self.engine.source_bound(inst, scope, bind(at))
            })
            .collect();
        let mut next = self.host_again(widget, next_source, next_sides);
        if let Some(reading) = self.engine.held(next_source).filter(|_| !self.hidden.contains(&next.placement().key)) {
            next.offer(reading);
        }
        self.succeed(widget, next, old_time);
        self.refilter_all = true;
        self.settle();
    }

    fn host(&self, placement: Placement, source: SourceId) -> Box<dyn Hosted> {
        let mut widget = crate::hosted::make_host(placement, source);
        widget.set_spawn(self.spawn.clone());
        widget.set_measure(self.measure.clone());
        widget.set_analytics_updating(self.analytics_updating.clone());
        widget
    }

    fn host_again(&self, widget: usize, source: SourceId, sides: Vec<SourceId>) -> Box<dyn Hosted> {
        let old = &*self.widgets[widget];
        let &Placement { key, view, ref options, rect } = old.placement();
        let mut next = self.host(Placement { key, view, options: options.clone(), rect }, source);
        next.set_presentation(old.presentation().clone());
        next.succeed(old);
        next.set_sides(sides);
        next
    }

    fn succeed(&mut self, widget: usize, next: Box<dyn Hosted>, time: TimeBind) {
        let left = std::mem::replace(&mut self.widgets[widget], next).leave(time, self.now);
        self.widgets[widget].follow(left);
    }

    pub fn stand(&mut self, widget: usize) {
        let old = &self.widgets[widget];
        if old.stands() {
            return;
        }
        let mut next = self.host_again(widget, old.source(), old.sides().to_vec());
        next.stand();
        self.succeed(widget, next, self.times[widget]);
    }

    pub fn set_stacks(&mut self, stacks: Vec<Vec<usize>>) {
        for (at, widget) in self.widgets.iter_mut().enumerate() {
            if !stacks.iter().flatten().any(|held| *held == at) {
                widget.release(true);
            }
        }
        self.stacks = stacks;
    }

    fn answered_together(&self, stack: &[usize]) -> bool {
        stack.iter().all(|&at| self.widgets[at].whole())
    }

    pub fn showing(&self, widget: usize) -> crate::hosted::Showing<'_> {
        self.widgets[widget].showing(self.times[widget])
    }

    pub fn time(&self, widget: usize) -> TimeBind {
        self.times[widget]
    }

    pub fn set_views(&mut self, widget: usize, views: Option<widget_core::ViewSwitch>) {
        self.widgets[widget].set_views(views);
    }

    pub fn set_offering(&mut self, widget: usize, offering: bool) {
        self.widgets[widget].own_view_mut().set_offering(offering);
        self.widgets[widget].view_mut().set_offering(offering);
    }

    pub fn set_presentation(&mut self, widget: usize, presentation: crate::hosted::Presentation) {
        self.widgets[widget].set_presentation(presentation);
    }

    pub fn activate(&mut self, widget: usize, cx: &Ctx<'_>, key: scene_marks::Key) -> Vec<Intent> {
        let intents = self.widgets[widget].activate(cx, key);
        if intents.contains(&Intent::State(Action::Retry(Retry::Local))) {
            self.retry(widget);
        }
        intents
    }

    pub fn show(&mut self, widget: usize, shown: bool) {
        if self.set_shown(widget, shown) {
            self.hush();
        }
    }

    pub fn show_batch(&mut self, updates: impl IntoIterator<Item = (usize, bool)>) {
        let mut changed = false;
        for (widget, shown) in updates {
            changed |= self.set_shown(widget, shown);
        }
        if changed {
            self.hush();
        }
    }

    fn set_shown(&mut self, widget: usize, shown: bool) -> bool {
        let key = self.widgets[widget].placement().key;
        let was = !self.hidden.contains(&key);
        if shown == was {
            return false;
        }
        if shown {
            self.hidden.remove(&key);
            if let Some(reading) = self.engine.held(self.widgets[widget].source()) {
                self.widgets[widget].offer(reading);
            }
        } else {
            self.hidden.insert(key);
        }
        self.refilter_all = true;
        true
    }

    fn hush(&mut self) {
        let mut heard = std::collections::HashSet::with_capacity(self.widgets.len());
        for widget in &self.widgets {
            if !self.hidden.contains(&widget.placement().key) {
                heard.insert(widget.source());
                heard.extend(widget.sides().iter().copied());
            }
        }
        for hover in &self.hovers {
            if !hover.given {
                heard.insert(hover.source);
            }
        }
        let live: Vec<SourceId> = self.engine.live().collect();
        for source in live {
            self.engine.quiet(source, !heard.contains(&source));
        }
    }

    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    pub fn len(&self) -> usize {
        self.widgets.len()
    }

    pub fn is_empty(&self) -> bool {
        self.widgets.is_empty()
    }

    pub fn rect(&self, widget: usize) -> Rect {
        self.widgets[widget].placement().rect
    }

    pub fn hosted(&self, widget: usize) -> &dyn Hosted {
        &*self.widgets[widget]
    }

    pub fn hosted_mut(&mut self, widget: usize) -> &mut dyn Hosted {
        &mut *self.widgets[widget]
    }

    pub fn quiet(&mut self, widget: usize, quiet: bool) {
        self.widgets[widget].quiet(quiet);
    }

    pub fn probe(&mut self, widget: usize, probe: &Ctx<'_>, live: &Ctx<'_>) -> Option<Vec<scene_marks::Painted>> {
        Some(self.widgets.get_mut(widget)?.view_mut().probe(probe, live))
    }

    pub fn due(&self) -> Option<f32> {
        let handing_over = self.stacks.iter().any(|stack| self.answered_together(stack) && stack.iter().any(|&at| !self.showing(at).answered));
        self.widgets.iter().filter(|w| !self.hidden.contains(&w.placement().key)).filter_map(|w| w.view().due()).chain(handing_over.then_some(0.0)).reduce(f32::min)
    }

    pub fn scrolling(&self) -> bool {
        self.widgets.iter().any(|w| !self.hidden.contains(&w.placement().key) && w.view().scrolling())
    }

    pub fn beside_of(&self, widget: usize, dataset: &dataset::Descriptor) -> Option<(&Side, Option<i32>)> {
        let hosted = &self.widgets[widget];
        let at = hosted.placement().view.sides().iter().position(|read| read.dataset.name == dataset.name)?;
        let source = *hosted.sides().get(at)?;
        self.held_side(source).map(|sided| (&sided.side, sided.hour))
    }


    pub fn lookahead(&self, widget: usize) -> Option<i32> {
        self.widgets[widget].lookahead()
    }

    pub fn fraction(&self, widget: usize) -> f32 {
        self.widgets[widget].fraction()
    }

    pub fn frame(&mut self, clock: &Clock) -> PageFrame {
        self.now = clock.position.floor() as i32;
        let frame = self.engine.frame(clock);
        self.due.extend(frame.due);
        PageFrame { requests: frame.requests }
    }

    pub fn wanted(&self) -> Wanted {
        self.engine.wanted()
    }

    pub fn requests(&mut self, clock: &Clock) -> Vec<Request> {
        self.frame(clock).requests
    }

    pub fn skipped(&mut self, request: &Request) -> bool {
        self.engine.skipped(request)
    }

    pub fn deliver(&mut self, delivery: Delivery) -> bool {
        let source = delivery.request.source;
        match self.engine.deliver(delivery) {
            Delivered::Taken(due) => {
                self.due.extend(due.into_iter().map(|r| (source, r)));
                true
            }
            Delivered::Dropped => false,
        }
    }

    pub fn retry(&mut self, widget: usize) -> bool {
        self.engine.retry(self.widgets[widget].source())
    }

    pub fn set_analytics_updating(&mut self, updating: Option<(Option<String>, String)>) {
        if self.analytics_updating == updating {
            return;
        }
        self.analytics_updating = updating.clone();
        for widget in &mut self.widgets {
            widget.set_analytics_updating(updating.clone());
        }
    }

    pub fn renew(&mut self) {
        self.engine.renew();
        crate::retire::drop_bg(std::mem::take(&mut self.due));
        for hovered in &mut self.hovers {
            hovered.given = false;
        }
    }

    pub fn retry_not_up_to_date(&mut self) -> bool {
        self.retry_not_up_to_date_matching(|_| true)
    }

    pub fn retry_not_up_to_date_matching(&mut self, mut matches: impl FnMut(&dataset::Instance) -> bool) -> bool {
        let sources: Vec<SourceId> = self
            .sources()
            .filter_map(|(source, instance)| matches(instance).then_some(source))
            .collect();
        let mut cleared = false;
        for source in sources {
            cleared |= self.engine.retry_not_up_to_date(source);
        }
        cleared
    }

    pub fn input(&mut self, widget: usize, cx: &Ctx<'_>, input: Input) -> Handled {
        let handled = self.widgets[widget].input(cx, input);
        if handled.intents.contains(&Intent::State(Action::Retry(Retry::Local))) {
            self.retry(widget);
        }
        let source = self.widgets[widget].source();
        let zoom = effective_zoom(self.times[widget], self.widgets[widget].zoom());
        if let Some(scope) = self.engine.scope(source).filter(|s| s.zoom != zoom && s.px > 0) {
            let rect = self.widgets[widget].placement().rect;
            self.resource(widget, rect, Some(Scope { zoom, ..scope }));
        }
        let (source, rows) = (self.widgets[widget].source(), self.widgets[widget].rows());
        if let Some(scope) = self.engine.scope(source).filter(|s| rows.is_some() && s.log.as_ref().is_some_and(|ask| Some(ask.offset) != rows)) {
            let rect = self.widgets[widget].placement().rect;
            let zoom = scope.zoom;
            self.resource(widget, rect, Some(kept_scope(scope, zoom, rows, None)));
        }
        handled
    }

    pub fn sources(&self) -> impl Iterator<Item = (SourceId, &dataset::Instance)> + '_ {
        self.engine.live().map(|source| (source, self.engine.instance(source)))
    }

    pub fn set_extent(&mut self, extent: timeline::Span) {
        self.engine.set_extent(extent);
    }

    pub fn cancel_pending(&mut self) {
        self.engine.cancel_pending();
    }

    pub fn reset_gpu(&mut self) {
        for widget in &mut self.widgets {
            widget.view_mut().reset_gpu();
        }
    }

    pub fn hosted_reset_gpu(&mut self, index: usize) {
        if let Some(widget) = self.widgets.get_mut(index) {
            widget.view_mut().reset_gpu();
        }
    }

    pub fn set_outside(&mut self, outside: bool) {
        self.engine.set_outside(outside);
    }

    pub fn set_late(&mut self, frames: u64) {
        self.engine.set_late(frames);
    }

    pub fn set_budget(&mut self, ns: u64) {
        self.budget = ns;
    }

    pub fn set_measure(&mut self, measure: Option<crate::hosted::Measure>) {
        for widget in &mut self.widgets {
            widget.set_measure(measure.clone());
        }
        self.measure = measure;
    }

    pub fn set_spawn(&mut self, spawn: Option<Spawn>) {
        for widget in &mut self.widgets {
            widget.set_spawn(spawn.clone());
        }
        self.spawn = spawn;
    }

    pub fn set_reduced(&mut self, reduced: bool) {
        self.reduced = reduced;
    }

    pub fn snap(&mut self) {
        self.snapping = self.widgets.iter().map(|w| w.placement().key).collect();
    }

    pub fn read(&mut self, store: &mut dyn Read, clock: &Clock) -> (usize, usize) {
        let requests = self.requests(clock);
        let mut delivered = 0;
        for request in &requests {
            let delivery = store.read(self.engine.instance(request.source), request);
            delivered += usize::from(self.deliver(delivery));
        }
        (requests.len(), delivered)
    }

    fn held_side(&self, source: SourceId) -> Option<&Sided> {
        self.sides.binary_search_by_key(&source, |(held, _)| *held).ok().map(|at| &self.sides[at].1.sided)
    }

    fn decide_sides(&mut self, playing: bool) -> (usize, Vec<SourceId>) {
        let engine = &self.engine;
        let mut retired_sides: Vec<Side> = Vec::new();
        let mut retired_windows: Vec<WindowSide> = Vec::new();
        let mut retired_decisions: Vec<Decision> = Vec::new();
        let mut retire_side = |side: Side| {
            if playing
                && let Side::Read(ref state) = side
                && Arc::strong_count(state) == 1
            {
                retired_sides.push(side);
            }
        };
        let mut retire_decision = |decision: Decision| {
            let last = |content: Option<&Content>| {
                matches!(content, Some(Content::Table(state)) if Arc::strong_count(state) == 1)
            };
            if playing && (last(decision.now.as_ref()) || last(decision.next.as_ref())) {
                retired_decisions.push(decision);
            }
        };
        self.sides.retain(|(source, _)| engine.is_live(*source));
        self.window_sides.retain(|(source, _)| engine.is_live(*source));
        let mut wanted: Vec<SourceId> = self.widgets.iter().filter(|w| !self.hidden.contains(&w.placement().key)).flat_map(|w| w.sides().iter().copied()).collect();
        wanted.sort_unstable();
        wanted.dedup();
        let mut changed = Vec::new();
        for &source in &wanted {
            let is_window = matches!(self.engine.instance(source).descriptor.shape, Shape::Log | Shape::History);
            let decision = self.engine.decide(source, playing);
            if is_window {
                let maybe_side = window_side(&decision);
                retire_decision(decision);
                let Some(side) = maybe_side else { continue };
                match self.window_sides.binary_search_by_key(&source, |(held, _)| *held) {
                    Ok(at) if self.window_sides[at].1.side.same(&side.side) => {
                        self.window_sides[at].1.hour = side.hour;
                        if playing {
                            retired_windows.push(side.side);
                        }
                    }
                    Ok(at) => {
                        let old = std::mem::replace(&mut self.window_sides[at].1, side);
                        if playing {
                            retired_windows.push(old.side);
                        }
                        changed.push(source);
                    }
                    Err(at) => {
                        self.window_sides.insert(at, (source, side));
                        changed.push(source);
                    }
                }
                continue;
            }
            let maybe_incoming = side(&decision);
            retire_decision(decision);
            let Some(mut incoming) = maybe_incoming else { continue };
            let raw_now = incoming.side.clone();
            let raw_next = incoming.next.as_ref().map(|(next, _)| next.clone());
            match self.sides.binary_search_by_key(&source, |(held, _)| *held) {
                Ok(at) => {
                    let entry = &mut self.sides[at].1;
                    let same = |a: &Side, b: &Side| if playing { a.same_ptr(b) } else { a.same(b) };
                    let now_same = if entry.raw_now.same_ptr(&incoming.side) {
                        retire_side(incoming.side);
                        true
                    } else if entry.raw_next.as_ref().is_some_and(|raw| raw.same_ptr(&incoming.side)) {
                        match entry.sided.next.as_ref() {
                            Some((canon_next, _)) if entry.sided.side.same_ptr(canon_next) => {
                                retire_side(incoming.side);
                                true
                            }
                            Some((canon_next, _)) => {
                                retire_side(std::mem::replace(&mut entry.sided.side, canon_next.clone()));
                                retire_side(incoming.side);
                                false
                            }
                            None => {
                                if same(&entry.sided.side, &incoming.side) {
                                    retire_side(incoming.side);
                                    true
                                } else {
                                    retire_side(std::mem::replace(&mut entry.sided.side, incoming.side));
                                    false
                                }
                            }
                        }
                    } else if same(&entry.sided.side, &incoming.side) {
                        retire_side(incoming.side);
                        true
                    } else {
                        retire_side(std::mem::replace(&mut entry.sided.side, incoming.side));
                        false
                    };
                    if !now_same {
                        changed.push(source);
                    }
                    retire_side(std::mem::replace(&mut entry.raw_now, raw_now));
                    entry.sided.hour = incoming.hour;
                    entry.sided.refused = incoming.refused;
                    let canonical_next = match incoming.next {
                        None => None,
                        Some((next_side, next_hour)) => {
                            let resolved = if entry.raw_next.as_ref().is_some_and(|raw| raw.same_ptr(&next_side)) {
                                match entry.sided.next.as_ref() {
                                    Some((prev, _)) => {
                                        retire_side(next_side);
                                        prev.clone()
                                    }
                                    None => next_side,
                                }
                            } else if entry.raw_now.same_ptr(&next_side) || same(&entry.sided.side, &next_side) {
                                retire_side(next_side);
                                entry.sided.side.clone()
                            } else if let Some((prev, _)) = entry.sided.next.as_ref().filter(|(prev, _)| same(prev, &next_side)) {
                                retire_side(next_side);
                                prev.clone()
                            } else {
                                next_side
                            };
                            Some((resolved, next_hour))
                        }
                    };
                    if let Some((old_next, _)) = std::mem::replace(&mut entry.sided.next, canonical_next) {
                        retire_side(old_next);
                    }
                    if let Some(old_raw_next) = std::mem::replace(&mut entry.raw_next, raw_next) {
                        retire_side(old_raw_next);
                    }
                }
                Err(at) => {
                    if let Some((next_side, _)) = incoming.next.as_mut()
                        && if playing { incoming.side.same_ptr(next_side) } else { incoming.side.same(next_side) }
                    {
                        retire_side(std::mem::replace(next_side, incoming.side.clone()));
                    }
                    self.sides.insert(at, (source, HeldSide { sided: incoming, raw_now, raw_next }));
                    changed.push(source);
                }
            }
        }
        if !retired_sides.is_empty() || !retired_windows.is_empty() || !retired_decisions.is_empty() {
            crate::retire::drop_bg((retired_sides, retired_windows, retired_decisions));
        }
        (wanted.len(), changed)
    }

    fn refilter(&mut self, changed: &[SourceId]) -> (usize, usize) {
        let all = std::mem::take(&mut self.refilter_all);
        let mut checked = 0usize;
        let mut moved = Vec::new();
        let mut side_moved: Vec<(usize, usize, Scope)> = Vec::new();
        for (i, widget) in self.widgets.iter().enumerate().filter(|(_, w)| !self.hidden.contains(&w.placement().key)) {
            let placement = widget.placement();
            let side_changed = all || widget.sides().iter().any(|source| changed.binary_search(source).is_ok());
            if !side_changed {
                continue;
            }
            let has_log_program = placement.view.program.log().is_some();
            let has_construction_side = widget.sides().iter().any(|source| self.engine.instance(*source).descriptor.name == "production.construction-log");
            if !has_log_program && !has_construction_side {
                continue;
            }
            let (reads, sides): (Vec<views::Read>, Vec<Side>) = placement.view.sides().into_iter().zip(widget.sides()).filter_map(|(read, source)| self.held_side(*source).map(|sided| (read, sided.side.clone()))).unzip();
            let beside = views::Beside::new(&reads, &sides);
            if let Some(program) = placement.view.program.log()
                && let Some(scope) = self.engine.scope(widget.source())
            {
                checked += 1;
                let wanted = views::log::asked(&program, placement.view.options, &placement.options, &beside);
                let sift = views::log::sifted(&program, &placement.options, &beside);
                if scope.log.as_ref().is_some_and(|ask| ask.filter != wanted || ask.sift != sift) {
                    moved.push((i, Scope { log: scope.log.map(|ask| views::LogAsk { offset: 0, filter: wanted, sift, ..ask }), ..scope }));
                }
            }
            if has_construction_side {
                for (side_idx, &source) in widget.sides().iter().enumerate() {
                    let desc = self.engine.instance(source).descriptor;
                    if desc.name != "production.construction-log" {
                        continue;
                    }
                    let Some(scope) = self.engine.scope(source) else { continue };
                    checked += 1;
                    let wanted_filter = views::log::country(desc, "country", &placement.options, "country")
                        .filter(|f| !f.values().is_empty())
                        .or_else(|| {
                            let tag = placement.options.country("country")?;
                            let slots = views::series::Labels::of(&beside).slots(tag);
                            if slots.is_empty() {
                                return None;
                            }
                            let col = views::log::column(desc, "country")?;
                            Some(dataset::log::Filter::new(col, slots))
                        });
                    let wanted_limit = if wanted_filter.is_some() { u32::MAX } else { 0 };
                    if scope.log.as_ref().is_some_and(|ask| ask.filter != wanted_filter || ask.limit != wanted_limit) {
                        side_moved.push((
                            i,
                            side_idx,
                            Scope { log: scope.log.map(|ask| views::LogAsk { offset: 0, limit: wanted_limit, filter: wanted_filter, ..ask }), ..scope },
                        ));
                    }
                }
            }
        }
        let moves = moved.len() + side_moved.len();
        for (widget, scope) in moved {
            let rect = self.widgets[widget].placement().rect;
            self.resource(widget, rect, Some(scope));
        }
        if !side_moved.is_empty() {
            for (widget_idx, side_idx, new_scope) in side_moved {
                let mut sides = self.widgets[widget_idx].sides().to_vec();
                let old_source = sides[side_idx];
                let instance = self.engine.instance(old_source).clone();
                let (starts, campaigns) = (self.widgets[widget_idx].placement().view.starts(), self.widgets[widget_idx].placement().view.campaigns());
                let bind = sides_bound(self.times[widget_idx], &starts, &campaigns)(side_idx);
                sides[side_idx] = self.engine.source_bound(instance, Some(new_scope), bind);
                self.widgets[widget_idx].set_sides(sides);
            }
            self.settle();
        }
        (checked, moves)
    }

    pub fn update(&mut self, cx: &Ctx<'_>, clock: &Clock, dt: f32, fades: Fades, out: impl FnMut(usize, Patch)) -> FrameStats {
        self.update_admitting(cx, clock, dt, fades, |_| true, out)
    }

    pub(crate) fn update_admitting(&mut self, cx: &Ctx<'_>, clock: &Clock, dt: f32, fades: Fades, admit: impl Fn(usize) -> bool, out: impl FnMut(usize, Patch)) -> FrameStats {
        let motion = self.motion(clock);
        let budget = self.budget;
        self.update_with(cx, motion, dt, admit, out, |tasks, due, began| budgeted(tasks, budget, began, |task| task.run(cx, fades, due), |task| task.defer(cx)))
    }

    pub fn update_on(&mut self, cx: &Ctx<'_>, pool: Pool<'_>, clock: &Clock, dt: f32, fades: Fades, admit: impl Fn(usize) -> bool, mut out: impl FnMut(usize, Patch)) -> FrameStats {
        self.update_in_pool(cx, pool, clock, dt, fades, &admit, &mut out)
    }

    fn update_in_pool(&mut self, cx: &Ctx<'_>, pool: Pool<'_>, clock: &Clock, dt: f32, fades: Fades, admit: &dyn Fn(usize) -> bool, out: &mut dyn FnMut(usize, Patch)) -> FrameStats {
        let Ctx { tokens, styles, revision, withheld, header_measure, footer, country_history, collected, family, names, .. } = *cx;
        let look = cx.text.look;
        let Pool { text, art } = pool;
        let check_cx = Ctx { art, ..*cx };
        let motion = self.motion(clock);
        let budget = self.budget;
        let playing = clock.playing;
        self.update_with(&check_cx, motion, dt, admit, out, |mut tasks, due, _| {
            let room = if playing { budget } else { u64::MAX };
            let run_one = |task: Task<'_>| {
                let cx = Ctx { tokens, styles, text: widget_core::ctx::Measure::with_look(text, look), art, revision, withheld, header_measure, footer, country_history, collected, family, names };
                task.widget.set_room(room);
                let fades = if task.snap { Fades::NONE } else { fades };
                if task.admitted { task.run(&cx, fades, due) } else { task.defer(&cx) }
            };
            if playing && budget < u64::MAX {
                let lanes = if job_priority::usable_processors() <= 1 { 1 } else { update_pool().map_or(1, |pool| pool.current_num_threads() as u64) };
                admit_within(&mut tasks, budget.saturating_mul(lanes));
            }
            let heavy = tasks.iter().filter(|task| task.heavy && task.admitted).count();
            let restoring = tasks.iter().any(|task| task.restore);
            if tasks.len() <= 1 || (heavy <= 1 && !restoring) || job_priority::usable_processors() <= 1 {
                return tasks.into_iter().map(run_one).collect();
            }
            let done: Vec<Done> = match update_pool() {
                Some(pool) => pool.install(|| tasks.into_par_iter().map(run_one).collect()),
                None => tasks.into_iter().map(run_one).collect(),
            };
            if restoring {
                engine_allocation::collect();
            }
            done
        })
    }

    pub fn exact(&mut self, generation: u64, playing: bool, participants: Vec<(u64, Participant)>) {
        self.exactly = Some(Exactly { generation, playing, participants, asked: Vec::new(), cancelled: false, conflict: Vec::new() });
    }

    pub fn exact_questions(&mut self) -> Vec<Question> {
        let Some(frame) = self.exactly.as_mut() else { return Vec::new() };
        let mut posed: Vec<(SourceId, Posed, Option<(At, Option<At>)>)> = Vec::new();
        frame.conflict.clear();
        for (widget, &time) in self.widgets.iter().zip(&self.times) {
            let key = widget.placement().key;
            let Some((_, participant)) = frame.participants.iter().find(|(at, _)| *at == key) else {
                frame.conflict.push((key, crate::core::UNPOSED.to_owned()));
                continue;
            };
            for source in std::iter::once(widget.source()).chain(participant.sides(widget.as_ref()).iter().copied()) {
                let (pose, ats) = match (*participant, self.engine.independent_hour(source, time)) {
                    (Participant::Read { at, .. }, Some(hour)) => (Posed::At(Pose { hour, next: None, fraction: 0.0 }), Some((At { hour, ..at }, None))),
                    (Participant::Read { at, next, fraction }, None) => (Posed::At(Pose { hour: at.hour, next: next.map(|n| n.hour), fraction }), Some((at, next))),
                    (Participant::Absent { hour, missing }, _) => (Posed::Absent { hour, missing }, None),
                };
                match posed.iter().find(|(held, _, _)| *held == source) {
                    Some((_, held, held_ats)) if *held != pose || *held_ats != ats => frame.conflict.push((key, ONE_SOURCE_TWO_HOURS.to_owned())),
                    Some(_) => {}
                    None => posed.push((source, pose, ats)),
                }
            }
        }
        let poses: Vec<(SourceId, Posed)> = posed.iter().map(|(source, pose, _)| (*source, *pose)).collect();
        let requests = self.engine.exact(&poses, frame.generation);
        let questions: Vec<Question> = requests
            .into_iter()
            .filter_map(|request| {
                let (_, _, ats) = posed.iter().find(|(source, _, _)| *source == request.source)?;
                let (at, next) = (*ats)?;
                let at = if request.hour == at.hour { at } else { next.filter(|next| next.hour == request.hour)? };
                Some(Question { instance: self.engine.instance(request.source).clone(), request, at })
            })
            .collect();
        frame.asked.extend(questions.iter().cloned());
        questions
    }

    pub fn exact_answer(&mut self, question: &Question, reply: Reply) -> Result<(), Rejected> {
        let Some(frame) = self.exactly.as_mut() else { return Err(Rejected::NotAsked) };
        let Some(asked) = frame.asked.iter().position(|held| held == question) else { return Err(Rejected::NotAsked) };
        let found = match reply {
            Reply::Table(Ok(answer)) if question.request.window.is_none() => Ok((answer.at, answer.generation, Found::Reading { shows: answer.at.hour, quality: timeline::Quality::Exact, content: Content::Table(answer.state) })),
            Reply::Window(Ok(answer)) if question.request.window.is_some() => Ok((answer.at, answer.generation, Found::Reading { shows: answer.at.hour, quality: timeline::Quality::Exact, content: Content::Window(answer.slice) })),
            Reply::Table(Ok(_)) | Reply::Window(Ok(_)) => return Err(Rejected::Kind),
            Reply::Table(Err(refusal)) | Reply::Window(Err(refusal)) => Err(refusal),
        };
        let found = match found {
            Ok((answered, generation, found)) => {
                if answered != question.at {
                    return Err(Rejected::Another { asked: question.at, answered });
                }
                if generation != frame.generation {
                    return Err(Rejected::Generation { asked: frame.generation, answered: generation });
                }
                found
            }
            Err(Refusal::Late) => return Err(Rejected::Late),
            Err(Refusal::Superseded) => return Err(Rejected::Superseded),
            Err(Refusal::Cancelled) => {
                frame.cancelled = true;
                frame.asked.remove(asked);
                return Ok(());
            }
            Err(Refusal::Gap(gap)) => {
                frame.asked.remove(asked);
                return if self.engine.absent(&question.request, Missing::Gap { first: gap.first, last: gap.last }) { Ok(()) } else { Err(Rejected::NotAsked) };
            }
            Err(Refusal::Outside { first, last }) => {
                frame.asked.remove(asked);
                return if self.engine.absent(&question.request, Missing::Outside { first, last }) { Ok(()) } else { Err(Rejected::NotAsked) };
            }
            Err(refusal @ (Refusal::Beyond { .. } | Refusal::Refused { .. })) => crate::live::refusal_found(refusal).unwrap_or(Found::Nothing),
        };
        frame.asked.remove(asked);
        if self.deliver(Delivery { request: question.request.clone(), found }) { Ok(()) } else { Err(Rejected::NotAsked) }
    }

    pub fn exact_update(&mut self, cx: &Ctx<'_>, dt: f32, interval: f32, reset: bool, out: impl FnMut(usize, Patch)) -> FrameStats {
        let playing = self.exactly.as_ref().is_some_and(|frame| frame.playing);
        self.update_with(cx, Motion { playing, interval, reset }, dt, |_| true, out, |tasks, due, _| {
            tasks
                .into_iter()
                .map(|task| {
                    task.widget.set_room(u64::MAX);
                    task.run(cx, Fades::NONE, due)
                })
                .collect()
        })
    }

    pub fn exact_state(&self) -> ExactState {
        let Some(frame) = self.exactly.as_ref() else { return ExactState::Outstanding(self.widgets.iter().map(|w| (w.placement().key, Outstanding::Failed(crate::core::UNPOSED.to_owned()))).collect()) };
        if frame.cancelled {
            return ExactState::Cancelled;
        }
        let mut out: Vec<(u64, Outstanding)> = frame.conflict.iter().map(|(key, why)| (*key, Outstanding::Failed(why.clone()))).collect();
        for widget in &self.widgets {
            let key = widget.placement().key;
            let Some((_, participant)) = frame.participants.iter().find(|(at, _)| *at == key) else { continue };
            let (hour, next) = match participant {
                Participant::Read { at, next, .. } => (at.hour, next.map(|n| n.hour)),
                Participant::Absent { hour, .. } => (*hour, None),
            };
            let mut drawn = match self.engine.exactly(widget.source()) {
                Exact::Waiting(hour) => {
                    out.push((key, Outstanding::Answer(hour)));
                    continue;
                }
                Exact::Failed(why) => {
                    out.push((key, Outstanding::Failed(why)));
                    continue;
                }
                Exact::Settled { next } => next,
            };
            let mut sided = true;
            for &side in participant.sides(widget.as_ref()) {
                match self.engine.exactly(side) {
                    Exact::Waiting(hour) => out.push((key, Outstanding::Side(hour))),
                    Exact::Failed(why) => out.push((key, Outstanding::Failed(why))),
                    Exact::Settled { next } => {
                        drawn &= next;
                        continue;
                    }
                }
                sided = false;
            }
            if !sided {
                continue;
            }
            if let Some(outstanding) = widget.exact(hour, next.filter(|_| drawn)) {
                out.push((key, outstanding));
            }
        }
        if out.is_empty() { ExactState::Settled } else { ExactState::Outstanding(out) }
    }

    fn motion(&self, clock: &Clock) -> Motion {
        let interval = match self.engine.cadence() {
            Some(c) if clock.playing && clock.speed > 0.0 => (f64::from(c.stride) / clock.speed) as f32,
            _ => f32::INFINITY,
        };
        Motion { playing: clock.playing, interval, reset: false }
    }

    fn rehover(&mut self) {
        let mut next: Vec<Hovered> = Vec::new();
        for widget in self.widgets.iter().filter(|w| !self.hidden.contains(&w.placement().key)) {
            let Some(hour) = widget.hover_hour() else { continue };
            let key = widget.placement().key;
            if let Some(held) = self.hovers.iter().find(|h| h.key == key && h.hour == hour) {
                next.push(*held);
                continue;
            }
            let Some(scope) = self.engine.scope(widget.source()).filter(|s| s.log.is_none()) else { continue };
            let instance = self.engine.instance(widget.source()).clone();
            let source = self.engine.source_bound(instance, Some(Scope { trailing: None, zoom: Some((hour, hour)), ..scope }), TimeBind::Pin(hour));
            next.push(Hovered { key, hour, source, given: false });
        }
        if next != self.hovers {
            self.hovers = next;
            self.settle();
        }
    }

    fn give_hovers(&mut self) {
        let reason = |why: &str| widget_core::value::Reason::new(why).unwrap_or_else(|_| widget_core::value::Reason::from(UNREASONED));
        for at in 0..self.hovers.len() {
            let hovered = self.hovers[at];
            if hovered.given {
                continue;
            }
            let decision = self.engine.decide(hovered.source, false);
            let read = match (&decision.body, &decision.now) {
                (Body::Picture, Some(content)) => Ok(content.clone()),
                (Body::NotRecorded { reason: Some(why), .. }, _) => Err(reason(why)),
                (Body::NotRecorded { reason: None, span: Some(span) }, _) => Err(reason(&format!("{} \u{b7} {}", widget_core::missing::RECORDING_GAP, widget_core::date::format_hour_span(span.first, span.last)))),
                (Body::NotRecorded { .. }, _) => Err(reason(UNREASONED)),
                (Body::OutsideRecording { .. }, _) => Err(reason(OUTSIDE)),
                (Body::Failed { .. }, _) => {
                    self.hovers[at].given = true;
                    continue;
                }
                _ => continue,
            };
            if let Some(widget) = self.widgets.iter_mut().find(|w| w.placement().key == hovered.key) {
                widget.hover_read(hovered.hour, read.as_ref().map_err(Clone::clone));
            }
            self.hovers[at].given = true;
        }
    }

    fn update_with(&mut self, cx: &Ctx<'_>, motion: Motion, dt: f32, admit: impl Fn(usize) -> bool, mut out: impl FnMut(usize, Patch), build: impl FnOnce(Vec<Task<'_>>, &[(SourceId, Reading)], u64) -> Vec<Done>) -> FrameStats {
        let began = now();
        self.give_hovers();
        self.rehover();
        let mut stats = FrameStats::default();
        let Motion { playing, interval, reset } = motion;
        let mut due = std::mem::take(&mut self.due);
        due.sort_by(|(s, a), (t, b)| s.cmp(t).then_with(|| (b.generation, b.rank()).cmp(&(a.generation, a.rank()))));
        let (side_decisions, changed) = self.decide_sides(playing);
        stats.side_decisions = side_decisions;
        let (refilters, refilter_moves) = self.refilter(&changed);
        stats.refilters = refilters;
        stats.refilter_moves = refilter_moves;
        let frame = self.frames;
        self.frames += 1;
        for stack in &self.stacks {
            if stack.first().is_some_and(|&top| self.widgets[top].bare()) {
                stack.iter().for_each(|&at| self.widgets[at].follow(None));
            }
            let together = self.answered_together(stack);
            for &at in stack {
                self.widgets[at].release(together);
            }
        }
        let mut tasks = Vec::with_capacity(self.widgets.len());
        for (index, widget) in self.widgets.iter_mut().enumerate().filter(|(_, w)| !self.hidden.contains(&w.placement().key)) {
            let source = widget.source();
            widget.clock(self.now);
            for at in 0..widget.sides().len() {
                if let Ok(i) = self.sides.binary_search_by_key(&widget.sides()[at], |(held, _)| *held) {
                    widget.beside(at, self.sides[i].1.sided.clone());
                }
            }
            for at in 0..widget.sides().len() {
                if let Ok(i) = self.window_sides.binary_search_by_key(&widget.sides()[at], |(held, _)| *held) {
                    widget.beside_window(at, self.window_sides[i].1.clone());
                }
            }
            let decision = self.engine.decide(source, playing);
            let key = widget.placement().key;
            let holding = decision.behind || matches!(decision.body, Body::Held { .. });
            let snap = self.snapping.contains(&key) && (holding || !(widget.settled(&decision) && !widget.waiting() && !widget.in_flight()));
            if !snap {
                self.snapping.retain(|held| *held != key);
            }
            let pose = widget_core::Clock { dt, fraction: decision.fraction, interval, playing, reduced: self.reduced, reset: reset || snap };
            let first = due.partition_point(|(s, _)| *s < source);
            let readings = first..first + due[first..].partition_point(|(s, _)| *s == source);
            let side_changed = !changed.is_empty() && widget.sides().iter().any(|s| changed.contains(s));
            let heavy = side_changed
                || widget.in_flight()
                || self.pending.iter().any(|(held, _)| *held == key)
                || due[readings.clone()].iter().any(|(_, reading)| widget.takes(reading))
                || !widget.settled(&decision);
            let since = if heavy { self.pending.iter().find(|(held, _)| *held == key).map_or(frame, |(_, since)| *since) } else { frame };
            let last_admitted = self.admitted_at.iter().find(|(held, _)| *held == key).map_or(0, |(_, at)| *at);
            let estimate = self.costs.iter().find(|(held, _)| *held == key).map_or(0, |(_, cost)| *cost);
            let renewing = std::iter::once(&source).chain(widget.sides()).any(|source| self.engine.is_renewing(*source));
            let admitted = admit(index) && !renewing;
            let restore = admitted && widget.view().scene().mark_count() > 0 && (widget.view().scene().is_unsent() || widget.view().style_stale(cx));
            tasks.push(Task { index, key, widget, decision, readings, pose, admitted, heavy, since, last_admitted, estimate, restore, snap });
        }
        let done = build(tasks, &due, began);
        let mut deferred: Vec<SourceId> = Vec::new();
        for done in done {
            match (done.heavy, done.deferred || done.waiting) {
                (true, true) => {
                    if done.deferred {
                        deferred.push(done.source);
                    }
                    if !self.pending.iter().any(|(key, _)| *key == done.key) {
                        self.pending.push((done.key, done.since));
                    }
                }
                (true, false) => self.pending.retain(|(key, _)| *key != done.key),
                (false, _) => {}
            }
            if done.heavy && !done.deferred {
                let stamped = frame.saturating_add(1);
                match self.admitted_at.iter_mut().find(|(key, _)| *key == done.key) {
                    Some((_, at)) => *at = stamped,
                    None => self.admitted_at.push((done.key, stamped)),
                }
                match self.costs.iter_mut().find(|(key, _)| *key == done.key) {
                    Some((_, cost)) => *cost = done.cost.max(*cost / 4 * 3),
                    None => self.costs.push((done.key, done.cost)),
                }
            }
            stats.deferred += usize::from(done.deferred);
            stats.placements_visited += 1;
            stats.due_scans += done.offered;
            stats.models += usize::from(done.built);
            stats.rebuilt += usize::from(done.rebuilt);
            stats.model_ns += done.model_ns;
            stats.build_ns += done.build_ns;
            stats.restamps += usize::from(done.restamped);
            stats.admitted += usize::from(done.heavy && !done.deferred);
            let bytes = done.patch.bytes();
            stats.patch_bytes += bytes;
            let delta = done.delta;
            stats.projections += delta.projections;
            stats.stepped += delta.stepped;
            stats.retimes += delta.retimed;
            stats.rows_projected += delta.rows_projected;
            stats.rows_stepped += delta.rows_stepped;
            stats.rows_labeled += delta.rows_labeled;
            if delta.applied > 0 || done.rebuilt || done.restamped || bytes > 0 {
                stats.placements_touched += 1;
            }
            if done.built || done.rebuilt || done.restamped || bytes > 0 || delta.applied > 0 || delta.posed > 0 || delta.offers > 0 || delta.projections > 0 || delta.retimed > 0 {
                stats.updated += 1;
            }
            out(done.index, done.patch);
        }
        if !deferred.is_empty() {
            deferred.sort_unstable();
            let mut keep: Vec<(SourceId, Reading)> = Vec::new();
            let mut drop_list = Vec::new();
            for item in due {
                if deferred.binary_search(&item.0).is_ok() && keep.last().is_none_or(|(prev, _)| *prev != item.0) {
                    keep.push(item);
                } else {
                    drop_list.push(item);
                }
            }
            self.due = keep;
            if !drop_list.is_empty() {
                crate::retire::drop_bg(drop_list);
            }
        } else if !due.is_empty() {
            crate::retire::drop_bg(due);
        }
        let shown: Vec<u64> = self.widgets.iter().map(|w| w.placement().key).filter(|key| !self.hidden.contains(key)).collect();
        self.pending.retain(|(key, _)| shown.contains(key));
        self.snapping.retain(|key| self.widgets.iter().any(|w| w.placement().key == *key));
        self.costs.retain(|(key, _)| shown.contains(key));
        self.admitted_at.retain(|(key, _)| shown.contains(key));
        self.engine.presented();
        stats
    }
}

#[derive(Clone, Copy)]
struct Motion {
    playing: bool,
    interval: f32,
    reset: bool,
}

#[derive(Clone, Copy)]
pub struct Pool<'a> {
    pub text: &'a (dyn scene_marks::TextMeasure + Sync),
    pub art: &'a (dyn widget_core::ArtAtlas + Sync),
}

struct Task<'a> {
    index: usize,
    key: u64,
    widget: &'a mut Box<dyn Hosted>,
    decision: Decision,
    readings: std::ops::Range<usize>,
    pose: widget_core::Clock,
    admitted: bool,
    heavy: bool,
    since: u64,
    last_admitted: u64,
    estimate: u64,
    restore: bool,
    snap: bool,
}

struct Done {
    index: usize,
    key: u64,
    source: SourceId,
    since: u64,
    heavy: bool,
    deferred: bool,
    waiting: bool,
    cost: u64,
    patch: Patch,
    offered: usize,
    built: bool,
    rebuilt: bool,
    restamped: bool,
    delta: crate::hosted::Work,
    model_ns: u64,
    build_ns: u64,
}

impl Task<'_> {
    fn run(self, cx: &Ctx<'_>, fades: Fades, due: &[(SourceId, Reading)]) -> Done {
        let Task { index, key, widget, decision, readings, pose, heavy, since, .. } = self;
        let before = widget.work();
        let source = widget.source();
        let t0 = now();
        let offered = readings.len();
        for (_, reading) in &due[readings] {
            widget.offer(reading);
        }
        let built = widget.apply(decision);
        let waiting = widget.waiting();
        let t1 = now();
        let rebuilt = widget.rebuild(cx, fades);
        let t2 = now();
        let restamped = widget.pose(cx, pose, fades);
        let patch = widget.view_mut().patch();
        let cost = now().saturating_sub(t0);
        Done { index, key, source, since, heavy, deferred: false, waiting, cost, patch, offered, built, rebuilt, restamped, delta: widget.work().delta(before), model_ns: t1.saturating_sub(t0), build_ns: t2.saturating_sub(t1) }
    }

    fn defer(self, cx: &Ctx<'_>) -> Done {
        let Task { index, key, widget, pose, heavy, since, restore, .. } = self;
        let before = widget.work();
        let source = widget.source();
        let rebuilt = restore && widget.rebuild(cx, Fades::NONE);
        let restamped = restore && widget.pose(cx, widget_core::Clock { fraction: 0.0, ..pose }, Fades::NONE);
        let patch = if restore { widget.view_mut().patch() } else { Patch::default() };
        Done { index, key, source, since, heavy, deferred: true, waiting: false, cost: 0, patch, offered: 0, built: false, rebuilt, restamped, delta: widget.work().delta(before), model_ns: 0, build_ns: 0 }
    }
}

fn admit_within(tasks: &mut [Task<'_>], room: u64) {
    const MAX_HEAVY_PER_FRAME: usize = 64;
    let mut heavy: Vec<_> = tasks.iter_mut().filter(|task| task.heavy && task.admitted && !task.widget.in_flight()).collect();
    heavy.sort_unstable_by_key(|task| (task.last_admitted, task.since, task.index));
    let mut admitted = 0;
    let mut spent = 0u64;
    for task in heavy {
        let cost = if task.estimate == 0 { 350_000 } else { task.estimate.clamp(60_000, 4_000_000) };
        task.admitted = admitted == 0 || (admitted < MAX_HEAVY_PER_FRAME && spent.saturating_add(cost) <= room);
        if task.admitted {
            spent = spent.saturating_add(cost);
            admitted += 1;
        }
    }
}

fn budgeted<'a>(tasks: Vec<Task<'a>>, budget: u64, began: u64, mut run: impl FnMut(Task<'a>) -> Done, mut defer: impl FnMut(Task<'a>) -> Done) -> Vec<Done> {
    let (light, mut heavy): (Vec<Task<'a>>, Vec<Task<'a>>) = tasks.into_iter().partition(|task| !task.heavy);
    heavy.sort_by_key(|task| (task.since, task.index));
    let room = |task: &mut Task<'a>| task.widget.set_room(budget.saturating_sub(now().saturating_sub(began)));
    let mut out: Vec<Done> = light
        .into_iter()
        .map(|mut task| {
            if task.admitted {
                room(&mut task);
                run(task)
            } else {
                defer(task)
            }
        })
        .collect();
    let mut ran = 0usize;
    let mut full = false;
    for mut task in heavy {
        if task.admitted && task.widget.in_flight() {
            if ran > 0 && now().saturating_sub(began) > budget {
                out.push(defer(task));
            } else {
                room(&mut task);
                out.push(run(task));
            }
            continue;
        }
        full |= ran > 0 && now().saturating_sub(began).saturating_add(task.estimate) > budget;
        if !task.admitted || full {
            out.push(defer(task));
        } else {
            room(&mut task);
            ran += 1;
            out.push(run(task));
        }
    }
    out
}
