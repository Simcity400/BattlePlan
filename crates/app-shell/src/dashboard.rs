use app_state::layout::{PageId, Placement, PlacementId};
use app_state::session::RecordingId;
use dashboard_engine::{Clock, Delivery, FrameStats, Page, Progress, Request};
use dataset::Instance;
use playback_clock::{Extent, Sample};
use scene_marks::{Fades, Patch, Rect};
use scene_render::{Layer, Renderer, WidgetId};
use widget_bars::Bars;
use widget_core::body::{Action, Subject};
use widget_core::{Body, Ctx, FrameContent, Panel};

pub const NOT_BUILT: &str = "This widget’s family isn’t built in the native app yet. Its saved settings are retained.";

#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    pub page: PageId,
    pub placements: Vec<Placement>,
    pub arrangement: app_state::layout::Arrangement,
    pub recording: RecordingId,
    pub branch: u64,
    pub extent: Extent,
    pub area: [u32; 4],
    pub scale: u32,
    pub revision: u64,
}

enum Drawn {
    Engine(usize),
    Alone(Box<Panel<Bars>>),
}

pub struct Widget {
    pub placement: PlacementId,
    pub title: String,
    pub rect: Rect,
    drawn: Drawn,
    id: WidgetId,
    pub faults: Option<String>,
}

pub struct Asks {
    pub generation: u64,
    pub asks: Vec<(Instance, Request)>,
}

#[derive(Default)]
pub struct Dashboard {
    key: Option<Key>,
    page: Option<Page>,
    widgets: Vec<Widget>,
    generation: u64,
    pub stats: FrameStats,
    pub dropped: u64,
    pub delivered: u64,
    pub patched: bool,
    offset: f32,
    pub bottom: f32,
    waiting: Vec<(u64, Vec<Delivery>)>,
    pressed: Option<(usize, Action)>,
}

fn subject(title: &str) -> Subject {
    Subject { subject: title.to_lowercase(), things: "rows".into(), loading_label: None, pinned: false }
}

fn alone(title: &str, why: String, rect: Rect) -> Panel<Bars> {
    let frame = FrameContent { title: title.to_owned(), icon: None, subtitle: None, summary: None, country: None, views: None, time: None, editing: false };
    let mut panel = Panel::new(frame, subject(title), (rect.width(), rect.height()));
    panel.set_body(Body::NotApplicable { reason: why });
    panel
}

pub fn clock(sample: &Sample, frame_rate: f64) -> Clock {
    Clock { position: sample.position, speed: if sample.playing { sample.hours_per_second } else { 0.0 }, frame_rate, playing: sample.playing, generation: sample.generation }
}

impl Dashboard {
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn widgets(&self) -> &[Widget] {
        &self.widgets
    }

    pub fn shown(&self) -> Option<&Key> {
        self.key.as_ref()
    }

    pub fn instances(&self) -> Vec<Instance> {
        self.page.as_ref().map(|page| (0..page.engine().sources()).map(|source| page.engine().instance(source).clone()).collect()).unwrap_or_default()
    }

    pub fn clear(&mut self, renderer: &mut Renderer) {
        for widget in self.widgets.drain(..) {
            let _ = renderer.remove_widget(widget.id);
        }
        self.page = None;
        if self.key.take().is_some() {
            self.generation += 1;
        }
    }

    pub fn forget(&mut self) {
        self.widgets.clear();
        self.page = None;
        if self.key.take().is_some() {
            self.generation += 1;
        }
    }

