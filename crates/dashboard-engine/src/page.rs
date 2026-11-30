use std::sync::Arc;

use dataset::State;
use scene_marks::{Fades, Patch, Point, Rect};
use views::{Options, Program, View, ViewError};
use widget_bars::{Bars, BarsModel, Bind};
use widget_core::body::{Action, Choice, Retry, Subject};
use widget_core::{Body, Button, Ctx, FrameContent, Intent, Mods, Nav, Panel, TimeChip};

use crate::cadence::Clock;
use crate::core::{Decision, Delivered, Delivery, Engine, Progress, Reading, Request, SourceId};
use crate::store::Read;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    Move(Point),
    Leave,
    Press(Point, Button),
    Release(Point, Button),
    Wheel { at: Point, delta: Point },
    Key { nav: Nav, mods: Mods, time_ms: u64 },
    Focus(bool),
}

pub struct Placement {
    pub view: &'static View,
    pub options: Options,
    pub rect: Rect,
}

struct Kept {
    state: Arc<State>,
    shows: i32,
    rank: (i32, u8),
    generation: u64,
    model: Option<BarsModel>,
}

struct Widget {
    placement: Placement,
    source: SourceId,
    built: BuiltProgram,
    panel: Panel<Bars>,
    kept: Option<Kept>,
    offered: bool,
    drawn: Option<(Arc<State>, i32, Option<Arc<State>>)>,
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
    due: Vec<(SourceId, Reading)>,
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
    fn new(placement: Placement, source: SourceId) -> Self {
        let built = BuiltProgram::of(placement.view, &placement.options);
        let size = (placement.rect.width(), placement.rect.height());
        let panel = Panel::new(frame(placement.view, None, None), subject(placement.view), size);
        Widget { placement, source, built, panel, kept: None, offered: false, drawn: None, spare: None, restamped: false, decision: None, presented: None, cut: false, lookahead: None, posed: 0.0 }
    }

    fn place(&mut self, rect: Rect) {
        self.placement.rect = rect;
        self.panel.resize((rect.width(), rect.height()));
    }

    fn unbound(&self) -> Option<Body> {
        let choose = self.placement.view.unbound(&self.placement.options)?;
        Some(Body::Choose { choice: Choice::Country { prompt: Some(choose.prompt.to_owned()) } })
    }

    fn per_hour(&self) -> bool {
        matches!(self.built, BuiltProgram::PerHour(_))
    }

    fn offer(&mut self, reading: &Reading) {
        let better = self.kept.as_ref().is_none_or(|k| reading.generation > k.generation || reading.generation == k.generation && reading.rank() > k.rank);
        if !better || self.placement.view.unbound(&self.placement.options).is_some() {
            return;
        }
        let restamp = !self.per_hour() && self.kept.as_ref().is_some_and(|k| Arc::ptr_eq(&k.state, &reading.state));
        let model = if restamp {
            None
        } else {
            match model(&self.built, &self.placement.options, &reading.state, reading.shows) {
                Ok(model) => Some(model),
                Err(_) => return,
            }
        };
        self.kept = Some(Kept { state: Arc::clone(&reading.state), shows: reading.shows, rank: reading.rank(), generation: reading.generation, model });
        self.offered = true;
    }

    fn clear(&mut self) {
        self.panel.clear_model();
        self.drawn = None;
        self.spare = None;
        self.lookahead = None;
    }

    fn set_model(&mut self, model: BarsModel, next: Option<BarsModel>) {
        self.lookahead = next.as_ref().map(|m| m.hour);
        self.panel.set_model(model, next);
    }

