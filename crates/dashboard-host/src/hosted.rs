use std::any::Any;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use dashboard_contract::core::{Content, Decision, Reading, SourceId, TimeBind};
use dashboard_contract::hosted::{
    self, Carried, Cost, DETACHED_JOBS, Detached, Handled, Hosted, Input, KEPT_JOBS, Measure, Outstanding, Placement,
    Presentation, Showing, Shown, Sided, Spawn, UNSIDED, WindowSided, Work,
};
use dashboard_contract::retire;
use dataset::State;
use scene_marks::{Fades, Key, Point, Rect};
use views::stamp::Stamp;
use views::{Beside, Blocked, Gain, Options, Side, Slice, Stepping, View, WindowSide};
use widget_core::body::{Action, Subject};
use widget_core::model::Valid;
use widget_core::panel::PanelView;
use widget_core::frame::Changing;
use widget_core::{Body, Ctx, Family, FrameContent, FrameControl, Intent, Panel, TimeChip, Tooltip, ViewSwitch};

pub type Model<P> = Valid<<<P as Projection>::Family as Family>::Model>;

fn playing(decision: &Decision) -> bool {
    matches!(decision.rest, TimeChip::Live { playing: true })
}

type Landed<M> = Arc<Mutex<Option<(Result<(M, Option<Carried>), Blocked>, Work, u64)>>>;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Unmade {
    Pending,
    Refused(Blocked),
}

impl From<Blocked> for Unmade {
    fn from(blocked: Blocked) -> Unmade {
        Unmade::Refused(blocked)
    }
}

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
        self.content.same(content) && self.hour == hour && self.sides.len() == sides.len() && self.sides.iter().zip(sides).all(|(a, b)| a.same_ptr(b))
    }
}

