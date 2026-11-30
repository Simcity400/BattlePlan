use std::sync::Arc;

use dataset::State;
use scene_marks::{Fades, Patch, Rect};
use views::{Options, Program, View, ViewError};
use widget_bars::{Bars, BarsModel, Bind};
use widget_core::body::{Choice, Subject};
use widget_core::{Body, Ctx, FrameContent, Panel, TimeChip};

use crate::cadence::Clock;
use crate::core::{Decision, Delivery, Engine, Progress, Request, SourceId};
use crate::store::Read;

pub struct Placement {
    pub view: &'static View,
    pub options: Options,
    pub rect: Rect,
}

struct Widget {
    placement: Placement,
    source: SourceId,
    built: BuiltProgram,
    panel: Panel<Bars>,
    shown: Option<(Arc<State>, Option<Arc<State>>, i32)>,
    failed: Option<String>,
    spare: Option<BarsModel>,
    restamped: bool,
    decision: Option<Decision>,
    presented: Option<u64>,
    cut: bool,
    lookahead: Option<i32>,
    posed: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameStats {
    pub requests: usize,
    pub delivered: usize,
    pub models: usize,
    pub rebuilt: usize,
    pub patch_bytes: usize,
    pub restamps: usize,
    pub model_ns: u64,
    pub build_ns: u64,
}

pub struct Page {
    engine: Engine,
    widgets: Vec<Widget>,
}

fn subject(view: &View) -> Subject {
    Subject { subject: view.title.to_lowercase(), things: "rows".into(), loading_label: None, pinned: false }
}

fn frame(view: &View, decision: Option<&Decision>, chip: Option<TimeChip>) -> FrameContent {
    let summary = decision.and_then(|d| d.progress).map(|p: Progress| format!("Baked {:.0}% hourly, {:.0}% daily", p.hourly() * 100.0, p.daily() * 100.0));
    FrameContent {
        title: view.title.to_owned(),
        icon: None,
        subtitle: Some(view.label.to_owned()),
        summary,
        country: None,
        views: None,
        time: chip,
        editing: false,
    }
}

fn model_of(built: &BuiltProgram, options: &Options, state: &State, hour: i32) -> Result<BarsModel, String> {
    model(built, options, state, hour)
}

pub fn model(built: &BuiltProgram, options: &Options, state: &State, hour: i32) -> Result<BarsModel, String> {
    match built {
        BuiltProgram::Bind(bind) => widget_bars::project(bind, &state.table, hour).map_err(|e| e.to_string()),
        BuiltProgram::PerHour(program) => program(options, state, hour),
    }
}

pub enum BuiltProgram {
    Bind(Bind),
    PerHour(views::PerHour),
}

impl BuiltProgram {
    pub fn of(view: &View, options: &Options) -> Self {
        match view.program {
            Program::Bars(bind) => BuiltProgram::Bind(bind(options)),
            Program::BarsAt(program) => BuiltProgram::PerHour(program),
        }
    }
}

impl Widget {
    fn unbound(&self) -> Option<Body> {
        let choose = self.placement.view.unbound(&self.placement.options)?;
        Some(Body::Choose { choice: Choice::Country { prompt: Some(choose.prompt.to_owned()) } })
    }

    fn clear(&mut self) {
        self.panel.clear_model();
        self.lookahead = None;
        self.shown = None;
        self.spare = None;
        self.failed = None;
    }

