use std::collections::BTreeMap;
use std::sync::Arc;

use app_state::layout::{PageId, Placement, PlacementId};
use app_state::session::RecordingId;
use dashboard_engine::live::At;
use dashboard_engine::{Clock, Damage, Delivery, ExactState, FrameStats, Input, Missing, Outstanding, Page, Participant, Progress, Question, Rejected, Reply, Request, SourceId, Wanted};
use video_export::readiness::{self, Readiness, Wait};
use video_export::schedule::frame_plan::{Absence, ParticipantState, PlacementKey, PlannedFrame};
use video_export::FrameKey;
use dataset::Instance;
use playback_clock::{Extent, Sample};
use scene_marks::{Fades, Patch, Rect};
use scene_render::{Layer, Renderer, WidgetId};
use widget_bars::Bars;
use widget_core::body::Subject;
use widget_core::{Body, Ctx, FrameContent, Intent, Panel};

pub const ASSIGNED: &str = "This widget reads another campaign. The native dashboard shows one campaign’s figures at a time, so it waits until that campaign is the shown one.";
pub const LATE_FRAMES: u64 = 1;
pub const WEAKER: f64 = 4.0;
pub const AFTER_UPDATE_NS: u64 = 1_000_000;
pub const PROJECTION_THREADS: usize = 2;
pub const NOT_BUILT: &str = "This widget’s family isn’t built in the native app yet. Its saved settings are retained.";

#[derive(Clone, Debug, PartialEq)]
pub struct Content {
    pub page: PageId,
    pub placements: Vec<Placement>,
    pub effective_options: BTreeMap<PlacementId, BTreeMap<String, app_state::layout::OptionValue>>,
    pub presentations: BTreeMap<PlacementId, dashboard_engine::Presentation>,
    pub unavailable: BTreeMap<PlacementId, String>,
    pub recording: RecordingId,
    pub role: app_state::session::Role,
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
    pub name: String,
    pub rect: Rect,
    drawn: Drawn,
    id: WidgetId,
    pub faults: Option<String>,
    pub patches: u64,
    seen: u64,
    pub hidden: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Follows {
    Player,
    Country(String, u32),
    Gone(String),
}

impl Follows {
    fn of(followed: &app_state::country::Followed<'_>) -> Self {
        match followed {
            app_state::country::Followed::Player => Follows::Player,
            app_state::country::Followed::Country { tag, slot } => Follows::Country((*tag).to_owned(), *slot),
            app_state::country::Followed::Gone { tag } => Follows::Gone((*tag).to_owned()),
        }
    }

    fn is(&self, followed: &app_state::country::Followed<'_>) -> bool {
        match (self, followed) {
            (Follows::Player, app_state::country::Followed::Player) => true,
            (Follows::Country(held, held_slot), app_state::country::Followed::Country { tag, slot }) => held == tag && held_slot == slot,
            (Follows::Gone(held), app_state::country::Followed::Gone { tag }) => held == tag,
            _ => false,
        }
    }
}

struct Inputs {
    follows: Vec<Follows>,
    player: Option<String>,
    countries: Option<Arc<[crate::header::Country]>>,
    editing: bool,
}

pub struct Shown<'a> {
    pub placements: &'a [Placement],
    pub page: &'a PageId,
    pub recording: &'a RecordingId,
    pub role: app_state::session::Role,
    pub branch: u64,
    pub extent: Extent,
    pub revision: u64,
    pub player: Option<&'a str>,
    pub countries: Option<&'a Arc<[crate::header::Country]>>,
    pub editing: bool,
}