    fn draw(&mut self, state: &Arc<State>, hour: i32, next: Option<(&Arc<State>, i32)>) -> Result<bool, String> {
        let next_state = next.map(|(n, _)| n);
        let restamp = match &self.drawn {
            Some((s, h, n)) if Arc::ptr_eq(s, state) => {
                let same_next = match (n, next_state) {
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                    (None, None) => true,
                    _ => false,
                };
                if *h == hour && same_next {
                    return Ok(false);
                }
                (*h == hour || !self.per_hour()) && self.panel.model().is_some()
            }
            _ => false,
        };
        let next_model = next.and_then(|(n, h)| model(&self.built, &self.placement.options, n, h).ok());
        let reused = if restamp { self.spare.take().or_else(|| self.panel.model().cloned()) } else { None };
        let built = match reused {
            Some(mut current) => {
                current.hour = hour;
                self.restamped = true;
                self.set_model(current, next_model);
                false
            }
            None => {
                self.spare = None;
                let fresh = self.kept.as_mut().filter(|k| Arc::ptr_eq(&k.state, state) && k.shows == hour).and_then(|k| k.model.take());
                let main = match fresh {
                    Some(main) => main,
                    None => model(&self.built, &self.placement.options, state, hour)?,
                };
                self.set_model(main, next_model);
                true
            }
        };
        self.drawn = Some((Arc::clone(state), hour, next_state.cloned()));
        Ok(built)
    }