    fn apply(&mut self, decision: Decision) -> bool {
        if self.decision.as_ref() == Some(&decision) {
            return false;
        }
        let mut built = false;
        let mut kept = None;
        let mut body = decision.body.clone();
        let mut chip = decision.chip;
        let per_hour = matches!(self.built, BuiltProgram::PerHour(_));
        let next_hour = decision.next_hour.unwrap_or(decision.hour);
        match (&decision.now, self.unbound()) {
            (_, Some(choose)) => {
                self.clear();
                body = choose;
            }
            (None, None) => self.clear(),
            (Some(now), None) => {
                let same_states = self.shown.as_ref().is_some_and(|(held, next, _)| {
                    Arc::ptr_eq(held, now)
                        && match (next, &decision.next) {
                            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                            (None, None) => true,
                            _ => false,
                        }
                });
                let same_hour = self.shown.as_ref().is_some_and(|(_, _, hour)| *hour == decision.hour);
                if same_states && !same_hour && !per_hour && self.failed.is_none() {
                    if let Some(mut model) = self.spare.take().or_else(|| self.panel.model().cloned()) {
                        model.hour = decision.hour;
                        let next = decision.next.as_ref().and_then(|n| model_of(&self.built, &self.placement.options, n, next_hour).ok());
                        self.lookahead = next.as_ref().map(|m| m.hour);
                        self.panel.set_model(model, next);
                        self.restamped = true;
                    }
                } else if !same_states || per_hour && !same_hour {
                    self.spare = None;
                    match model(&self.built, &self.placement.options, now, decision.hour) {
                        Ok(model) => {
                            let next = decision.next.as_ref().and_then(|n| model_of(&self.built, &self.placement.options, n, next_hour).ok());
                            self.lookahead = next.as_ref().map(|m| m.hour);
                            self.panel.set_model(model, next);
                            self.failed = None;
                            built = true;
                        }
                        Err(_) if !matches!(decision.body, Body::Picture) && self.panel.model().is_some() => kept = self.panel.model().map(|m| m.hour),
                        Err(reason) => {
                            self.panel.clear_model();
                            self.lookahead = None;
                            self.failed = Some(reason);
                        }
                    }
                }
                if let Some(hour) = kept {
                    body = Body::Held { since: hour };
                    chip = TimeChip::Held { hour };
                } else {
                    self.shown = Some((Arc::clone(now), decision.next.clone(), decision.hour));
                }
                if let Some(reason) = &self.failed {
                    if matches!(decision.body, Body::Picture) {
                        body = Body::NotRecorded { reason: Some(reason.clone()), span: None };
                    } else {
                        body = Body::Waiting;
                        chip = TimeChip::Reading { hour: decision.at, spinner: true };
                    }
                }
            }
        }
        if let Some(generation) = decision.generation
            && kept.is_none()
            && self.presented != Some(generation)
        {
            self.presented = Some(generation);
            self.cut = true;
        }
        self.panel.set_body(body);
        self.panel.set_frame(frame(self.placement.view, Some(&decision), Some(chip)));
        self.decision = Some(decision);
        built
    }
}

fn now() -> u64 {
    if platform::meter::calibrated() { platform::meter::precise_thread_ns() } else { platform::meter::thread_cpu_ns() }
}

impl Page {
    pub fn new(placements: Vec<Placement>, extent: timeline::Span) -> Result<Self, ViewError> {
        let mut engine = Engine::new();
        engine.set_extent(extent);
        let mut widgets = Vec::with_capacity(placements.len());
        for placement in placements {
            let source = placement.view.sources(&placement.options)?.into_iter().next().ok_or(ViewError::Dataset("no dataset"))?;
            let source = engine.source(source);
            let built = BuiltProgram::of(placement.view, &placement.options);
            let size = (placement.rect.width(), placement.rect.height());
            let panel = Panel::new(frame(placement.view, None, None), subject(placement.view), size);
            widgets.push(Widget { placement, source, built, panel, shown: None, failed: None, spare: None, restamped: false, decision: None, presented: None, cut: false, lookahead: None, posed: 0.0 });
        }
        Ok(Self { engine, widgets })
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
        self.widgets[widget].placement.rect
    }

    pub fn panel(&self, widget: usize) -> &Panel<Bars> {
        &self.widgets[widget].panel
    }

    pub fn lookahead(&self, widget: usize) -> Option<(i32, f32)> {
        let widget = &self.widgets[widget];
        widget.lookahead.map(|hour| (hour, widget.posed))
    }

    pub fn requests(&mut self, clock: &Clock) -> Vec<Request> {
        self.engine.frame(clock)
    }

    pub fn deliver(&mut self, delivery: Delivery) -> bool {
        self.engine.deliver(delivery)
    }

    pub fn retry(&mut self, widget: usize) -> bool {
        self.engine.retry(self.widgets[widget].source)
    }

    pub fn progress(&mut self, store: &mut dyn Read) {
        for source in 0..self.engine.sources() {
            let progress = store.progress(self.engine.instance(source));
            self.engine.set_progress(source, progress);
        }
    }

    pub fn read(&mut self, store: &mut dyn Read, clock: &Clock) -> (usize, usize) {
        let requests = self.engine.frame(clock);
        let mut delivered = 0;
        for request in &requests {
            let delivery = store.read(self.engine.instance(request.source), request);
            delivered += usize::from(self.engine.deliver(delivery));
        }
        (requests.len(), delivered)
    }

    pub fn update(&mut self, cx: &Ctx<'_>, clock: &Clock, dt: f32, fades: Fades, mut out: impl FnMut(usize, Patch)) -> FrameStats {
        let mut stats = FrameStats::default();
        let cadence = self.engine.cadence();
        let interval = match cadence {
            Some(c) if clock.playing && clock.speed > 0.0 => (f64::from(c.stride) / clock.speed) as f32,
            _ => f32::INFINITY,
        };
        for (i, widget) in self.widgets.iter_mut().enumerate() {
            let decision = self.engine.decide(widget.source, clock.playing);
            let fraction = decision.fraction;
            let t0 = now();
            stats.models += usize::from(widget.apply(decision));
            let t1 = now();
            let cut = std::mem::take(&mut widget.cut);
            stats.rebuilt += usize::from(widget.panel.rebuild(cx, if cut { Fades::NONE } else { fades }));
            stats.model_ns += t1.saturating_sub(t0);
            stats.build_ns += now().saturating_sub(t1);
            let displaced = widget.panel.recycle();
            if std::mem::take(&mut widget.restamped) {
                stats.restamps += 1;
                widget.spare = displaced;
            }
            let held = !matches!(widget.panel.body, Body::Picture);
            let pose = widget_core::Clock { dt, fraction: if held { 0.0 } else { fraction }, interval, playing: clock.playing, reduced: false, reset: cut };
            widget.posed = pose.fraction;
            widget.panel.pose(cx, &pose);
            let patch = widget.panel.patch();
            stats.patch_bytes += patch.bytes();
            out(i, patch);
        }
        stats
    }
}
