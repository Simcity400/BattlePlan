use std::collections::BTreeMap;
use std::sync::Arc;

use app_state::layout::{PageId, Placement, PlacementId};
use app_state::session::{RecordingId, Role};
use dashboard_engine::live::At;
use dashboard_engine::{Clock, Delivery, ExactState, FrameStats, Input, Missing, Outstanding, Page, Participant, Question, Rejected, Reply, Request, SourceId, Wanted};
use video_export::readiness::{self, Readiness, Wait};
use video_export::schedule::frame_plan::{Absence, ParticipantState, PlacementKey, PlannedFrame};
use video_export::FrameKey;
use dataset::Instance;
use playback_clock::{Extent, Sample};
use scene_marks::{Fades, Patch, Rect};
use scene_render::{Layer, Renderer, WidgetId};
use widget_core::empty::Family as EmptyFamily;
use widget_core::body::Subject;
use widget_core::{Body, Ctx, FrameContent, Intent, Panel};

pub const ASSIGNED: &str = "This widget reads another campaign. The native dashboard shows one campaign’s figures at a time, so it waits until that campaign is the shown one.";
pub const LATE_FRAMES: u64 = 1;
pub const UPDATE_SHARE: f64 = 0.65;
pub const AFTER_UPDATE_NS: u64 = 1_250_000;
pub const UNDRAWN: &str = "couldn’t be drawn";
pub const NOT_BUILT: &str = "This widget’s family isn’t built in the native app yet. Its saved settings are retained.";

#[derive(Clone, Debug, PartialEq)]
pub struct Content {
    pub page: PageId,
    pub placements: Vec<Placement>,
    pub effective_options: BTreeMap<PlacementId, BTreeMap<String, app_state::layout::OptionValue>>,
    pub presentations: BTreeMap<PlacementId, dashboard_engine::Presentation>,
    pub unavailable: BTreeMap<PlacementId, String>,
    pub waiting: std::collections::BTreeSet<PlacementId>,
    pub recording: RecordingId,
    pub country_colours: Option<views::CountryColours>,
    pub role: Option<Role>,
    pub branch: u64,
    pub extent: Extent,
    pub revision: u64,
    pub compared: Vec<Track>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub role: Role,
    pub recording: RecordingId,
    pub country_colours: Option<views::CountryColours>,
    pub revision: String,
    pub branch: u64,
    pub extent: Extent,
    pub offset: Option<i32>,
}

impl Track {
    fn same_base(&self, other: &Track) -> bool {
        self.role == other.role && self.recording == other.recording && self.revision == other.revision && self.branch == other.branch && self.extent == other.extent
    }

    fn outside(&self, position: f64) -> bool {
        self.offset.is_none_or(|offset| outside(self.extent, position + f64::from(offset)))
    }

    fn clock(&self, clock: &Clock) -> Clock {
        Clock { position: clock.position + f64::from(self.offset.unwrap_or(0)), ..*clock }
    }
}

fn outside(extent: Extent, position: f64) -> bool {
    let hour = position.floor();
    hour < f64::from(extent.first) || hour > f64::from(extent.last)
}

struct Part {
    track: Track,
    page: Page,
    generation: u64,
    asked: BTreeMap<SourceId, u64>,
}

pub struct Compared {
    pub role: Role,
    pub branch: u64,
    pub asks: Asks,
}

const PARTS: u64 = 1 << 62;

enum Drawn {
    Engine(usize),
    Part(usize, usize),
    Alone(Box<Panel<EmptyFamily>>),
}

type Lists = (Vec<dashboard_engine::Placement>, Vec<dashboard_engine::Presentation>, Vec<dashboard_engine::TimeBind>);

fn page_in<'a>(page: &'a mut Option<Page>, parts: &'a mut [Part], drawn: &Drawn) -> Option<(&'a mut Page, usize)> {
    match drawn {
        Drawn::Engine(index) => page.as_mut().map(|page| (page, *index)),
        Drawn::Part(part, index) => parts.get_mut(*part).map(|part| (&mut part.page, *index)),
        Drawn::Alone(_) => None,
    }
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
    pub excluded: bool,
    pub map: bool,
}

struct HeldSource {
    source: crate::export::Source,
    valid: (i32, i32),
}

impl HeldSource {
    fn new(source: &crate::export::Source) -> Self {
        let countries = source.countries.as_ref().map_or((i32::MIN, i32::MAX), |countries| countries.valid_range(source.hour));
        let groups = match &source.memberships {
            Some(Ok(memberships)) => memberships.valid_range(source.hour),
            Some(Err(_)) | None => (i32::MIN, i32::MAX),
        };
        let valid = (countries.0.max(groups.0), countries.1.min(groups.1));
        Self { source: source.clone(), valid }
    }

    fn holds(&self, now: &crate::export::Source) -> bool {
        let held = &self.source;
        let countries = match (&held.countries, &now.countries) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        let groups = match (&held.memberships, &now.memberships) {
            (Some(Ok(a)), Some(Ok(b))) => Arc::ptr_eq(a, b),
            (Some(Err(a)), Some(Err(b))) => a == b,
            (None, None) => true,
            _ => false,
        };
        countries && groups && (self.valid.0..=self.valid.1).contains(&now.hour)
            && held.follow == now.follow && held.player == now.player && held.pending == now.pending
            && held.extent == now.extent && held.game_start == now.game_start
    }
}

struct Inputs {
    sources: BTreeMap<Role, HeldSource>,
    widgets: app_state::widget_defaults::WidgetDefaults,
    icons: BTreeMap<String, app_state::settings::IconStyle>,
    editing: bool,
    expanded: Option<PlacementId>,
    cut: Option<PlacementId>,
    room: Option<(PlacementId, u32)>,
    lanes: Vec<Option<usize>>,
}

pub(crate) struct Shown<'a> {
    pub placements: &'a [Placement],
    pub widgets: &'a app_state::widget_defaults::WidgetDefaults,
    pub icons: &'a BTreeMap<String, app_state::settings::IconStyle>,
    pub page: &'a PageId,
    pub recording: &'a RecordingId,
    pub country_colours: Option<&'a views::CountryColours>,
    pub role: Role,
    pub branch: u64,
    pub extent: Extent,
    pub revision: u64,
    pub sources: &'a BTreeMap<Role, crate::export::Source>,
    pub editing: bool,
    pub expanded: Option<PlacementId>,
    pub cut: Option<PlacementId>,
    pub room: Option<(PlacementId, u32)>,
    pub compared: &'a [Track],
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

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Solo {
    pub placement: PlacementId,
    pub others: f32,
    pub viewport: Rect,
}

const MAX_PARKED_PAGES: usize = 12;

struct ParkedPage {
    content: Content,
    page: Page,
    parts: Vec<Part>,
    widgets: Vec<Widget>,
}

#[derive(Default)]
pub struct Dashboard {
    content: Option<Content>,
    page: Option<Page>,
    parts: Vec<Part>,
    parked: Vec<ParkedPage>,
    cold_turn: bool,
    minted: u64,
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
    kept: Option<(PlacementId, widget_models::table::Saved)>,
    kept_folds: Option<(PlacementId, Vec<String>)>,
    spawn: Option<dashboard_engine::Spawn>,
    text: Option<Arc<dyn scene_marks::TextMeasure + Send + Sync>>,
    measure: Option<(u64, dashboard_engine::Measure)>,
    inputs: Option<Inputs>,
    turn: Turn,
    solo: Option<Solo>,
    read: Option<widget_core::page_read::PageRead>,
    note: Option<widget_core::page_read::PageNote>,
}

#[derive(Default)]
struct Turn {
    leaving: Vec<(WidgetId, f32)>,
    entering: Vec<(WidgetId, f32)>,
    held: f32,
}

impl Turn {
    fn is_empty(&self) -> bool {
        self.leaving.is_empty() && self.entering.is_empty()
    }

    fn retire(&mut self, id: WidgetId, renderer: &mut Renderer) {
        let shown = self.entering.iter().position(|(entering, _)| *entering == id).map_or(1.0, |at| self.entering.swap_remove(at).1);
        if shown > 0.0 {
            self.leaving.push((id, shown));
        } else {
            let _ = renderer.remove_widget(id);
        }
    }

    fn enter(&mut self, id: WidgetId) {
        self.entering.push((id, 0.0));
        self.held = 0.0;
    }

    fn shown(&self, id: WidgetId) -> f32 {
        self.entering.iter().find(|(entering, _)| *entering == id).map_or(1.0, |(_, shown)| *shown)
    }

    fn step(&mut self, by: f32, renderer: &mut Renderer) {
        self.leaving.retain_mut(|(id, shown)| {
            *shown = (*shown - by).max(0.0);
            if *shown > 0.0 {
                let _ = renderer.set_fade(*id, *shown);
                true
            } else {
                let _ = renderer.remove_widget(*id);
                false
            }
        });
        for (_, shown) in &mut self.entering {
            *shown = (*shown + by).min(1.0);
        }
    }

    fn clear(&mut self, renderer: &mut Renderer) {
        for (id, _) in self.leaving.drain(..) {
            let _ = renderer.remove_widget(id);
        }
        self.entering.clear();
        self.held = 0.0;
    }
}

fn undrawn(title: &str, error: &scene_render::RenderError) -> String {
    eprintln!("battleplan: widget “{title}” {UNDRAWN}: {error:?}");
    format!("The “{title}” widget {UNDRAWN}: {error}.")
}

fn subject(title: &str) -> Subject {
    Subject { subject: title.to_lowercase(), things: "rows".into(), loading_label: None, pinned: false }
}

fn alone(title: &str, presentation: &dashboard_engine::Presentation, why: String, rect: Rect) -> Panel<EmptyFamily> {
    held(title, presentation, Body::Unavailable { message: why }, rect)
}

fn time_chip(time: app_state::layout::TimeMode) -> widget_core::TimeChip {
    use app_state::layout::TimeMode;
    use widget_core::TimeChip;
    match time {
        TimeMode::Follow => TimeChip::Live { playing: false },
        TimeMode::Campaign => TimeChip::Campaign,
        TimeMode::Pin(hour) => TimeChip::Pinned { hour: Some(hour) },
        TimeMode::Range { from, to } => TimeChip::Range { span: Some((from, to)) },
    }
}

fn held(title: &str, presentation: &dashboard_engine::Presentation, body: Body, rect: Rect) -> Panel<EmptyFamily> {
    let frame = FrameContent { title: title.to_owned(), short: presentation.short.clone().filter(|_| presentation.title.is_none()), icon: presentation.icon.clone(), icon_ink: presentation.icon_ink, editing: presentation.editing, expand: presentation.expand.filter(|_| !presentation.editing), expand_key: presentation.expand_key.clone(), counted: presentation.counted.clone(), ..FrameContent::default() };
    let mut panel = Panel::new(frame, subject(title), (rect.width(), rect.height()));
    panel.set_zoom(f32::from(presentation.zoom) / 100.0);
    panel.set_footers(presentation.footers);
    panel.set_body(body);
    panel
}

fn present(page: &mut Page, presentations: Vec<dashboard_engine::Presentation>, times: Vec<dashboard_engine::TimeBind>) {
    for (at, (presentation, time)) in presentations.into_iter().zip(times).enumerate() {
        page.set_presentation(at, presentation);
        page.set_time(at, time);
    }
}