    pub fn show(&mut self, key: Key, area: Rect, pixels_per_point: f32, renderer: &mut Renderer) -> Result<(), String> {
        if self.key.as_ref() == Some(&key) {
            return Ok(());
        }
        self.clear(renderer);
        self.generation += 1;
        let span = timeline::Span::new(key.extent.first, key.extent.last).ok_or("The shown history holds no hours.")?;
        let mut engine = Vec::new();
        let mut widgets = Vec::new();
        for placement in &key.placements {
            let Some(arranged) = key.arrangement.widgets.iter().find(|arranged| arranged.id == placement.id) else { continue };
            let r = arranged.rect;
            let rect = Rect::new((area.x0 + r.x * pixels_per_point).round(), (area.y0 + r.y * pixels_per_point).round(), (area.x0 + (r.x + r.w) * pixels_per_point).round(), (area.y0 + (r.y + r.h) * pixels_per_point).round());
            let built = crate::catalogue::find(&placement.view).map(|view| (view, crate::catalogue::options(view, &placement.options)));
            let (title, drawn) = match built {
                Some((view, Ok(options))) => {
                    engine.push(dashboard_engine::Placement { view, options, rect });
                    (placement.title.clone().unwrap_or_else(|| view.title.to_owned()), Drawn::Engine(engine.len() - 1))
                }
                Some((view, Err(why))) => (view.title.to_owned(), Drawn::Alone(Box::new(alone(view.title, why, rect)))),
                None => {
                    let title = placement.title.clone().unwrap_or_else(|| placement.view.kind.clone());
                    let panel = alone(&title, NOT_BUILT.to_owned(), rect);
                    (title, Drawn::Alone(Box::new(panel)))
                }
            };
            let shown = Rect::new(rect.x0, rect.y0 - self.offset, rect.x1, rect.y1 - self.offset);
            let id = renderer.add_widget(scene_render::Placement { rect: shown, layer: Layer::Page }).map_err(|error| error.to_string())?;
            widgets.push(Widget { placement: placement.id, title, rect, drawn, id, faults: None });
        }
        self.page = Some(Page::new(engine, span).map_err(|error| error.to_string())?);
        self.bottom = key.arrangement.height * pixels_per_point;
        self.widgets = widgets;
        self.key = Some(key);
        Ok(())
    }

    pub fn asks(&mut self, clock: &Clock) -> Option<Asks> {
        self.offer();
        let page = self.page.as_mut()?;
        let requests = page.requests(clock);
        if requests.is_empty() {
            return None;
        }
        let asks = requests.into_iter().map(|request| (page.engine().instance(request.source).clone(), request)).collect();
        Some(Asks { generation: self.generation, asks })
    }

    pub fn timed(&self) -> bool {
        (0..self.widgets.len()).filter_map(|at| self.body(at)).any(|body| matches!(body, Body::Loading { .. } | Body::Waiting | Body::Held { .. }))
    }

    pub fn waiting(&self) -> bool {
        !self.waiting.is_empty()
    }

    pub fn arrived(&mut self, generation: u64, deliveries: Vec<Delivery>) {
        if generation == self.generation {
            self.waiting.push((generation, deliveries));
        } else {
            self.dropped += deliveries.len() as u64;
        }
    }

    fn offer(&mut self) {
        for (generation, deliveries) in std::mem::take(&mut self.waiting) {
            match self.page.as_mut().filter(|_| generation == self.generation) {
                Some(page) => self.delivered += deliveries.into_iter().map(|delivery| u64::from(page.deliver(delivery))).sum::<u64>(),
                None => self.dropped += deliveries.len() as u64,
            }
        }
    }

    pub fn lookahead(&self, at: usize) -> Option<i32> {
        match (self.widgets.get(at).map(|widget| &widget.drawn), self.page.as_ref()) {
            (Some(Drawn::Engine(index)), Some(page)) => page.lookahead(*index),
            _ => None,
        }
    }

    pub fn progressed(&mut self, generation: u64, progress: Vec<Progress>) {
        let Some(page) = self.page.as_mut().filter(|_| generation == self.generation) else { return };
        page.progress(&mut Answered(progress));
    }

    pub fn update(&mut self, cx: &Ctx<'_>, clock: &Clock, dt: f32, fades: Fades, renderer: &mut Renderer) -> Result<(), String> {
        let mut failed = None;
        let ids: Vec<(usize, WidgetId)> = self.widgets.iter().filter_map(|widget| match widget.drawn {
            Drawn::Engine(at) => Some((at, widget.id)),
            Drawn::Alone(_) => None,
        }).collect();
        if let Some(page) = self.page.as_mut() {
            let mut apply = |at: usize, patch: Patch| {
                if let Some((_, id)) = ids.iter().find(|(index, _)| *index == at)
                    && let Err(error) = renderer.apply(*id, &patch)
                {
                    failed.get_or_insert(error.to_string());
                }
            };
            self.stats = page.update(cx, clock, dt, fades, &mut apply);
        }
        self.patched = self.stats.patch_bytes > 0;
        for widget in &mut self.widgets {
            if let Drawn::Alone(panel) = &mut widget.drawn {
                panel.rebuild(cx, Fades::NONE);
                panel.pose(cx, &widget_core::pose::Clock::still(0.0));
                let patch = panel.patch();
                self.patched |= patch.bytes() > 0;
                if let Err(error) = renderer.apply(widget.id, &patch) {
                    failed.get_or_insert(error.to_string());
                }
            }
        }
        for at in 0..self.widgets.len() {
            let faults = self.faults(at);
            if faults != self.widgets[at].faults {
                if let Some(faults) = &faults {
                    eprintln!("battleplan: widget “{}” has scene faults {faults}", self.widgets[at].title);
                }
                self.widgets[at].faults = faults;
            }
        }
        failed.map_or(Ok(()), Err)
    }