    fn apply(&mut self, decision: Decision) -> bool {
        if !std::mem::take(&mut self.offered) && self.decision.as_ref() == Some(&decision) {
            return false;
        }
        let mut built = false;
        let next = decision.next.clone().map(|n| (n, decision.next_hour.unwrap_or(decision.hour)));
        let (body, chip, generation) = if let Some(choose) = self.unbound() {
            self.clear();
            (choose, decision.chip, None)
        } else {
            match (&decision.body, &decision.now) {
                (Body::Picture, Some(now)) => match self.draw(&Arc::clone(now), decision.hour, next.as_ref().map(|(n, h)| (n, *h))) {
                    Ok(b) => {
                        built = b;
                        (Body::Picture, decision.chip, decision.generation)
                    }
                    Err(reason) => {
                        self.clear();
                        (Body::NotRecorded { reason: Some(reason), span: None }, decision.chip, decision.generation)
                    }
                },
                (Body::NotRecorded { .. } | Body::OutsideRecording { .. } | Body::Failed { .. }, _) => {
                    self.clear();
                    (decision.body.clone(), decision.chip, decision.generation)
                }
                _ => match self.kept.as_ref().map(|k| (Arc::clone(&k.state), k.shows, k.generation)) {
                    Some((state, shows, generation)) => match self.draw(&state, shows, None) {
                        Ok(b) => {
                            built = b;
                            (Body::Held { since: shows }, TimeChip::Held { hour: shows }, Some(generation))
                        }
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
                },
            }
        };
        if let Some(generation) = generation {
            self.kept.take_if(|k| k.generation < generation);
            if self.presented != Some(generation) {
                self.presented = Some(generation);
                self.cut = true;
            }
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
        let mut page = Self { engine, widgets: Vec::new(), due: Vec::new() };
        page.arrange(placements)?;
        Ok(page)
    }

    pub fn arrange(&mut self, placements: Vec<Placement>) -> Result<(), ViewError> {
        let instances = placements.iter().map(|p| p.view.sources(&p.options)?.into_iter().next().ok_or(ViewError::Dataset("no dataset"))).collect::<Result<Vec<_>, _>>()?;
        let mut old: Vec<Option<Widget>> = std::mem::take(&mut self.widgets).into_iter().map(Some).collect();
        for (placement, instance) in placements.into_iter().zip(instances) {
            let same = old.iter_mut().find(|w| w.as_ref().is_some_and(|w| std::ptr::eq(w.placement.view, placement.view) && w.placement.options == placement.options));
            let widget = match same.and_then(Option::take) {
                Some(mut widget) => {
                    widget.place(placement.rect);
                    widget
                }
                None => Widget::new(placement, self.engine.source(instance)),
            };
            self.widgets.push(widget);
        }
        for source in 0..self.engine.sources() {
            if self.engine.is_live(source) && !self.widgets.iter().any(|w| w.source == source) {
                self.engine.release(source);
            }
        }
        Ok(())
    }

    pub fn place(&mut self, widget: usize, rect: Rect) {
        self.widgets[widget].place(rect);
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

    pub fn lookahead(&self, widget: usize) -> Option<i32> {
        self.widgets[widget].lookahead
    }

    pub fn fraction(&self, widget: usize) -> f32 {
        self.widgets[widget].posed
    }

    pub fn requests(&mut self, clock: &Clock) -> Vec<Request> {
        let frame = self.engine.frame(clock);
        self.due.extend(frame.due);
        frame.requests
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
        self.engine.retry(self.widgets[widget].source)
    }

    pub fn input(&mut self, widget: usize, cx: &Ctx<'_>, input: Input) -> Vec<Intent> {
        let w = &mut self.widgets[widget];
        let origin = |at: Point| Point::new(at.x - w.placement.rect.x0, at.y - w.placement.rect.y0);
        let intents = match input {
            Input::Move(at) => w.panel.pointer_move(cx, origin(at)),
            Input::Leave => w.panel.pointer_leave(cx),
            Input::Press(at, button) => w.panel.press(cx, origin(at), button),
            Input::Release(at, button) => w.panel.release(cx, origin(at), button),
            Input::Wheel { at, delta } => w.panel.wheel(cx, origin(at), delta),
            Input::Key { nav, mods, time_ms } => w.panel.key(cx, nav, mods, time_ms),
            Input::Focus(on) => w.panel.focus(cx, on),
        };
        if intents.contains(&Intent::State(Action::Retry(Retry::Local))) {
            self.retry(widget);
        }
        intents
    }

    pub fn sources(&self) -> impl Iterator<Item = (SourceId, &dataset::Instance)> + '_ {
        (0..self.engine.sources()).filter(|&source| self.engine.is_live(source)).map(|source| (source, self.engine.instance(source)))
    }

    pub fn set_progress(&mut self, source: SourceId, progress: Progress) {
        self.engine.set_progress(source, progress);
    }

    pub fn progress(&mut self, store: &mut dyn Read) {
        for source in 0..self.engine.sources() {
            if self.engine.is_live(source) {
                let progress = store.progress(self.engine.instance(source));
                self.set_progress(source, progress);
            }
        }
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

    pub fn update(&mut self, cx: &Ctx<'_>, clock: &Clock, dt: f32, fades: Fades, mut out: impl FnMut(usize, Patch)) -> FrameStats {
        let mut stats = FrameStats::default();
        let cadence = self.engine.cadence();
        let interval = match cadence {
            Some(c) if clock.playing && clock.speed > 0.0 => (f64::from(c.stride) / clock.speed) as f32,
            _ => f32::INFINITY,
        };
        let mut due = std::mem::take(&mut self.due);
        due.sort_by(|(_, a), (_, b)| (b.generation, b.rank()).cmp(&(a.generation, a.rank())));
        for (i, widget) in self.widgets.iter_mut().enumerate() {
            let decision = self.engine.decide(widget.source, clock.playing);
            let fraction = decision.fraction;
            let t0 = now();
            let source = widget.source;
            for (_, reading) in due.iter().filter(|(s, _)| *s == source) {
                widget.offer(reading);
            }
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
            let settle = if cut { fades.enter.max(fades.exit) } else { 0.0 };
            let pose = widget_core::Clock { dt: dt + settle, fraction: if widget.lookahead.is_some() { fraction } else { 0.0 }, interval, playing: clock.playing, reduced: false, reset: cut };
            widget.posed = pose.fraction;
            widget.panel.pose(cx, &pose);
            let patch = widget.panel.patch();
            stats.patch_bytes += patch.bytes();
            out(i, patch);
        }
        self.engine.presented();
        stats
    }
}