fn time_bind(mode: app_state::layout::TimeMode, export_end: Option<i32>) -> dashboard_engine::TimeBind {
    match mode {
        app_state::layout::TimeMode::Follow => dashboard_engine::TimeBind::Follow,
        app_state::layout::TimeMode::Campaign => dashboard_engine::TimeBind::Campaign,
        app_state::layout::TimeMode::Pin(hour) => dashboard_engine::TimeBind::Pin(hour),
        app_state::layout::TimeMode::Range { from, to } => {
            let to = match export_end {
                Some(last) if from <= last => to.min(last),
                _ => to,
            };
            dashboard_engine::TimeBind::Range { from, to }
        }
    }
}

enum Resolved {
    Engine(Box<(dashboard_engine::Placement, dashboard_engine::Presentation, dashboard_engine::TimeBind)>),
    Alone(Box<Panel<EmptyFamily>>),
}

fn part_of(content: &Content, placement: &Placement) -> Option<Option<usize>> {
    let role = placement.reads.other_role(content.role)?;
    Some(content.compared.iter().position(|track| track.role == role))
}

pub(crate) fn map_tile(content: &Content, placement: &Placement) -> bool {
    crate::catalogue::is_map(&placement.view) && placement.reads.other_role(content.role).is_none()
}

fn resolve(content: &Content, placement: &Placement, rect: Rect) -> (String, Resolved) {
    let effective = content.effective_options.get(&placement.id).unwrap_or(&placement.options);
    let presentation = content.presentations.get(&placement.id).cloned().unwrap_or_default();
    let part = part_of(content, placement);
    let extent = part.flatten().map_or(content.extent, |index| content.compared[index].extent);
    let built = crate::catalogue::find(&placement.view).map(|view| (view, crate::catalogue::options(view, &crate::catalogue::while_following(effective, placement.time, extent.last))));
    let elsewhere = matches!(part, Some(None));
    let titled = |view: &dashboard_engine::Placement| presentation.title.clone().unwrap_or_else(|| view.view.title.to_owned());
    let lone = |title: String, why: String| {
        let unsupported = why == app_state::layout::UNSUPPORTED_TIME;
        let mut panel = alone(&title, &presentation, why, rect);
        if unsupported {
            panel.set_frame(FrameContent { time: Some(time_chip(placement.time)), ..panel.frame().clone() });
        }
        (title, Resolved::Alone(Box::new(panel)))
    };
    match (built, content.unavailable.get(&placement.id)) {
        _ if crate::catalogue::is_map(&placement.view) => {
            let title = presentation.title.clone().unwrap_or_else(|| crate::catalogue::MAP_TITLE.to_owned());
            if !map_tile(content, placement) {
                return lone(title, ASSIGNED.to_owned());
            }
            let mut panel = held(&title, &presentation, Body::Waiting, rect);
            if presentation.exported.is_some() {
                panel.set_frame(FrameContent {
                    exported: presentation.exported,
                    time: Some(time_chip(placement.time)),
                    campaign: presentation.campaign.clone(),
                    ..panel.frame().clone()
                });
            }
            (title, Resolved::Alone(Box::new(panel)))
        }
        (Some((view, _)), _) if elsewhere => lone(presentation.title.clone().unwrap_or_else(|| view.title.to_owned()), ASSIGNED.to_owned()),
        (Some((view, _)), Some(why)) => lone(presentation.title.clone().unwrap_or_else(|| view.title.to_owned()), why.clone()),
        (Some((view, _)), None) if content.waiting.contains(&placement.id) => {
            let title = presentation.title.clone().unwrap_or_else(|| view.title.to_owned());
            let panel = held(&title, &presentation, Body::Loading { label: widget_core::body::LoadingLabel::Reading, label_shown: false }, rect);
            (title, Resolved::Alone(Box::new(panel)))
        }
        (Some((view, Ok(options))), None) => {
            use app_state::layout::{COUNTRY_OPTION, OptionValue};
            let following = matches!(placement.options.get(COUNTRY_OPTION), None | Some(OptionValue::Country(None))) && options.country(COUNTRY_OPTION).is_some();
            let options = if following { options.following_header() } else { options };
            let colours = part.flatten().map_or(&content.country_colours, |index| &content.compared[index].country_colours);
            let options = options.with_country_colours(colours.clone()).with_room(presentation.room);
            let built = dashboard_engine::Placement { key: u64::from(placement.id.0), view, options, rect };
            let time = time_bind(placement.time, presentation.exported.map(|_| extent.last));
            (titled(&built), Resolved::Engine(Box::new((built, presentation, time))))
        }
        (Some((view, Err(why))), None) => lone(presentation.title.clone().unwrap_or_else(|| view.title.to_owned()), why),
        (None, _) => lone(presentation.title.clone().unwrap_or_else(|| placement.view.kind.clone()), NOT_BUILT.to_owned()),
    }
}

pub fn projection_threads() -> usize {
    viewer_runtime::parallel::usable_processors().saturating_sub(1).clamp(1, 8)
}

pub fn update_budget(frame_rate: f64, spent: u64) -> u64 {
    let rate = frame_rate.max(1.0);
    let frame = (1e9 / rate * UPDATE_SHARE) as u64;
    let after = if rate >= 120.0 { AFTER_UPDATE_NS / 2 } else { AFTER_UPDATE_NS };
    frame.saturating_sub(after).saturating_sub(spent)
}

pub fn clock(sample: &Sample, frame_rate: f64) -> Clock {
    Clock { position: sample.position, speed: if sample.playing { sample.hours_per_second } else { 0.0 }, frame_rate, playing: sample.playing, generation: sample.generation }
}

const EPOCH: u64 = 1 << 40;

const PREVIEWS: u32 = app_base::stack::PREVIEWS;

pub fn preview(slot: u32) -> PlacementId {
    PlacementId(u32::MAX - slot.min(PREVIEWS - 1))
}

pub fn is_preview(placement: PlacementId) -> bool {
    placement.0 > u32::MAX - PREVIEWS
}

pub fn stacked(owner: PlacementId, at: usize) -> PlacementId {
    app_base::stack::pane(owner, at)
}

pub fn stack_owner(placement: PlacementId) -> Option<PlacementId> {
    app_base::stack::owner_of(placement).map(|(owner, _)| owner)
}

pub fn stack_bands(rects: &BTreeMap<PlacementId, Rect>) -> BTreeMap<PlacementId, f32> {
    let mut below: BTreeMap<PlacementId, f32> = BTreeMap::new();
    for (placement, rect) in rects {
        let Some(owner) = stack_owner(*placement) else { continue };
        let Some(top) = rects.get(&owner) else { continue };
        let band = (top.y1 - rect.y0).max(0.0);
        below.entry(owner).and_modify(|held| *held = held.max(band)).or_insert(band);
    }
    below
}

impl Dashboard {
    pub fn detached(spawn: dashboard_engine::Spawn, text: Arc<dyn scene_marks::TextMeasure + Send + Sync>) -> Self {
        Self { spawn: Some(spawn), text: Some(text), ..Self::default() }
    }

