use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use app_state::details::{DetailId, Details, Fit, Owner, Read, ReadKey, Reads, Ticket, Window};
use app_state::layout::{OptionValue, Placement, TimeMode};
use dashboard_engine::live::{Ask, Generation, Live, Refusal};
use native_land::detail::army_size::{
    ArmyForceState, ArmyMeasure, ArmyScope, ArmySizeDetail, EMPTY_FORCE, build_army_size_detail,
};
use scene_marks::{Build, ClipId, Color, Fades, Key, Point, Rect, RectStyle, Scene, SceneBuilder, TextMeasure};
use scene_render::{Layer, Placement as RenderPlacement, Renderer, WidgetId};
use scene_style::{ColourRole, FamilyStyles, SpaceRole, Tokens, TypeRole};
use widget_core::art::ArtAtlas;
use widget_core::ctx::baseline;
use widget_core::date::format_date_time;
use widget_core::format::format_shown;
use crate::missing::{BUSY, DASH, DATA_MISSING, RECORDING_GAP};
use widget_core::{Art, Format, Value};

use super::host::pixels;
use super::reading::Handle;
use super::{Census, Spec};
use crate::headless::draw::PixelClip;

pub const SIZE_DETAIL: &str = views::army_size::DETAIL;

pub const SIZE_TITLE: &str = "Army breakdown";

pub const SIZE_SPEC: Spec = Spec { endpoint: SIZE_DETAIL, size: (400.0, 440.0), fit: Fit::Anchored, pauses: false, facts: false };

pub const FOLLOW_NEAR_HOURS: i32 = 45 * 24;

pub const FOLLOW_LABEL: &str = "Follow";
pub const FOLLOW_NAME: &str = "Follow playback";
pub const CLOSE_NAME: &str = "Close";
pub const SCOPE_NAME: &str = "Switch owned or hosted forces";
pub const TRY_AGAIN: &str = "Try again";

const DESCRIPTOR_SIZE: &str = "land.army-size-detail";

pub fn is_size_endpoint(endpoint: &str) -> bool {
    endpoint == SIZE_DETAIL
}

