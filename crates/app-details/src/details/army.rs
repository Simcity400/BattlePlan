use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use app_state::details::{DetailId, Details, Fit, Owner, Read, ReadKey, Reads, Ticket, Window};
use app_state::layout::{OptionValue, Placement, TimeMode};
use dashboard_live::live::{Ask, Generation, Live, Refusal};
use native_land::detail::army_size::{ArmyMeasure, ArmyScope, ArmySizeDetail, build_army_size_detail};
use scene_marks::{Build, Fades, Key, Rect, Scene, TextMeasure};
use scene_render::{Layer, Placement as RenderPlacement, Renderer, WidgetId};
use scene_style::{FamilyStyles, Tokens};
use widget_data::art::ArtAtlas;
use widget_data::format::format_shown;
use crate::missing::{BUSY, DASH, NOT_RECORDED, RECORDING_GAP};
use widget_data::{Format, Value};

use super::host::pixels;
use super::reading::Handle;
use super::{Census, Spec};
use app_base::draw_pass::PixelClip;

pub const SIZE_DETAIL: &str = views::army_size::DETAIL;

pub const SIZE_TITLE: &str = "Army Breakdown";

pub const SIZE_SPEC: Spec = Spec { endpoint: SIZE_DETAIL, size: (400.0, 440.0), fit: Fit::Anchored, pauses: false, facts: false };

pub const FOLLOW_NEAR_HOURS: i32 = 45 * 24;

pub const FOLLOW_LABEL: &str = "Follow";
pub const FOLLOW_NAME: &str = "Follow Playback";
pub const CLOSE_NAME: &str = "Close";
pub const SCOPE_NAME: &str = "Switch Owned or Hosted Forces";
pub const TRY_AGAIN: &str = "Try Again";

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
        Refusal::Gap(gap) => format!("{RECORDING_GAP} \u{b7} {}", widget_data::date::format_date_range(gap.first, gap.last)),
        Refusal::Refused { detail, .. } => {
            widget_data::missing::met(&detail, None, None);
            NOT_RECORDED.to_owned()
        }
        Refusal::Outside { .. } | Refusal::Beyond { .. } | Refusal::Cancelled | Refusal::Late | Refusal::Superseded => NOT_RECORDED.to_owned(),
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
    let (Some(army), Some(named)) = (answers.next(), answers.next()) else { return Read::Missing(NOT_RECORDED.to_owned()) };
    let army = match army {
        Ok(answer) => answer.state,
        Err(refusal) => return Read::Missing(refused(refusal)),
    };
    let named = named.map(|answer| answer.state).map_err(refused);
    let named = Some(named.as_ref().map(|state| state.as_ref()).map_err(String::as_str));
    Read::Ready(Arc::new(Loaded::Size(build_army_size_detail(subject, *hour, *measure, *scope, Ok(army.as_ref()), named))))
}

pub struct Laid {
    pub build: Build,
    pub hits: Vec<(Rect, Hit)>,
    pub nodes: Vec<crate::access::Node>,
    pub states: Vec<crate::access::Control>,
    pub body: Rect,
    pub content_height: f32,
    pub wants: Vec<(Arc<str>, scene_marks::ArtSize)>,
}

pub type LayFn = fn(&Held, Option<&Read<Loaded>>, (f32, f32), &Tokens, &FamilyStyles, &dyn TextMeasure, &dyn ArtAtlas, f32) -> Laid;

static LAY_HOOK: std::sync::OnceLock<LayFn> = std::sync::OnceLock::new();

pub fn register_lay(f: LayFn) {
    let _ = LAY_HOOK.set(f);
}

pub fn share_fraction(permille: u32) -> f32 {
    f32::from(permille as u16) / 1000.0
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
    pub keys: bool,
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
            keys: false,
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

    pub fn ring(&self, hit: Hit) -> bool {
        self.keys && self.focus == Some(hit)
    }

    pub fn focus_next(&mut self, reverse: bool) -> bool {
        self.keys = true;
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
                Some(crate::access::Window { id: window.id, stamp: window.stamp, title, rect, nodes, controls: laid.states.clone() })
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

pub fn window_title(held: &Held, read: Option<&Read<Loaded>>) -> String {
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

pub fn format_value<'a>(value: &'a Value, format: &Format) -> (String, Option<&'a str>, bool) {
    match value {
        Value::Known(nz) => (format_shown(nz.get(), format).unwrap_or_else(|_| nz.get().to_string()), None, false),
        Value::Zero => (format_shown(widget_data::Fixed::ZERO, format).unwrap_or_else(|_| "0".to_owned()), None, false),
        Value::Partial { value, reason, .. } => (
            format_shown(*value, format).unwrap_or_else(|_| value.to_string()),
            Some(reason.as_str()),
            false,
        ),
        Value::NotRecorded(why) | Value::NotApplicable(why) => (DASH.to_owned(), Some(why.as_str()), true),
        Value::Pending(why) => (BUSY.to_owned(), Some(why.as_str()), true),
    }
}

pub fn format_share(permille: u32) -> String {
    let whole = permille / 10;
    let tenths = permille % 10;
    format!("{whole}.{tenths}%")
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
        Mode::Size { .. } => (LAY_HOOK.get().expect("army detail painter was not registered; call app_details_ui::install()"))(held, read, size, tokens, styles, text, art, ppp),
    }
}