    pub fn body(&self, at: usize) -> Option<&Body> {
        let widget = self.widgets.get(at)?;
        match &widget.drawn {
            Drawn::Engine(index) => self.page.as_ref().map(|page| page.hosted(*index).body()),
            Drawn::Alone(panel) => Some(panel.body()),
        }
    }

    pub fn drawn(&self, at: usize) -> Vec<widget_core::fact::Drawn> {
        let Some(widget) = self.widgets.get(at) else { return Vec::new() };
        match &widget.drawn {
            Drawn::Engine(index) => self.page.as_ref().map(|page| page.hosted(*index).drawn()).unwrap_or_default(),
            Drawn::Alone(panel) => panel.drawn(),
        }
    }

    pub fn faults(&self, at: usize) -> Option<String> {
        let faults = match &self.widgets.get(at)?.drawn {
            Drawn::Engine(index) => self.page.as_ref()?.hosted(*index).scene().faults(),
            Drawn::Alone(panel) => panel.scene().faults(),
        };
        (!faults.is_empty()).then(|| faults.to_string())
    }

    pub fn semantics(&self, at: usize) -> Vec<scene_marks::Node> {
        let Some(widget) = self.widgets.get(at) else { return Vec::new() };
        match &widget.drawn {
            Drawn::Engine(index) => self.page.as_ref().map(|page| page.hosted(*index).semantics()).unwrap_or_default(),
            Drawn::Alone(panel) => panel.semantics(),
        }
    }

    pub fn shown_rect(&self, widget: &Widget) -> Rect {
        Rect::new(widget.rect.x0, widget.rect.y0 - self.offset, widget.rect.x1, widget.rect.y1 - self.offset)
    }

    pub fn scroll(&mut self, offset: f32, renderer: &mut Renderer) {
        if offset == self.offset {
            return;
        }
        self.offset = offset;
        for widget in &self.widgets {
            let _ = renderer.set_placement(widget.id, scene_render::Placement { rect: self.shown_rect(widget), layer: Layer::Page });
        }
    }

    pub fn visible(&self, area: Rect) -> usize {
        self.widgets.iter().filter(|widget| self.shown_rect(widget).intersects(&area)).count()
    }

    pub fn widget_at(&self, at: [f32; 2]) -> Option<usize> {
        self.widgets.iter().position(|widget| {
            let rect = self.shown_rect(widget);
            at[0] >= rect.x0 && at[0] < rect.x1 && at[1] >= rect.y0 && at[1] < rect.y1
        })
    }

    fn action(&self, at: usize, point: [f32; 2]) -> Option<Action> {
        let widget = self.widgets.get(at)?;
        let rect = self.shown_rect(widget);
        let local = scene_marks::Point::new(point[0] - rect.x0, point[1] - rect.y0);
        let target = match &widget.drawn {
            Drawn::Engine(index) => self.page.as_ref()?.panel_of::<Bars>(*index).and_then(|panel| panel.over(local)),
            Drawn::Alone(panel) => panel.over(local),
        };
        match target {
            Some(widget_core::Target::Action(action)) => Some(action),
            _ => None,
        }
    }

    pub fn press(&mut self, at: usize, point: [f32; 2]) {
        self.pressed = self.action(at, point).map(|action| (at, action));
    }

    pub fn release(&mut self, at: usize, point: [f32; 2]) -> bool {
        let pressed = self.pressed.take();
        match (pressed, self.action(at, point)) {
            (Some((was, Action::Retry(_))), Some(Action::Retry(_))) if was == at => self.retry(at),
            _ => false,
        }
    }

    pub fn retry(&mut self, at: usize) -> bool {
        match (self.widgets.get(at).map(|widget| &widget.drawn), self.page.as_mut()) {
            (Some(Drawn::Engine(index)), Some(page)) => page.retry(*index),
            _ => false,
        }
    }
}

struct Answered(Vec<Progress>);

impl dashboard_engine::Read for Answered {
    fn read(&mut self, _: &Instance, request: &Request) -> Delivery {
        Delivery { request: *request, found: dashboard_engine::Found::Nothing }
    }

    fn progress(&mut self, _: &Instance) -> Progress {
        if self.0.is_empty() { Progress::default() } else { self.0.remove(0) }
    }
}