pub struct Asks {
    pub generation: u64,
    pub asks: Vec<(Instance, Request)>,
    pub wanted: Wanted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HoveredDetail {
    pub placement: PlacementId,
    pub detail: std::sync::Arc<str>,
    pub subject: std::sync::Arc<str>,
    pub row_key: u64,
    pub hour: i32,
}

#[derive(Default)]
pub struct Dashboard {
    content: Option<Content>,
    page: Option<Page>,
    widgets: Vec<Widget>,
    generation: u64,
    epoch: u64,
    scrubbed: Option<(u64, u64, f64)>,
    pub stats: FrameStats,
    pub dropped: u64,
    pub delivered: u64,
    pub patched: bool,
    pub placed: u64,
    pub arranged: u64,
    pub failed: Vec<String>,
    pub asked: BTreeMap<SourceId, u64>,
    area: Rect,
    offset: f32,
    pub bottom: f32,
    waiting: Vec<(u64, Vec<Delivery>)>,
    hovered: Option<usize>,
    damaged: Vec<Damage>,
    spawn: Option<dashboard_engine::Spawn>,
    text: Option<Arc<dyn scene_marks::TextMeasure + Send + Sync>>,
    measure: Option<(u64, dashboard_engine::Measure)>,
    inputs: Option<Inputs>,
}

fn subject(title: &str) -> Subject {
    Subject { subject: title.to_lowercase(), things: "rows".into(), loading_label: None, pinned: false }
}

fn alone(title: &str, presentation: &dashboard_engine::Presentation, why: String, rect: Rect) -> Panel<Bars> {
    let frame = FrameContent { title: title.to_owned(), icon: presentation.icon.clone(), summary: None, country: None, views: None, time: None, editing: presentation.editing };
    let mut panel = Panel::new(frame, subject(title), (rect.width(), rect.height()));
    panel.set_zoom(f32::from(presentation.zoom) / 100.0);
    panel.set_body(Body::Unavailable { message: why });
    panel
}

fn present(page: &mut Page, presentations: Vec<dashboard_engine::Presentation>, times: Vec<dashboard_engine::TimeBind>) {
    for (at, (presentation, time)) in presentations.into_iter().zip(times).enumerate() {
        page.set_presentation(at, presentation);
        page.set_time(at, time);
    }
}

fn time_bind(mode: app_state::layout::TimeMode) -> dashboard_engine::TimeBind {
    match mode {
        app_state::layout::TimeMode::Follow => dashboard_engine::TimeBind::Follow,
        app_state::layout::TimeMode::Campaign => dashboard_engine::TimeBind::Campaign,
        app_state::layout::TimeMode::Pin(hour) => dashboard_engine::TimeBind::Pin(hour),
        app_state::layout::TimeMode::Range { from, to } => dashboard_engine::TimeBind::Range { from, to },
    }
}

enum Resolved {
    Engine(Box<(dashboard_engine::Placement, dashboard_engine::Presentation, dashboard_engine::TimeBind)>),
    Alone(Box<Panel<Bars>>),
}

fn resolve(content: &Content, placement: &Placement, rect: Rect) -> (String, Resolved) {
    let effective = content.effective_options.get(&placement.id).unwrap_or(&placement.options);
    let presentation = content.presentations.get(&placement.id).cloned().unwrap_or_default();
    let built = crate::catalogue::find(&placement.view).map(|view| (view, crate::catalogue::options(view, effective)));
    let elsewhere = matches!(placement.reads, app_state::layout::Reads::Role(role) if role != content.role);
    let titled = |view: &dashboard_engine::Placement| placement.title.clone().unwrap_or_else(|| view.view.title.to_owned());
    let lone = |title: String, why: String| {
        let panel = alone(&title, &presentation, why, rect);
        (title, Resolved::Alone(Box::new(panel)))
    };
    match (built, content.unavailable.get(&placement.id)) {
        (Some((view, _)), _) if elsewhere => lone(placement.title.clone().unwrap_or_else(|| view.title.to_owned()), ASSIGNED.to_owned()),
        (Some((view, _)), Some(why)) => lone(placement.title.clone().unwrap_or_else(|| view.title.to_owned()), why.clone()),
        (Some((view, Ok(options))), None) => {
            let built = dashboard_engine::Placement { key: u64::from(placement.id.0), view, options, rect };
            (titled(&built), Resolved::Engine(Box::new((built, presentation.clone(), time_bind(placement.time)))))
        }
        (Some((view, Err(why))), None) => lone(placement.title.clone().unwrap_or_else(|| view.title.to_owned()), why),
        (None, _) => lone(placement.title.clone().unwrap_or_else(|| placement.view.kind.clone()), NOT_BUILT.to_owned()),
    }
}

pub fn update_budget(frame_rate: f64, spent: u64) -> u64 {
    let frame = (1e9 / frame_rate / WEAKER) as u64;
    frame.saturating_sub(AFTER_UPDATE_NS).saturating_sub(spent)
}

pub fn aggregate(progress: &[(Instance, Progress)]) -> Progress {
    let mut counted: Vec<&Instance> = Vec::with_capacity(progress.len());
    let mut sum = Progress::default();
    for (instance, p) in progress {
        if counted.contains(&instance) {
            continue;
        }
        counted.push(instance);
        sum = Progress { hours_baked: sum.hours_baked + p.hours_baked, hours: sum.hours + p.hours, days_baked: sum.days_baked + p.days_baked, days: sum.days + p.days, revision: 0 };
    }
    sum
}

pub fn clock(sample: &Sample, frame_rate: f64) -> Clock {
    Clock { position: sample.position, speed: if sample.playing { sample.hours_per_second } else { 0.0 }, frame_rate, playing: sample.playing, generation: sample.generation }
}

const EPOCH: u64 = 1 << 40;

impl Dashboard {
    pub fn detached(spawn: dashboard_engine::Spawn, text: Arc<dyn scene_marks::TextMeasure + Send + Sync>) -> Self {
        Self { spawn: Some(spawn), text: Some(text), ..Self::default() }
    }

