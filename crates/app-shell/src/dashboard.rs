use std::collections::BTreeMap;

use app_state::layout::{PageId, Placement, PlacementId};
use app_state::session::RecordingId;
use dashboard_engine::{Clock, Damage, Delivery, FrameStats, Input, Page, Progress, Request, SourceId};
use dataset::Instance;
use playback_clock::{Extent, Sample};
use scene_marks::{Fades, Patch, Rect};
use scene_render::{Layer, Renderer, WidgetId};
use widget_bars::Bars;
use widget_core::body::Subject;
use widget_core::{Body, Ctx, FrameContent, Intent, Panel};

pub const NOT_BUILT: &str = "This widget’s family isn’t built in the native app yet. Its saved settings are retained.";

#[derive(Clone, Debug, PartialEq)]
pub struct Content {
    pub page: PageId,
    pub placements: Vec<Placement>,
    pub recording: RecordingId,
    pub branch: u64,
    pub extent: Extent,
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
    content: Option<Content>,
    page: Option<Page>,
    widgets: Vec<Widget>,
    generation: u64,
    pub stats: FrameStats,
    pub dropped: u64,
    pub delivered: u64,
    pub patched: bool,
    pub placed: u64,
    offset: f32,
    pub bottom: f32,
    waiting: Vec<(u64, Vec<Delivery>)>,
    hovered: Option<usize>,
    damaged: Vec<Damage>,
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

    pub fn shown(&self) -> Option<&Content> {
        self.content.as_ref()
    }

    pub fn sources(&self) -> Vec<(SourceId, Instance)> {
        self.page.as_ref().map(|page| page.sources().map(|(source, instance)| (source, instance.clone())).collect()).unwrap_or_default()
    }

    pub fn clear(&mut self, renderer: &mut Renderer) {
        for widget in self.widgets.drain(..) {
            let _ = renderer.remove_widget(widget.id);
        }
        self.page = None;
        if self.content.take().is_some() {
            self.generation += 1;
        }
    }

    pub fn forget(&mut self) {
        self.widgets.clear();
        self.page = None;
        if self.content.take().is_some() {
            self.generation += 1;
        }
    }

    pub fn show(&mut self, content: Content, rects: &BTreeMap<PlacementId, Rect>, height: f32, renderer: &mut Renderer) -> Result<(), String> {
        self.bottom = height;
        if self.content.as_ref() == Some(&content) {
            self.place(rects, renderer);
            return Ok(());
        }
        self.clear(renderer);
        self.generation += 1;
        let span = timeline::Span::new(content.extent.first, content.extent.last).ok_or("The shown history holds no hours.")?;
        let mut engine = Vec::new();
        let mut widgets = Vec::new();
        for placement in &content.placements {
            let Some(rect) = rects.get(&placement.id).copied() else { continue };
            let built = crate::catalogue::find(&placement.view).map(|view| (view, crate::catalogue::options(view, &placement.options)));
            let (title, drawn) = match built {
                Some((view, Ok(options))) => {
                    engine.push(dashboard_engine::Placement { key: u64::from(placement.id.0), view, options, rect });
                    (placement.title.clone().unwrap_or_else(|| view.title.to_owned()), Drawn::Engine(engine.len() - 1))
                }
                Some((view, Err(why))) => (view.title.to_owned(), Drawn::Alone(Box::new(alone(view.title, why, rect)))),
                None => {
                    let title = placement.title.clone().unwrap_or_else(|| placement.view.kind.clone());
                    let panel = alone(&title, NOT_BUILT.to_owned(), rect);
                    (title, Drawn::Alone(Box::new(panel)))
                }
            };
            let id = renderer.add_widget(scene_render::Placement { rect: self.scrolled(rect), layer: Layer::Page }).map_err(|error| error.to_string())?;
            widgets.push(Widget { placement: placement.id, title, rect, drawn, id, faults: None });
        }
        self.page = Some(Page::new(engine, span).map_err(|error| error.to_string())?);
        self.widgets = widgets;
        self.content = Some(content);
        Ok(())
    }

    fn place(&mut self, rects: &BTreeMap<PlacementId, Rect>, renderer: &mut Renderer) {
        let offset = self.offset;
        for widget in &mut self.widgets {
            let Some(rect) = rects.get(&widget.placement).copied().filter(|rect| *rect != widget.rect) else { continue };
            widget.rect = rect;
            match (&mut widget.drawn, self.page.as_mut()) {
                (Drawn::Engine(index), Some(page)) => page.place(*index, rect),
                (Drawn::Alone(panel), _) => panel.resize((rect.width(), rect.height())),
                (Drawn::Engine(_), None) => {}
            }
            let shown = Rect::new(rect.x0, rect.y0 - offset, rect.x1, rect.y1 - offset);
            let _ = renderer.set_placement(widget.id, scene_render::Placement { rect: shown, layer: Layer::Page });
            self.placed += 1;
        }
    }

    pub fn asks(&mut self, clock: &Clock) -> Option<Asks> {
        self.offer();
        let page = self.page.as_mut()?;
        let frame = page.frame(clock);
        self.damaged.extend(frame.damaged);
        if frame.requests.is_empty() {
            return None;
        }
        let asks = frame.requests.into_iter().map(|request| (page.engine().instance(request.source).clone(), request)).collect();
        Some(Asks { generation: self.generation, asks })
    }

    pub fn take_damaged(&mut self) -> Vec<Damage> {
        std::mem::take(&mut self.damaged)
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

    pub fn progressed(&mut self, generation: u64, progress: Vec<(SourceId, Progress)>) {
        let Some(page) = self.page.as_mut().filter(|_| generation == self.generation) else { return };
        for (source, progress) in progress {
            page.set_progress(source, progress);
        }
    }

    pub fn retry_source(&mut self, generation: u64, source: SourceId) -> usize {
        let Some(page) = self.page.as_mut().filter(|_| generation == self.generation) else { return 0 };
        let widgets: Vec<usize> = (0..page.len()).filter(|index| page.hosted(*index).source() == source).collect();
        widgets.into_iter().map(|index| usize::from(page.retry(index))).sum()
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
                drop(panel.recycle());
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

    fn scrolled(&self, rect: Rect) -> Rect {
        Rect::new(rect.x0, rect.y0 - self.offset, rect.x1, rect.y1 - self.offset)
    }

    pub fn shown_rect(&self, widget: &Widget) -> Rect {
        self.scrolled(widget.rect)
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

    pub fn page_point(&self, at: [f32; 2]) -> scene_marks::Point {
        scene_marks::Point::new(at[0], at[1] + self.offset)
    }

    pub fn input(&mut self, at: usize, cx: &Ctx<'_>, input: Input) -> Vec<Intent> {
        match (self.widgets.get(at).map(|widget| &widget.drawn), self.page.as_mut()) {
            (Some(Drawn::Engine(index)), Some(page)) => page.input(*index, cx, input).intents,
            _ => Vec::new(),
        }
    }

    pub fn hover(&mut self, at: Option<usize>, cx: &Ctx<'_>) -> Vec<Intent> {
        if self.hovered == at {
            return Vec::new();
        }
        let left = std::mem::replace(&mut self.hovered, at);
        left.map(|left| self.input(left, cx, Input::Leave)).unwrap_or_default()
    }

    pub fn retry(&mut self, at: usize) -> bool {
        match (self.widgets.get(at).map(|widget| &widget.drawn), self.page.as_mut()) {
            (Some(Drawn::Engine(index)), Some(page)) => page.retry(*index),
            _ => false,
        }
    }
}