pub fn opens_size_following(source_time: Option<TimeMode>, hour: i32, playing: bool, playhead: i32) -> bool {
    let source_follows = matches!(source_time, None | Some(TimeMode::Follow));
    source_follows && (playing || hour.abs_diff(playhead) <= FOLLOW_NEAR_HOURS as u32)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SizeOpening {
    pub measure: ArmyMeasure,
    pub scope: ArmyScope,
    pub hour: i32,
    pub following: bool,
}

pub fn plan_size_open(placement: Option<&Placement>, fallback_hour: i32, playing: bool, playhead: i32, branch_last: i32) -> SizeOpening {
    let source_time = placement.map(|p| p.time);
    let hour = match source_time {
        Some(TimeMode::Pin(pinned)) => pinned,
        Some(TimeMode::Campaign) => branch_last,
        Some(TimeMode::Range { to, .. }) => to,
        _ => fallback_hour,
    };
    let measure = placement
        .and_then(|p| p.options.get("measure"))
        .and_then(|v| match v {
            OptionValue::Choice(choice) => Some(ArmyMeasure::parse(choice)),
            _ => None,
        })
        .unwrap_or(ArmyMeasure::Battalions);
    let scope = placement
        .and_then(|p| p.options.get("countFor"))
        .and_then(|v| match v {
            OptionValue::Choice(choice) => Some(ArmyScope::parse(choice)),
            _ => None,
        })
        .unwrap_or(ArmyScope::Owner);
    let following = opens_size_following(source_time, hour, playing, playhead);
    SizeOpening { measure, scope, hour, following }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hit {
    Title,
    Follow,
    Close,
    Scope,
    Measure(ArmyMeasure),
    Retry,
    Body,
}

pub fn key(hit: Hit) -> Key {
    match hit {
        Hit::Title => Key::of("army detail title"),
        Hit::Follow => Key::of("army detail follow"),
        Hit::Close => Key::of("army detail close"),
        Hit::Scope => Key::of("army detail scope"),
        Hit::Measure(m) => Key::of(("army detail measure", m.as_str())),
        Hit::Retry => Key::of("army detail retry"),
        Hit::Body => Key::of("army detail body"),
    }
}

const FOCUS_ORDER: [Hit; 10] = [
    Hit::Close,
    Hit::Follow,
    Hit::Scope,
    Hit::Measure(ArmyMeasure::ALL[0]),
    Hit::Measure(ArmyMeasure::ALL[1]),
    Hit::Measure(ArmyMeasure::ALL[2]),
    Hit::Measure(ArmyMeasure::ALL[3]),
    Hit::Measure(ArmyMeasure::ALL[4]),
    Hit::Measure(ArmyMeasure::ALL[5]),
    Hit::Retry,
];

const ALL_HITS: [Hit; 11] = [
    Hit::Title,
    Hit::Follow,
    Hit::Close,
    Hit::Scope,
    Hit::Measure(ArmyMeasure::ALL[0]),
    Hit::Measure(ArmyMeasure::ALL[1]),
    Hit::Measure(ArmyMeasure::ALL[2]),
    Hit::Measure(ArmyMeasure::ALL[3]),
    Hit::Measure(ArmyMeasure::ALL[4]),
    Hit::Measure(ArmyMeasure::ALL[5]),
    Hit::Retry,
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Loaded {
    Size(ArmySizeDetail),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WantedKind {
    Size {
        subject: String,
        hour: i32,
        measure: ArmyMeasure,
        scope: ArmyScope,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub id: DetailId,
    pub ticket: Ticket,
    pub kind: WantedKind,
}

fn refused(refusal: Refusal) -> String {
    match refusal {
        Refusal::Gap(gap) => format!("{RECORDING_GAP} \u{b7} {}", widget_core::date::format_date_range(gap.first, gap.last)),
        Refusal::Refused { detail, .. } => {
            widget_core::missing::met(&detail, None, None);
            DATA_MISSING.to_owned()
        }
        Refusal::Outside { .. } | Refusal::Beyond { .. } | Refusal::Cancelled | Refusal::Late | Refusal::Superseded => DATA_MISSING.to_owned(),
    }
}

pub fn read_detail(live: &Live, kind: &WantedKind) -> Read<Loaded> {
    let WantedKind::Size { subject, hour, measure, scope } = kind;
    let params = match dataset::army::ARMY.params([("count", scope.as_str()), ("parts", measure.parts())]) {
        Ok(params) => params,
        Err(why) => return Read::Failed(why.to_string()),
    };
    let countries = &dataset::countries::COUNTRIES;
    let asks = [
        Ask { instance: dataset::army::ARMY.instance(params), at: live.at(*hour), sort: None, rows: None },
        Ask { instance: countries.instance(countries.defaults()), at: live.at(*hour), sort: None, rows: None },
    ];
    let mut answers = live.answer(&asks, &Generation::new(0)).into_iter();
    let (Some(army), Some(named)) = (answers.next(), answers.next()) else { return Read::Missing(DATA_MISSING.to_owned()) };
    let army = match army {
        Ok(answer) => answer.state,
        Err(refusal) => return Read::Missing(refused(refusal)),
    };
    let named = named.map(|answer| answer.state).map_err(refused);
    let named = Some(named.as_ref().map(|state| state.as_ref()).map_err(String::as_str));
    Read::Ready(Arc::new(Loaded::Size(build_army_size_detail(subject, *hour, *measure, *scope, Ok(army.as_ref()), named))))
}

struct Laid {
    build: Build,
    hits: Vec<(Rect, Hit)>,
    nodes: Vec<crate::access::Node>,
    body: Rect,
    content_height: f32,
    wants: Vec<(Arc<str>, scene_marks::ArtSize)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    Size {
        subject: String,
        hour: i32,
        measure: ArmyMeasure,
        scope: ArmyScope,
    },
}

pub struct Held {
    pub mode: Mode,
    pub following: bool,
    pub focus: Option<Hit>,
    pub scroll: f32,
    asked: Option<ReadKey>,
    retry: bool,
    widget: Option<WidgetId>,
    scene: Scene,
    rect: Rect,
    laid: Option<Laid>,
    drawn: Option<u64>,
}

impl Held {
    fn new(mode: Mode, following: bool) -> Self {
        Self {
            mode,
            following,
            focus: None,
            scroll: 0.0,
            asked: None,
            retry: false,
            widget: None,
            scene: Scene::new(),
            rect: Rect::new(0.0, 0.0, 0.0, 0.0),
            laid: None,
            drawn: None,
        }
    }

    fn read_key(&self, id: DetailId) -> ReadKey {
        match &self.mode {
            Mode::Size { subject, hour, measure, scope } => ReadKey {
                owner: Owner::Detail(id),
                descriptor: DESCRIPTOR_SIZE.to_owned(),
                parameters: format!("{subject}|{}|{}", measure.as_str(), scope.as_str()),
                hours: (*hour, *hour),
            },
        }
    }

    pub fn has_hit(&self, hit: Hit) -> bool {
        self.laid.as_ref().is_some_and(|laid| laid.hits.iter().any(|(_, h)| *h == hit))
    }

    pub fn focus_next(&mut self, reverse: bool) -> bool {
        let available: Vec<Hit> = FOCUS_ORDER.into_iter().filter(|h| self.has_hit(*h)).collect();
        if available.is_empty() {
            self.focus = None;
            return false;
        }
        let next = match (self.focus, reverse) {
            (None, false) => Some(available[0]),
            (None, true) => available.last().copied(),
            (Some(current), false) => available.iter().position(|h| *h == current).and_then(|i| available.get(i + 1).copied()),
            (Some(current), true) => available.iter().position(|h| *h == current).and_then(|i| i.checked_sub(1).map(|j| available[j])),
        };
        self.focus = next;
        next.is_some()
    }
}

#[derive(Default)]
pub struct Army {
    held: BTreeMap<DetailId, Held>,
    reads: Reads<Loaded>,
    initial_size: BTreeMap<DetailId, SizeOpening>,
    lives: BTreeMap<DetailId, Arc<Handle>>,
    viewport: Option<Rect>,
}

fn clip_of(rect: Rect, size: [u32; 2]) -> Option<PixelClip> {
    let x0 = rect.x0.max(0.0) as u32;
    let y0 = rect.y0.max(0.0) as u32;
    let x1 = (rect.x1.max(0.0) as u32).min(size[0]);
    let y1 = (rect.y1.max(0.0) as u32).min(size[1]);
    (x1 > x0 && y1 > y0).then_some(PixelClip { x: x0, y: y0, width: x1 - x0, height: y1 - y0 })
}

impl Army {
    pub fn has(&self, id: DetailId) -> bool {
        self.held.contains_key(&id)
    }

    pub fn get(&self, id: DetailId) -> Option<&Held> {
        self.held.get(&id)
    }

    pub fn get_mut(&mut self, id: DetailId) -> Option<&mut Held> {
        self.held.get_mut(&id)
    }

    pub fn read_of(&self, id: DetailId) -> Option<&Read<Loaded>> {
        let held = self.held.get(&id)?;
        let key = held.read_key(id);
        self.reads.get(&key)
    }

    pub fn loaded_of(&self, id: DetailId) -> Option<&Arc<Loaded>> {
        match self.read_of(id) {
            Some(Read::Ready(loaded)) => Some(loaded),
            _ => None,
        }
    }

    pub fn set_initial_size(&mut self, id: DetailId, open: SizeOpening) {
        if let Some(held) = self.held.get_mut(&id) {
            held.following = open.following;
            let Mode::Size { hour, measure, scope, .. } = &mut held.mode;
            *hour = open.hour;
            *measure = open.measure;
            *scope = open.scope;
            held.drawn = None;
        } else {
            self.initial_size.insert(id, open);
        }
    }

    pub fn toggle_follow(&mut self, id: DetailId, playhead: Option<i32>) -> bool {
        let Some(held) = self.held.get_mut(&id) else {
            return false;
        };
        held.following = !held.following;
        if held.following
            && let Some(hour) = playhead
        {
            match &mut held.mode {
                Mode::Size { hour: target, .. } => *target = hour,
            }
        }
        held.drawn = None;
        true
    }

    pub fn toggle_scope(&mut self, id: DetailId) -> bool {
        let Some(held) = self.held.get_mut(&id) else { return false };
        let Mode::Size { scope, .. } = &mut held.mode;
        *scope = scope.toggle();
        held.scroll = 0.0;
        held.asked = None;
        held.drawn = None;
        true
    }

    pub fn set_size_measure(&mut self, id: DetailId, next: ArmyMeasure) -> bool {
        let Some(held) = self.held.get_mut(&id) else { return false };
        let Mode::Size { measure, .. } = &mut held.mode;
        if *measure == next {
            return false;
        }
        *measure = next;
        held.asked = None;
        held.drawn = None;
        true
    }

    pub fn retry(&mut self, id: DetailId) {
        if let Some(held) = self.held.get_mut(&id) {
            held.retry = true;
            held.drawn = None;
        }
    }

    pub fn forget(&mut self) {
        for held in self.held.values_mut() {
            held.widget = None;
            held.drawn = None;
        }
    }

    pub fn follow(&mut self, details: &Details, playhead: Option<i32>, renderer: &mut Renderer) -> Vec<Wanted> {
        let open: Vec<&Window> = details.windows().iter().filter(|window| is_size_endpoint(&window.endpoint)).collect();
        let gone: Vec<DetailId> = self.held.keys().filter(|id| !open.iter().any(|window| window.id == **id)).copied().collect();
        for id in gone {
            if let Some(held) = self.held.remove(&id)
                && let Some(widget) = held.widget
            {
                let _ = renderer.remove_widget(widget);
            }
            self.reads.release(&Owner::Detail(id));
            self.initial_size.remove(&id);
            self.lives.remove(&id);
        }

        let mut wanted = Vec::new();
        for window in open {
            let held = self.held.entry(window.id).or_insert_with(|| {
                {
                    let init = self.initial_size.remove(&window.id).unwrap_or(SizeOpening {
                        measure: ArmyMeasure::Battalions,
                        scope: ArmyScope::Owner,
                        hour: window.hour,
                        following: false,
                    });
                    Held::new(
                        Mode::Size {
                            subject: window.subject.clone(),
                            hour: init.hour,
                            measure: init.measure,
                            scope: init.scope,
                        },
                        init.following,
                    )
                }
            });

            if held.following
                && let Some(hour) = playhead
            {
                match &mut held.mode {
                    Mode::Size { hour: target, .. } => {
                        if *target != hour {
                            *target = hour;
                            held.drawn = None;
                        }
                    }
                }
            }

            let key = held.read_key(window.id);
            let ask = held.asked.as_ref() != Some(&key) || held.retry;
            if ask {
                held.asked = Some(key.clone());
                held.retry = false;
                if let Some(ticket) = self.reads.want(key) {
                    let kind = match &held.mode {
                        Mode::Size { subject, hour, measure, scope } => WantedKind::Size {
                            subject: subject.clone(),
                            hour: *hour,
                            measure: *measure,
                            scope: *scope,
                        },
                    };
                    wanted.push(Wanted { id: window.id, ticket, kind });
                }
            }
        }
        wanted
    }

    pub fn live_of(&self, id: DetailId) -> Option<Arc<Handle>> {
        self.lives.get(&id).cloned()
    }

    pub fn loaded(&mut self, id: DetailId, ticket: Ticket, read: Read<Loaded>, live: Option<Arc<Handle>>) -> bool {
        if let Some(live) = live.filter(|_| self.held.contains_key(&id)) {
            self.lives.entry(id).or_insert(live);
        }
        let accepted = self.reads.arrived(ticket, read);
        if accepted
            && let Some(held) = self.held.get_mut(&id)
        {
            held.drawn = None;
        }
        accepted
    }

    pub fn wanted_art(&self) -> Vec<(Arc<str>, scene_marks::ArtSize)> {
        let mut out: Vec<(Arc<str>, scene_marks::ArtSize)> = Vec::new();
        for want in self.held.values().filter_map(|held| held.laid.as_ref()).flat_map(|laid| &laid.wants) {
            if !out.contains(want) {
                out.push(want.clone());
            }
        }
        out
    }

    #[expect(clippy::too_many_arguments, reason = "syncs every open army size detail window against renderer, theme tokens, styles, text measurer and art atlas")]
    pub fn sync(
        &mut self,
        details: &Details,
        viewport: Rect,
        renderer: &mut Renderer,
        tokens: &Tokens,
        styles: &FamilyStyles,
        text: &dyn TextMeasure,
        art: &dyn ArtAtlas,
        ppp: f32,
        revision: u64,
    ) -> Result<(), String> {
        self.viewport = Some(viewport);
        let open: Vec<&Window> = details.windows().iter().filter(|window| is_size_endpoint(&window.endpoint)).collect();
        for window in open {
            let Some(held) = self.held.get_mut(&window.id) else { continue };
            let rect = pixels(window.rect, ppp);
            let widget = match held.widget {
                Some(widget) => {
                    if held.rect != rect {
                        renderer.set_placement(widget, RenderPlacement { rect, layer: Layer::Detached }).map_err(|why| why.to_string())?;
                        held.rect = rect;
                    }
                    widget
                }
                None => {
                    let widget = renderer.add_widget(RenderPlacement { rect, layer: Layer::Detached }).map_err(|why| why.to_string())?;
                    held.widget = Some(widget);
                    held.rect = rect;
                    widget
                }
            };

            let read_key = held.read_key(window.id);
            let read = self.reads.get(&read_key);
            let size = (rect.width(), rect.height());
            let stamp = stamp_of(size, held, read, revision, art.revision());
            if held.drawn != Some(stamp) {
                let mut laid = lay(held, read, size, tokens, styles, text, art, ppp);
                let max_scroll = (laid.content_height - laid.body.height()).max(0.0);
                let clamped = held.scroll.clamp(0.0, max_scroll);
                if (clamped - held.scroll).abs() > f32::EPSILON {
                    held.scroll = clamped;
                    laid = lay(held, read, size, tokens, styles, text, art, ppp);
                }
                held.scene.reconcile(laid.build.clone(), Fades::NONE);
                renderer.apply(widget, &held.scene.patch()).map_err(|why| why.to_string())?;
                held.laid = Some(laid);
                held.drawn = Some(stamp);
            }
        }
        Ok(())
    }

    pub fn order(&self, details: &Details, size: [u32; 2]) -> Vec<(DetailId, WidgetId, PixelClip)> {
        details
            .windows()
            .iter()
            .filter(|window| is_size_endpoint(&window.endpoint))
            .filter_map(|window| {
                let held = self.held.get(&window.id)?;
                let widget = held.widget?;
                let visible = self.visible(held.rect)?;
                clip_of(visible, size).map(|clip| (window.id, widget, clip))
            })
            .collect()
    }

    fn visible(&self, rect: Rect) -> Option<Rect> {
        let Some(view) = self.viewport else { return Some(rect) };
        let cut = Rect::new(rect.x0.max(view.x0), rect.y0.max(view.y0), rect.x1.min(view.x1), rect.y1.min(view.y1));
        (cut.x1 > cut.x0 && cut.y1 > cut.y0).then_some(cut)
    }

    pub fn at(&self, details: &Details, px: [f32; 2]) -> Option<(usize, DetailId, Hit)> {
        details.windows().iter().enumerate().rev().find_map(|(index, window)| {
            if !is_size_endpoint(&window.endpoint) {
                return None;
            }
            let held = self.held.get(&window.id)?;
            let r = self.visible(held.rect)?;
            if !(px[0] >= r.x0 && px[0] < r.x1 && px[1] >= r.y0 && px[1] < r.y1) {
                return None;
            }
            let local = [px[0] - held.rect.x0, px[1] - held.rect.y0];
            let hit = held
                .laid
                .as_ref()
                .and_then(|laid| laid.hits.iter().rev().find(|(rect, _)| contains(*rect, local)).map(|(_, hit)| *hit))
                .unwrap_or(Hit::Body);
            Some((index, window.id, hit))
        })
    }

    pub fn hit_of(&self, id: DetailId, k: Key) -> Option<Hit> {
        let held = self.held.get(&id)?;
        ALL_HITS.into_iter().find(|hit| key(*hit) == k && held.has_hit(*hit))
    }

    pub fn scroll_by(&mut self, id: DetailId, by: f32) -> bool {
        let Some(held) = self.held.get_mut(&id) else { return false };
        let max_scroll = held.laid.as_ref().map_or(0.0, |laid| (laid.content_height - laid.body.height()).max(0.0));
        let next = (held.scroll + by).clamp(0.0, max_scroll);
        if (next - held.scroll).abs() <= f32::EPSILON {
            return false;
        }
        held.scroll = next;
        held.drawn = None;
        true
    }

    pub fn scroll_to(&mut self, id: DetailId, to: f32) {
        if let Some(held) = self.held.get_mut(&id) {
            let max_scroll = held.laid.as_ref().map_or(0.0, |laid| (laid.content_height - laid.body.height()).max(0.0));
            held.scroll = to.clamp(0.0, max_scroll);
            held.drawn = None;
        }
    }

    pub fn access(&self, details: &Details, ppp: f32) -> Vec<crate::access::Window> {
        details
            .windows()
            .iter()
            .filter(|window| is_size_endpoint(&window.endpoint))
            .filter_map(|window| {
                let held = self.held.get(&window.id)?;
                let laid = held.laid.as_ref()?;
                let rect = egui::Rect::from_min_max(
                    egui::pos2(held.rect.x0 / ppp, held.rect.y0 / ppp),
                    egui::pos2(held.rect.x1 / ppp, held.rect.y1 / ppp),
                );
                let title = window_title(held, self.read_of(window.id));
                let nodes = laid
                    .nodes
                    .iter()
                    .filter(|node| node.bounds.y1 <= laid.body.y0 || (node.bounds.y1 > laid.body.y0 && node.bounds.y0 < laid.body.y1))
                    .map(|node| crate::access::Node {
                        key: node.key,
                        parent: node.parent,
                        role: node.role,
                        actionable: node.actionable,
                        name: node.name.clone(),
                        value: node.value.clone(),
                        bounds: node.bounds,
                    })
                    .collect();
                Some(crate::access::Window { id: window.id, stamp: window.stamp, title, rect, nodes })
            })
            .collect()
    }

    pub fn census(&self) -> Census {
        let mut census = Census { windows: self.held.len(), targets: 0, ..Census::default() };
        for held in self.held.values() {
            let (pool, order) = (held.scene.pool_len() as u64, held.scene.order_len() as u64);
            census.gpu_bytes += pool * 64 + order * 4;
            census.cpu_bytes += pool * 64 + order * 4 + held.scene.record_count() as u64 * 64;
        }
        census
    }
}

fn contains(rect: Rect, point: [f32; 2]) -> bool {
    point[0] >= rect.x0 && point[0] < rect.x1 && point[1] >= rect.y0 && point[1] < rect.y1
}

fn window_title(held: &Held, read: Option<&Read<Loaded>>) -> String {
    match (read, &held.mode) {
        (Some(Read::Ready(loaded)), _) => match loaded.as_ref() {
            Loaded::Size(detail) => detail.title(),
        },
        (_, Mode::Size { subject, .. }) => format!("{subject} · {SIZE_TITLE}"),
    }
}

fn stamp_of(size: (f32, f32), held: &Held, read: Option<&Read<Loaded>>, revision: u64, art_revision: u64) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    size.0.to_bits().hash(&mut h);
    size.1.to_bits().hash(&mut h);
    match &held.mode {
        Mode::Size { subject, hour, measure, scope } => {
            0u8.hash(&mut h);
            subject.hash(&mut h);
            hour.hash(&mut h);
            measure.hash(&mut h);
            scope.hash(&mut h);
        }
    }
    held.following.hash(&mut h);
    held.focus.hash(&mut h);
    held.scroll.to_bits().hash(&mut h);
    revision.hash(&mut h);
    art_revision.hash(&mut h);
    match read {
        None | Some(Read::Loading) => 0u8.hash(&mut h),
        Some(Read::Missing(why)) => {
            1u8.hash(&mut h);
            why.hash(&mut h);
        }
        Some(Read::Empty) => 2u8.hash(&mut h),
        Some(Read::Unsupported(why)) => {
            3u8.hash(&mut h);
            why.hash(&mut h);
        }
        Some(Read::Failed(why)) => {
            4u8.hash(&mut h);
            why.hash(&mut h);
        }
        Some(Read::Ready(loaded)) => {
            5u8.hash(&mut h);
            match loaded.as_ref() {
                Loaded::Size(detail) => {
                    detail.hash(&mut h);
                }
            }
        }
    }
    h.finish()
}

fn half(v: f32) -> f32 {
    f32::midpoint(v, 0.0)
}

fn format_value<'a>(value: &'a Value, format: &Format) -> (String, Option<&'a str>, bool) {
    match value {
        Value::Known(nz) => (format_shown(nz.get(), format).unwrap_or_else(|_| nz.get().to_string()), None, false),
        Value::Zero => (format_shown(widget_core::Fixed::ZERO, format).unwrap_or_else(|_| "0".to_owned()), None, false),
        Value::Partial { value, reason, .. } => (
            format_shown(*value, format).unwrap_or_else(|_| value.to_string()),
            Some(reason.as_str()),
            false,
        ),
        Value::NotRecorded(why) | Value::NotApplicable(why) => (DASH.to_owned(), Some(why.as_str()), true),
        Value::Pending(why) => (BUSY.to_owned(), Some(why.as_str()), true),
    }
}

fn format_share(permille: u32) -> String {
    let whole = permille / 10;
    let tenths = permille % 10;
    format!("{whole}.{tenths}%")
}


#[expect(clippy::too_many_arguments, reason = "draws a framed country flag sprite or named placeholder in one helper")]
fn draw_art(
    b: &mut SceneBuilder,
    k: Key,
    rect: Rect,
    art: Option<&Art>,
    fallback: &str,
    radius: f32,
    atlas: &dyn ArtAtlas,
    tokens: &Tokens,
    text: &dyn TextMeasure,
) -> Option<(Arc<str>, scene_marks::ArtSize)> {
    let size = widget_core::art::pixels(rect);
    let rect = widget_core::art::snapped(rect);
    let wanted = art.filter(|a| a.why_missing().is_none());
    match wanted.and_then(|a| atlas.sprite(&a.handle, size)) {
        Some(id) => {
            b.art(k, rect, id, radius, Color::rgba(u8::MAX, u8::MAX, u8::MAX, u8::MAX));
            None
        }
        None => {
            let stroke = tokens.space.get(SpaceRole::Hair);
            b.rect(
                k,
                rect,
                &RectStyle::fill(tokens.colour(ColourRole::FillControl).into())
                    .radius(radius)
                    .stroke(stroke, tokens.colour(ColourRole::Hairline).into()),
            );
            let label_text = art.map_or(fallback, |a| &*a.short);
            let style = tokens.type_scale.get(TypeRole::Micro);
            let shaped = text.shape(label_text, &style, Some(rect.width()));
            let x = (rect.x0 + half(rect.width() - shaped.width)).max(rect.x0);
            b.text(
                k.child("short"),
                Point::new(x, baseline(rect.y0, rect.height(), &shaped)),
                &shaped,
                tokens.colour(ColourRole::TextSecondary).into(),
            );
            wanted.map(|a| (Arc::clone(&a.handle), size))
        }
    }
}

#[expect(clippy::too_many_arguments, reason = "draws a labelled header or filter button with focus ring and accessible node")]
fn draw_button(
    b: &mut SceneBuilder,
    hits: &mut Vec<(Rect, Hit)>,
    nodes: &mut Vec<crate::access::Node>,
    hit: Hit,
    rect: Rect,
    label: &str,
    accessible_name: &str,
    selected: bool,
    disabled: bool,
    focused: bool,
    radius: f32,
    tokens: &Tokens,
    styles: &FamilyStyles,
    text: &dyn TextMeasure,
) {
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let fill = if selected {
        ink(ColourRole::FillControlSelected)
    } else if disabled {
        ink(ColourRole::GlassPanelFlat)
    } else {
        ink(ColourRole::FillControl)
    };
    let border = if focused {
        ink(ColourRole::FocusRing)
    } else if selected {
        ink(ColourRole::Accent)
    } else {
        ink(ColourRole::HairlineStrong)
    };
    let stroke = if focused { styles.chrome.focus_stroke } else { styles.chrome.control_stroke };
    let k = key(hit);
    b.rect(k.child("bg"), rect, &RectStyle::fill(fill).radius(radius).stroke(stroke, border));
    let style = tokens.type_scale.get(TypeRole::Label);
    let shaped = text.shape(label, &style, Some(rect.width()));
    let x = rect.x0 + half(rect.width() - shaped.width).max(0.0);
    let label_ink = if disabled {
        ink(ColourRole::TextTertiary)
    } else if selected {
        ink(ColourRole::AccentInk)
    } else {
        ink(ColourRole::TextPrimary)
    };
    b.text(k, Point::new(x, baseline(rect.y0, rect.height(), &shaped)), &shaped, label_ink);
    if !disabled {
        hits.push((rect, hit));
    }
    nodes.push(crate::access::Node {
        key: k,
        parent: None,
        role: egui::accesskit::Role::Button,
        actionable: !disabled,
        name: accessible_name.to_owned(),
        value: selected.then(|| "Selected".to_owned()),
        bounds: rect,
    });
}

fn button_width(label: &str, pad_x: f32, min_w: f32, tokens: &Tokens, text: &dyn TextMeasure) -> f32 {
    let style = tokens.type_scale.get(TypeRole::Label);
    let shaped = text.shape(label, &style, None);
    (shaped.width + pad_x + pad_x).max(min_w)
}

#[expect(clippy::too_many_arguments, reason = "lays out the Army breakdown window")]
fn lay(
    held: &Held,
    read: Option<&Read<Loaded>>,
    size: (f32, f32),
    tokens: &Tokens,
    styles: &FamilyStyles,
    text: &dyn TextMeasure,
    art: &dyn ArtAtlas,
    ppp: f32,
) -> Laid {
    match &held.mode {
        Mode::Size { .. } => lay_size(held, read, size, tokens, styles, text, art, ppp),
    }
}

#[expect(clippy::too_many_arguments, reason = "lays out the Army breakdown detail window in one pass")]
fn lay_size(
    held: &Held,
    read: Option<&Read<Loaded>>,
    size: (f32, f32),
    tokens: &Tokens,
    styles: &FamilyStyles,
    text: &dyn TextMeasure,
    art: &dyn ArtAtlas,
    ppp: f32,
) -> Laid {
    let Mode::Size { subject, hour, measure, scope } = &held.mode;
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let (w, h) = size;
    let pad = tokens.space.get(SpaceRole::Sm);
    let gap = styles.chrome.button_gap;
    let header_h = app_state::details::HEADER * ppp;
    let btn_h = styles.chrome.button_small_height.min(header_h - pad);
    let btn_y = half(header_h - btn_h).max(0.0);
    let radius = tokens.radius.get(styles.chrome.control_radius);
    let row_h = styles.chrome.row_height;
    let detail_ref = match read {
        Some(Read::Ready(loaded)) => match loaded.as_ref() {
            Loaded::Size(d) => Some(d),
        },
        _ => None,
    };

    let mut b = SceneBuilder::new();
    let mut hits = Vec::new();
    let mut nodes = Vec::new();
    let frame = Rect::new(0.0, 0.0, w, h);
    b.rect(
        Key::of("army size panel"),
        frame,
        &RectStyle::fill(ink(ColourRole::GlassPanelFlat)).radius(tokens.radius.get(styles.chrome.overlay_radius)).stroke(styles.chrome.control_stroke, ink(ColourRole::HairlineStrong)),
    );
    b.rect(
        Key::of("army size header"),
        Rect::new(0.0, 0.0, w, header_h),
        &RectStyle::fill(ink(ColourRole::FillControl)).radius(tokens.radius.get(styles.chrome.overlay_radius)),
    );

    let close_w = btn_h;
    let close_rect = Rect::new((w - pad - close_w).max(0.0), btn_y, (w - pad).max(0.0), btn_y + btn_h);
    let follow_w = button_width(FOLLOW_LABEL, styles.chrome.button_small_pad_x, btn_h, tokens, text);
    let follow_rect = Rect::new((close_rect.x0 - gap - follow_w).max(0.0), btn_y, (close_rect.x0 - gap).max(0.0), btn_y + btn_h);
    let scope_label = scope.short_label();
    let scope_w = button_width(scope_label, styles.chrome.button_small_pad_x, btn_h, tokens, text);
    let scope_rect = Rect::new((follow_rect.x0 - gap - scope_w).max(0.0), btn_y, (follow_rect.x0 - gap).max(0.0), btn_y + btn_h);

    let flag_w = styles.chrome.tooltip_flag_width;
    let flag_h = styles.chrome.tooltip_flag_height;
    let flag_rect = Rect::new(pad, half(header_h - flag_h).max(0.0), pad + flag_w, half(header_h + flag_h));
    let country_art = detail_ref.and_then(|d| d.country_art.as_ref());
    let fallback_tag = detail_ref.map_or(subject.as_str(), |d| d.tag.as_str());
    let wants: Vec<(Arc<str>, scene_marks::ArtSize)> = draw_art(&mut b, Key::of("army size flag"), flag_rect, country_art, fallback_tag, tokens.radius.get(styles.chrome.chip_radius), art, tokens, text).into_iter().collect();

    let title_x = flag_rect.x1 + gap;
    let title_text = window_title(held, read);
    let title_style = tokens.type_scale.get(TypeRole::BodyStrong);
    let title_w = (scope_rect.x0 - gap - title_x).max(0.0);
    let shaped_title = text.shape(&title_text, &title_style, Some(title_w));
    b.text(key(Hit::Title), Point::new(title_x, baseline(0.0, header_h, &shaped_title)), &shaped_title, ink(ColourRole::TextPrimary));
    let title_rect = Rect::new(0.0, 0.0, scope_rect.x0.max(0.0), header_h);
    hits.push((title_rect, Hit::Title));
    nodes.push(crate::access::Node {
        key: key(Hit::Title),
        parent: None,
        role: egui::accesskit::Role::Label,
        actionable: false,
        name: title_text,
        value: Some(format_date_time(*hour)),
        bounds: title_rect,
    });

    draw_button(&mut b, &mut hits, &mut nodes, Hit::Scope, scope_rect, scope_label, SCOPE_NAME, *scope == ArmyScope::Host, false, held.focus == Some(Hit::Scope), radius, tokens, styles, text);
    draw_button(&mut b, &mut hits, &mut nodes, Hit::Follow, follow_rect, FOLLOW_LABEL, FOLLOW_NAME, held.following, false, held.focus == Some(Hit::Follow), radius, tokens, styles, text);
    draw_button(&mut b, &mut hits, &mut nodes, Hit::Close, close_rect, "×", CLOSE_NAME, false, false, held.focus == Some(Hit::Close), radius, tokens, styles, text);

    let mut top = header_h + gap;
    let quiet_style = tokens.type_scale.get(TypeRole::Label);
    let follow_word = if held.following { "Following" } else { "Pinned" };
    let meta = format!("{} · {} · {follow_word}", format_date_time(*hour), scope.label());
    let shaped_meta = text.shape(&meta, &quiet_style, Some((w - pad - pad).max(0.0)));
    b.text(Key::of("army size meta"), Point::new(pad, baseline(top, row_h, &shaped_meta)), &shaped_meta, ink(ColourRole::TextSecondary));
    top += row_h;

    let mut pill_x = pad;
    for m in ArmyMeasure::ALL {
        let label = m.short_label();
        let pw = button_width(label, styles.chrome.button_small_pad_x, btn_h, tokens, text);
        if pill_x > pad && pill_x + pw > w - pad {
            pill_x = pad;
            top += btn_h + gap;
        }
        let pill_rect = Rect::new(pill_x, top, (pill_x + pw).min(w - pad), top + btn_h);
        draw_button(&mut b, &mut hits, &mut nodes, Hit::Measure(m), pill_rect, label, m.label(), *measure == m, false, held.focus == Some(Hit::Measure(m)), radius, tokens, styles, text);
        pill_x = pill_rect.x1 + gap;
    }
    top += btn_h + gap;

    let body = Rect::new(0.0, top, w, (h - pad).max(top));
    hits.push((body, Hit::Body));
    let clip = b.clip(body);
    b.set_clip(clip);

    let mut y = top - held.scroll;
    let start_y = y;
    let content_w = (w - pad - pad).max(0.0);
    let body_style = tokens.type_scale.get(TypeRole::Body);
    let fig_style = tokens.type_scale.get(TypeRole::Figure);

    match read {
        None | Some(Read::Loading) => {
            let shaped = text.shape(BUSY, &body_style, Some(content_w));
            b.text(Key::of("army size loading"), Point::new(pad, baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
            y += row_h;
        }
        Some(Read::Missing(why) | Read::Unsupported(why)) => {
            let shaped = text.shape(why, &body_style, Some(content_w));
            b.text(Key::of("army size missing"), Point::new(pad, baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
            y += row_h;
        }
        Some(Read::Empty) => {
            let shaped = text.shape(EMPTY_FORCE, &body_style, Some(content_w));
            b.text(Key::of("army size empty"), Point::new(pad, baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
            y += row_h;
        }
        Some(Read::Failed(why)) => {
            let shaped = text.shape(why, &body_style, Some(content_w));
            b.text(Key::of("army size failed"), Point::new(pad, baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
            y += row_h + gap;
            let rw = button_width(TRY_AGAIN, styles.chrome.button_pad_x, btn_h, tokens, text);
            let retry_rect = Rect::new(pad, y, pad + rw, y + btn_h);
            draw_button(&mut b, &mut hits, &mut nodes, Hit::Retry, retry_rect, TRY_AGAIN, TRY_AGAIN, false, false, held.focus == Some(Hit::Retry), radius, tokens, styles, text);
            y += btn_h + gap;
        }
        Some(Read::Ready(loaded)) => {
            {
                let Loaded::Size(detail) = loaded.as_ref();
                match &detail.state {
                    ArmyForceState::Refused(why) => {
                        let shaped = text.shape(why, &body_style, Some(content_w));
                        b.text(Key::of("army size refused"), Point::new(pad, baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
                        y += row_h + gap;
                        let rw = button_width(TRY_AGAIN, styles.chrome.button_pad_x, btn_h, tokens, text);
                        let retry_rect = Rect::new(pad, y, pad + rw, y + btn_h);
                        draw_button(&mut b, &mut hits, &mut nodes, Hit::Retry, retry_rect, TRY_AGAIN, TRY_AGAIN, false, false, held.focus == Some(Hit::Retry), radius, tokens, styles, text);
                        y += btn_h + gap;
                    }
                    ArmyForceState::AbsentCountry => {
                        let shaped = text.shape(DATA_MISSING, &body_style, Some(content_w));
                        b.text(Key::of("army size absent"), Point::new(pad, baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
                        y += row_h;
                    }
                    ArmyForceState::NoTotalsForCountry => {
                        let shaped = text.shape(DATA_MISSING, &body_style, Some(content_w));
                        b.text(Key::of("army size no totals"), Point::new(pad, baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
                        y += row_h;
                    }
                    ArmyForceState::AmbiguousHolder(why) => {
                        let shaped = text.shape(why, &body_style, Some(content_w));
                        b.text(Key::of("army size ambig"), Point::new(pad, baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
                        y += row_h;
                    }
                    ArmyForceState::Recorded | ArmyForceState::EmptyForce => {
                        for reading in &detail.measures {
                            let selected = reading.measure == detail.measure;
                            let row_rect = Rect::new(pad, y, w - pad, y + row_h);
                            if selected {
                                b.rect(
                                    Key::of(("army size chosen bg", reading.measure.as_str())),
                                    row_rect,
                                    &RectStyle::fill(ink(ColourRole::FillControlSelected)).radius(tokens.radius.get(styles.chrome.chip_radius)),
                                );
                            }
                            let (val_text, why, missing) = format_value(&reading.value, &reading.measure.format());
                            let shaped_val = text.shape(&val_text, &fig_style, None);
                            let val_x = (w - pad - gap - shaped_val.width).max(pad);
                            let label_w = (val_x - pad - gap - gap).max(0.0);
                            let shaped_lbl = text.shape(reading.measure.label(), if selected { &title_style } else { &body_style }, Some(label_w));
                            b.text(
                                Key::of(("army size m label", reading.measure.as_str())),
                                Point::new(pad + gap, baseline(y, row_h, &shaped_lbl)),
                                &shaped_lbl,
                                ink(if selected { ColourRole::AccentInk } else { ColourRole::TextPrimary }),
                            );
                            b.text(
                                Key::of(("army size m val", reading.measure.as_str())),
                                Point::new(val_x, baseline(y, row_h, &shaped_val)),
                                &shaped_val,
                                ink(if missing { ColourRole::TextTertiary } else if selected { ColourRole::AccentInk } else { ColourRole::TextPrimary }),
                            );
                            nodes.push(crate::access::Node {
                                key: Key::of(("army size m node", reading.measure.as_str())),
                                parent: None,
                                role: egui::accesskit::Role::ListItem,
                                actionable: false,
                                name: reading.measure.label().to_owned(),
                                value: Some(match why {
                                    Some(reason) => format!("{val_text}, {reason}"),
                                    None => val_text,
                                }),
                                bounds: row_rect,
                            });
                            y += row_h;
                            if let Some(reason) = why {
                                let shaped_why = text.shape(reason, &quiet_style, Some(content_w));
                                b.text(Key::of(("army size m why", reading.measure.as_str())), Point::new(pad + gap, baseline(y, row_h, &shaped_why)), &shaped_why, ink(ColourRole::TextSecondary));
                                y += row_h;
                            }
                        }

                        y += gap;
                        b.rect(Key::of("army size divider"), Rect::new(pad, y, w - pad, y + tokens.space.get(SpaceRole::Hair)), &RectStyle::fill(ink(ColourRole::Hairline)));
                        y += gap;

                        let heading = text.shape(detail.measure.parts_heading(), &title_style, Some(content_w));
                        b.text(Key::of("army size parts heading"), Point::new(pad, baseline(y, row_h, &heading)), &heading, ink(ColourRole::TextPrimary));
                        y += row_h;

                        if detail.state == ArmyForceState::EmptyForce {
                            let shaped = text.shape(EMPTY_FORCE, &body_style, Some(content_w));
                            b.text(Key::of("army size zero force"), Point::new(pad, baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
                            y += row_h;
                        } else if let Some(why) = &detail.parts_missing {
                            let said = if detail.measure.has_parts() {
                                widget_core::missing::met(why, None, Some(*hour));
                                DATA_MISSING
                            } else {
                                why.as_str()
                            };
                            let shaped = text.shape(said, &body_style, Some(content_w));
                            b.text(Key::of("army size parts missing"), Point::new(pad, baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
                            y += row_h;
                        } else {
                            let swatch = styles.chrome.tooltip_swatch_size;
                            let bar_h = tokens.space.get(SpaceRole::Xs);
                            for (idx, part) in detail.parts.iter().enumerate() {
                                let sw_y = y + half(row_h - swatch);
                                let swatch_color = part.paint.map_or_else(|| ink(ColourRole::Accent), |p| p.resolve(tokens));
                                b.rect(
                                    Key::of(("army size swatch", idx)),
                                    Rect::new(pad, sw_y, pad + swatch, sw_y + swatch),
                                    &RectStyle::fill(swatch_color).radius(styles.chrome.tooltip_swatch_radius),
                                );
                                let (val_text, why, missing) = format_value(&part.value, &Format::Integer);
                                let figure = match part.share_permille {
                                    Some(pm) => format!("{val_text} ({})", format_share(pm)),
                                    None => val_text.clone(),
                                };
                                let shaped_fig = text.shape(&figure, &fig_style, None);
                                let fig_x = (w - pad - shaped_fig.width).max(pad + swatch + gap);
                                let lbl_x = pad + swatch + gap;
                                let lbl_w = (fig_x - lbl_x - gap).max(0.0);
                                let shaped_lbl = text.shape(&part.label, &body_style, Some(lbl_w));
                                b.text(Key::of(("army size part lbl", idx)), Point::new(lbl_x, baseline(y, row_h, &shaped_lbl)), &shaped_lbl, ink(ColourRole::TextPrimary));
                                b.text(
                                    Key::of(("army size part fig", idx)),
                                    Point::new(fig_x, baseline(y, row_h, &shaped_fig)),
                                    &shaped_fig,
                                    ink(if missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary }),
                                );
                                let row_start = y;
                                y += row_h;

                                let track = Rect::new(lbl_x, y, w - pad, y + bar_h);
                                b.rect(Key::of(("army size part track", idx)), track, &RectStyle::fill(ink(ColourRole::BarTrack)).radius(tokens.radius.get(styles.chrome.chip_radius)));
                                if let Some(pm) = part.share_permille {
                                    let fill_w = track.width() * (f32::from(pm as u16) / f32::from(u16::try_from(1000).unwrap_or(u16::MAX)));
                                    if fill_w > 0.0 {
                                        b.rect(
                                            Key::of(("army size part fill", idx)),
                                            Rect::new(track.x0, track.y0, track.x0 + fill_w.min(track.width()), track.y1),
                                            &RectStyle::fill(swatch_color).radius(tokens.radius.get(styles.chrome.chip_radius)),
                                        );
                                    }
                                }
                                y += bar_h + styles.chrome.tooltip_row_gap;

                                let note = part.unresolved.as_deref().or(why);
                                if let Some(note) = note {
                                    let shaped_note = text.shape(note, &quiet_style, Some((w - lbl_x - pad).max(0.0)));
                                    b.text(Key::of(("army size part note", idx)), Point::new(lbl_x, baseline(y, row_h, &shaped_note)), &shaped_note, ink(ColourRole::TextSecondary));
                                    y += row_h;
                                }
                                nodes.push(crate::access::Node {
                                    key: Key::of(("army size part node", idx)),
                                    parent: None,
                                    role: egui::accesskit::Role::ListItem,
                                    actionable: false,
                                    name: part.label.clone(),
                                    value: Some(match note {
                                        Some(note) => format!("{figure}, {note}"),
                                        None => figure,
                                    }),
                                    bounds: Rect::new(pad, row_start, w - pad, y),
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    b.set_clip(ClipId::WIDGET);
    let content_height = (y - start_y).max(0.0);
    Laid { build: b.finish(), hits, nodes, body, content_height, wants }
}