    fn measure(&mut self, cx: &Ctx<'_>) {
        let Some(text) = self.text.as_ref().filter(|_| self.measure.as_ref().is_none_or(|(revision, _)| *revision != cx.revision)) else { return };
        let (tokens, styles, text, revision) = (cx.tokens.clone(), *cx.styles, Arc::clone(text), cx.revision);
        let measure: dashboard_engine::Measure = Arc::new(move |f: &mut dyn FnMut(&Ctx<'_>)| f(&Ctx::new(&tokens, &styles, &*text, revision)));
        for page in self.page.iter_mut().chain(self.parts.iter_mut().map(|part| &mut part.page)) {
            page.set_measure(Some(Arc::clone(&measure)));
        }
        self.measure = Some((revision, measure));
    }

    fn rebind_measure(&mut self) {
        let Some((_, measure)) = &self.measure else { return };
        for page in self.page.iter_mut().chain(self.parts.iter_mut().map(|part| &mut part.page)) {
            page.set_measure(Some(Arc::clone(measure)));
        }
    }

    fn engage(&self, page: &mut Page) {
        page.set_spawn(self.spawn.clone());
        page.set_measure(self.measure.as_ref().map(|(_, measure)| Arc::clone(measure)));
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

    pub fn set_analytics_updating(&mut self, role: Role, updating: Option<(Option<String>, String)>) {
        if self.content.as_ref().is_some_and(|content| content.role == Some(role))
            && let Some(page) = &mut self.page
        {
            page.set_analytics_updating(updating.clone());
        }
        for part in &mut self.parts {
            if part.track.role == role {
                part.page.set_analytics_updating(updating.clone());
            }
        }
        for parked in &mut self.parked {
            if parked.content.role == Some(role) {
                parked.page.set_analytics_updating(updating.clone());
            }
            for part in &mut parked.parts {
                if part.track.role == role {
                    part.page.set_analytics_updating(updating.clone());
                }
            }
        }
    }

    pub fn refresh_not_up_to_date(&mut self, role: Role) -> bool {
        self.refresh_not_up_to_date_matching(role, |_| true)
    }

    pub fn refresh_not_up_to_date_for(&mut self, role: Role, ready_groups: &std::collections::BTreeSet<String>) -> bool {
        if ready_groups.is_empty() {
            return false;
        }
        self.refresh_not_up_to_date_matching(role, |instance| {
            recorder_forms::cache::group_for_instance(instance)
                .is_some_and(|group| ready_groups.contains(&group))
                || (instance.name() == dataset::factions::STRENGTH
                    && ready_groups.contains(dataset::factions::FACTION_NAMES.name))
        })
    }

    fn refresh_not_up_to_date_matching(&mut self, role: Role, mut matches: impl FnMut(&dataset::Instance) -> bool) -> bool {
        let mut retried = false;
        if self.content.as_ref().is_some_and(|content| content.role == Some(role))
            && let Some(page) = &mut self.page
        {
            retried |= page.retry_not_up_to_date_matching(&mut matches);
        }
        for part in &mut self.parts {
            if part.track.role == role {
                retried |= part.page.retry_not_up_to_date_matching(&mut matches);
            }
        }
        for parked in &mut self.parked {
            if parked.content.role == Some(role) {
                retried |= parked.page.retry_not_up_to_date_matching(&mut matches);
            }
            for part in &mut parked.parts {
                if part.track.role == role {
                    retried |= part.page.retry_not_up_to_date_matching(&mut matches);
                }
            }
        }
        retried
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn widgets(&self) -> &[Widget] {
        let shown = self.widgets.iter().position(|widget| is_preview(widget.placement)).unwrap_or(self.widgets.len());
        &self.widgets[..shown]
    }

    pub fn raise_previews(&self, renderer: &mut Renderer) {
        for widget in self.widgets.iter().filter(|widget| is_preview(widget.placement)) {
            let _ = renderer.raise(widget.id);
        }
    }

    pub fn clip_previews(&self, clips: &BTreeMap<PlacementId, Rect>, renderer: &mut Renderer) {
        for widget in self.widgets.iter().filter(|widget| is_preview(widget.placement)) {
            let _ = renderer.set_clip(widget.id, clips.get(&widget.placement).copied());
        }
    }

    fn laid(&self, placement: PlacementId, rect: Rect) -> scene_render::Placement {
        if is_preview(placement) {
            scene_render::Placement { rect, layer: Layer::Overlay }
        } else {
            scene_render::Placement { rect: self.scrolled(rect), layer: Layer::Page }
        }
    }

    pub fn shown(&self) -> Option<&Content> {
        self.content.as_ref()
    }

    pub(crate) fn country_name(&self, role: Role, placement: &Placement, tag: &str) -> Option<String> {
        let source = &self.inputs.as_ref()?.sources.get(&role)?.source;
        let hour = crate::groups::shown_hour(placement.time, source.hour, source.extent);
        source.countries.as_ref()?.by_tag(tag, hour).map(|country| country.title())
    }

    pub fn sources(&self) -> Vec<(SourceId, Instance)> {
        self.page.as_ref().map(|page| page.sources().map(|(source, instance)| (source, instance.clone())).collect()).unwrap_or_default()
    }

    pub fn clear(&mut self, renderer: &mut Renderer) {
        self.turn.clear(renderer);
        for widget in self.widgets.drain(..) {
            let _ = renderer.remove_widget(widget.id);
        }
        self.forget();
    }

    pub fn forget(&mut self) {
        self.turn = Turn::default();
        self.widgets.clear();
        self.hovered = None;
        self.inputs = None;
        self.waiting.clear();
        self.page = None;
        self.parts.clear();
        self.parked.clear();
        self.cold_turn = false;
        if self.content.take().is_some() {
            self.generation += 1;
        }
    }

    pub fn reattach(&mut self, renderer: &mut Renderer) -> Result<(), String> {
        self.turn = Turn::default();
        self.parked.clear();
        self.cold_turn = false;
        if let Some(page) = self.page.as_mut() {
            page.reset_gpu();
        }
        for part in &mut self.parts {
            part.page.reset_gpu();
        }
        let placements: Vec<scene_render::Placement> = self.widgets.iter().map(|w| self.laid(w.placement, w.rect)).collect();
        for (widget, laid) in self.widgets.iter_mut().zip(placements) {
            widget.id = renderer.add_widget(laid).map_err(|error| error.to_string())?;
            if let Drawn::Alone(panel) = &mut widget.drawn {
                panel.reset_gpu();
            }
        }
        self.apply_solo(renderer);
        Ok(())
    }

    pub fn take_cold_turn(&mut self) -> bool {
        std::mem::take(&mut self.cold_turn)
    }

    pub fn has_parked(&self, page: &PageId) -> bool {
        self.parked.iter().any(|p| p.content.page == *page)
    }

    fn page_of(&self, drawn: &Drawn) -> Option<(&Page, usize)> {
        match drawn {
            Drawn::Engine(index) => self.page.as_ref().map(|page| (page, *index)),
            Drawn::Part(part, index) => self.parts.get(*part).map(|part| (&part.page, *index)),
            Drawn::Alone(_) => None,
        }
    }

    fn hosted(&self, at: usize) -> Option<&dyn dashboard_engine::Hosted> {
        self.page_of(&self.widgets.get(at)?.drawn).map(|(page, index)| page.hosted(index))
    }

    pub fn due(&self) -> Option<f32> {
        self.page.iter().chain(self.parts.iter().map(|part| &part.page)).filter_map(Page::due).reduce(f32::min)
    }

    pub fn scrolling(&self) -> bool {
        self.page.iter().chain(self.parts.iter().map(|part| &part.page)).any(Page::scrolling)
    }

    pub fn parts(&self) -> usize {
        self.parts.len()
    }

    pub fn part_sources(&self) -> Vec<(Role, usize)> {
        self.parts.iter().map(|part| (part.track.role, part.page.sources().count())).collect()
    }

    fn presentations_only(&self, content: &Content) -> bool {
        let Some(held) = self.content.as_ref() else { return false };
        let rooms = |content: &Content| content.presentations.iter().filter_map(|(id, presentation)| Some((*id, presentation.room?))).collect::<Vec<_>>();
        if rooms(held) != rooms(content) {
            return false;
        }
        let alone_unchanged = self.widgets.iter().filter(|widget| matches!(widget.drawn, Drawn::Alone(_))).all(|widget| held.presentations.get(&widget.placement) == content.presentations.get(&widget.placement));
        alone_unchanged
            && held.page == content.page
            && held.placements == content.placements
            && held.country_colours == content.country_colours
            && held.effective_options == content.effective_options
            && held.unavailable == content.unavailable
            && held.waiting == content.waiting
            && held.extent == content.extent
            && held.compared == content.compared
    }

    fn same_base(&self, content: &Content) -> bool {
        self.page.is_some() && self.content.as_ref().is_some_and(|held| held.recording == content.recording && held.role == content.role && held.branch == content.branch && held.extent.first == content.extent.first && held.extent.last <= content.extent.last)
    }

    fn build(&mut self, content: &Content, rects: &BTreeMap<PlacementId, Rect>, turning: bool, renderer: &mut Renderer) -> Result<(Lists, Vec<Lists>), String> {
        let mut kept: BTreeMap<PlacementId, WidgetId> = BTreeMap::new();
        let mut gone: Vec<(PlacementId, WidgetId)> = Vec::new();
        let unchanged: std::collections::BTreeSet<PlacementId> = self.content.iter().filter(|_| turning).flat_map(|held| &held.placements).filter(|old| content.placements.iter().any(|new| new.id == old.id && new.view == old.view && new.options == old.options)).map(|old| old.id).collect();
        let hovered = self.hovered.take().and_then(|at| self.widgets.get(at)).map(|widget| widget.id);
        for widget in self.widgets.drain(..) {
            if !matches!(widget.drawn, Drawn::Alone(_)) {
                kept.insert(widget.placement, widget.id);
            } else {
                gone.push((widget.placement, widget.id));
            }
        }
        let (mut engine, mut presentations, mut times) = (Vec::new(), Vec::new(), Vec::new());
        let mut parts: Vec<Lists> = content.compared.iter().map(|_| (Vec::new(), Vec::new(), Vec::new())).collect();
        for placement in &content.placements {
            let Some(rect) = rects.get(&placement.id).copied() else { continue };
            let map = map_tile(content, placement);
            let (title, drawn) = match resolve(content, placement, rect) {
                (title, Resolved::Engine(resolved)) => {
                    let (built, presentation, time) = *resolved;
                    let (engine, presentations, times, part) = match part_of(content, placement).flatten() {
                        Some(at) => {
                            let (engine, presentations, times) = &mut parts[at];
                            (engine, presentations, times, Some(at))
                        }
                        None => (&mut engine, &mut presentations, &mut times, None),
                    };
                    engine.push(built);
                    presentations.push(presentation);
                    times.push(time);
                    (title, part.map_or(Drawn::Engine(engine.len() - 1), |at| Drawn::Part(at, engine.len() - 1)))
                }
                (title, Resolved::Alone(panel)) => (title, Drawn::Alone(panel)),
            };
            let reuse = (!matches!(drawn, Drawn::Alone(_)) && (!turning || unchanged.contains(&placement.id))).then(|| kept.remove(&placement.id)).flatten();
            let id = match reuse {
                Some(id) => {
                    let _ = renderer.set_placement(id, self.laid(placement.id, rect));
                    id
                }
                None => {
                    let id = renderer.add_widget(self.laid(placement.id, rect)).map_err(|error| error.to_string())?;
                    if turning && !is_preview(placement.id) {
                        self.turn.enter(id);
                    }
                    id
                }
            };
            let label = crate::catalogue::find(&placement.view).map(|view| view.label).filter(|label| !label.is_empty());
            let name = label.map_or_else(|| title.clone(), |label| format!("{title} · {label}"));
            if hovered == Some(id) {
                self.hovered = Some(self.widgets.len());
            }
            self.widgets.push(Widget { placement: placement.id, title, name, rect, drawn, id, faults: None, patches: 0, seen: u64::MAX, hidden: false, excluded: false, map });
        }
        for (placement, id) in gone.into_iter().chain(kept) {
            if turning && !is_preview(placement) {
                self.turn.retire(id, renderer);
            } else {
                let _ = renderer.remove_widget(id);
            }
        }
        Ok(((engine, presentations, times), parts))
    }

    pub(crate) fn holds(&self, shown: &Shown<'_>) -> bool {
        let (Some(content), Some(inputs)) = (self.content.as_ref(), self.inputs.as_ref()) else { return false };
        content.placements == shown.placements
            && inputs.widgets == *shown.widgets
            && inputs.icons == *shown.icons
            && content.page == *shown.page
            && content.recording == *shown.recording
            && content.country_colours.as_ref() == shown.country_colours
            && (content.role, content.branch, content.extent, content.revision) == (Some(shown.role), shown.branch, shown.extent, shown.revision)
            && inputs.editing == shown.editing
            && inputs.expanded == shown.expanded
            && inputs.cut == shown.cut
            && inputs.room == shown.room
            && content.compared == shown.compared
            && inputs.sources.len() == shown.sources.len()
            && inputs.sources.iter().all(|(role, held)| shown.sources.get(role).is_some_and(|now| held.holds(now)))
            && self.same_lane_counts(shown.placements, &inputs.lanes)
    }

    fn same_lane_counts(&self, placements: &[Placement], held: &[Option<usize>]) -> bool {
        if held.len() != placements.len() {
            return false;
        }
        if self.widgets.len() == placements.len()
            && self.widgets.iter().zip(placements).all(|(w, p)| w.placement == p.id)
        {
            return (0..self.widgets.len()).all(|at| self.hosted(at).and_then(|h| h.lanes_shown()) == held[at]);
        }
        placements.iter().zip(held).all(|(placement, &lanes)| self.lanes_shown(placement.id) == lanes)
    }

    fn lane_counts(&self, placements: &[Placement]) -> Vec<Option<usize>> {
        if self.widgets.len() == placements.len()
            && self.widgets.iter().zip(placements).all(|(w, p)| w.placement == p.id)
        {
            return (0..self.widgets.len()).map(|at| self.hosted(at).and_then(|h| h.lanes_shown())).collect();
        }
        placements.iter().map(|placement| self.lanes_shown(placement.id)).collect()
    }

    pub(crate) fn remember(&mut self, shown: &Shown<'_>) {
        self.inputs = Some(Inputs {
            sources: shown.sources.iter().map(|(&role, source)| (role, HeldSource::new(source))).collect(),
            widgets: shown.widgets.clone(),
            icons: shown.icons.clone(),
            editing: shown.editing,
            expanded: shown.expanded,
            cut: shown.cut,
            room: shown.room,
            lanes: self.lane_counts(shown.placements),
        });
    }

    pub fn show_held(&mut self, rects: &BTreeMap<PlacementId, Rect>, area: Rect, height: f32, renderer: &mut Renderer) {
        self.bottom = height;
        let area_changed = self.area != area;
        self.area = area;
        let moved = self.place(rects, renderer);
        if self.turning() {
            self.apply_solo(renderer);
        } else if area_changed || moved {
            self.reveal();
        }
    }

    pub(crate) fn set_solo(&mut self, solo: Option<Solo>, renderer: &mut Renderer) {
        if self.solo != solo {
            self.solo = solo;
            self.apply_solo(renderer);
        }
    }

    fn apply_solo(&mut self, renderer: &mut Renderer) {
        let viewport = self.solo.map(|solo| self.scrolled(solo.viewport));
        for widget in &mut self.widgets {
            let (opacity, clip) = match self.solo {
                Some(solo) if widget.placement == solo.placement || stack_owner(widget.placement) == Some(solo.placement) => (1.0, viewport),
                Some(solo) if !is_preview(widget.placement) && stack_owner(widget.placement) != Some(solo.placement) => (solo.others, None),
                _ => (1.0, None),
            };
            if !is_preview(widget.placement) {
                let _ = renderer.set_clip(widget.id, clip);
            }
            widget.excluded = opacity <= 0.0;
            let _ = renderer.set_fade(widget.id, opacity * self.turn.shown(widget.id));
        }
        self.reveal();
    }

    pub fn show(&mut self, content: Content, rects: &BTreeMap<PlacementId, Rect>, area: Rect, height: f32, renderer: &mut Renderer) -> Result<(), String> {
        let turning = self.same_base(&content) && self.content.as_ref().is_some_and(|held| held.page != content.page);
        let shown = self.show_content(content, rects, area, height, renderer);
        self.restack(rects);
        if turning {
            self.page.iter_mut().chain(self.parts.iter_mut().map(|part| &mut part.page)).for_each(Page::snap);
        }
        shown
    }

    fn show_content(&mut self, content: Content, rects: &BTreeMap<PlacementId, Rect>, area: Rect, height: f32, renderer: &mut Renderer) -> Result<(), String> {
        self.bottom = height;
        self.area = area;
        if self.content.as_ref() == Some(&content) {
            self.place(rects, renderer);
            self.apply_solo(renderer);
            return Ok(());
        }
        if self.same_base(&content) && self.presentations_only(&content) {
            for widget in &self.widgets {
                if let Some(presentation) = content.presentations.get(&widget.placement)
                    && let Some((page, index)) = page_in(&mut self.page, &mut self.parts, &widget.drawn)
                {
                    page.set_presentation(index, presentation.clone());
                }
            }
            self.content = Some(content);
            self.place(rects, renderer);
            self.apply_solo(renderer);
            return Ok(());
        }
        let fresh = !self.same_base(&content);
        let turning = !fresh && self.content.as_ref().is_some_and(|held| held.page != content.page);
        if fresh {
            self.clear(renderer);
            self.generation += 1;
        }
        let has_previews = content.placements.iter().any(|p| is_preview(p.id));
        let shares_widget = self.content.as_ref().is_some_and(|held| {
            held.placements.iter().any(|a| content.placements.iter().any(|b| a.id == b.id && a.view == b.view))
        });
        if turning && !has_previews && !shares_widget && !self.widgets.iter().any(|w| is_preview(w.placement)) {
            if let (Some(held_content), Some(mut held_page)) = (self.content.take(), self.page.take()) {
                let mut held_parts = std::mem::take(&mut self.parts);
                let held_widgets = std::mem::take(&mut self.widgets);
                self.hovered = None;
                self.waiting.clear();
                held_page.cancel_pending();
                for part in &mut held_parts {
                    part.page.cancel_pending();
                }
                for widget in &held_widgets {
                    self.turn.retire(widget.id, renderer);
                }
                self.parked.retain(|p| p.content.page != held_content.page);
                self.parked.push(ParkedPage { content: held_content, page: held_page, parts: held_parts, widgets: held_widgets });
                if self.parked.len() > MAX_PARKED_PAGES {
                    self.parked.remove(0);
                }
            }
            if let Some(at) = self.parked.iter().position(|p| {
                p.content.page == content.page
                    && p.content.recording == content.recording
                    && p.content.role == content.role
                    && p.content.branch == content.branch
                    && p.content.extent.first == content.extent.first
                    && p.content.extent.last <= content.extent.last
            }) {
                let mut parked = self.parked.remove(at);
                let restyled = parked.content.revision != content.revision;
                self.generation += 1;
                for part in &mut parked.parts {
                    self.minted += 1;
                    part.generation = PARTS | self.minted;
                }
                self.page = Some(parked.page);
                self.parts = parked.parts;
                self.widgets = parked.widgets;
                self.content = Some(parked.content);
                self.rebind_measure();
                for at in 0..self.widgets.len() {
                    let placement = self.widgets[at].placement;
                    let rect = rects.get(&placement).copied().unwrap_or(self.widgets[at].rect);
                    let id = renderer.add_widget(self.laid(placement, rect)).map_err(|error| error.to_string())?;
                    self.widgets[at].id = id;
                    self.turn.enter(id);
                    let reset_gpu = |widget: &mut Widget, page: &mut Option<Page>, parts: &mut [Part]| match &mut widget.drawn {
                        Drawn::Alone(panel) => panel.reset_gpu(),
                        drawn => {
                            if let Some((page, index)) = page_in(page, parts, drawn) {
                                page.hosted_reset_gpu(index);
                            }
                        }
                    };
                    if restyled {
                        reset_gpu(&mut self.widgets[at], &mut self.page, &mut self.parts);
                    } else if let Some(scene) = self.scene_mut(at) {
                        let patch = scene.full_patch();
                        if !patch.is_empty() && renderer.apply(id, &patch).is_err() {
                            reset_gpu(&mut self.widgets[at], &mut self.page, &mut self.parts);
                        }
                    }
                }
                if self.content.as_ref() == Some(&content) {
                    self.place(rects, renderer);
                    self.apply_solo(renderer);
                    return Ok(());
                }
                if self.presentations_only(&content) {
                    for widget in &self.widgets {
                        if let Some(presentation) = content.presentations.get(&widget.placement)
                            && let Some((page, index)) = page_in(&mut self.page, &mut self.parts, &widget.drawn)
                        {
                            page.set_presentation(index, presentation.clone());
                        }
                    }
                    self.content = Some(content);
                    self.place(rects, renderer);
                    self.apply_solo(renderer);
                    return Ok(());
                }
                let ((placements, presentations, times), lists) = self.build(&content, rects, false, renderer)?;
                if let Some(page) = self.page.as_mut() {
                    if let Some(span) = timeline::Span::new(content.extent.first, content.extent.last) {
                        page.set_extent(span);
                    }
                    page.arrange(placements).map_err(|error| error.to_string())?;
                    present(page, presentations, times);
                    self.arranged += 1;
                }
                let mut old = std::mem::take(&mut self.parts);
                for (track, (placements, presentations, times)) in content.compared.iter().zip(lists) {
                    let held = old.iter().position(|part| part.track.same_base(track)).map(|at| old.remove(at));
                    let part = match held {
                        Some(mut part) => {
                            part.page.arrange(placements).map_err(|error| error.to_string())?;
                            present(&mut part.page, presentations, times);
                            part.track = track.clone();
                            part
                        }
                        None => {
                            let span = timeline::Span::new(track.extent.first, track.extent.last).ok_or("The compared history holds no hours.")?;
                            let mut page = Page::new(placements, span).map_err(|error| error.to_string())?;
                            page.set_late(LATE_FRAMES);
                            self.engage(&mut page);
                            present(&mut page, presentations, times);
                            self.minted += 1;
                            Part { track: track.clone(), page, generation: PARTS | self.minted, asked: BTreeMap::new() }
                        }
                    };
                    self.parts.push(part);
                }
                self.content = Some(content);
                self.apply_solo(renderer);
                return Ok(());
            }
            self.generation += 1;
            self.cold_turn = true;
        }
        let ((placements, presentations, times), lists) = self.build(&content, rects, turning, renderer)?;
        match self.page.as_mut() {
            Some(page) if !fresh => {
                if let Some(span) = timeline::Span::new(content.extent.first, content.extent.last) {
                    page.set_extent(span);
                }
                page.arrange(placements).map_err(|error| error.to_string())?;
                present(page, presentations, times);
                self.arranged += 1;
            }
            _ => {
                let span = timeline::Span::new(content.extent.first, content.extent.last).ok_or("The shown history holds no hours.")?;
                let mut page = Page::new(placements, span).map_err(|error| error.to_string())?;
                page.set_late(LATE_FRAMES);
                self.engage(&mut page);
                present(&mut page, presentations, times);
                self.page = Some(page);
            }
        }
        let mut old = std::mem::take(&mut self.parts);
        for (track, (placements, presentations, times)) in content.compared.iter().zip(lists) {
            let held = old.iter().position(|part| part.track.same_base(track)).map(|at| old.remove(at));
            let part = match held {
                Some(mut part) => {
                    part.page.arrange(placements).map_err(|error| error.to_string())?;
                    present(&mut part.page, presentations, times);
                    part.track = track.clone();
                    part
                }
                None => {
                    let span = timeline::Span::new(track.extent.first, track.extent.last).ok_or("The compared history holds no hours.")?;
                    let mut page = Page::new(placements, span).map_err(|error| error.to_string())?;
                    page.set_late(LATE_FRAMES);
                    self.engage(&mut page);
                    present(&mut page, presentations, times);
                    self.minted += 1;
                    Part { track: track.clone(), page, generation: PARTS | self.minted, asked: BTreeMap::new() }
                }
            };
            self.parts.push(part);
        }
        self.content = Some(content);
        self.apply_solo(renderer);
        Ok(())
    }

    fn place(&mut self, rects: &BTreeMap<PlacementId, Rect>, renderer: &mut Renderer) -> bool {
        let mut moved = false;
        for at in 0..self.widgets.len() {
            let Some(rect) = rects.get(&self.widgets[at].placement).copied().filter(|rect| *rect != self.widgets[at].rect) else { continue };
            let laid = self.laid(self.widgets[at].placement, rect);
            let widget = &mut self.widgets[at];
            widget.rect = rect;
            match &mut widget.drawn {
                Drawn::Alone(panel) => panel.resize((rect.width(), rect.height())),
                drawn => {
                    if let Some((page, index)) = page_in(&mut self.page, &mut self.parts, drawn) {
                        page.place(index, rect);
                    }
                }
            }
            let _ = renderer.set_placement(widget.id, laid);
            self.placed += 1;
            moved = true;
        }
        self.restack(rects);
        moved
    }

    fn restack(&mut self, rects: &BTreeMap<PlacementId, Rect>) {
        let below = stack_bands(rects);
        let owners: Vec<PlacementId> = self.widgets.iter().map(|widget| widget.placement).filter(|placement| stack_owner(*placement).is_none()).collect();
        for owner in owners {
            let band = below.get(&owner).copied().unwrap_or(0.0);
            if let Some(hosted) = self.hosted_of_mut(owner) {
                hosted.set_below(band);
            }
        }
    }

    fn reveal(&mut self) {
        let area = self.area;
        let offset = self.offset;
        let mut main_updates: Vec<(usize, bool)> = Vec::new();
        let mut part_updates: Vec<Vec<(usize, bool)>> = vec![Vec::new(); self.parts.len()];
        for widget in &mut self.widgets {
            let rect = Rect::new(widget.rect.x0, widget.rect.y0 - offset, widget.rect.x1, widget.rect.y1 - offset);
            widget.hidden = widget.excluded || (!is_preview(widget.placement) && !rect.intersects(&area));
            match widget.drawn {
                Drawn::Engine(index) => main_updates.push((index, !widget.hidden)),
                Drawn::Part(part, index) => {
                    if let Some(updates) = part_updates.get_mut(part) {
                        updates.push((index, !widget.hidden));
                    }
                }
                Drawn::Alone(_) => {}
            }
        }
        if let Some(page) = self.page.as_mut() {
            page.show_batch(main_updates);
        }
        for (part, updates) in self.parts.iter_mut().zip(part_updates) {
            part.page.show_batch(updates);
        }
    }

    pub fn wanted_art(&self) -> Vec<(std::sync::Arc<str>, scene_marks::ArtSize)> {
        let mut out: Vec<(std::sync::Arc<str>, scene_marks::ArtSize)> = Vec::new();
        for widget in self.widgets.iter().filter(|widget| !widget.hidden) {
            let Some((page, index)) = self.page_of(&widget.drawn) else { continue };
            for want in page.hosted(index).wants() {
                if !out.contains(want) {
                    out.push(want.clone());
                }
            }
        }
        out
    }

    pub fn tooltips(&self) -> Vec<(usize, widget_core::tooltip::Tooltip)> {
        self.widgets.iter().enumerate().filter(|(_, widget)| !widget.hidden && !widget.excluded && !is_preview(widget.placement)).filter_map(|(at, widget)| {
            let tip = match &widget.drawn {
                Drawn::Alone(panel) => {
                    let mut tip = panel.tooltip()?;
                    tip.anchor = tip.anchor.translate(widget.rect.x0, widget.rect.y0);
                    tip
                }
                _ => self.hosted(at)?.tooltip()?,
            };
            Some((at, tip))
        }).collect()
    }

    pub fn hovered_detail(&self, at: usize) -> Option<HoveredDetail> {
        let widget = self.widgets.get(at)?;
        let (detail, subject, row_key, hour) = self.hosted(at)?.hovered_table_detail()?;
        Some(HoveredDetail { placement: widget.placement, detail, subject, row_key, hour: hour? })
    }

    pub fn side(&self, placement: PlacementId, dataset: &dataset::Descriptor) -> Option<views::Side> {
        let widget = self.widgets.iter().find(|widget| widget.placement == placement)?;
        let (page, index) = self.page_of(&widget.drawn)?;
        page.beside_of(index, dataset).map(|(side, _)| side.clone())
    }

    pub fn source_of(&self, at: usize) -> Option<SourceId> {
        self.hosted(at).map(|hosted| hosted.source())
    }

    pub fn requests(&self, at: usize) -> Option<u64> {
        let source = self.source_of(at)?;
        let asked = match self.widgets.get(at)?.drawn {
            Drawn::Part(part, _) => &self.parts.get(part)?.asked,
            _ => &self.asked,
        };
        Some(asked.get(&source).copied().unwrap_or(0))
    }

    pub fn campaign_of(&self, at: usize) -> Option<Role> {
        match self.widgets.get(at)?.drawn {
            Drawn::Engine(_) => self.content.as_ref().and_then(|content| content.role),
            Drawn::Part(part, _) => self.parts.get(part).map(|part| part.track.role),
            Drawn::Alone(_) => None,
        }
    }

    pub fn asks(&mut self, clock: &Clock) -> Option<Asks> {
        self.offer();
        let beyond = self.content.as_ref().is_some_and(|content| !content.compared.is_empty() && outside(content.extent, clock.position));
        let page = self.page.as_mut()?;
        page.set_outside(beyond);
        let frame = page.frame(clock);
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

    pub fn compared(&mut self, clock: &Clock) -> Vec<Compared> {
        let mut out = Vec::new();
        for part in &mut self.parts {
            part.page.set_outside(part.track.outside(clock.position));
            let frame = part.page.frame(&part.track.clock(clock));
            for request in &frame.requests {
                *part.asked.entry(request.source).or_default() += 1;
            }
            let page = &part.page;
            part.asked.retain(|source, _| page.engine().is_live(*source));
            if frame.requests.is_empty() {
                continue;
            }
            let asks = frame.requests.into_iter().map(|request| (part.page.engine().instance(request.source).clone(), request)).collect();
            out.push(Compared { role: part.track.role, branch: part.track.branch, asks: Asks { generation: part.generation, asks, wanted: part.page.wanted() } });
        }
        out
    }

    pub fn timed(&self) -> Vec<PlacementId> {
        (0..self.widgets().len()).filter(|at| self.body(*at).is_some_and(|body| matches!(body, Body::Loading { .. } | Body::Waiting | Body::Held { .. }))).map(|at| self.widgets[at].placement).collect()
    }

    pub fn waiting(&self) -> bool {
        !self.waiting.is_empty()
    }

    pub fn arrived(&mut self, generation: u64, deliveries: Vec<Delivery>) {
        if generation == self.generation || self.parts.iter().any(|part| part.generation == generation) {
            self.waiting.push((generation, deliveries));
        } else {
            self.dropped += deliveries.len() as u64;
            dashboard_engine::retire::drop_bg(deliveries);
        }
    }

    pub fn skipped(&mut self, generation: u64, requests: &[Request]) {
        let part = self.parts.iter_mut().find(|part| part.generation == generation).map(|part| &mut part.page);
        if let Some(page) = self.page.as_mut().filter(|_| generation == self.generation).or(part) {
            for request in requests {
                page.skipped(request);
            }
        }
    }

    pub fn offer(&mut self) {
        for (generation, deliveries) in std::mem::take(&mut self.waiting) {
            let part = self.parts.iter_mut().find(|part| part.generation == generation).map(|part| &mut part.page);
            match self.page.as_mut().filter(|_| generation == self.generation).or(part) {
                Some(page) => self.delivered += deliveries.into_iter().map(|delivery| u64::from(page.deliver(delivery))).sum::<u64>(),
                None => {
                    self.dropped += deliveries.len() as u64;
                    dashboard_engine::retire::drop_bg(deliveries);
                }
            }
        }
    }

    pub fn lookahead(&self, at: usize) -> Option<i32> {
        let (page, index) = self.page_of(&self.widgets.get(at)?.drawn)?;
        page.lookahead(index)
    }

    pub fn turning(&self) -> bool {
        !self.turn.is_empty()
    }

    fn entering_unready(&self) -> bool {
        self.widgets.iter().enumerate().filter(|(_, widget)| !widget.hidden && self.turn.entering.iter().any(|(id, shown)| *id == widget.id && *shown == 0.0)).any(|(at, _)| self.body(at).is_none_or(|body| matches!(body, Body::Loading { .. } | Body::Waiting)))
    }

    pub fn turn_counts(&self) -> (usize, usize) {
        (self.turn.leaving.len(), self.turn.entering.len())
    }

    pub fn update(&mut self, cx: &Ctx<'_>, pool: dashboard_engine::Pool<'_>, clock: &Clock, dt: f32, fades: Fades, (turn, hold): (f32, f32), reduced: bool, budget: u64, renderer: &mut Renderer) -> Result<(), String> {
        let began = platform::meter::precise_thread_ns();
        if !self.turn.is_empty() {
            self.turn.held += dt;
            if self.turn.held >= hold || !self.entering_unready() {
                self.turn.step(if turn > 0.0 { dt / turn } else { 1.0 }, renderer);
                self.apply_solo(renderer);
                self.turn.entering.retain(|(_, shown)| *shown < 1.0);
            }
        }
        let left = || budget.saturating_sub(platform::meter::precise_thread_ns().saturating_sub(began));
        self.measure(cx);
        self.hush();
        let mut failed = None;
        let mut reset_hosted: Vec<(Option<usize>, usize)> = Vec::new();
        let ids: Vec<(Option<usize>, usize, usize, WidgetId)> = self.widgets.iter().enumerate().filter_map(|(shown, widget)| match widget.drawn {
            Drawn::Engine(at) => Some((None, at, shown, widget.id)),
            Drawn::Part(part, at) => Some((Some(part), at, shown, widget.id)),
            Drawn::Alone(_) => None,
        }).collect();
        let mut patched: Vec<(Option<usize>, usize)> = Vec::new();
        let mut queued: Vec<(Option<usize>, usize, usize, WidgetId, Patch)> = Vec::new();
        let flush = |queued: &mut Vec<(Option<usize>, usize, usize, WidgetId, Patch)>,
                     renderer: &mut Renderer,
                     reset_hosted: &mut Vec<(Option<usize>, usize)>,
                     failed: &mut Option<(usize, scene_render::RenderError)>| {
            if queued.is_empty() {
                return;
            }
            let batch: Vec<(WidgetId, &Patch)> = queued.iter().map(|(_, _, _, id, p)| (*id, p)).collect();
            for (idx, error) in renderer.apply_batch(&batch) {
                let (part, at, shown, ..) = queued[idx];
                reset_hosted.push((part, at));
                failed.get_or_insert((shown, error));
            }
            queued.clear();
        };
        let enqueue = |queued: &mut Vec<(Option<usize>, usize, usize, WidgetId, Patch)>,
                       patched: &mut Vec<(Option<usize>, usize)>,
                       part: Option<usize>,
                       at: usize,
                       patch: Patch| {
            if patch.is_empty() {
                return;
            }
            if patch.bytes() > 0 {
                patched.push((part, at));
            }
            if let Some((_, _, shown, id)) = ids.iter().find(|(held, index, ..)| *held == part && *index == at) {
                queued.push((part, at, *shown, *id, patch));
            }
        };
        let mut compared_bytes = 0;
        if let Some(page) = self.page.as_mut() {
            page.set_reduced(reduced);
            page.set_budget(left());
            self.stats = page.update_on(cx, pool, clock, dt, fades, |_| true, |at, patch| enqueue(&mut queued, &mut patched, None, at, patch));
        }
        flush(&mut queued, renderer, &mut reset_hosted, &mut failed);
        for (at, part) in self.parts.iter_mut().enumerate() {
            part.page.set_reduced(reduced);
            part.page.set_budget(left());
            compared_bytes += part.page.update_on(cx, pool, &part.track.clock(clock), dt, fades, |_| true, |index, patch| enqueue(&mut queued, &mut patched, Some(at), index, patch)).patch_bytes;
        }
        flush(&mut queued, renderer, &mut reset_hosted, &mut failed);
        if self.hush() {
            if let Some(page) = self.page.as_mut() {
                page.set_budget(left());
                let extra = page.update_on(cx, pool, clock, 0.0, Fades::NONE, |_| true, |at, patch| enqueue(&mut queued, &mut patched, None, at, patch));
                self.stats.patch_bytes += extra.patch_bytes;
            }
            for (at, part) in self.parts.iter_mut().enumerate() {
                part.page.set_budget(left());
                compared_bytes += part.page.update_on(cx, pool, &part.track.clock(clock), 0.0, Fades::NONE, |_| true, |index, patch| enqueue(&mut queued, &mut patched, Some(at), index, patch)).patch_bytes;
            }
            flush(&mut queued, renderer, &mut reset_hosted, &mut failed);
        }
        for (part, at) in reset_hosted {
            match part {
                None => {
                    if let Some(page) = self.page.as_mut() {
                        page.hosted_reset_gpu(at);
                    }
                }
                Some(part_idx) => {
                    if let Some(part) = self.parts.get_mut(part_idx) {
                        part.page.hosted_reset_gpu(at);
                    }
                }
            }
        }
        for widget in &mut self.widgets {
            let key = match widget.drawn {
                Drawn::Engine(index) => (None, index),
                Drawn::Part(part, index) => (Some(part), index),
                Drawn::Alone(_) => continue,
            };
            if patched.contains(&key) {
                widget.patches += 1;
            }
        }
        self.patched = self.stats.patch_bytes + compared_bytes > 0;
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
                    let _ = panel.recycle();
                    self.patched |= patch.bytes() > 0;
                    changed.push(at);
                    if let Err(error) = renderer.apply(widget.id, &patch) {
                        panel.reset_gpu();
                        failed.get_or_insert((at, error));
                    }
                }
                Drawn::Engine(_) | Drawn::Part(..) if widget.patches != widget.seen => {
                    widget.seen = widget.patches;
                    changed.push(at);
                }
                Drawn::Engine(_) | Drawn::Part(..) => {}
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
        failed.map_or(Ok(()), |(at, error)| Err(undrawn(&self.widgets[at].title, &error)))
    }

    fn hush(&mut self) -> bool {
        use widget_core::page_read::{Read, Waiting};
        let mut waiting: Vec<(usize, Waiting)> = Vec::new();
        for (at, widget) in self.widgets.iter().enumerate().filter(|(_, widget)| !is_preview(widget.placement) && !widget.excluded && !widget.hidden) {
            let track = match widget.drawn {
                Drawn::Engine(_) => 0,
                Drawn::Part(part, _) => u32::try_from(part).map_or(u32::MAX, |part| part.saturating_add(1)),
                Drawn::Alone(_) => continue,
            };
            let Some(hosted) = self.hosted(at) else { continue };
            if !matches!(hosted.body(), Body::UpdatingAnalytics { .. }) && let Some(hour) = hosted.awaits() {
                waiting.push((at, Waiting { read: Read { track, hour }, dataset: hosted.source(), long: hosted.waited_long() }));
            }
        }
        let waits: Vec<Waiting> = waiting.iter().map(|(_, wait)| *wait).collect();
        (self.read, self.note) = widget_core::page_read::settle(self.read.take(), &waits, false);
        let mut flipped_updating = false;
        for at in 0..self.widgets.len() {
            let quiet = match self.hosted(at).map(|hosted| hosted.body()) {
                Some(Body::UpdatingAnalytics { quiet, .. }) => {
                    flipped_updating |= *quiet;
                    false
                }
                _ => self.read.as_ref().is_some_and(|read| waiting.iter().any(|(held, wait)| *held == at && read.quiets(wait.read))),
            };
            let drawn = match self.widgets[at].drawn {
                Drawn::Engine(index) => Drawn::Engine(index),
                Drawn::Part(part, index) => Drawn::Part(part, index),
                Drawn::Alone(_) => continue,
            };
            if let Some((page, index)) = page_in(&mut self.page, &mut self.parts, &drawn) {
                page.quiet(index, quiet);
            }
        }
        flipped_updating
    }

    pub fn page_note(&self) -> Option<&widget_core::page_read::PageNote> {
        self.note.as_ref()
    }

    pub fn body(&self, at: usize) -> Option<&Body> {
        match &self.widgets.get(at)?.drawn {
            Drawn::Alone(panel) => Some(panel.body()),
            _ => self.hosted(at).map(|hosted| hosted.body()),
        }
    }

    pub fn drilled(&self, at: usize) -> Option<(Vec<String>, String)> {
        self.hosted(at)?.drilled()
    }

    pub fn drilling(&self, placement: PlacementId) -> Option<widget_core::Drilling> {
        let at = self.widgets.iter().position(|widget| widget.placement == placement)?;
        Some(self.hosted(at)?.drilling())
    }

    pub fn drawn_by(&self) -> Vec<(PlacementId, widget_core::drill::Into)> {
        (0..self.widgets.len()).filter_map(|at| Some((self.widgets[at].placement, self.drawn_by_at(at)?))).collect()
    }

    pub fn drawn_by_at(&self, at: usize) -> Option<widget_core::drill::Into> {
        self.hosted(at)?.drilling().steps.pop().filter(|step| step.view.is_some())
    }

    pub fn moves(&self) -> Vec<(PlacementId, String)> {
        (0..self.widgets.len()).filter_map(|at| Some((self.widgets[at].placement, self.hosted(at)?.moved()?.to_owned()))).collect()
    }

    pub fn held(&self, at: usize) -> Vec<widget_core::HeldOption> {
        self.hosted(at).map(|hosted| hosted.held()).unwrap_or_default()
    }

    pub fn offer_views(&mut self, open: Option<PlacementId>) {
        for widget in &self.widgets {
            if let Some((page, index)) = page_in(&mut self.page, &mut self.parts, &widget.drawn) {
                page.set_offering(index, open == Some(widget.placement));
            }
        }
    }

    pub fn drawn_view(&self, at: usize) -> Option<widget_core::ViewDrawn> {
        self.hosted(at)?.drawn_view()
    }

    pub fn lanes_shown(&self, placement: PlacementId) -> Option<usize> {
        let at = self.widgets.iter().position(|widget| widget.placement == placement)?;
        self.hosted(at)?.lanes_shown()
    }

    pub fn table_menu(&self, at: usize) -> Option<widget_models::table::Menu> {
        self.hosted(at)?.table_menu()
    }

    pub fn column_resize_cursor(&self) -> bool {
        self.hovered.and_then(|at| self.hosted(at)).is_some_and(|widget| widget.column_resize_cursor())
    }

    fn saved_as(&self, at: usize) -> Option<PlacementId> {
        let placement = self.widgets.get(at)?.placement;
        Some(stack_owner(placement).unwrap_or(placement))
    }

    fn table_saved(&self, at: usize) -> Option<(PlacementId, widget_models::table::Saved)> {
        Some((self.saved_as(at)?, self.hosted(at)?.table_saved()?))
    }

    fn folds_saved(&self, at: usize) -> Option<(PlacementId, Vec<String>)> {
        Some((self.saved_as(at)?, self.hosted(at)?.folded()?))
    }

    fn keep(&mut self, at: usize, before: (Option<(PlacementId, widget_models::table::Saved)>, Option<(PlacementId, Vec<String>)>)) {
        let after = self.table_saved(at);
        if after.is_some() && after != before.0 {
            self.kept = after;
        }
        let folds = self.folds_saved(at);
        if folds.is_some() && folds != before.1 {
            self.kept_folds = folds;
        }
    }

    pub fn take_kept(&mut self) -> Option<(PlacementId, widget_models::table::Saved)> {
        self.kept.take()
    }

    pub fn take_kept_folds(&mut self) -> Option<(PlacementId, Vec<String>)> {
        self.kept_folds.take()
    }

    pub fn chart(&self, at: usize) -> Option<(usize, u64)> {
        self.hosted(at)?.chart_stats()
    }

    pub fn shown_hour(&self, at: usize) -> Option<dashboard_engine::Shown> {
        self.hosted(at)?.shown()
    }

    pub fn hour_offset(&self, at: usize) -> i32 {
        match self.widgets.get(at).map(|widget| &widget.drawn) {
            Some(Drawn::Part(part, _)) => self.parts.get(*part).and_then(|part| part.track.offset).unwrap_or(0),
            _ => 0,
        }
    }

    pub fn drawn(&self, at: usize) -> Vec<widget_core::fact::Drawn> {
        let Some(widget) = self.widgets.get(at) else { return Vec::new() };
        match &widget.drawn {
            Drawn::Alone(panel) => panel.drawn(),
            _ => self.hosted(at).map(|hosted| hosted.drawn()).unwrap_or_default(),
        }
    }

    pub fn probe(&mut self, probe: &Ctx<'_>, live: &Ctx<'_>) -> Vec<(WidgetId, scene_marks::Key)> {
        let mut out = Vec::new();
        for at in 0..self.widgets.len() {
            if self.widgets[at].hidden {
                continue;
            }
            let id = self.widgets[at].id;
            if let Some((before, after)) = self.probe_one(id, probe, live) {
                out.extend(app_base::usage::used(&before, &after).into_iter().map(|key| (id, key)));
            }
        }
        out
    }

    pub fn probe_one(&mut self, id: WidgetId, probe: &Ctx<'_>, live: &Ctx<'_>) -> Option<(Vec<scene_marks::Painted>, Vec<scene_marks::Painted>)> {
        let at = self.widgets.iter().position(|widget| widget.id == id)?;
        let before = self.scene(at)?.painted();
        let after = match &mut self.widgets[at].drawn {
            Drawn::Alone(panel) => panel.probe(probe, live),
            drawn => page_in(&mut self.page, &mut self.parts, drawn).and_then(|(page, index)| page.probe(index, probe, live))?,
        };
        Some((before, after))
    }

    fn scene(&self, at: usize) -> Option<&scene_marks::Scene> {
        match &self.widgets.get(at)?.drawn {
            Drawn::Alone(panel) => Some(panel.scene()),
            _ => self.hosted(at).map(|hosted| hosted.scene()),
        }
    }

    fn scene_mut(&mut self, at: usize) -> Option<&mut scene_marks::Scene> {
        match &mut self.widgets.get_mut(at)?.drawn {
            Drawn::Alone(panel) => Some(panel.scene_mut()),
            drawn => page_in(&mut self.page, &mut self.parts, drawn).map(|(page, index)| page.hosted_mut(index).scene_mut()),
        }
    }

    pub fn painted_bounds(&self, id: WidgetId, key: scene_marks::Key) -> Option<(Rect, f32)> {
        let at = self.widgets.iter().position(|widget| widget.id == id && !widget.hidden)?;
        let shown = self.shown_rect(&self.widgets[at]);
        let (rect, radius) = self.scene(at)?.painted_bounds(key)?;
        let rect = rect.translate(shown.x0, shown.y0);
        let clipped = Rect::new(rect.x0.max(shown.x0), rect.y0.max(shown.y0), rect.x1.min(shown.x1), rect.y1.min(shown.y1));
        (clipped.x1 > clipped.x0 && clipped.y1 > clipped.y0).then_some((rect, radius))
    }

    pub fn widget_id(&self, at: usize) -> Option<WidgetId> {
        self.widgets.get(at).filter(|widget| !widget.hidden).map(|widget| widget.id)
    }

    pub fn painted_of(&self, id: WidgetId) -> Option<(Vec<scene_marks::Painted>, Rect)> {
        let at = self.widgets.iter().position(|widget| widget.id == id)?;
        Some((self.scene(at)?.painted(), self.shown_rect(&self.widgets[at])))
    }

    pub fn bounds_in(&self, id: WidgetId, key: scene_marks::Key) -> Option<(Rect, f32)> {
        let at = self.widgets.iter().position(|widget| widget.id == id)?;
        let shown = self.shown_rect(&self.widgets[at]);
        self.scene(at)?.painted_bounds(key).map(|(rect, radius)| (rect.translate(shown.x0, shown.y0), radius))
    }

    pub fn faults(&self, at: usize) -> Option<String> {
        let faults = match &self.widgets.get(at)?.drawn {
            Drawn::Alone(panel) => panel.scene().faults(),
            _ => self.hosted(at)?.scene().faults(),
        };
        (!faults.is_empty()).then(|| faults.to_string())
    }

    pub fn semantics_epoch(&self, at: usize) -> Option<u64> {
        let widget = self.widgets.get(at)?;
        match &widget.drawn {
            Drawn::Alone(panel) => Some(panel.scene().semantics_epoch()),
            _ => self.hosted(at).map(|hosted| hosted.scene().semantics_epoch()),
        }
    }

    pub fn semantics(&self, at: usize) -> Vec<scene_marks::Node> {
        let Some(widget) = self.widgets.get(at) else { return Vec::new() };
        match &widget.drawn {
            Drawn::Alone(panel) => panel.semantics(),
            _ => self.hosted(at).map(|hosted| hosted.semantics()).unwrap_or_default(),
        }
    }

    pub fn set_map_body(&mut self, placement: PlacementId, body: Body) {
        for widget in self.widgets.iter_mut().filter(|widget| widget.map && widget.placement == placement) {
            if let Drawn::Alone(panel) = &mut widget.drawn
                && *panel.body() != body
            {
                panel.set_body(body.clone());
            }
        }
    }

    pub fn map_tiles(&self) -> Vec<PlacementId> {
        self.widgets.iter().filter(|widget| widget.map).map(|widget| widget.placement).collect()
    }

    pub fn map_body(&self, placement: PlacementId) -> Option<Rect> {
        let widget = self.widgets.iter().find(|widget| widget.map && widget.placement == placement)?;
        if self.solo.is_some_and(|expanded| expanded.placement != placement) {
            return None;
        }
        let Drawn::Alone(panel) = &widget.drawn else { return None };
        let shown = self.shown_rect(widget);
        let body = panel.picture_rect()?;
        Some(Rect::new(shown.x0 + body.x0, shown.y0 + body.y0, (shown.x0 + body.x1).min(shown.x1), (shown.y0 + body.y1).min(shown.y1)))
    }

    pub fn scrolled(&self, rect: Rect) -> Rect {
        Rect::new(rect.x0, rect.y0 - self.offset, rect.x1, rect.y1 - self.offset)
    }

    pub fn shown_rect(&self, widget: &Widget) -> Rect {
        let expanded = self.solo.filter(|solo| solo.placement == widget.placement);
        self.scrolled(expanded.map_or(widget.rect, |solo| solo.viewport))
    }

    pub fn offset(&self) -> f32 {
        self.offset
    }

    fn hosted_of_mut(&mut self, placement: PlacementId) -> Option<&mut dyn dashboard_engine::Hosted> {
        let drawn = match &self.widgets.iter().find(|widget| widget.placement == placement)?.drawn {
            Drawn::Engine(index) => (None, *index),
            Drawn::Part(part, index) => (Some(*part), *index),
            Drawn::Alone(_) => return None,
        };
        match drawn {
            (None, index) => self.page.as_mut().map(|page| page.hosted_mut(index)),
            (Some(part), index) => self.parts.get_mut(part).map(|part| part.page.hosted_mut(index)),
        }
    }

    pub fn plate(&self, placement: PlacementId, room: widget_core::natural::Room) -> Option<widget_core::natural::Plate> {
        let at = self.widgets.iter().position(|widget| widget.placement == placement)?;
        self.hosted(at)?.plate(room)
    }

    pub fn set_plate(&mut self, placement: PlacementId, plate: Option<widget_core::natural::Plate>) {
        if let Some(hosted) = self.hosted_of_mut(placement) {
            hosted.set_plate(plate);
        }
    }

    pub fn rows_in(&self, placement: PlacementId) -> Option<u32> {
        let at = self.widgets.iter().position(|widget| widget.placement == placement)?;
        self.hosted(at)?.rows_in()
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
            let _ = renderer.set_placement(widget.id, self.laid(widget.placement, widget.rect));
        }
        self.reveal();
    }

    pub fn visible(&self) -> usize {
        self.widgets.iter().filter(|widget| !widget.hidden).count()
    }

    pub fn widget_at(&self, at: [f32; 2]) -> Option<usize> {
        let under = |widget: &Widget| {
            let rect = self.shown_rect(widget);
            !widget.excluded && at[0] >= rect.x0 && at[0] < rect.x1 && at[1] >= rect.y0 && at[1] < rect.y1
        };
        let widgets = self.widgets();
        let shown = |placement: PlacementId| self.solo.is_none_or(|solo| solo.placement == placement || stack_owner(placement) == Some(solo.placement));
        widgets.iter().position(|widget| stack_owner(widget.placement).is_some() && shown(widget.placement) && under(widget)).or_else(|| widgets.iter().position(|widget| shown(widget.placement) && under(widget)))
    }

    pub fn page_point(&self, at: [f32; 2]) -> scene_marks::Point {
        scene_marks::Point::new(at[0], at[1] + self.offset)
    }

    pub fn input(&mut self, at: usize, cx: &Ctx<'_>, input: Input) -> dashboard_engine::Handled {
        let before = (self.table_saved(at), self.folds_saved(at));
        let handled = self.input_to(at, cx, input);
        self.keep(at, before);
        handled
    }

    fn input_to(&mut self, at: usize, cx: &Ctx<'_>, input: Input) -> dashboard_engine::Handled {
        let Some(widget) = self.widgets.get_mut(at) else { return dashboard_engine::Handled { intents: Vec::new(), used: false } };
        match &mut widget.drawn {
            Drawn::Alone(panel) => {
                if let Input::Tab { back } = input {
                    return dashboard_engine::Handled { intents: Vec::new(), used: panel.tab(back) };
                }
                let rect = widget.rect;
                let local = |p: scene_marks::Point| scene_marks::Point::new(p.x - rect.x0, p.y - rect.y0);
                let intents = match input {
                    Input::Move(p) => panel.pointer_move(cx, local(p)),
                    Input::Leave => panel.pointer_leave(cx),
                    Input::Press(p, b) => panel.press(cx, local(p), b),
                    Input::Release(p, b) => panel.release(cx, local(p), b),
                    Input::Wheel { at: p, delta, step } => panel.wheel(cx, local(p), delta, step),
                    Input::Key { nav, mods, time_ms } => panel.key(cx, nav, mods, time_ms),
                    Input::Focus(on) => panel.focus(cx, on),
                    Input::Opened(control) => {
                        panel.set_opened(control);
                        Vec::new()
                    }
                    Input::Tab { .. } => Vec::new(),
                };
                let used = !intents.is_empty();
                dashboard_engine::Handled { intents, used }
            }
            drawn => match page_in(&mut self.page, &mut self.parts, drawn) {
                Some((page, index)) => page.input(index, cx, input),
                None => dashboard_engine::Handled { intents: Vec::new(), used: false },
            },
        }
    }

    pub fn activate(&mut self, at: usize, cx: &Ctx<'_>, key: scene_marks::Key) -> Vec<Intent> {
        let before = (self.table_saved(at), self.folds_saved(at));
        let Some(widget) = self.widgets.get_mut(at) else { return Vec::new() };
        let intents = match &mut widget.drawn {
            Drawn::Alone(panel) => panel.activate(cx, key),
            drawn => page_in(&mut self.page, &mut self.parts, drawn).map(|(page, index)| page.activate(index, cx, key)).unwrap_or_default(),
        };
        self.keep(at, before);
        intents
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
        let Some(widget) = self.widgets.get(at) else { return false };
        page_in(&mut self.page, &mut self.parts, &widget.drawn).is_some_and(|(page, index)| page.retry(index))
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

    pub fn widget_ids(&self) -> Vec<WidgetId> {
        self.widgets.iter().map(|widget| widget.id).collect()
    }

    pub(crate) fn map_panel(&mut self, placement: PlacementKey) -> Result<&mut Panel<EmptyFamily>, String> {
        match self.widgets.iter_mut().find(|widget| widget.key == placement.0).map(|widget| &mut widget.drawn) {
            Some(Drawn::Alone(panel)) => Ok(panel),
            _ => Err(format!("The campaign map has no panel for placement {}", placement.0)),
        }
    }

    pub fn of(content: &Content, rects: &BTreeMap<PlacementId, Rect>, renderer: &mut Renderer) -> Result<Self, String> {
        let span = timeline::Span::new(content.extent.first, content.extent.last).ok_or("The shown history holds no hours.")?;
        let mut export = Self::new(Vec::new(), Vec::new(), Vec::new(), span, renderer)?;
        export.arrange(content, rects, renderer)?;
        Ok(export)
    }

    pub(crate) fn arrange(&mut self, content: &Content, rects: &BTreeMap<PlacementId, Rect>, renderer: &mut Renderer) -> Result<(), String> {
        let mut kept = BTreeMap::new();
        for widget in self.widgets.drain(..) {
            if matches!(widget.drawn, Drawn::Engine(_)) {
                kept.insert(widget.key, widget.id);
            } else {
                renderer.remove_widget(widget.id).map_err(|error| error.to_string())?;
            }
        }
        let (mut engine, mut presentations, mut times) = (Vec::new(), Vec::new(), Vec::new());
        for placement in &content.placements {
            let Some(rect) = rects.get(&placement.id).copied() else { continue };
            let key = u64::from(placement.id.0);
            let drawn = match resolve(content, placement, rect).1 {
                Resolved::Engine(resolved) => {
                    let (built, presentation, time) = *resolved;
                    engine.push(built);
                    presentations.push(presentation);
                    times.push(time);
                    Drawn::Engine(engine.len() - 1)
                }
                Resolved::Alone(panel) => Drawn::Alone(panel),
            };
            let id = match &drawn {
                Drawn::Engine(_) => kept.remove(&key),
                _ => None,
            };
            let id = match id {
                Some(id) => id,
                None => renderer.add_widget(scene_render::Placement { rect, layer: Layer::Page }).map_err(|error| error.to_string())?,
            };
            self.widgets.push(Exported { key, drawn, id });
        }
        for id in kept.into_values() {
            renderer.remove_widget(id).map_err(|error| error.to_string())?;
        }
        self.page.arrange(engine).map_err(|error| error.to_string())?;
        present(&mut self.page, presentations, times);
        let bands = stack_bands(rects);
        for widget in &self.widgets {
            if let Drawn::Engine(index) = widget.drawn
                && let Some(band) = u32::try_from(widget.key).ok().and_then(|id| bands.get(&PlacementId(id)))
            {
                self.page.hosted_mut(index).set_below(*band);
            }
        }
        Ok(())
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

    pub fn wanted_art(&self) -> Vec<(Arc<str>, scene_marks::ArtSize)> {
        let mut out: Vec<(Arc<str>, scene_marks::ArtSize)> = Vec::new();
        for widget in &self.widgets {
            let Drawn::Engine(index) = widget.drawn else { continue };
            for want in self.page.hosted(index).wants() {
                if !out.contains(want) {
                    out.push(want.clone());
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
            Drawn::Part(..) => return None,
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
            for (handle, _) in self.page.hosted(index).wants().iter().filter(|(handle, size)| cx.art.sprite(handle, *size).is_none()) {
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
            Drawn::Alone(_) | Drawn::Part(..) => None,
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
                let _ = panel.recycle();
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
    fn page(placement: dashboard_engine::Placement, last: i32) -> dashboard_engine::Page {
        widget_frame::install();
        crate::widgets::install();
        dashboard_engine::Page::new(vec![placement], timeline::Span::new(0, last).unwrap()).unwrap()
    }

        #[test]
    fn the_newest_revision_of_the_shown_history_keeps_the_page_and_its_pictures() {
        let view = ::catalogue::view("army-size", "table").expect("the army table is listed");
        let placement = dashboard_engine::Placement { key: 0, view, options: view.options(Vec::new()).unwrap(), rect: scene_marks::Rect::new(0.0, 0.0, 640.0, 300.0) };
        let content = |branch: u64, last: i32| super::Content {
            page: app_state::layout::PageId("land".into()),
            placements: Vec::new(),
            effective_options: std::collections::BTreeMap::new(),
            presentations: std::collections::BTreeMap::new(),
            unavailable: std::collections::BTreeMap::new(),
            waiting: std::collections::BTreeSet::new(),
            recording: app_state::session::RecordingId("one campaign".into()),
            country_colours: None,
            role: Some(app_state::session::Role(0)),
            branch,
            extent: playback_clock::Extent { first: 0, last },
            revision: 3,
            compared: Vec::new(),
        };
        let dashboard = super::Dashboard { page: Some(page(placement, 100)), content: Some(content(1, 100)), ..super::Dashboard::default() };
        assert!(dashboard.same_base(&content(1, 400)), "the app reopened the recording at its newest revision, which holds more hours of the same history: the page and its pictures stay");
        assert!(dashboard.same_base(&super::Content { revision: 99, ..content(1, 100) }), "changing colour scheme or scale repaints the kept page instead of reloading its datasets");
        assert!(!dashboard.same_base(&content(1, 50)), "fewer hours are another history");
        assert!(!dashboard.same_base(&content(2, 400)), "so is another branch");

        use app_state::layout::{OptionValue, PlacementId, Reads, TimeMode, ViewRef};
        use app_state::session::Role;
        let mut compared = content(1, 100);
        compared.country_colours = Some(std::sync::Arc::new([("ZZA#4".into(), [40, 180, 70])].into()));
        compared.compared.push(super::Track {
            country_colours: None,
            role: Role(1), recording: app_state::session::RecordingId("later".into()), revision: "one".into(), branch: 2,
            extent: playback_clock::Extent { first: 300, last: 400 }, offset: Some(300),
        });
        let flow = ViewRef { kind: "trade-flows".into(), view: "flow".into() };
        let mut trade = crate::catalogue::build().placement(&flow, PlacementId(1), None).unwrap();
        trade.options.insert("measure".into(), OptionValue::Choice("ic".into()));
        trade.reads = Reads::Role(Role(1));
        for (time, end) in [(TimeMode::Campaign, 400), (TimeMode::Range { from: 350, to: 375 }, 375)] {
            trade.time = time;
            let (_, super::Resolved::Engine(placed)) = super::resolve(&compared, &trade, scene_marks::Rect::new(0.0, 0.0, 640.0, 300.0)) else { panic!("the trade widget resolves") };
            assert_eq!(placed.0.options.number(views::flow::UNTIL.name), Some(end), "flow totals end on the compared branch's clock");
            assert!(placed.0.options.country_colours().is_none(), "the reference campaign's colours cannot leak into another campaign");
        }

        let exported = Some(widget_core::Exported { title: false, country: false });
        trade.time = TimeMode::Range { from: 350, to: 475 };
        compared.presentations.insert(trade.id, dashboard_engine::Presentation { exported, ..Default::default() });
        let (_, super::Resolved::Engine(placed)) = super::resolve(&compared, &trade, scene_marks::Rect::new(0.0, 0.0, 640.0, 300.0)) else { panic!("the trade widget resolves") };
        assert_eq!(placed.2, dashboard_engine::TimeBind::Range { from: 350, to: 400 }, "a saved date range on a shorter recording ends at the last hour the export reads");

        let mut map = crate::catalogue::build().placement(&crate::catalogue::map_view(), PlacementId(2), None).unwrap();
        map.time = TimeMode::Pin(24);
        compared.presentations.insert(map.id, dashboard_engine::Presentation { exported, ..Default::default() });
        let (_, super::Resolved::Alone(tile)) = super::resolve(&compared, &map, scene_marks::Rect::new(0.0, 0.0, 640.0, 300.0)) else { panic!("map tile") };
        assert_eq!(tile.frame().time, Some(widget_core::TimeChip::Pinned { hour: Some(24) }), "a map tile also needs its date beneath the exported map");
        assert_eq!(tile.frame().exported, exported, "the tile obeys the same header settings as other exported widgets");
    }

    #[test]
    fn alternating_two_widths_keeps_request_counters_bounded_by_live_sources() {
        let view = ::catalogue::view("game-score", "lines").expect("the game score chart is listed");
        let rect = |width: f32| scene_marks::Rect::new(0.0, 0.0, width, 300.0);
        let placement = dashboard_engine::Placement { key: 0, view, options: view.options(Vec::new()).unwrap(), rect: rect(640.0) };
        let mut dashboard = super::Dashboard { page: Some(page(placement, 5_000)), ..super::Dashboard::default() };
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
        let mut dashboard = super::Dashboard { page: Some(page(placement, 5_000)), ..super::Dashboard::default() };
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

    #[test]
    fn update_budget_never_starves_high_refresh_displays() {
        for (rate, spent) in [(60.0, 1_500_000), (120.0, 1_500_000), (144.0, 1_500_000), (240.0, 1_000_000)] {
            let budget = super::update_budget(rate, spent);
            assert!(budget > 0, "at {rate} Hz with {spent} ns already spent, widgets still get update budget");
        }
    }

    #[test]
    fn restored_parked_page_rebinds_measurement_to_current_scale() {
        use dashboard_engine::{Clock, Content, Delivery, Found};
        use scene_marks::Fades;
        use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
        use std::sync::{Arc, Mutex};
        use widget_core::Ctx;

        struct CaptureScale {
            inner: widget_core::testing::MonoMeasure,
            sizes: Mutex<Vec<u32>>,
        }
        impl scene_marks::TextMeasure for CaptureScale {
            fn shape(&self, text: &str, style: &scene_style::TypeStyle, max_width: Option<f32>) -> scene_marks::ShapedText {
                self.sizes.lock().unwrap().push(style.size.to_bits());
                self.inner.shape(text, style, max_width)
            }
        }

        let view = ::catalogue::view("army-size", "table").expect("army-size table");
        let make_placement = || dashboard_engine::Placement { key: 0, view, options: view.options(Vec::new()).unwrap(), rect: scene_marks::Rect::new(0.0, 0.0, 640.0, 300.0) };
        let queue: Arc<Mutex<Vec<Box<dyn FnOnce() + Send>>>> = Arc::default();
        let held = Arc::clone(&queue);
        let text = Arc::new(CaptureScale { inner: widget_core::testing::MonoMeasure { em: 0.55 }, sizes: Mutex::default() });
        let mut dashboard = super::Dashboard::detached(Arc::new(move |job| held.lock().unwrap().push(job)), Arc::clone(&text) as Arc<dyn scene_marks::TextMeasure + Send + Sync>);

        let mut page_a = page(make_placement(), 1_000);
        dashboard.engage(&mut page_a);
        dashboard.page = Some(page_a);

        let tokens0 = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
        let styles0 = FamilyStyles::at(Scale::ONE);
        let cx0 = Ctx::new(&tokens0, &styles0, &*text, 0);
        dashboard.measure(&cx0);

        let mut table = widget_core::model::Table::new(vec![
            widget_core::model::Column::new("name", "name"),
            widget_core::model::Column::new("paint", "paint"),
            widget_core::model::Column::new("art", "art"),
            widget_core::model::Column::new("battalions", "Battalions"),
            widget_core::model::Column::new("manpower", "Fielded manpower"),
        ]);
        let val = widget_core::Value::known(widget_core::Fixed::from(10));
        let name = widget_core::TextValue::from_option(Some("AAA"), widget_core::Reason::new("no name").unwrap());
        table.push(widget_core::model::RowKey::from("AAA"), vec![widget_core::model::Cell::Text(name), widget_core::model::Cell::Paint(widget_core::model::Paint::Series(0)), widget_core::model::Cell::Empty, widget_core::model::Cell::Value(val.clone()), widget_core::model::Cell::Value(val)]).unwrap();
        let state = Arc::new(dataset::State::new(table));
        let clock0 = Clock { position: 100.0, speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
        let active_a = dashboard.page.as_mut().unwrap();
        for request in active_a.requests(&clock0) {
            active_a.deliver(Delivery { request: request.clone(), found: Found::Reading { shows: request.hour, quality: timeline::Quality::Exact, content: Content::Table(Arc::clone(&state)) } });
        }
        active_a.update(&cx0, &clock0, 0.0, Fades::NONE, |_, _| {});
        text.sizes.lock().unwrap().clear();
        for job in std::mem::take(&mut *queue.lock().unwrap()) {
            job();
        }
        let max_at_1x = text.sizes.lock().unwrap().iter().copied().map(f32::from_bits).fold(0.0_f32, f32::max);
        assert!(max_at_1x > 0.0, "baseline 1.0x detached projection measures text");

        let parked_a = dashboard.page.take().unwrap();
        let mut page_b = page(make_placement(), 1_000);
        dashboard.engage(&mut page_b);
        dashboard.page = Some(page_b);

        let scale1 = Scale::new(1.5).unwrap();
        let tokens1 = Tokens::resolve(Theme::built_in(Mode::Dark), scale1);
        let styles1 = FamilyStyles::at(scale1);
        let cx1 = Ctx::new(&tokens1, &styles1, &*text, 1);
        dashboard.measure(&cx1);

        dashboard.page = Some(parked_a);
        dashboard.rebind_measure();
        dashboard.measure(&cx1);

        let clock1 = Clock { position: 200.0, speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
        let restored = dashboard.page.as_mut().unwrap();
        restored.set_budget(0);
        for request in restored.requests(&clock1) {
            restored.deliver(Delivery { request: request.clone(), found: Found::Reading { shows: request.hour, quality: timeline::Quality::Exact, content: Content::Table(Arc::clone(&state)) } });
        }
        restored.update(&cx1, &clock1, 0.0, Fades::NONE, |_, _| {});
        text.sizes.lock().unwrap().clear();
        let jobs: Vec<_> = std::mem::take(&mut *queue.lock().unwrap());
        assert_eq!(jobs.len(), 1, "restored page queues a detached projection");
        for job in jobs {
            job();
        }
        let max_at_15x = text.sizes.lock().unwrap().iter().copied().map(f32::from_bits).fold(0.0_f32, f32::max);
        assert!(max_at_15x >= max_at_1x * 1.4, "restored parked page must measure at the 1.5x scale (got max {max_at_15x} vs 1.0x max {max_at_1x})");
    }
}