    fn measure(&mut self, cx: &Ctx<'_>) {
        let Some(text) = self.text.as_ref().filter(|_| self.measure.as_ref().is_none_or(|(revision, _)| *revision != cx.revision)) else { return };
        let (tokens, styles, text, revision) = (cx.tokens.clone(), *cx.styles, Arc::clone(text), cx.revision);
        let measure: dashboard_engine::Measure = Arc::new(move |f: &mut dyn FnMut(&Ctx<'_>)| f(&Ctx::new(&tokens, &styles, &*text, revision)));
        if let Some(page) = self.page.as_mut() {
            page.set_measure(Some(Arc::clone(&measure)));
        }
        self.measure = Some((revision, measure));
    }

    pub fn clock(&mut self, sample: &Sample, frame_rate: f64) -> Clock {
        let plain = clock(sample, frame_rate);
        let moved = !sample.playing && self.scrubbed.is_some_and(|(generation, branch, position)| generation == sample.generation && branch == sample.branch && position != sample.position);
        if moved {
            self.epoch = self.epoch.wrapping_add(1);
        }
        self.scrubbed = Some((sample.generation, sample.branch, sample.position));
        Clock { generation: plain.generation.wrapping_add(self.epoch.wrapping_mul(EPOCH)), ..plain }
    }

    pub fn ask_again(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
    }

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

    fn presentations_only(&self, content: &Content) -> bool {
        let Some(held) = self.content.as_ref() else { return false };
        let alone_unchanged = self.widgets.iter().filter(|widget| matches!(widget.drawn, Drawn::Alone(_))).all(|widget| held.presentations.get(&widget.placement) == content.presentations.get(&widget.placement));
        alone_unchanged && held.page == content.page && held.placements == content.placements && held.effective_options == content.effective_options && held.unavailable == content.unavailable
    }

    fn same_base(&self, content: &Content) -> bool {
        self.page.is_some() && self.content.as_ref().is_some_and(|held| held.recording == content.recording && held.role == content.role && held.branch == content.branch && held.extent == content.extent && held.revision == content.revision)
    }

    fn build(&mut self, content: &Content, rects: &BTreeMap<PlacementId, Rect>, renderer: &mut Renderer) -> Result<(Vec<dashboard_engine::Placement>, Vec<dashboard_engine::Presentation>, Vec<dashboard_engine::TimeBind>), String> {
        let mut kept: BTreeMap<PlacementId, WidgetId> = BTreeMap::new();
        for widget in self.widgets.drain(..) {
            if matches!(widget.drawn, Drawn::Engine(_)) {
                kept.insert(widget.placement, widget.id);
            } else {
                let _ = renderer.remove_widget(widget.id);
            }
        }
        let mut engine = Vec::new();
        let mut presentations = Vec::new();
        let mut times = Vec::new();
        for placement in &content.placements {
            let Some(rect) = rects.get(&placement.id).copied() else { continue };
            let (title, drawn) = match resolve(content, placement, rect) {
                (title, Resolved::Engine(resolved)) => {
                    let (built, presentation, time) = *resolved;
                    engine.push(built);
                    presentations.push(presentation);
                    times.push(time);
                    (title, Drawn::Engine(engine.len() - 1))
                }
                (title, Resolved::Alone(panel)) => (title, Drawn::Alone(panel)),
            };
            let reuse = matches!(drawn, Drawn::Engine(_)).then(|| kept.remove(&placement.id)).flatten();
            let id = match reuse {
                Some(id) => {
                    let _ = renderer.set_placement(id, scene_render::Placement { rect: self.scrolled(rect), layer: Layer::Page });
                    id
                }
                None => renderer.add_widget(scene_render::Placement { rect: self.scrolled(rect), layer: Layer::Page }).map_err(|error| error.to_string())?,
            };
            let label = crate::catalogue::find(&placement.view).map(|view| view.label).filter(|label| !label.is_empty());
            let name = label.map_or_else(|| title.clone(), |label| format!("{title} · {label}"));
            self.widgets.push(Widget { placement: placement.id, title, name, rect, drawn, id, faults: None, patches: 0, seen: u64::MAX, hidden: false });
        }
        for id in kept.into_values() {
            let _ = renderer.remove_widget(id);
        }
        Ok((engine, presentations, times))
    }

    pub fn holds<'a>(&self, shown: &Shown<'_>, followed: impl Fn(&Placement) -> app_state::country::Followed<'a>) -> bool {
        let (Some(content), Some(inputs)) = (self.content.as_ref(), self.inputs.as_ref()) else { return false };
        let countries = match (inputs.countries.as_ref(), shown.countries) {
            (Some(held), Some(now)) => Arc::ptr_eq(held, now) || **held == **now,
            (None, None) => true,
            _ => false,
        };
        content.placements == shown.placements
            && content.page == *shown.page
            && content.recording == *shown.recording
            && (content.role, content.branch, content.extent, content.revision) == (shown.role, shown.branch, shown.extent, shown.revision)
            && inputs.player.as_deref() == shown.player
            && inputs.editing == shown.editing
            && countries
            && inputs.follows.len() == shown.placements.len()
            && inputs.follows.iter().zip(shown.placements).all(|(held, placement)| held.is(&followed(placement)))
    }

    pub fn remember<'a>(&mut self, shown: &Shown<'_>, followed: impl Fn(&Placement) -> app_state::country::Followed<'a>) {
        self.inputs = Some(Inputs { follows: shown.placements.iter().map(|placement| Follows::of(&followed(placement))).collect(), player: shown.player.map(str::to_owned), countries: shown.countries.map(Arc::clone), editing: shown.editing });
    }

    pub fn show_held(&mut self, rects: &BTreeMap<PlacementId, Rect>, area: Rect, height: f32, renderer: &mut Renderer) {
        self.bottom = height;
        self.area = area;
        self.place(rects, renderer);
        self.reveal();
    }