pub trait Projection: 'static {
    type Family: Family<Model: Clone> + 'static;

    fn project(&mut self, options: &Options, content: &Content, beside: &Beside<'_>, hour: i32) -> Result<Model<Self>, Blocked>;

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

    fn step(&mut self, options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Model<Self>, from: i32, gains: &[(i32, Gain)], hour: i32) -> Result<u64, Blocked> {
        let _ = (options, slice, beside, model, from, gains, hour);
        Err(Blocked::not_recorded(NOT_STEPPED))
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

pub fn gain_rows(gains: &[(i32, Gain)]) -> u64 {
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

pub(crate) fn window_rows(slice: &Slice, hour: i32) -> u64 {
    let through = hour.min(slice.through);
    let gains = slice.window.gains(None, through, gain_rows);
    match &slice.window.base {
        views::Base::Series(read) => {
            let closed = read.closed.total_entries();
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

pub const NOT_RESTAMPED: &str = "This family's model is projected again for each hour";
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stepped {
    Done,
    Not,
    Off,
}

const NOT_STEPPED: &str = "This family's model is projected again for each hour, not stepped";
const NOT_A_TABLE: &str = "This view reads a table at each hour, and its source answered a window";
pub const NOT_A_WINDOW: &str = "This view steps through a window, and its source answered a table";


fn same_next(a: &Option<(Side, i32)>, b: &Option<(Side, i32)>) -> bool {
    match (a, b) {
        (Some((a, at)), Some((b, bt))) => at == bt && a.same_ptr(b),
        (None, None) => true,
        _ => false,
    }
}

pub fn table(content: &Content) -> Result<&State, String> {
    content.table().map(|state| &**state).ok_or_else(|| NOT_A_TABLE.to_owned())
}

pub struct At<F: Family>(pub views::PerHour<F::Model>);

impl<F: Family<Model: Clone> + 'static> Projection for At<F> {
    type Family = F;

    fn project(&mut self, options: &Options, content: &Content, beside: &Beside<'_>, hour: i32) -> Result<Valid<F::Model>, Blocked> {
        let state = table(content).map_err(views::not_recorded)?;
        (self.0)(options, state, &dataset::rows::population(state), beside, hour)
    }

    fn detached(&self) -> Option<Detached<Valid<F::Model>>> {
        let program = self.0;
        Some(Arc::new(move |options, content, beside, hour| {
            let state = table(content).map_err(views::not_recorded)?;
            program(options, state, &dataset::rows::population(state), beside, hour).map(|model| (model, None))
        }))
    }
}

pub struct Stamped<F: Family>(pub views::PerHour<F::Model>);

impl<F: Family<Model: Clone + Stamp> + 'static> Projection for Stamped<F> {
    type Family = F;

    fn project(&mut self, options: &Options, content: &Content, beside: &Beside<'_>, hour: i32) -> Result<Valid<F::Model>, Blocked> {
        let state = table(content).map_err(views::not_recorded)?;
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
            let state = table(content).map_err(views::not_recorded)?;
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

    fn project(&mut self, options: &Options, content: &Content, beside: &Beside<'_>, hour: i32) -> Result<Valid<F::Model>, Blocked> {
        let slice = content.slice().ok_or_else(|| NOT_A_WINDOW.to_owned()).map_err(views::not_recorded)?;
        (self.stepping.project)(options, slice, beside, hour)
    }

    fn steps(&self) -> bool {
        true
    }

    fn step(&mut self, options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<F::Model>, from: i32, gains: &[(i32, Gain)], hour: i32) -> Result<u64, Blocked> {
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
            let slice = content.slice().ok_or_else(|| NOT_A_WINDOW.to_owned()).map_err(views::not_recorded)?;
            project(options, slice, beside, hour).map(|model| (model, None))
        }))
    }
}

struct Kept<M> {
    content: Content,
    shows: i32,
    rank: (i32, u8),
    generation: u64,
    model: Option<M>,
}

pub struct Widget<P: Projection> {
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
    campaign_windows: Vec<bool>,
    refused: Vec<Option<(widget_core::missing::Missing, Body)>>,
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
    chip: Option<TimeChip>,
    rest: Option<TimeChip>,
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
    quiet: bool,
    options: Options,
    analytics_updating: Option<(Option<String>, String)>,
    not_up_to_date_reason: Option<String>,
    before: Option<Box<dyn Hosted>>,
    left: Option<(TimeBind, i32)>,
    idle: bool,
    changing: Vec<Changing>,
}

fn worded(spec: &views::OptionSpec, options: &Options) -> Option<String> {
    use views::{OptionKind, OptionValue};
    match (spec.kind.plain(), options.get(spec.name)?) {
        (OptionKind::Measure { choices, .. } | OptionKind::Choice { choices, .. }, OptionValue::Choice(chosen)) => choices.iter().find(|(key, _)| *key == &**chosen).map(|(_, label)| (*label).to_owned()),
        (_, OptionValue::Toggle(on)) => Some(if *on { "On" } else { "Off" }.to_owned()),
        (_, OptionValue::Count(Some(count))) => Some(count.to_string()),
        _ => None,
    }
}

fn time_word(time: TimeBind) -> String {
    match time {
        TimeBind::Follow => TimeChip::Live { playing: false },
        TimeBind::Campaign => TimeChip::Campaign,
        TimeBind::Pin(hour) => TimeChip::Pinned { hour: Some(hour) },
        TimeBind::Range { from, to } => TimeChip::Range { span: Some((from, to)) },
    }
    .label()
}

fn changes(old: &Showing<'_>, next: &Placement, presentation: &Presentation, time: TimeBind, grouping: bool) -> Vec<Changing> {
    let mut changes: Vec<Changing> = Vec::new();
    let mut tell = |control: FrameControl, name: &str, from: Option<String>, to: Option<String>| {
        if !changes.iter().any(|held| held.control == control) {
            let text = match (from, to) {
                (Some(from), Some(to)) if from != to => format!("{from}, changing to {to}"),
                (from, _) => format!("{}, changing", from.as_deref().unwrap_or(name)),
            };
            changes.push(Changing { control, text });
        }
    };
    let (view, shown) = (old.placement.view, old.presentation);
    let country = |presentation: &Presentation| presentation.country.as_ref().map(|chip| chip.label.clone());
    let or_menu = |there: bool, control: FrameControl| if there { control } else { FrameControl::Menu };
    let switched = !std::ptr::eq(view, next.view);
    if switched {
        tell(or_menu(shown.views.is_some(), FrameControl::ViewMenu), view.title, Some(view.label.to_owned()), Some(next.view.label.to_owned()));
    }
    if old.time != time {
        tell(FrameControl::Time, view.title, Some(time_word(old.time)), Some(time_word(time)));
    }
    if grouping && country(shown) != country(presentation) {
        tell(or_menu(shown.country.is_some(), FrameControl::Country), view.title, country(shown), country(presentation));
    }
    let measured = view.measure().or_else(|| view.header_rows().map(|(spec, _)| spec)).map(|spec| spec.name);
    let offered = |spec: &&views::OptionSpec| !switched || next.view.options.iter().any(|other| other.name == spec.name);
    for spec in view.options.iter().filter(offered).filter(|spec| spec.name != widget_core::legend_toggle::OPTION && old.placement.options.get(spec.name) != next.options.get(spec.name)) {
        if [views::common::TOP.name, views::common::COUNTRIES.name, views::common::COUNTRY.name].contains(&spec.name) {
            tell(or_menu(shown.country.is_some(), FrameControl::Country), spec.label, country(shown), country(presentation));
        } else if measured == Some(spec.name) && shown.measure.is_some() {
            tell(FrameControl::Measure, spec.label, shown.measure.clone(), presentation.measure.clone());
        } else {
            tell(FrameControl::Menu, spec.label, worded(spec, &old.placement.options).map(|from| format!("{}: {from}", spec.label)), worded(spec, &next.options));
        }
    }
    changes
}

fn undrilled<T>(before: &mut dyn Hosted, act: impl FnOnce(&mut dyn Hosted) -> T) -> T {
    let drilling = before.drilling();
    let done = act(before);
    if before.drilling() != drilling {
        before.set_drilling(drilling);
    }
    done
}

pub(crate) fn subject(view: &View) -> Subject {
    Subject { subject: view.title.to_lowercase(), things: "rows".into(), loading_label: None, pinned: false }
}

pub(crate) fn frame(view: &View, chip: Option<TimeChip>, presentation: &Presentation) -> FrameContent {
    let time = chip.filter(|_| !presentation.dated).map(|chip| if presentation.time_static { chip.as_static() } else { chip });
    let exported = presentation.exported;
    FrameContent {
        title: presentation.title.clone().unwrap_or_else(|| view.title.to_owned()),
        short: presentation.short.clone().filter(|_| presentation.title.is_none()),
        icon: presentation.icon.clone(),
        icon_ink: presentation.icon_ink,
        summary: None,
        country: presentation.country.clone(),
        views: presentation.views.clone().filter(|_| exported.is_none()),
        time,
        editing: presentation.editing && exported.is_none(),
        measure: presentation.measure.clone(),
        measure_flag: presentation.measure_flag.clone(),
        busy: false,
        window: presentation.window.clone(),
        back: None,
        exported,
        expand: presentation.expand.filter(|_| exported.is_none() && !presentation.editing),
        expand_key: presentation.expand_key.clone(),
        counted: presentation.counted.clone(),
        campaign: presentation.campaign.clone(),
        pane: presentation.pane,
        changing: Vec::new(),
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
    project: impl FnOnce(&Options, &Content, &Beside<'_>, i32) -> Result<M, Blocked>,
) -> (Result<M, Blocked>, Work) {
    let beside = Beside::with_windows(reads, sides, window_reads, windows).for_options(options);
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
) -> Result<Model<P>, Blocked> {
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
    pub fn boxed(projection: P, placement: Placement, source: SourceId) -> Box<dyn Hosted> {
        let size = (placement.rect.width(), placement.rect.height());
        let presentation = Presentation::default();
        let mut panel = Panel::new(frame(placement.view, None, &presentation), subject(placement.view), size);
        panel.set_names(placement.options.names());
        let all_reads = placement.view.sides();
        let (starts, campaigns) = (placement.view.starts(), placement.view.campaigns());
        let mut start_sides = Vec::new();
        let mut campaign_windows = Vec::new();
        let mut reads = Vec::new();
        let mut window_reads = Vec::new();
        let mut side_index = Vec::with_capacity(all_reads.len());
        for read in all_reads {
            if matches!(read.dataset.shape, dataset::Shape::Log | dataset::Shape::History) {
                campaign_windows.push(campaigns.get(side_index.len()).copied().unwrap_or(false));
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
        let beside = vec![Side::Without(UNSIDED.into()); count];
        let window_beside = vec![WindowSide::Without(UNSIDED.into()); wcount];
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
            campaign_windows,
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
            chip: None,
            rest: None,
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
            quiet: false,
            analytics_updating: None,
            not_up_to_date_reason: None,
            before: None,
            left: None,
            idle: false,
            changing: Vec::new(),
        })
    }

    fn shown_body(&self, body: Body) -> Body {
        match body {
            Body::NotUpToDate { reason } => match &self.analytics_updating {
                Some((progress, updating_reason)) => Body::UpdatingAnalytics { progress: progress.clone(), reason: updating_reason.clone(), quiet: self.quiet },
                None => Body::NotUpToDate { reason },
            },
            other => other,
        }
    }

    fn say_reading(&mut self, chip: TimeChip) {
        let loading_label = matches!(chip, TimeChip::Reading { spinner: true, .. }).then(|| chip.label()).filter(|_| !self.quiet);
        self.panel.set_subject(Subject { loading_label, ..self.panel.subject().clone() });
    }

    fn projected(&mut self, ns: u64, content: &Content, hour: i32) {
        let hours = content.slice().map_or(1, |slice| hour.saturating_sub(slice.window.first).saturating_add(1));
        self.projected = Some(Cost::measured(self.projected, ns, hours));
    }

    fn off_frame(&self) -> bool {
        self.spawn.is_some() && self.projection.detached().is_some()
    }

    fn fresh(&mut self, content: &Content, hour: i32, sides: Vec<Side>) -> Result<Model<P>, Unmade> {
        self.fresh_or_off(content, hour, sides, false)
    }

    fn fresh_or_off(&mut self, content: &Content, hour: i32, sides: Vec<Side>, off: bool) -> Result<Model<P>, Unmade> {
        let fits = !off
            && (self.room == u64::MAX
                || (content.slice().is_none()
                    && self.projected.is_some_and(|cost| cost.fits_inline(self.room))));
        let detached = self.spawn.as_ref().filter(|_| !fits).and_then(|spawn| self.projection.detached().map(|detached| (Arc::clone(spawn), detached)));
        let Some((spawn, detached)) = detached else {
            let began = hosted::now();
            let model = project_into(&self.placement, &self.options, &self.reads, &mut self.projection, &mut self.work, content, hour, &sides, &self.window_reads, &self.window_beside);
            self.projected(hosted::now().saturating_sub(began), content, hour);
            return model.map_err(Unmade::Refused);
        };
        if let Some(at) = self.jobs.iter().position(|job| job.is(content, hour, &sides)) {
            let landed = self.jobs[at].landed.lock().unwrap_or_else(PoisonError::into_inner).take();
            return match landed {
                Some((model, work, cost)) => {
                    self.jobs.remove(at);
                    self.projected(cost, content, hour);
                    self.work = self.work.plus(work);
                    model.map_err(Unmade::Refused).map(|(model, carried)| {
                        if let Some(carried) = carried {
                            self.projection.absorb(carried);
                        }
                        model
                    })
                }
                None => Err(Unmade::Pending),
            };
        }
        if self.jobs.iter().filter(|job| !job.landed()).count() >= DETACHED_JOBS {
            return Err(Unmade::Pending);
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
            let began = hosted::now();
            let (model, work) = project_with(view, &options, (&reads, &job_sides), (&window_reads, &windows), steps, &job_content, hour, |options, content, beside, hour| detached(options, content, beside, hour));
            let cost = hosted::now().saturating_sub(began);
            if let (Some((m, panel)), Ok((model, _))) = (&measure, &model) {
                m(&mut |cx| panel.measure(model, cx));
            }
            *job_landed.lock().unwrap_or_else(PoisonError::into_inner) = Some((model, work, cost));
        }));
        self.jobs.push(Job { content: content.clone(), hour, sides, landed, cancel });
        while self.jobs.len() > KEPT_JOBS {
            let Some(oldest) = self.jobs.iter().position(Job::landed) else { break };
            self.jobs.remove(oldest);
        }
        Err(Unmade::Pending)
    }

    fn main(&mut self, content: &Content, hour: i32) -> Result<Model<P>, Unmade> {
        self.main_or_off(content, hour, false)
    }

    fn main_or_off(&mut self, content: &Content, hour: i32, off: bool) -> Result<Model<P>, Unmade> {
        let model = self.fresh_or_off(content, hour, self.beside.clone(), off);
        self.pending |= model.as_ref().err() == Some(&Unmade::Pending);
        model
    }

    fn landed(&self) -> bool {
        self.jobs.iter().any(Job::landed)
    }

    fn input_context<'a>(&self, cx: &Ctx<'a>) -> Ctx<'a> {
        let country_history = self.presentation.over_time.filter(|_| self.panel.drilling().steps.is_empty()).map(|view| (view, views::common::COUNTRIES.name));
        Ctx { country_history, ..*cx }
    }

    fn sync_drill(&mut self) {
        let drilling = self.panel.drilling();
        let sibling = drilling.steps.last().and_then(|step| step.view.as_ref());
        let drilled = sibling.is_none().then(|| views::Drilled { path: drilling.path(), root: drilling.root.len(), label: drilling.label.clone() });
        let options = self.placement.options.drilled(drilled).remembering(&drilling.kept);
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

    fn framed(&self, chip: Option<TimeChip>, updating: bool) -> FrameContent {
        let reading = matches!(chip, Some(TimeChip::Reading { spinner: true, .. })) && self.rest.is_some();
        let mut content = frame(self.placement.view, if reading { self.rest } else { chip }, &self.presentation);
        content.busy = reading || updating;
        content.changing.clone_from(&self.changing);
        content.summary = self.panel.model().and_then(|model| widget_core::model::Model::summary(&**model)).map(str::to_owned);
        let (measure, rows) = self.held_controls();
        if measure {
            content.measure = None;
        }
        if rows {
            content.country = None;
            content.views = None;
        }
        content
    }

    fn held_controls(&self) -> (bool, bool) {
        let held = self.panel.held_options();
        let is_held = |name: &str| held.iter().any(|option| &*option.option == name);
        let measure = self.placement.view.measure().is_some_and(|spec| is_held(spec.name));
        (measure, [views::common::TOP.name, views::common::COUNTRIES.name, views::common::COUNTRY.name].into_iter().any(is_held))
    }

    fn drop_jobs(&mut self) {
        for job in self.jobs.drain(..) {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }

    fn unchanged(&self, decision: &Decision) -> (Body, TimeChip, Option<u64>) {
        (self.panel.body().clone(), self.chip.or(self.panel.frame().time).unwrap_or(decision.chip), None)
    }

    fn unmoved(&self, held: &Decision, next: &Decision) -> bool {
        let reading = matches!(self.chip.or(self.panel.frame().time).map(TimeChip::unwrapped), Some(TimeChip::Reading { .. }));
        held.body == next.body
            && held.chip == next.chip
            && held.rest == next.rest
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
        self.beside_at.iter().zip(&self.start_sides).all(|(at, start)| *start || at.is_none_or(|at| at == hour)) && self.window_at.iter().zip(&self.campaign_windows).all(|(at, campaign)| *campaign || at.is_none_or(|at| at == hour))
    }

    fn ready(&self, content: &Content) -> bool {
        self.beside_at.iter().chain(&self.window_at).all(Option::is_some) && self.projection.ready(&self.options, content, &Beside::with_windows(&self.reads, &self.beside, &self.window_reads, &self.window_beside))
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


    fn side_updating(&self) -> Option<String> {
        self.refused.iter().flatten().find_map(|(_, body)| match body {
            Body::NotUpToDate { reason } => Some(reason.clone()),
            _ => None,
        })
    }

    fn refused_beside(&self, reason: &widget_core::missing::Missing) -> Option<Body> {
        self.refused.iter().flatten().find(|(why, body)| reason.as_str() == why.as_str() && matches!(body, Body::NotShown { .. } | Body::NotOverTime { .. } | Body::NotUpToDate { .. })).map(|(_, body)| body.clone())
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
                Err(Unmade::Pending) => self.unchanged(decision),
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

    fn retire_before(&mut self) {
        if self.before.is_some() && !self.panel.loading() {
            retire::drop_bg(self.before.take());
            self.cut = true;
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
        let began = hosted::now();
        let beside = Beside::with_windows(&self.reads, &self.beside, &self.window_reads, &self.window_beside).for_options(&self.options);
        let projection = &mut self.projection;
        let options = &self.options;
        let work = &mut self.work;
        let stepped = target.gains(from, |gains| {
            let rows = projection.step(options, target, &beside, &mut model, from, gains, hour)?;
            work.rows_stepped += rows;
            Ok::<(), Blocked>(())
        });
        self.stepped = Some(Cost::measured(self.stepped, hosted::now().saturating_sub(began), hours));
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

    fn draw_stepped(&mut self, state: &Content, hour: i32) -> Result<bool, Unmade> {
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
                let unmoved = n.same(state) && self.next_sides(h).is_some_and(|sides| sides.iter().zip(&self.beside).all(|(a, b)| a.same_ptr(b)));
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

    fn draw_landed(&mut self, hour: i32) -> bool {
        let newer = |job: &Job<Model<P>>| job.hour <= hour && self.pictured.is_none_or(|shown| job.hour > shown) && job.landed();
        let Some(at) = self.jobs.iter().enumerate().filter(|(_, job)| newer(job)).max_by_key(|(_, job)| job.hour).map(|(at, _)| at) else { return false };
        let job = self.jobs.remove(at);
        let Some((model, work, cost)) = job.landed.lock().unwrap_or_else(PoisonError::into_inner).take() else { return false };
        self.projected(cost, &job.content, job.hour);
        self.work = self.work.plus(work);
        let Ok((model, carried)) = model else { return false };
        if let Some(carried) = carried {
            self.projection.absorb(carried);
        }
        self.set_model(model, None);
        self.drawn = Some((job.content, job.hour, None));
        self.pictured = Some(job.hour);
        self.work.projected += 1;
        true
    }

    fn set_model(&mut self, model: Model<P>, next: Option<(Model<P>, i32)>) {
        self.lookahead = next.as_ref().map(|(_, hour)| *hour);
        let held = self.held_controls();
        self.panel.set_model(model, next.map(|(m, _)| m));
        if self.held_controls() != held {
            let frame = self.framed(self.panel.frame().time, self.panel.frame().busy);
            self.panel.set_frame(frame);
        }
    }

    fn draw(&mut self, state: &Content, hour: i32, next: Option<(&Content, i32)>) -> Result<bool, Unmade> {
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
                        *nh == hour && nc.same(state) && ns.len() == self.beside.len() && ns.iter().zip(&self.beside).all(|(a, b)| a.same_ptr(b))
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
                let unmoved = self.projection.stamps() && n.same(state) && sides.iter().zip(&self.beside).all(|(a, b)| a.same_ptr(b));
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
                        Err(Unmade::Pending) => {}
                        Err(Unmade::Refused(why)) => self.next_failed = Some(why.to_string()),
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
        if let Some(before) = self.before.as_mut() {
            let source = before.source();
            before.place(rect, source);
        }
    }

    fn showing(&self, time: TimeBind) -> Showing<'_> {
        match self.before.as_ref() {
            Some(before) => Showing { own: self.panel.body(), ..before.showing(time) },
            None => Showing { placement: &self.placement, presentation: &self.presentation, time: self.left.map_or(time, |(time, _)| time), hour: self.pictured, answered: self.left.is_none(), own: self.panel.body() },
        }
    }

    fn leave(mut self: Box<Self>, time: TimeBind, now: i32) -> Option<Box<dyn Hosted>> {
        self.drop_jobs();
        if self.before.is_some() {
            return self.before.take();
        }
        if self.panel.loading() {
            return None;
        }
        self.left = Some((time, now));
        if let (Body::Held { .. }, Some(since)) = (self.panel.body(), self.pictured) {
            self.panel.stand_at(since);
        }
        if let (Body::Picture, Some(since)) = (self.panel.body(), self.pictured) {
            let chip = TimeChip::Held { hour: since };
            self.chip = Some(chip);
            self.panel.set_body(Body::Held { since });
            let frame = self.framed(Some(chip), false);
            self.panel.set_frame(frame);
        }
        self.panel.reset_gpu();
        Some(self)
    }

    fn follow(&mut self, before: Option<Box<dyn Hosted>>) {
        self.before = before;
        self.place(self.placement.rect, self.source);
    }

    fn succeed(&mut self, old: &dyn Hosted) {
        if let Some(panel) = old.own_panel().downcast_ref::<Panel<P::Family>>() {
            self.panel.carry_on(panel);
            self.sync_drill();
        }
    }

    fn clock(&mut self, now: i32) {
        if let Some(before) = self.before.as_mut() {
            before.clock(now);
        } else if let (Some((_, left)), Some(since)) = (self.left, self.pictured)
            && left != now
        {
            self.panel.stand_at(since);
        }
    }

    fn stand(&mut self) {
        self.idle = true;
    }

    fn stands(&self) -> bool {
        self.idle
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
        self.panel.set_names(options.names());
        self.placement.options = options;
        self.sync_drill();
    }

    fn set_analytics_updating(&mut self, updating: Option<(Option<String>, String)>) {
        if self.analytics_updating == updating {
            return;
        }
        self.analytics_updating = updating;
        if let Some(reason) = self.not_up_to_date_reason.clone() {
            let body = self.shown_body(Body::NotUpToDate { reason });
            let busy = matches!(body, Body::UpdatingAnalytics { .. });
            let frame = self.framed(self.chip.or(self.panel.frame().time), busy);
            self.panel.set_body(body);
            self.panel.set_frame(frame);
            self.retire_before();
        }
    }

    fn presentation(&self) -> &Presentation {
        &self.presentation
    }

    fn say_changes(&mut self, time: TimeBind) {
        if let Some(before) = self.before.as_mut() {
            let changing = changes(&before.showing(time), &self.placement, &self.presentation, time, self.idle);
            before.set_changing(changing);
        }
    }

    fn set_changing(&mut self, changing: Vec<Changing>) {
        if self.changing != changing {
            self.changing = changing;
            let frame = self.framed(self.chip.or(self.panel.frame().time), false);
            self.panel.set_frame(frame);
        }
    }

    fn set_presentation(&mut self, presentation: Presentation) {
        if let Some(before) = self.before.as_mut() {
            before.set_presentation(presentation.clone());
        }
        let presentation = if self.left.is_some() {
            let Presentation { zoom, editing, footers, expand, expand_key, pane, .. } = presentation;
            Presentation { zoom, editing, footers, expand, expand_key, pane, ..self.presentation.clone() }
        } else {
            presentation
        };
        if self.presentation != presentation {
            hosted::controls().present(&mut self.panel, &self.presentation, &presentation);
            self.panel.set_zoom(presentation.zoom_scale());
            self.panel.set_footers(presentation.footers);
            if presentation.root != self.presentation.root {
                self.panel.set_root(&presentation.root);
            }
            if presentation.drill != self.presentation.drill {
                self.panel.hold_drill(&presentation.drill);
            }
            self.presentation = presentation;
            self.panel.set_frame(self.framed(self.chip.or(self.panel.frame().time), matches!(self.panel.body(), Body::UpdatingAnalytics { .. })));
            self.sync_drill();
        }
    }

    fn drilling(&self) -> widget_core::Drilling {
        self.panel.drilling().clone()
    }

    fn names_countries(&self) -> bool {
        self.panel.names_countries()
    }

    fn held(&self) -> Vec<widget_core::HeldOption> {
        self.panel.held_options()
    }

    fn drawn_view(&self) -> Option<widget_core::ViewDrawn> {
        self.panel.drawn_view().cloned()
    }

    fn set_drilling(&mut self, drilling: widget_core::Drilling) {
        self.panel.set_drilling(drilling);
        self.sync_drill();
    }

    fn activate(&mut self, cx: &Ctx<'_>, key: Key) -> Vec<Intent> {
        if let Some(before) = self.before.as_mut() {
            return undrilled(before.as_mut(), |before| before.activate(cx, key));
        }
        let intents = self.panel.activate(&self.input_context(cx), key);
        self.sync_drill();
        intents
    }

    fn beside(&mut self, at: usize, sided: Sided) {
        let Some(&(false, idx)) = self.side_index.get(at) else { return };
        let Some(held) = self.beside.get_mut(idx) else { return };
        self.refused[at] = match (&sided.side, sided.refused) {
            (Side::Without(why), Some(body)) => Some((why.clone(), body)),
            _ => None,
        };
        let next_changed = !same_next(&self.beside_next[idx], &sided.next);
        let moved = self.beside_at[idx] != sided.hour || next_changed;
        self.beside_at[idx] = sided.hour;
        let old_next = std::mem::replace(&mut self.beside_next[idx], sided.next);
        if held.same_ptr(&sided.side) {
            self.offered |= moved;
            if next_changed
                && let Some((Side::Read(ref state), _)) = old_next
                && Arc::strong_count(state) == 1
            {
                retire::drop_bg(old_next);
            }
            return;
        }
        let old_held = std::mem::replace(held, sided.side);
        self.offered = true;
        let old_drawn = self.drawn.take();
        let old_spare = self.spare.take();
        let old_spare_at = self.spare_at.take();
        let old_kept_model = self.kept.as_mut().and_then(|kept| kept.model.take());
        let last_next = matches!(&old_next, Some((Side::Read(state), _)) if Arc::strong_count(state) == 1);
        let last_held = matches!(&old_held, Side::Read(state) if Arc::strong_count(state) == 1);
        if last_next || last_held || old_drawn.is_some() || old_spare.is_some() || old_kept_model.is_some() {
            retire::drop_bg((old_next, old_held, old_drawn, old_spare, old_spare_at, old_kept_model));
        }
    }

    fn beside_window(&mut self, at: usize, sided: WindowSided) {
        let Some(&(true, idx)) = self.side_index.get(at) else { return };
        let Some(held) = self.window_beside.get_mut(idx) else { return };
        self.refused[at] = match (&sided.side, sided.refused) {
            (WindowSide::Without(why), Some(body)) => Some((why.clone(), body)),
            _ => None,
        };
        let moved = self.window_at[idx] != sided.hour;
        self.window_at[idx] = sided.hour;
        if held.same(&sided.side) {
            self.offered |= moved;
            return;
        }
        let stepped = self.projection.steps()
            && sided.side.follows(held)
            && matches!(held, WindowSide::Read(prev) if self.pictured.is_none_or(|h| prev.through >= h));
        let old_held = std::mem::replace(held, sided.side);
        self.drop_jobs();
        self.next_ready = None;
        self.offered = true;
        let old_drawn = (!stepped).then(|| self.drawn.take()).flatten();
        if !stepped {
            self.spare = None;
            self.spare_at = None;
            if let Some(kept) = self.kept.as_mut() {
                kept.model = None;
            }
        }
        if matches!(&old_held, WindowSide::Read(_)) || old_drawn.is_some() {
            retire::drop_bg((old_held, old_drawn));
        }
    }

    fn takes(&self, reading: &Reading) -> bool {
        let better = self.kept.as_ref().is_none_or(|k| reading.generation > k.generation || reading.generation == k.generation && reading.rank() > k.rank);
        better && !self.idle && self.placement.view.unbound(&self.placement.options).is_none()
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

    fn waited_long(&self) -> bool {
        self.panel.waited_long()
    }

    fn awaits(&self) -> Option<i32> {
        match self.chip.map(TimeChip::unwrapped) {
            Some(TimeChip::Reading { hour, spinner: true }) if self.panel.loading() && self.before.is_none() => Some(hour),
            _ => None,
        }
    }

    fn quiet(&mut self, quiet: bool) {
        if std::mem::replace(&mut self.quiet, quiet) != quiet {
            if let Some(chip) = self.chip {
                self.say_reading(chip);
            }
            if let Some(reason) = self.not_up_to_date_reason.clone() {
                let body = self.shown_body(Body::NotUpToDate { reason });
                self.panel.set_body(body);
            }
        }
    }

    fn offer(&mut self, reading: &Reading) {
        if !self.takes(reading) {
            return;
        }
        let shown = |content: &Content| self.kept.as_ref().is_some_and(|k| k.content.same(content)) || self.drawn.as_ref().is_some_and(|(drawn, _, _)| drawn.same(content));
        let restamp = self.projection.stamps() && shown(&reading.content);
        let ready_next = self.next_ready.as_ref().is_some_and(|(nc, nh, ns)| {
            *nh == reading.shows && nc.same(&reading.content) && ns.len() == self.beside.len() && ns.iter().zip(&self.beside).all(|(a, b)| a.same_ptr(b))
        });
        let model = if restamp || ready_next || self.projection.steps() || !self.consistent(reading.shows) || !self.ready(&reading.content) {
            None
        } else {
            match self.fresh(&reading.content, reading.shows, self.beside.clone()) {
                Ok(model) => Some(model),
                Err(Unmade::Pending) => None,
                Err(_) => return,
            }
        };
        self.kept = Some(Kept { content: reading.content.clone(), shows: reading.shows, rank: reading.rank(), generation: reading.generation, model });
        self.offered = true;
        self.work.offers += 1;
    }

    fn apply(&mut self, decision: Decision) -> bool {
        if self.idle {
            return false;
        }
        let landed = self.landed();
        if !std::mem::take(&mut self.offered) && !landed && self.decision.as_ref().is_some_and(|held| self.unmoved(held, &decision)) {
            self.decision = Some(decision);
            return false;
        }
        self.pending = false;
        let mut built = false;
        self.failed = None;
        let next = decision.next.clone().map(|n| (n, decision.next_hour.unwrap_or(decision.hour)));
        let side_updating = self.side_updating();
        let (body, chip, generation) = if let Some(choose) = self.unbound() {
            self.clear();
            (choose, decision.chip, None)
        } else {
            match (&decision.body, &decision.now) {
                (Body::Picture | Body::Held { .. }, Some(now)) if !self.consistent(decision.hour) || !self.ready(now) => self.hold(&decision),
                (Body::Picture | Body::Held { .. }, Some(_)) if let Some(reason) = side_updating => {
                    self.clear();
                    (Body::NotUpToDate { reason }, decision.chip, decision.generation)
                }
                (Body::Picture, Some(now)) => match self.draw(&now.clone(), decision.hour, next.as_ref().map(|(n, h)| (n, *h))) {
                    Ok(b) => {
                        built = b;
                        if let Some(generation) = decision.generation.filter(|_| self.kept.as_ref().is_none_or(|k| !k.content.same(now))) {
                            self.kept = Some(Kept { content: now.clone(), shows: decision.hour, rank: Reading::exact_rank(decision.hour), generation, model: None });
                        }
                        (Body::Picture, decision.chip, decision.generation)
                    }
                    Err(Unmade::Pending) if playing(&decision) && self.draw_landed(decision.hour) => {
                        built = true;
                        self.pending = false;
                        (Body::Picture, decision.rest, None)
                    }
                    Err(Unmade::Pending) => self.unchanged(&decision),
                    Err(Unmade::Refused(blocked)) => {
                        self.clear();
                        self.failed = Some(blocked.to_string());
                        let body = blocked.recorded_reason().and_then(|reason| self.refused_beside(reason)).unwrap_or_else(|| blocked.body());
                        (body, decision.chip, decision.generation)
                    }
                },
                (Body::Held { since }, Some(now)) if decision.behind && decision.generation.is_some_and(|newer| self.kept.as_ref().is_none_or(|k| newer > k.generation)) => {
                    let (since, generation) = (*since, decision.generation);
                    match self.draw(&now.clone(), since, None) {
                        Ok(b) => {
                            built = b;
                            self.kept = generation.map(|generation| Kept { content: now.clone(), shows: since, rank: Reading::exact_rank(since), generation, model: None });
                            (Body::Held { since }, TimeChip::Held { hour: since }, generation)
                        }
                        Err(Unmade::Pending) => self.unchanged(&decision),
                        Err(_) => self.keep_drawn(&decision, &mut built),
                    }
                }
                (Body::NotRecorded { .. } | Body::OutsideRecording { .. } | Body::Failed { .. } | Body::Unavailable { .. } | Body::NotOverTime { .. } | Body::NotShown { .. } | Body::NotUpToDate { .. }, _) => {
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
        self.rest = Some(decision.rest);
        self.chip = Some(chip);
        self.say_reading(chip);
        let retimed = std::mem::take(&mut self.retimed);
        self.not_up_to_date_reason = match &body {
            Body::NotUpToDate { reason } => Some(reason.clone()),
            _ => None,
        };
        let body = match (body, self.panel.body()) {
            (Body::Waiting, shown @ Body::Blocked { ask, .. })
                if playing(&decision) && self.decision.is_some() && (!ask.rows.is_empty() || matches!(ask.control, Some(Action::Choose(_)))) => shown.clone(),
            (body, _) => self.shown_body(body),
        };
        let frame = self.framed(Some(chip), matches!(body, Body::UpdatingAnalytics { .. }));
        if !retimed || self.panel.body() != &body || self.panel.frame() != &frame {
            self.work.applied += 1;
        }
        self.panel.set_body(body);
        self.panel.set_frame(frame);
        self.panel.set_hour(Some(decision.hour));
        self.panel.set_playback(decision.playback);
        self.decision = Some(decision);
        self.retire_before();
        built
    }

    fn settled(&self, decision: &Decision) -> bool {
        self.idle || !self.offered && !self.landed() && self.decision.as_ref().is_some_and(|held| self.unmoved(held, decision))
    }

    fn rebuild(&mut self, cx: &Ctx<'_>, fades: Fades) -> bool {
        if let Some(before) = self.before.as_mut() {
            return before.rebuild(cx, fades);
        }
        let rebuilt = self.panel.rebuild(&self.input_context(cx), if self.cut { Fades::NONE } else { fades });
        self.work.rebuilt += u64::from(rebuilt);
        rebuilt
    }

    fn pose(&mut self, cx: &Ctx<'_>, clock: widget_core::Clock, fades: Fades) -> bool {
        if let Some(before) = self.before.as_mut() {
            let fraction = before.fraction();
            return before.pose(cx, widget_core::Clock { fraction, playing: false, ..clock }, fades);
        }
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
        self.work.posed += u64::from(self.panel.pose(&self.input_context(cx), &pose));
        self.panel.set_jump_hours(cx.tokens.followers.rank_cue.jump_hour_count);
        if self.panel.take_kept_moved() {
            self.sync_drill();
        }
        restamped
    }

    fn input(&mut self, cx: &Ctx<'_>, input: Input) -> Handled {
        if let Some(before) = self.before.as_mut() {
            match input {
                Input::Opened(control) => self.panel.set_opened(control),
                Input::Focus(on) => drop(self.panel.focus(cx, on)),
                _ => {}
            }
            return undrilled(before.as_mut(), |before| before.input(cx, input));
        }
        let cx = &self.input_context(cx);
        let rect = self.placement.rect;
        let local = |at: Point| Point::new(at.x - rect.x0, at.y - rect.y0);
        let before = self.panel.state().clone();
        let pick_before = self.panel.pick_focus().cloned();
        let captured = match input {
            Input::Press(at, button) | Input::Release(at, button) => button == widget_core::Button::Primary && self.panel.over(local(at)).is_some(),
            Input::Wheel { at, .. } => self.panel.wheels(local(at)),
            _ => false,
        };
        if let Input::Tab { back } = input {
            return Handled { intents: Vec::new(), used: self.panel.tab(back) };
        }
        let intents = match input {
            Input::Move(at) => self.panel.pointer_move(cx, local(at)),
            Input::Leave => self.panel.pointer_leave(cx),
            Input::Press(at, button) => self.panel.press(cx, local(at), button),
            Input::Release(at, button) => self.panel.release(cx, local(at), button),
            Input::Wheel { at, delta, step } => self.panel.wheel(cx, local(at), delta, step),
            Input::Key { nav, mods, time_ms } => self.panel.key(cx, nav, mods, time_ms),
            Input::Focus(on) => self.panel.focus(cx, on),
            Input::Opened(control) => {
                self.panel.set_opened(control);
                Vec::new()
            }
            Input::Tab { .. } => Vec::new(),
        };
        let drilled = self.options.clone();
        self.sync_drill();
        let used = captured || !intents.is_empty() || *self.panel.state() != before || self.panel.pick_focus() != pick_before.as_ref() || self.options != drilled;
        Handled { intents, used }
    }

    fn shown(&self) -> Option<Shown> {
        let decision = self.decision.as_ref().filter(|_| matches!(self.panel.body(), Body::Picture))?;
        Some(match decision.chip {
            TimeChip::Live { .. } => Shown::Hour(decision.hour),
            _ => Shown::Fixed,
        })
    }

    fn view(&self) -> &dyn PanelView {
        match self.before.as_ref() {
            Some(before) => before.view(),
            None => &self.panel,
        }
    }

    fn view_mut(&mut self) -> &mut dyn PanelView {
        match self.before.as_mut() {
            Some(before) => before.view_mut(),
            None => &mut self.panel,
        }
    }

    fn own_view_mut(&mut self) -> &mut dyn PanelView {
        &mut self.panel
    }

    fn own_panel(&self) -> &dyn Any {
        &self.panel
    }

    fn tooltip(&self) -> Option<Tooltip> {
        if let Some(before) = self.before.as_ref() {
            return before.tooltip();
        }
        let rect = self.placement.rect;
        self.panel.tooltip().map(|tip| tip.translate(rect.x0, rect.y0))
    }

    fn wants(&self) -> &[(std::sync::Arc<str>, scene_marks::ArtSize)] {
        match self.before.as_ref() {
            Some(before) => before.wants(),
            None => &self.panel.picture().wants.art,
        }
    }

    fn lookahead(&self) -> Option<i32> {
        self.before.as_ref().map_or(self.lookahead, |before| before.lookahead())
    }

    fn fraction(&self) -> f32 {
        self.before.as_ref().map_or(self.posed, |before| before.fraction())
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
                let options = self.options.unranked();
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

    fn exact(&self, hour: i32, next: Option<i32>) -> Option<Outstanding> {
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

    fn shows(&self) -> Option<(Content, i32)> {
        self.drawn.as_ref().map(|(c, h, _)| (c.clone(), *h))
    }

    fn panel(&self) -> &dyn Any {
        match self.before.as_ref() {
            Some(before) => before.panel(),
            None => &self.panel,
        }
    }
}