    pub fn show(&mut self, content: Content, rects: &BTreeMap<PlacementId, Rect>, area: Rect, height: f32, renderer: &mut Renderer) -> Result<(), String> {
        self.bottom = height;
        self.area = area;
        if self.content.as_ref() == Some(&content) {
            self.place(rects, renderer);
            self.reveal();
            return Ok(());
        }
        if self.same_base(&content) && self.presentations_only(&content) {
            if let Some(page) = self.page.as_mut() {
                for widget in &self.widgets {
                    if let (Drawn::Engine(index), Some(presentation)) = (&widget.drawn, content.presentations.get(&widget.placement)) {
                        page.set_presentation(*index, presentation.clone());
                    }
                }
            }
            self.content = Some(content);
            self.place(rects, renderer);
            self.reveal();
            return Ok(());
        }
        if self.same_base(&content) {
            let (placements, presentations, times) = self.build(&content, rects, renderer)?;
            if let Some(page) = self.page.as_mut() {
                page.arrange(placements).map_err(|error| error.to_string())?;
                present(page, presentations, times);
            }
            self.arranged += 1;
            self.content = Some(content);
            self.reveal();
            return Ok(());
        }
        self.clear(renderer);
        self.generation += 1;
        let span = timeline::Span::new(content.extent.first, content.extent.last).ok_or("The shown history holds no hours.")?;
        let (placements, presentations, times) = self.build(&content, rects, renderer)?;
        let mut page = Page::new(placements, span).map_err(|error| error.to_string())?;
        page.set_late(LATE_FRAMES);
        page.set_spawn(self.spawn.clone());
        page.set_measure(self.measure.as_ref().map(|(_, measure)| Arc::clone(measure)));
        present(&mut page, presentations, times);
        self.page = Some(page);
        self.content = Some(content);
        self.reveal();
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

    fn reveal(&mut self) {
        let area = self.area;
        let offset = self.offset;
        for widget in &mut self.widgets {
            let rect = Rect::new(widget.rect.x0, widget.rect.y0 - offset, widget.rect.x1, widget.rect.y1 - offset);
            widget.hidden = !rect.intersects(&area);
            if let (Drawn::Engine(index), Some(page)) = (&widget.drawn, self.page.as_mut()) {
                page.show(*index, !widget.hidden);
            }
        }
    }

    pub fn wanted_art(&self) -> Vec<std::sync::Arc<str>> {
        let Some(page) = self.page.as_ref() else { return Vec::new() };
        let mut out: Vec<std::sync::Arc<str>> = Vec::new();
        for widget in self.widgets.iter().filter(|widget| !widget.hidden) {
            let Drawn::Engine(index) = widget.drawn else { continue };
            for handle in page.hosted(index).wants() {
                if !out.contains(handle) {
                    out.push(std::sync::Arc::clone(handle));
                }
            }
        }
        out
    }

    pub fn tooltips(&self) -> Vec<(usize, widget_core::tooltip::Tooltip)> {
        let Some(page) = self.page.as_ref() else { return Vec::new() };
        self.widgets
            .iter()
            .enumerate()
            .filter_map(|(at, widget)| match widget.drawn {
                Drawn::Engine(index) if !widget.hidden => page.hosted(index).tooltip().map(|tip| (at, tip)),
                _ => None,
            })
            .collect()
    }

    pub fn hovered_detail(&self, at: usize) -> Option<HoveredDetail> {
        let widget = self.widgets.get(at)?;
        let Drawn::Engine(index) = widget.drawn else { return None };
        let page = self.page.as_ref()?;
        let panel = page.hosted(index).panel().downcast_ref::<Panel<widget_table::TableFamily>>()?;
        let model = panel.model()?;
        let layout = panel.layout()?;
        let target = <widget_table::TableFamily as widget_core::Family>::pointed(model, panel.state(), layout)?;
        let row_key = target.row()?;
        let row = model.rows().position(row_key)?;
        let detail = model.rows().info(row).detail.as_ref()?;
        Some(HoveredDetail {
            placement: widget.placement,
            detail: std::sync::Arc::clone(&detail.detail),
            subject: std::sync::Arc::clone(&detail.subject),
            row_key: scene_marks::Key::of(&*row_key.0).0,
            hour: model.hour(),
        })
    }

    pub fn side(&self, placement: PlacementId, dataset: &dataset::Descriptor) -> Option<views::Side> {
        let widget = self.widgets.iter().find(|widget| widget.placement == placement)?;
        let Drawn::Engine(index) = widget.drawn else { return None };
        self.page.as_ref()?.beside_of(index, dataset).map(|(side, _)| side.clone())
    }

    pub fn source_of(&self, at: usize) -> Option<SourceId> {
        match (self.widgets.get(at).map(|widget| &widget.drawn), self.page.as_ref()) {
            (Some(Drawn::Engine(index)), Some(page)) => Some(page.hosted(*index).source()),
            _ => None,
        }
    }

    pub fn asks(&mut self, clock: &Clock) -> Option<Asks> {
        self.offer();
        let page = self.page.as_mut()?;
        let frame = page.frame(clock);
        self.damaged.extend(frame.damaged);
        for request in &frame.requests {
            *self.asked.entry(request.source).or_default() += 1;
        }
        self.asked.retain(|source, _| page.engine().is_live(*source));
        if frame.requests.is_empty() {
            return None;
        }
        let asks = frame.requests.into_iter().map(|request| (page.engine().instance(request.source).clone(), request)).collect();
        Some(Asks { generation: self.generation, asks, wanted: page.wanted() })
    }

    pub fn take_damaged(&mut self) -> Vec<Damage> {
        std::mem::take(&mut self.damaged)
    }

    pub fn timed(&self) -> Vec<PlacementId> {
        (0..self.widgets.len()).filter(|at| self.body(*at).is_some_and(|body| matches!(body, Body::Loading { .. } | Body::Waiting | Body::Held { .. }))).map(|at| self.widgets[at].placement).collect()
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

    pub fn offer(&mut self) {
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

    pub fn progressed(&mut self, generation: u64, progress: Vec<(Instance, Progress)>) {
        let Some(page) = self.page.as_mut().filter(|_| generation == self.generation) else { return };
        for (instance, progress) in progress {
            page.set_progress(&instance, progress);
        }
    }

    pub fn unplanned(&mut self, generation: u64, reasons: Vec<(Instance, Option<std::sync::Arc<str>>)>) {
        let Some(page) = self.page.as_mut().filter(|_| generation == self.generation) else { return };
        for (instance, why) in reasons {
            page.set_waiting(&instance, why);
        }
    }

    pub fn bake_ended(&mut self, generation: u64) {
        if let Some(page) = self.page.as_mut().filter(|_| generation == self.generation) {
            page.bake_ended();
        }
    }

    pub fn update(&mut self, cx: &Ctx<'_>, clock: &Clock, dt: f32, fades: Fades, reduced: bool, budget: u64, renderer: &mut Renderer) -> Result<(), String> {
        let mut failed = None;
        let ids: Vec<(usize, WidgetId)> = self.widgets.iter().filter_map(|widget| match widget.drawn {
            Drawn::Engine(at) => Some((at, widget.id)),
            Drawn::Alone(_) => None,
        }).collect();
        self.measure(cx);
        if let Some(page) = self.page.as_mut() {
            page.set_reduced(reduced);
            page.set_budget(budget);
            let mut patched = Vec::new();
            let mut apply = |at: usize, patch: Patch| {
                if patch.is_empty() {
                    return;
                }
                if patch.bytes() > 0 {
                    patched.push(at);
                }
                if let Some((_, id)) = ids.iter().find(|(index, _)| *index == at)
                    && let Err(error) = renderer.apply(*id, &patch)
                {
                    failed.get_or_insert(error.to_string());
                }
            };
            self.stats = page.update(cx, clock, dt, fades, &mut apply);
            for widget in &mut self.widgets {
                if let Drawn::Engine(index) = widget.drawn
                    && patched.contains(&index)
                {
                    widget.patches += 1;
                }
            }
        }
        self.patched = self.stats.patch_bytes > 0;
        let mut changed: Vec<usize> = Vec::new();
        for (at, widget) in self.widgets.iter_mut().enumerate() {
            match &mut widget.drawn {
                Drawn::Alone(panel) => {
                    if !panel.needs_rebuild(cx) {
                        continue;
                    }
                    panel.rebuild(cx, Fades::NONE);
                    panel.pose(cx, &widget_core::pose::Clock::still(0.0));
                    let patch = panel.patch();
                    drop(panel.recycle());
                    self.patched |= patch.bytes() > 0;
                    changed.push(at);
                    if let Err(error) = renderer.apply(widget.id, &patch) {
                        failed.get_or_insert(error.to_string());
                    }
                }
                Drawn::Engine(_) if widget.patches != widget.seen => {
                    widget.seen = widget.patches;
                    changed.push(at);
                }
                Drawn::Engine(_) => {}
            }
        }
        for at in changed {
            if let Some(Body::Failed { failure, .. }) = self.body(at) {
                let named = format!("{failure:?}");
                if !self.failed.contains(&named) {
                    self.failed.push(named);
                }
            }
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

    pub fn chart(&self, at: usize) -> Option<(usize, u64)> {
        let Drawn::Engine(index) = &self.widgets.get(at)?.drawn else { return None };
        let panel = self.page.as_ref()?.hosted(*index).panel().downcast_ref::<Panel<widget_time_chart::TimeChart>>()?;
        let lines = &panel.layout()?.lines;
        Some((lines.len(), lines.iter().map(|line| line.points).sum()))
    }

    pub fn shown_hour(&self, at: usize) -> Option<dashboard_engine::Shown> {
        match &self.widgets.get(at)?.drawn {
            Drawn::Engine(index) => self.page.as_ref()?.hosted(*index).shown(),
            Drawn::Alone(_) => None,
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

    pub fn scrolled(&self, rect: Rect) -> Rect {
        Rect::new(rect.x0, rect.y0 - self.offset, rect.x1, rect.y1 - self.offset)
    }

    pub fn shown_rect(&self, widget: &Widget) -> Rect {
        self.scrolled(widget.rect)
    }

    pub fn offset(&self) -> f32 {
        self.offset
    }

    pub fn raise(&self, placement: PlacementId, renderer: &mut Renderer) {
        if let Some(widget) = self.widgets.iter().find(|widget| widget.placement == placement) {
            let _ = renderer.raise(widget.id);
        }
    }

    pub fn scroll(&mut self, offset: f32, renderer: &mut Renderer) {
        if offset == self.offset {
            return;
        }
        self.offset = offset;
        for widget in &self.widgets {
            let _ = renderer.set_placement(widget.id, scene_render::Placement { rect: self.shown_rect(widget), layer: Layer::Page });
        }
        self.reveal();
    }

    pub fn visible(&self) -> usize {
        self.widgets.iter().filter(|widget| !widget.hidden).count()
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

    pub fn input(&mut self, at: usize, cx: &Ctx<'_>, input: Input) -> dashboard_engine::Handled {
        let Some(widget) = self.widgets.get_mut(at) else { return dashboard_engine::Handled { intents: Vec::new(), used: false } };
        match (&mut widget.drawn, self.page.as_mut()) {
            (Drawn::Engine(index), Some(page)) => page.input(*index, cx, input),
            (Drawn::Alone(panel), _) => {
                let rect = widget.rect;
                let local = |p: scene_marks::Point| scene_marks::Point::new(p.x - rect.x0, p.y - rect.y0);
                let intents = match input {
                    Input::Move(p) => panel.pointer_move(cx, local(p)),
                    Input::Leave => panel.pointer_leave(cx),
                    Input::Press(p, b) => panel.press(cx, local(p), b),
                    Input::Release(p, b) => panel.release(cx, local(p), b),
                    Input::Wheel { at: p, delta } => panel.wheel(cx, local(p), delta),
                    Input::Key { nav, mods, time_ms } => panel.key(cx, nav, mods, time_ms),
                    Input::Focus(on) => panel.focus(cx, on),
                };
                let used = !intents.is_empty();
                dashboard_engine::Handled { intents, used }
            }
            (Drawn::Engine(_), None) => dashboard_engine::Handled { intents: Vec::new(), used: false },
        }
    }

    pub fn activate(&mut self, at: usize, cx: &Ctx<'_>, key: scene_marks::Key) -> Vec<Intent> {
        let Some(widget) = self.widgets.get_mut(at) else { return Vec::new() };
        match (&mut widget.drawn, self.page.as_mut()) {
            (Drawn::Engine(index), Some(page)) => page.activate(*index, cx, key),
            (Drawn::Alone(panel), _) => panel.activate(cx, key),
            (Drawn::Engine(_), None) => Vec::new(),
        }
    }

    pub fn zoom_of(&self, at: usize) -> f32 {
        let Some(widget) = self.widgets.get(at) else { return 1.0 };
        self.content
            .as_ref()
            .and_then(|content| content.presentations.get(&widget.placement))
            .map_or(1.0, |presentation| f32::from(presentation.zoom) / 100.0)
    }

    pub fn hover(&mut self, at: Option<usize>, cx: &Ctx<'_>) -> Vec<Intent> {
        if self.hovered == at {
            return Vec::new();
        }
        let left = std::mem::replace(&mut self.hovered, at);
        left.map(|left| self.input(left, cx, Input::Leave).intents).unwrap_or_default()
    }

    pub fn retry(&mut self, at: usize) -> bool {
        match (self.widgets.get(at).map(|widget| &widget.drawn), self.page.as_mut()) {
            (Some(Drawn::Engine(index)), Some(page)) => page.retry(*index),
            _ => false,
        }
    }
}

pub const NO_FRAME: &str = "No export frame was begun on this page";
pub const ANOTHER_FRAME: &str = "Readiness was asked for another frame than the one begun on this page";

pub struct Settled {
    pub key: FrameKey,
    pub missing: Vec<readiness::Missing>,
}

struct Exported {
    key: u64,
    drawn: Drawn,
    id: WidgetId,
}

pub struct Export {
    page: Page,
    widgets: Vec<Exported>,
    key: Option<FrameKey>,
    motion: (f32, f32, bool),
    posed: bool,
    missing: Vec<readiness::Missing>,
    questions: Vec<Question>,
}

impl Export {
    pub fn new(placements: Vec<dashboard_engine::Placement>, times: Vec<dashboard_engine::TimeBind>, presentations: Vec<dashboard_engine::Presentation>, extent: timeline::Span, renderer: &mut Renderer) -> Result<Self, String> {
        let mut widgets = Vec::with_capacity(placements.len());
        for (index, placement) in placements.iter().enumerate() {
            let id = renderer.add_widget(scene_render::Placement { rect: placement.rect, layer: Layer::Page }).map_err(|error| error.to_string())?;
            widgets.push(Exported { key: placement.key, drawn: Drawn::Engine(index), id });
        }
        let mut page = Page::new(placements, extent).map_err(|error| error.to_string())?;
        present(&mut page, presentations, times);
        Ok(Self { page, widgets, key: None, motion: (0.0, f32::INFINITY, false), posed: false, missing: Vec::new(), questions: Vec::new() })
    }

    pub fn of(content: &Content, rects: &BTreeMap<PlacementId, Rect>, renderer: &mut Renderer) -> Result<Self, String> {
        let span = timeline::Span::new(content.extent.first, content.extent.last).ok_or("The shown history holds no hours.")?;
        let (mut engine, mut presentations, mut times, mut alone) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for placement in &content.placements {
            let Some(rect) = rects.get(&placement.id).copied() else { continue };
            match resolve(content, placement, rect).1 {
                Resolved::Engine(resolved) => {
                    let (built, presentation, time) = *resolved;
                    engine.push(built);
                    presentations.push(presentation);
                    times.push(time);
                }
                Resolved::Alone(panel) => alone.push((u64::from(placement.id.0), rect, panel)),
            }
        }
        let mut export = Self::new(engine, times, presentations, span, renderer)?;
        for (key, rect, panel) in alone {
            let id = renderer.add_widget(scene_render::Placement { rect, layer: Layer::Page }).map_err(|error| error.to_string())?;
            export.widgets.push(Exported { key, drawn: Drawn::Alone(panel), id });
        }
        Ok(export)
    }

    pub fn begin(&mut self, frame: &PlannedFrame) -> Vec<Question> {
        self.key = Some(frame.key);
        self.posed = false;
        self.missing.clear();
        self.questions.clear();
        let mut participants = Vec::new();
        let (mut playing, mut interval, mut reset) = (false, f32::INFINITY, false);
        for planned in &frame.participants {
            let at = |hour: i32| At { revision: planned.revision, line: planned.line, hour };
            let participant = match &planned.state {
                ParticipantState::Ready(sample) => {
                    playing |= sample.motion.playing;
                    reset |= sample.motion.reset_continuity;
                    if sample.motion.hours_per_second > 0.0 {
                        interval = (1.0 / sample.motion.hours_per_second) as f32;
                    }
                    Participant::Read { at: at(sample.source_hour), next: sample.next_pose_hour.map(at), fraction: sample.pose_fraction as f32 }
                }
                ParticipantState::Absent(absent) => {
                    self.missing.push(readiness::Missing { placement: planned.placement, hour: absent.source_hour, absence: absent.absence });
                    let missing = match absent.absence {
                        Absence::Gap { first, last } => Missing::Gap { first, last },
                        Absence::Outside { first, last } => Missing::Outside { first, last },
                    };
                    Participant::Absent { hour: absent.source_hour, missing }
                }
            };
            participants.push((planned.placement.0, participant));
        }
        self.motion = (frame.virtual_time.dt_seconds as f32, interval, reset);
        self.page.exact(frame.key.generation, playing, participants);
        self.page.exact_questions()
    }

    pub fn questions(&mut self) -> Vec<Question> {
        std::mem::take(&mut self.questions)
    }

    pub fn answer(&mut self, question: &Question, reply: Reply) -> Result<(), Rejected> {
        self.page.exact_answer(question, reply)
    }

    pub fn wanted_art(&self) -> Vec<Arc<str>> {
        let mut out: Vec<Arc<str>> = Vec::new();
        for widget in &self.widgets {
            let Drawn::Engine(index) = widget.drawn else { continue };
            for handle in self.page.hosted(index).wants() {
                if !out.contains(handle) {
                    out.push(Arc::clone(handle));
                }
            }
        }
        out
    }

    pub fn body(&self, key: u64) -> Option<&Body> {
        let widget = self.widgets.iter().find(|widget| widget.key == key)?;
        Some(match &widget.drawn {
            Drawn::Engine(index) => self.page.hosted(*index).body(),
            Drawn::Alone(panel) => panel.body(),
        })
    }

    pub fn ready(&mut self, key: &FrameKey, cx: &Ctx<'_>, renderer: &mut Renderer) -> Readiness<Settled> {
        let failed = |name: &str| Readiness::Failed(vec![readiness::Failed { placement: None, name: name.to_owned() }]);
        let Some(held) = self.key else { return failed(NO_FRAME) };
        if held != *key {
            return failed(ANOTHER_FRAME);
        }
        let (dt, interval, reset) = self.motion;
        if let Err(why) = self.update(cx, 0.0, interval, reset, renderer) {
            return failed(&why);
        }
        self.questions.extend(self.page.exact_questions());
        match self.page.exact_state() {
            ExactState::Cancelled => return Readiness::Cancelled,
            ExactState::Outstanding(outstanding) => {
                let placement = |key: u64| PlacementKey(key);
                let named: Vec<readiness::Failed> = outstanding.iter().filter_map(|(key, held)| match held {
                    Outstanding::Failed(name) => Some(readiness::Failed { placement: Some(placement(*key)), name: name.clone() }),
                    _ => None,
                }).collect();
                if !named.is_empty() {
                    return Readiness::Failed(named);
                }
                return Readiness::Waiting(outstanding.into_iter().filter_map(|(key, held)| {
                    let on = match held {
                        Outstanding::Answer(hour) => Wait::Answer { hour },
                        Outstanding::Side(hour) => Wait::Side { hour },
                        Outstanding::NextPose(hour) => Wait::NextPose { hour },
                        Outstanding::Picture(hour) => Wait::Picture { hour },
                        Outstanding::Failed(_) => return None,
                    };
                    Some(readiness::Waiting { placement: placement(key), on })
                }).collect());
            }
            ExactState::Settled => {}
        }
        let mut art = Vec::new();
        for widget in &self.widgets {
            let Drawn::Engine(index) = widget.drawn else { continue };
            for handle in self.page.hosted(index).wants().iter().filter(|handle| cx.art.sprite(handle).is_none()) {
                art.push(readiness::Waiting { placement: PlacementKey(widget.key), on: Wait::Art(Arc::clone(handle)) });
            }
        }
        if !art.is_empty() {
            return Readiness::Waiting(art);
        }
        if !std::mem::replace(&mut self.posed, true)
            && let Err(why) = self.update(cx, dt, interval, reset, renderer)
        {
            return failed(&why);
        }
        Readiness::Ready(Settled { key: held, missing: self.missing.clone() })
    }

    fn update(&mut self, cx: &Ctx<'_>, dt: f32, interval: f32, reset: bool, renderer: &mut Renderer) -> Result<(), String> {
        let mut failed = None;
        let ids: Vec<(usize, WidgetId)> = self.widgets.iter().filter_map(|widget| match widget.drawn {
            Drawn::Engine(at) => Some((at, widget.id)),
            Drawn::Alone(_) => None,
        }).collect();
        self.page.exact_update(cx, dt, interval, reset, |at, patch| {
            if let Some((_, id)) = ids.iter().find(|(index, _)| *index == at)
                && let Err(error) = renderer.apply(*id, &patch)
            {
                failed.get_or_insert(error.to_string());
            }
        });
        for widget in &mut self.widgets {
            if let Drawn::Alone(panel) = &mut widget.drawn {
                panel.rebuild(cx, Fades::NONE);
                panel.pose(cx, &widget_core::pose::Clock::still(0.0));
                let patch = panel.patch();
                drop(panel.recycle());
                if let Err(error) = renderer.apply(widget.id, &patch) {
                    failed.get_or_insert(error.to_string());
                }
            }
        }
        failed.map_or(Ok(()), Err)
    }
}

#[cfg(test)]
mod tests {
    use dashboard_engine::Progress;
    use dataset::catalogue::{ARMY, FACTORIES};

    #[test]
    fn adding_a_second_width_of_one_dataset_does_not_change_aggregate_bake_progress() {
        let (score, subjects) = (FACTORIES.instance(FACTORIES.defaults()), ARMY.instance(ARMY.defaults()));
        let baked = Progress { hours_baked: 1_000, hours: 1_000, days_baked: 42, days: 42, revision: 0 };
        let unbaked = Progress { hours_baked: 0, hours: 1_000, days_baked: 0, days: 42, revision: 0 };
        let one = super::aggregate(&[(score.clone(), baked), (subjects.clone(), unbaked)]);
        let two = super::aggregate(&[(score.clone(), baked), (score, baked), (subjects, unbaked)]);
        assert_eq!(one, Progress { hours_baked: 1_000, hours: 2_000, days_baked: 42, days: 84, revision: 0 }, "two datasets, one baked: half");
        assert_eq!(two, one, "a second width of the baked chart is the same instance and counts once");
    }

    #[test]
    fn alternating_two_widths_keeps_request_counters_bounded_by_live_sources() {
        let view = ::catalogue::view("game-score", "lines").expect("the game score chart is listed");
        let rect = |width: f32| scene_marks::Rect::new(0.0, 0.0, width, 300.0);
        let placement = dashboard_engine::Placement { key: 0, view, options: view.options(Vec::new()).unwrap(), rect: rect(640.0) };
        let mut dashboard = super::Dashboard { page: Some(dashboard_engine::Page::new(vec![placement], timeline::Span::new(0, 5_000).unwrap()).unwrap()), ..super::Dashboard::default() };
        let clock = dashboard_engine::Clock { position: 4_000.0, speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
        for turn in 0..20 {
            dashboard.page.as_mut().unwrap().place(0, rect(if turn % 2 == 0 { 1_400.0 } else { 640.0 }));
            assert!(dashboard.asks(&clock).is_some(), "turn {turn}: the new width's source asks");
        }
        let live = dashboard.page.as_ref().unwrap().sources().count();
        assert_eq!(dashboard.asked.len(), live, "one counter per live source, not one per source ever made");
    }

    #[test]
    fn during_a_drag_each_frame_asks_the_pointers_hour_shows_it_when_answered_and_wants_nothing_older() {
        use dashboard_engine::{Content, Delivery, Found, Request};
        let view = ::catalogue::view("army-size", "table").expect("the army table is listed");
        let placement = dashboard_engine::Placement { key: 0, view, options: view.options(Vec::new()).unwrap(), rect: scene_marks::Rect::new(0.0, 0.0, 640.0, 300.0) };
        let mut dashboard = super::Dashboard { page: Some(dashboard_engine::Page::new(vec![placement], timeline::Span::new(0, 5_000).unwrap()).unwrap()), ..super::Dashboard::default() };
        let sample = |hour: i32| playback_clock::Sample { branch: 1, position: f64::from(hour) + 0.5, playing: false, hours_per_second: 1.0, generation: 3 };
        let answer = |request: &Request| Delivery { request: request.clone(), found: Found::Reading { shows: request.hour, quality: timeline::Quality::Exact, content: Content::Table(std::sync::Arc::new(dataset::State::default())) } };
        let mut in_flight: Vec<Request> = Vec::new();
        for (frame, hour) in [100, 400, 250, 251, 90, 3_000, 2_999, 2_998, 10, 11].into_iter().enumerate() {
            let clock = dashboard.clock(&sample(hour), 60.0);
            let asks = dashboard.asks(&clock).unwrap_or_else(|| panic!("the pointer's new hour {hour} is asked in its frame"));
            assert!(asks.asks.iter().all(|(_, request)| request.hour == hour), "only the pointer's hour is asked: {:?}", asks.asks.iter().map(|(_, request)| request.hour).collect::<Vec<_>>());
            assert!(in_flight.iter().all(|request| !asks.wanted.wants(request)), "at hour {hour}, an ask still in flight for an earlier pointer hour is no longer wanted, so the reader skips it");
            in_flight = asks.asks.iter().map(|(_, request)| request.clone()).collect();
            if frame % 2 == 1 {
                continue;
            }
            dashboard.arrived(dashboard.generation(), in_flight.drain(..).map(|request| answer(&request)).collect());
            let _ = dashboard.asks(&clock);
            let page = dashboard.page.as_ref().unwrap();
            for (source, instance) in page.sources() {
                let decision = page.engine().decide(source, false);
                assert_eq!((decision.hour, &decision.body), (hour, &widget_core::Body::Picture), "{instance} shows the pointer's hour in the frame it was answered");
            }
        }
    }
}
