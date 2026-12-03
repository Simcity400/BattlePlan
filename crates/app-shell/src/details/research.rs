use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use app_state::details::{DetailId, Details, Fit, Window};
use dashboard_base::products::game_text::GameRun;
use dashboard_base::research_effects::{DoctrineRewardsRead, TechnologyEffectsRead};
use dashboard_engine::store::Read as _;
use game_model::doctrines::{DoctrineTrackDetail, StepStatus, format_mastery_fixed5};
use game_model::research::{
    EstimateSource, GrantKind, ModifierBreakdown, ResearchGrant, SlotDetail, TextState, format_days_fixed5, format_fixed5,
    format_percent_fixed5, format_signed_percent_fixed5,
};
use scene_marks::{Color, Fades, Key, Point, Rect, RectStyle, Scene, SceneBuilder, TextMeasure};
use scene_render::{Layer, Placement, Renderer, WidgetId};
use scene_style::{ColourRole, RadiusRole, SpaceRole, StrokeRole, Tokens, TypeRole, TypeStyle};
use widget_core::ArtAtlas;

use super::Spec;
use crate::headless::draw::PixelClip;

pub const SLOT: &str = native_research::detail::slot::DETAIL;
pub const DOCTRINE: &str = native_research::detail::doctrine::DETAIL;
pub const SLOT_SIZE: (f32, f32) = (460.0, 560.0);
pub const DOCTRINE_SIZE: (f32, f32) = (480.0, 560.0);
pub const SLOT_SPEC: Spec = Spec { endpoint: SLOT, size: SLOT_SIZE, fit: Fit::Anchored, pauses: false, facts: false };
pub const DOCTRINE_SPEC: Spec = Spec { endpoint: DOCTRINE, size: DOCTRINE_SIZE, fit: Fit::Anchored, pauses: false, facts: false };

pub const HEADER: f32 = app_state::details::HEADER;
pub const SLOT_TITLE: &str = "Research slot";
pub const DOCTRINE_TITLE: &str = "Doctrine mastery";
pub const LOADING: &str = "Reading from the recording…";
pub const EFFECTS_LOADING: &str = "Reading effects from the recording’s content…";
pub const NOT_BAKED: &str = "This detail waits for the campaign’s research tables to be built.";
pub const NOT_A_TABLE: &str = "Research detail data was not stored as a table.";
pub const CLOSE: &str = "Close";
pub const RETRY: &str = "Try again";
pub const ARTWORK_NOTE: &str = "Artwork from current installation";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Slot,
    Doctrine,
}

pub fn kind(endpoint: &str) -> Option<Kind> {
    match endpoint {
        SLOT => Some(Kind::Slot),
        DOCTRINE => Some(Kind::Doctrine),
        _ => None,
    }
}

pub fn title(kind: Kind) -> &'static str {
    match kind {
        Kind::Slot => SLOT_TITLE,
        Kind::Doctrine => DOCTRINE_TITLE,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hit {
    Title,
    Close,
    Body,
    Retry,
    RetryEffects,
}

pub fn key(hit: Hit) -> Key {
    match hit {
        Hit::Title => Key::of("research title"),
        Hit::Close => Key::of("research close"),
        Hit::Body => Key::of("research body"),
        Hit::Retry => Key::of("research retry"),
        Hit::RetryEffects => Key::of("research retry effects"),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Data {
    Slot(Box<SlotDetail>),
    Doctrine(Box<DoctrineTrackDetail>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EffectsData {
    Technology(TechnologyEffectsRead),
    Doctrine(DoctrineRewardsRead),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadState {
    Wanted,
    Asked,
    Ready(Data),
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EffectsState {
    Idle,
    Wanted,
    Asked,
    Ready(EffectsData),
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WantedData {
    pub id: DetailId,
    pub kind: Kind,
    pub subject: String,
    pub hour: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EffectsAsk {
    Technology { country_slot: u32, token: String, database_index: Option<i32> },
    Doctrine { country_slot: u32, sub_token: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WantedEffects {
    pub id: DetailId,
    pub hour: i32,
    pub ask: EffectsAsk,
}

fn read_chain(
    store: &Mutex<dashboard_engine::store::Store>,
    descriptor: &'static dataset::Descriptor,
    hour: i32,
) -> Result<Arc<dataset::State>, String> {
    let instance = descriptor.instance(descriptor.defaults());
    let request = dashboard_engine::Request { source: 0, hour, generation: 0, serial: 0, window: None };
    let delivery = store.lock().unwrap_or_else(PoisonError::into_inner).read(&instance, &request);
    match delivery.found {
        dashboard_engine::Found::Reading { shows, quality, content: dashboard_engine::Content::Table(state) } => {
            if quality == timeline::Quality::Beyond || shows != hour {
                Err(NOT_BAKED.to_owned())
            } else {
                Ok(state)
            }
        }
        dashboard_engine::Found::Reading { .. } => Err(NOT_A_TABLE.to_owned()),
        dashboard_engine::Found::Nothing | dashboard_engine::Found::Outside => Err(NOT_BAKED.to_owned()),
        dashboard_engine::Found::Failed(why) | dashboard_engine::Found::Damaged { why, .. } => Err(why),
    }
}

pub fn read_slot(store: &Mutex<dashboard_engine::store::Store>, subject: &str, hour: i32) -> Result<SlotDetail, String> {
    let state = read_chain(store, &native_research::detail::slot::SLOT_DETAILS, hour)?;
    native_research::detail::slot::read_slot_detail(&state, subject, hour)
}

pub fn read_doctrine(store: &Mutex<dashboard_engine::store::Store>, subject: &str, hour: i32) -> Result<DoctrineTrackDetail, String> {
    let state = read_chain(store, &native_research::detail::doctrine::DOCTRINE_DETAILS, hour)?;
    native_research::detail::doctrine::read_doctrine_detail(&state, subject, hour)
}

pub struct Held {
    pub kind: Kind,
    pub subject: String,
    pub hour: i32,
    pub title: String,
    pub data: LoadState,
    pub effects: EffectsState,
    pub focus: Option<Hit>,
    scroll: f32,
    version: u64,
    widget: Option<WidgetId>,
    rect: Rect,
    scene: Scene,
    laid: Option<Laid>,
    drawn: Option<u64>,
}

impl Held {
    fn new(kind: Kind, subject: String, hour: i32, initial_title: String) -> Self {
        Self {
            kind,
            subject,
            hour,
            title: initial_title,
            data: LoadState::Wanted,
            effects: EffectsState::Idle,
            focus: None,
            scroll: 0.0,
            version: 1,
            widget: None,
            rect: Rect::new(0.0, 0.0, 0.0, 0.0),
            scene: Scene::new(),
            laid: None,
            drawn: None,
        }
    }

    pub fn art_handle(&self) -> Option<&str> {
        match &self.data {
            LoadState::Ready(Data::Slot(detail)) => detail.art_handle.as_deref(),
            LoadState::Ready(Data::Doctrine(detail)) => detail.art_handle.as_deref(),
            _ => None,
        }
    }

    fn effects_ask(&self) -> Option<EffectsAsk> {
        match &self.data {
            LoadState::Ready(Data::Slot(detail)) if !detail.token.is_empty() => {
                Some(EffectsAsk::Technology {
                    country_slot: detail.holder_slot,
                    token: detail.token.clone(),
                    database_index: detail.database_index,
                })
            }
            LoadState::Ready(Data::Doctrine(detail)) => detail.sub_token.as_ref().map(|sub_token| EffectsAsk::Doctrine {
                country_slot: detail.holder_slot,
                sub_token: sub_token.clone(),
            }),
            _ => None,
        }
    }

    fn focus_order(&self) -> Vec<Hit> {
        let mut order = vec![Hit::Close];
        if matches!(self.data, LoadState::Failed(_)) {
            order.push(Hit::Retry);
        }
        if matches!(self.effects, EffectsState::Failed(_)) {
            order.push(Hit::RetryEffects);
        }
        order
    }

    pub fn focus_next(&mut self, back: bool) -> bool {
        let order = self.focus_order();
        let at = self.focus.and_then(|f| order.iter().position(|h| *h == f));
        self.focus = match (at, back) {
            (None, false) => order.first().copied(),
            (None, true) => None,
            (Some(i), false) => order.get(i + 1).copied(),
            (Some(0), true) => None,
            (Some(i), true) => order.get(i - 1).copied(),
        };
        self.version += 1;
        self.focus.is_some()
    }
}

struct Laid {
    hits: Vec<(Rect, Hit)>,
    nodes: Vec<crate::access::Node>,
    body: Rect,
    content: f32,
}

#[derive(Default)]
pub struct ResearchWindows {
    held: BTreeMap<DetailId, Held>,
    viewport: Option<Rect>,
}

fn clip_of(rect: Rect, size: [u32; 2]) -> Option<PixelClip> {
    let x0 = rect.x0.max(0.0) as u32;
    let y0 = rect.y0.max(0.0) as u32;
    let x1 = (rect.x1.max(0.0) as u32).min(size[0]);
    let y1 = (rect.y1.max(0.0) as u32).min(size[1]);
    (x1 > x0 && y1 > y0).then_some(PixelClip { x: x0, y: y0, width: x1 - x0, height: y1 - y0 })
}

fn meet(a: Rect, b: Rect) -> Option<Rect> {
    let cut = Rect::new(a.x0.max(b.x0), a.y0.max(b.y0), a.x1.min(b.x1), a.y1.min(b.y1));
    (cut.x1 > cut.x0 && cut.y1 > cut.y0).then_some(cut)
}

impl ResearchWindows {
    pub fn has(&self, id: DetailId) -> bool {
        self.held.contains_key(&id)
    }

    pub fn get(&self, id: DetailId) -> Option<&Held> {
        self.held.get(&id)
    }

    pub fn ids(&self) -> Vec<DetailId> {
        self.held.keys().copied().collect()
    }

    pub fn follow(&mut self, details: &Details, renderer: &mut Renderer) -> Vec<WantedData> {
        let open: Vec<&Window> = details.windows().iter().filter(|window| kind(&window.endpoint).is_some()).collect();
        let gone: Vec<DetailId> = self.held.keys().filter(|id| !open.iter().any(|window| window.id == **id)).copied().collect();
        for id in gone {
            if let Some(held) = self.held.remove(&id)
                && let Some(widget) = held.widget
            {
                let _ = renderer.remove_widget(widget);
            }
        }
        let mut wanted = Vec::new();
        for window in open {
            let Some(kind) = kind(&window.endpoint) else { continue };
            let held = self
                .held
                .entry(window.id)
                .or_insert_with(|| Held::new(kind, window.subject.clone(), window.hour, window.title.clone()));
            if held.data == LoadState::Wanted {
                held.data = LoadState::Asked;
                held.version += 1;
                wanted.push(WantedData { id: window.id, kind, subject: window.subject.clone(), hour: window.hour });
            }
        }
        wanted
    }

    pub fn follow_effects(&mut self) -> Vec<WantedEffects> {
        let mut wanted = Vec::new();
        for (&id, held) in &mut self.held {
            if held.effects == EffectsState::Wanted {
                if let Some(ask) = held.effects_ask() {
                    held.effects = EffectsState::Asked;
                    held.version += 1;
                    wanted.push(WantedEffects { id, hour: held.hour, ask });
                } else {
                    held.effects = EffectsState::Idle;
                }
            }
        }
        wanted
    }

    pub fn loaded(&mut self, id: DetailId, result: Result<Data, String>) {
        let Some(held) = self.held.get_mut(&id) else { return };
        match result {
            Ok(data) => {
                match &data {
                    Data::Slot(detail) => {
                        if let Some(name) = detail.name.display_text() {
                            held.title = name.to_owned();
                        } else {
                            held.title = format!("Slot {}", detail.slot_index + 1);
                        }
                    }
                    Data::Doctrine(detail) => {
                        if let Some(name) = detail.sub_name.as_ref().and_then(TextState::display_text) {
                            held.title = name.to_owned();
                        } else if let Some(track) = detail.track_name.display_text() {
                            held.title = track.to_owned();
                        }
                    }
                }
                held.data = LoadState::Ready(data);
                held.effects = if held.effects_ask().is_some() { EffectsState::Wanted } else { EffectsState::Idle };
            }
            Err(why) => {
                held.data = LoadState::Failed(why);
                held.effects = EffectsState::Idle;
            }
        }
        held.version += 1;
    }

    pub fn effects_loaded(&mut self, id: DetailId, result: Result<EffectsData, String>) {
        let Some(held) = self.held.get_mut(&id) else { return };
        held.effects = match result {
            Ok(data) => EffectsState::Ready(data),
            Err(why) => EffectsState::Failed(why),
        };
        held.version += 1;
    }

    pub fn retry(&mut self, id: DetailId, only_effects: bool) {
        let Some(held) = self.held.get_mut(&id) else { return };
        if !only_effects && matches!(held.data, LoadState::Failed(_)) {
            held.data = LoadState::Wanted;
            held.effects = EffectsState::Idle;
            held.version += 1;
        } else if matches!(held.effects, EffectsState::Failed(_)) {
            held.effects = EffectsState::Wanted;
            held.version += 1;
        }
    }

    pub fn retry_unbaked(&mut self) {
        for held in self.held.values_mut() {
            if matches!(&held.data, LoadState::Failed(why) if why == NOT_BAKED) {
                held.data = LoadState::Wanted;
                held.effects = EffectsState::Idle;
                held.version += 1;
            }
        }
    }

    pub fn wanted_art(&self) -> Vec<Arc<str>> {
        self.held.values().filter_map(|held| held.art_handle().map(Arc::from)).collect()
    }

    #[expect(clippy::too_many_arguments, reason = "one pass over every research detail window: state, viewport, renderer, tokens, text and art atlas")]
    pub fn sync(
        &mut self,
        details: &Details,
        viewport: Rect,
        renderer: &mut Renderer,
        tokens: &Tokens,
        text: &dyn TextMeasure,
        art: &dyn ArtAtlas,
        ppp: f32,
        revision: u64,
    ) -> Result<(), String> {
        self.viewport = Some(viewport);
        let art_rev = art.revision();
        for window in details.windows() {
            let Some(held) = self.held.get_mut(&window.id) else { continue };
            let rect = super::host::pixels(window.rect, ppp);
            let widget = match held.widget {
                Some(widget) => widget,
                None => {
                    let widget = renderer.add_widget(Placement { rect, layer: Layer::Detached }).map_err(|why| why.to_string())?;
                    held.widget = Some(widget);
                    widget
                }
            };
            if held.rect != rect {
                renderer.set_placement(widget, Placement { rect, layer: Layer::Detached }).map_err(|why| why.to_string())?;
                held.rect = rect;
            }
            let stamp = stamp_of(held, rect, revision, art_rev);
            if held.drawn != Some(stamp) {
                let (build, laid) = lay(held, (rect.width(), rect.height()), ppp, tokens, text, art);
                let max_scroll = (laid.content - laid.body.height()).max(0.0);
                if held.scroll > max_scroll {
                    held.scroll = max_scroll;
                    let (build2, laid2) = lay(held, (rect.width(), rect.height()), ppp, tokens, text, art);
                    held.scene.reconcile(build2, Fades::NONE);
                    renderer.apply(widget, &held.scene.patch()).map_err(|why| why.to_string())?;
                    held.laid = Some(laid2);
                } else {
                    held.scene.reconcile(build, Fades::NONE);
                    renderer.apply(widget, &held.scene.patch()).map_err(|why| why.to_string())?;
                    held.laid = Some(laid);
                }
                held.drawn = Some(stamp_of(held, rect, revision, art_rev));
            }
        }
        Ok(())
    }

    pub fn order(&self, details: &Details, size: [u32; 2]) -> Vec<(DetailId, WidgetId, PixelClip)> {
        details
            .windows()
            .iter()
            .filter_map(|window| {
                let held = self.held.get(&window.id)?;
                let widget = held.widget?;
                let rect = self.viewport.map_or(Some(held.rect), |view| meet(held.rect, view))?;
                Some((window.id, widget, clip_of(rect, size)?))
            })
            .collect()
    }

    pub fn at(&self, details: &Details, px: [f32; 2]) -> Option<(usize, DetailId, Hit)> {
        details.windows().iter().enumerate().rev().find_map(|(index, window)| {
            let held = self.held.get(&window.id)?;
            let r = self.viewport.map_or(Some(held.rect), |view| meet(held.rect, view))?;
            if !(px[0] >= r.x0 && px[0] < r.x1 && px[1] >= r.y0 && px[1] < r.y1) {
                return None;
            }
            let local = [px[0] - held.rect.x0, px[1] - held.rect.y0];
            let hit = held.laid.as_ref().and_then(|laid| {
                laid.hits
                    .iter()
                    .rev()
                    .find(|(hit, _)| local[0] >= hit.x0 && local[0] < hit.x1 && local[1] >= hit.y0 && local[1] < hit.y1)
                    .map(|(_, hit)| *hit)
            });
            Some((index, window.id, hit.unwrap_or(Hit::Body)))
        })
    }

    pub fn hit_of(&self, id: DetailId, target: Key) -> Option<Hit> {
        let laid = self.held.get(&id)?.laid.as_ref()?;
        if !laid.nodes.iter().any(|node| node.key == target) {
            return None;
        }
        [Hit::Close, Hit::Retry, Hit::RetryEffects].into_iter().find(|&hit| self::key(hit) == target)
    }

    pub fn scroll_by(&mut self, id: DetailId, delta: f32) {
        let Some(held) = self.held.get_mut(&id) else { return };
        let max_scroll = held.laid.as_ref().map_or(0.0, |laid| (laid.content - laid.body.height()).max(0.0));
        let next = (held.scroll + delta).clamp(0.0, max_scroll);
        if (next - held.scroll).abs() > f32::EPSILON {
            held.scroll = next;
            held.version += 1;
        }
    }

    pub fn scroll_to(&mut self, id: DetailId, y: f32) {
        let Some(held) = self.held.get_mut(&id) else { return };
        let max_scroll = held.laid.as_ref().map_or(0.0, |laid| (laid.content - laid.body.height()).max(0.0));
        let next = y.clamp(0.0, max_scroll);
        if (next - held.scroll).abs() > f32::EPSILON {
            held.scroll = next;
            held.version += 1;
        }
    }

    pub fn focused(&self, id: DetailId) -> Option<Hit> {
        self.held.get(&id).and_then(|held| held.focus)
    }

    pub fn focus_next(&mut self, id: DetailId, back: bool) -> bool {
        self.held.get_mut(&id).is_some_and(|held| held.focus_next(back))
    }

    pub fn access(&self, details: &Details, ppp: f32) -> Vec<crate::access::Window> {
        details
            .windows()
            .iter()
            .filter_map(|window| {
                let held = self.held.get(&window.id)?;
                let laid = held.laid.as_ref()?;
                let rect = egui::Rect::from_min_max(
                    egui::pos2(held.rect.x0 / ppp, held.rect.y0 / ppp),
                    egui::pos2(held.rect.x1 / ppp, held.rect.y1 / ppp),
                );
                let nodes = laid
                    .nodes
                    .iter()
                    .map(|node| crate::access::Node {
                        key: node.key,
                        parent: None,
                        role: node.role,
                        actionable: node.actionable,
                        name: node.name.clone(),
                        value: node.value.clone(),
                        bounds: node.bounds,
                    })
                    .collect();
                Some(crate::access::Window { id: window.id, stamp: window.stamp, title: held.title.clone(), rect, nodes })
            })
            .collect()
    }

    pub fn census(&self) -> super::Census {
        let mut census = super::Census { windows: self.held.len(), ..super::Census::default() };
        for held in self.held.values() {
            let (pool, order) = (held.scene.pool_len() as u64, held.scene.order_len() as u64);
            census.gpu_bytes += pool * 64 + order * 4;
            census.cpu_bytes += pool * 64 + order * 4 + held.scene.record_count() as u64 * 64;
        }
        census
    }

    pub fn forget(&mut self) {
        for held in self.held.values_mut() {
            held.widget = None;
            held.laid = None;
            held.drawn = None;
            held.scene = Scene::new();
        }
    }

    pub fn drop_all(&mut self, renderer: &mut Renderer) {
        for (_, held) in std::mem::take(&mut self.held) {
            if let Some(widget) = held.widget {
                let _ = renderer.remove_widget(widget);
            }
        }
    }
}

fn stamp_of(held: &Held, rect: Rect, revision: u64, art_rev: u64) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    held.version.hash(&mut h);
    held.scroll.to_bits().hash(&mut h);
    [rect.width().to_bits(), rect.height().to_bits()].hash(&mut h);
    revision.hash(&mut h);
    art_rev.hash(&mut h);
    h.finish()
}

fn wrap_lines(raw: &str, style: &TypeStyle, max_w: f32, text: &dyn TextMeasure) -> Vec<String> {
    let mut out = Vec::new();
    let limit = max_w.max(style.size);
    for paragraph in raw.split('\n') {
        let trimmed = paragraph.trim_end();
        if trimmed.is_empty() {
            if !out.is_empty() {
                out.push(String::new());
            }
            continue;
        }
        let mut current = String::new();
        for word in trimmed.split_whitespace() {
            let candidate = if current.is_empty() { word.to_owned() } else { format!("{current} {word}") };
            if text.shape(&candidate, style, None).width <= limit || current.is_empty() {
                current = candidate;
            } else {
                out.push(current);
                current = word.to_owned();
            }
        }
        if !current.is_empty() {
            out.push(current);
        }
    }
    if out.is_empty() && !raw.trim().is_empty() {
        out.push(raw.trim().to_owned());
    }
    out
}

fn tone_colour(tone: Option<&str>, tokens: &Tokens) -> Color {
    let role = match tone {
        Some("G") => ColourRole::TextPositive,
        Some("R") => ColourRole::TextNegative,
        Some("Y" | "H" | "O") => ColourRole::TextWarning,
        Some("B" | "C") => ColourRole::AccentInk,
        Some("g") => ColourRole::TextSecondary,
        _ => ColourRole::TextPrimary,
    };
    tokens.colour(role).into()
}

fn format_runs_lines(runs: &[GameRun]) -> Vec<(String, Option<String>)> {
    let mut lines: Vec<(String, Option<String>)> = Vec::new();
    let mut cur_text = String::new();
    let mut cur_tone: Option<String> = None;
    let flush = |lines: &mut Vec<(String, Option<String>)>, text: &mut String, tone: &mut Option<String>| {
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            lines.push((trimmed.to_owned(), tone.clone()));
        }
        text.clear();
        *tone = None;
    };
    for run in runs {
        match run {
            GameRun::Text { text, tone } => {
                let parts: Vec<&str> = text.split('\n').collect();
                for (idx, part) in parts.iter().enumerate() {
                    if idx > 0 {
                        flush(&mut lines, &mut cur_text, &mut cur_tone);
                    }
                    if !part.is_empty() {
                        if cur_tone.is_none() && tone.is_some() {
                            cur_tone = tone.clone();
                        }
                        cur_text.push_str(part);
                    }
                }
            }
            GameRun::Link { text, tone, .. } => {
                if cur_tone.is_none() {
                    cur_tone = tone.clone().or_else(|| Some("Y".to_owned()));
                }
                cur_text.push_str(text);
            }
            GameRun::Icon { sprite } => {
                if !cur_text.is_empty() && !cur_text.ends_with(' ') {
                    cur_text.push(' ');
                }
                cur_text.push('[');
                cur_text.push_str(sprite);
                cur_text.push(']');
            }
            GameRun::Flag { tag } => {
                if !cur_text.is_empty() && !cur_text.ends_with(' ') {
                    cur_text.push(' ');
                }
                cur_text.push('[');
                cur_text.push_str(tag);
                cur_text.push(']');
            }
        }
    }
    flush(&mut lines, &mut cur_text, &mut cur_tone);
    lines
}

struct Composer<'a> {
    b: &'a mut SceneBuilder,
    tokens: &'a Tokens,
    text: &'a dyn TextMeasure,
    art: &'a dyn ArtAtlas,
    hits: &'a mut Vec<(Rect, Hit)>,
    nodes: &'a mut Vec<crate::access::Node>,
    body: Rect,
    left: f32,
    width: f32,
    y: f32,
    seq: u64,
}

impl<'a> Composer<'a> {
    fn ink(&self, role: ColourRole) -> Color {
        self.tokens.colour(role).into()
    }

    fn next_key(&mut self, tag: &'static str) -> Key {
        self.seq += 1;
        Key::of((tag, self.seq))
    }

    fn visible(&self, y0: f32, y1: f32) -> bool {
        y1 > self.body.y0 && y0 < self.body.y1
    }

    fn gap(&mut self, role: SpaceRole) {
        self.y += self.tokens.space.get(role);
    }

    fn divider(&mut self) {
        let hair = self.tokens.stroke.get(StrokeRole::Hairline).max(1.0);
        let y0 = self.y;
        let y1 = y0 + hair;
        if self.visible(y0, y1) {
            let k = self.next_key("res div");
            self.b.rect(k, Rect::new(self.left, y0, self.left + self.width, y1), &RectStyle::fill(self.ink(ColourRole::Hairline)));
        }
        self.y = y1 + self.tokens.space.get(SpaceRole::Sm);
    }

    fn section(&mut self, heading: &str) {
        self.gap(SpaceRole::Sm);
        self.divider();
        let style = self.tokens.type_scale.get(TypeRole::LabelStrong);
        let h = style.line;
        let y0 = self.y;
        let y1 = y0 + h;
        let k = self.next_key("res sec");
        if self.visible(y0, y1) {
            let shaped = self.text.shape(heading, &style, Some(self.width));
            self.b.text(k, Point::new(self.left, widget_core::ctx::baseline(y0, h, &shaped)), &shaped, self.ink(ColourRole::TextSecondary));
        }
        self.nodes.push(crate::access::Node {
            key: k,
            parent: None,
            role: egui::accesskit::Role::Heading,
            actionable: false,
            name: heading.to_owned(),
            value: None,
            bounds: Rect::new(self.left, y0, self.left + self.width, y1),
        });
        self.y = y1 + self.tokens.space.get(SpaceRole::Xs);
    }

    fn wrapped(&mut self, raw: &str, role: TypeRole, colour: Color, indent_px: f32) {
        let style = self.tokens.type_scale.get(role);
        let max_w = (self.width - indent_px).max(style.size);
        let lines = wrap_lines(raw, &style, max_w, self.text);
        let start_y = self.y;
        let first_key = self.next_key("res para");
        for line in &lines {
            let y0 = self.y;
            let y1 = y0 + style.line;
            if !line.is_empty() && self.visible(y0, y1) {
                let shaped = self.text.shape(line, &style, Some(max_w));
                let k = self.next_key("res line");
                self.b.text(k, Point::new(self.left + indent_px, widget_core::ctx::baseline(y0, style.line, &shaped)), &shaped, colour);
            }
            self.y = y1;
        }
        if self.y > start_y {
            self.nodes.push(crate::access::Node {
                key: first_key,
                parent: None,
                role: egui::accesskit::Role::Label,
                actionable: false,
                name: raw.to_owned(),
                value: None,
                bounds: Rect::new(self.left + indent_px, start_y, self.left + self.width, self.y),
            });
            self.gap(SpaceRole::Hair);
        }
    }

    fn missing_box(&mut self, why: &str) {
        let pad = self.tokens.space.get(SpaceRole::Sm);
        let style = self.tokens.type_scale.get(TypeRole::Label);
        let inner_w = (self.width - pad - pad).max(style.size);
        let lines = wrap_lines(why, &style, inner_w, self.text);
        let box_h = pad + pad + style.line * (lines.len().max(1) as f32);
        let y0 = self.y;
        let y1 = y0 + box_h;
        let k = self.next_key("res miss box");
        if self.visible(y0, y1) {
            let rect = Rect::new(self.left, y0, self.left + self.width, y1);
            let hair = self.tokens.stroke.get(StrokeRole::Hairline).max(1.0);
            self.b.rect(
                k,
                rect,
                &RectStyle::fill(self.ink(ColourRole::MissingFill))
                    .radius(self.tokens.radius.get(RadiusRole::Control))
                    .stroke(hair, self.ink(ColourRole::Hairline)),
            );
            let mut ly = y0 + pad;
            let miss_ink = self.ink(ColourRole::Missing);
            for line in &lines {
                let shaped = self.text.shape(line, &style, Some(inner_w));
                let lk = self.next_key("res miss line");
                self.b.text(lk, Point::new(self.left + pad, widget_core::ctx::baseline(ly, style.line, &shaped)), &shaped, miss_ink);
                ly += style.line;
            }
        }
        self.nodes.push(crate::access::Node {
            key: k,
            parent: None,
            role: egui::accesskit::Role::Label,
            actionable: false,
            name: why.to_owned(),
            value: None,
            bounds: Rect::new(self.left, y0, self.left + self.width, y1),
        });
        self.y = y1 + self.tokens.space.get(SpaceRole::Xs);
    }

    fn kv_row(&mut self, label: &str, value: &str, value_colour: Color, note: Option<&str>, indent_px: f32) {
        let label_style = self.tokens.type_scale.get(TypeRole::Body);
        let val_style = self.tokens.type_scale.get(TypeRole::Data);
        let note_style = self.tokens.type_scale.get(TypeRole::Label);
        let gap = self.tokens.space.get(SpaceRole::Sm);
        let row_h = label_style.line.max(val_style.line);
        let y0 = self.y;
        let y1 = y0 + row_h;
        let val_shaped = self.text.shape(value, &val_style, None);
        let label_w = (self.width - indent_px - val_shaped.width - gap).max(label_style.size);
        let k = self.next_key("res kv");
        if self.visible(y0, y1) {
            let label_shaped = self.text.shape(label, &label_style, Some(label_w));
            self.b.text(k, Point::new(self.left + indent_px, widget_core::ctx::baseline(y0, row_h, &label_shaped)), &label_shaped, self.ink(ColourRole::TextSecondary));
            let vk = self.next_key("res kv val");
            self.b.text(vk, Point::new(self.left + self.width - val_shaped.width, widget_core::ctx::baseline(y0, row_h, &val_shaped)), &val_shaped, value_colour);
        }
        let mut total_y1 = y1;
        if let Some(note_text) = note {
            let note_w = (self.width - indent_px).max(note_style.size);
            let lines = wrap_lines(note_text, &note_style, note_w, self.text);
            let mut ny = y1;
            let quiet = self.ink(ColourRole::TextTertiary);
            for line in &lines {
                let ny1 = ny + note_style.line;
                if self.visible(ny, ny1) {
                    let shaped = self.text.shape(line, &note_style, Some(note_w));
                    let nk = self.next_key("res kv note");
                    self.b.text(nk, Point::new(self.left + indent_px, widget_core::ctx::baseline(ny, note_style.line, &shaped)), &shaped, quiet);
                }
                ny = ny1;
            }
            total_y1 = ny;
        }
        let spoken = match note {
            Some(n) => format!("{value} ({n})"),
            None => value.to_owned(),
        };
        self.nodes.push(crate::access::Node {
            key: k,
            parent: None,
            role: egui::accesskit::Role::ListItem,
            actionable: false,
            name: label.to_owned(),
            value: Some(spoken),
            bounds: Rect::new(self.left + indent_px, y0, self.left + self.width, total_y1),
        });
        self.y = total_y1 + self.tokens.space.get(SpaceRole::Hair);
    }

    fn progress_bar(&mut self, fraction: Option<f32>, ticks: &[f32]) {
        let bar_h = self.tokens.space.get(SpaceRole::Sm);
        let r = self.tokens.radius.get(RadiusRole::Mark);
        let y0 = self.y;
        let y1 = y0 + bar_h;
        if self.visible(y0, y1) {
            let track = Rect::new(self.left, y0, self.left + self.width, y1);
            let tk = self.next_key("res track");
            self.b.rect(tk, track, &RectStyle::fill(self.ink(ColourRole::BarTrack)).radius(r));
            if let Some(frac) = fraction {
                let clamped = frac.clamp(0.0, 1.0);
                if clamped > 0.0 {
                    let fk = self.next_key("res fill");
                    self.b.rect(
                        fk,
                        Rect::new(self.left, y0, self.left + self.width * clamped, y1),
                        &RectStyle::fill(self.ink(ColourRole::Accent)).radius(r),
                    );
                }
            }
            let tick_w = self.tokens.stroke.get(StrokeRole::Hairline).max(1.0);
            let tick_col = self.ink(ColourRole::TextPrimary);
            for &t in ticks {
                if t > 0.0 && t < 1.0 {
                    let x = self.left + self.width * t;
                    let mk = self.next_key("res tick");
                    self.b.rect(mk, Rect::new(x, y0, x + tick_w, y1), &RectStyle::fill(tick_col));
                }
            }
        }
        self.y = y1 + self.tokens.space.get(SpaceRole::Sm);
    }

    fn button(&mut self, label: &str, hit: Hit, focused: Option<Hit>) {
        let style = self.tokens.type_scale.get(TypeRole::Ui);
        let pad_x = self.tokens.space.get(SpaceRole::Lg);
        let pad_y = self.tokens.space.get(SpaceRole::Sm);
        let shaped = self.text.shape(label, &style, None);
        let w = (shaped.width + pad_x + pad_x).min(self.width);
        let h = style.line + pad_y + pad_y;
        let y0 = self.y;
        let y1 = y0 + h;
        let rect = Rect::new(self.left, y0, self.left + w, y1);
        let k = key(hit);
        if self.visible(y0, y1) {
            let hair = self.tokens.stroke.get(StrokeRole::Hairline).max(1.0);
            let stroke_w = if focused == Some(hit) { self.tokens.stroke.get(StrokeRole::Focus) } else { hair };
            let stroke_col = self.ink(if focused == Some(hit) { ColourRole::FocusRing } else { ColourRole::HairlineStrong });
            let bg = self.next_key("res btn bg");
            self.b.rect(
                bg,
                rect,
                &RectStyle::fill(self.ink(ColourRole::FillControlHover))
                    .radius(self.tokens.radius.get(RadiusRole::Control))
                    .stroke(stroke_w, stroke_col),
            );
            self.b.text(k, Point::new(rect.x0 + pad_x, widget_core::ctx::baseline(y0, h, &shaped)), &shaped, self.ink(ColourRole::TextPrimary));
            if let Some(clipped) = meet(rect, self.body) {
                self.hits.push((clipped, hit));
            }
        }
        self.nodes.push(crate::access::Node {
            key: k,
            parent: None,
            role: egui::accesskit::Role::Button,
            actionable: true,
            name: label.to_owned(),
            value: None,
            bounds: rect,
        });
        self.y = y1 + self.tokens.space.get(SpaceRole::Sm);
    }

    fn hero(&mut self, art_handle: Option<&str>, short_label: &str, heading: &str, subtitle: &str, meta_lines: &[String]) {
        let tile = self.tokens.space.get(SpaceRole::Xxxl) + self.tokens.space.get(SpaceRole::Lg);
        let gap = self.tokens.space.get(SpaceRole::Md);
        let title_style = self.tokens.type_scale.get(TypeRole::Title);
        let sub_style = self.tokens.type_scale.get(TypeRole::Label);
        let text_left = self.left + tile + gap;
        let text_w = (self.width - tile - gap).max(title_style.size);
        let y0 = self.y;

        let sprite = art_handle.and_then(|handle| self.art.sprite(handle)).filter(|&id| !self.art.placeholder(id));
        let art_rect = Rect::new(self.left, y0, self.left + tile, y0 + tile);
        if self.visible(art_rect.y0, art_rect.y1) {
            let rad = self.tokens.radius.get(RadiusRole::Control);
            let hair = self.tokens.stroke.get(StrokeRole::Hairline).max(1.0);
            let bg_k = self.next_key("res art bg");
            self.b.rect(bg_k, art_rect, &RectStyle::fill(self.ink(ColourRole::FillControl)).radius(rad).stroke(hair, self.ink(ColourRole::GlassEdge)));
            if let Some(sprite_id) = sprite {
                let ak = self.next_key("res art img");
                let opaque = Color::rgba(u8::MAX, u8::MAX, u8::MAX, u8::MAX);
                self.b.art(ak, art_rect, sprite_id, rad, opaque);
            } else {
                let ph_style = self.tokens.type_scale.get(TypeRole::Micro);
                let short: String = short_label.chars().take(6).collect();
                let shaped = self.text.shape(&short, &ph_style, Some(tile));
                let pk = self.next_key("res art ph");
                self.b.text(
                    pk,
                    Point::new(art_rect.x0 + ((tile - shaped.width) * 0.5).max(0.0), widget_core::ctx::baseline(art_rect.y0, tile, &shaped)),
                    &shaped,
                    self.ink(ColourRole::TextSecondary),
                );
            }
        }

        let mut ty = y0;
        let title_lines = wrap_lines(heading, &title_style, text_w, self.text);
        let tk_first = self.next_key("res hero title");
        for line in &title_lines {
            let ty1 = ty + title_style.line;
            if self.visible(ty, ty1) {
                let shaped = self.text.shape(line, &title_style, Some(text_w));
                let lk = self.next_key("res hero tl");
                self.b.text(lk, Point::new(text_left, widget_core::ctx::baseline(ty, title_style.line, &shaped)), &shaped, self.ink(ColourRole::TextPrimary));
            }
            ty = ty1;
        }
        self.nodes.push(crate::access::Node {
            key: tk_first,
            parent: None,
            role: egui::accesskit::Role::Heading,
            actionable: false,
            name: heading.to_owned(),
            value: (!subtitle.is_empty()).then(|| subtitle.to_owned()),
            bounds: Rect::new(text_left, y0, text_left + text_w, ty),
        });

        if !subtitle.is_empty() {
            for line in wrap_lines(subtitle, &sub_style, text_w, self.text) {
                let ty1 = ty + sub_style.line;
                if self.visible(ty, ty1) {
                    let shaped = self.text.shape(&line, &sub_style, Some(text_w));
                    let lk = self.next_key("res hero sub");
                    self.b.text(lk, Point::new(text_left, widget_core::ctx::baseline(ty, sub_style.line, &shaped)), &shaped, self.ink(ColourRole::TextSecondary));
                }
                ty = ty1;
            }
        }
        for meta in meta_lines {
            for line in wrap_lines(meta, &sub_style, text_w, self.text) {
                let ty1 = ty + sub_style.line;
                if self.visible(ty, ty1) {
                    let shaped = self.text.shape(&line, &sub_style, Some(text_w));
                    let lk = self.next_key("res hero meta");
                    self.b.text(lk, Point::new(text_left, widget_core::ctx::baseline(ty, sub_style.line, &shaped)), &shaped, self.ink(ColourRole::TextTertiary));
                }
                ty = ty1;
            }
        }
        if sprite.is_some() {
            let note_style = self.tokens.type_scale.get(TypeRole::Micro);
            let ty1 = ty + note_style.line;
            if self.visible(ty, ty1) {
                let shaped = self.text.shape(ARTWORK_NOTE, &note_style, Some(text_w));
                let nk = self.next_key("res hero artnote");
                self.b.text(nk, Point::new(text_left, widget_core::ctx::baseline(ty, note_style.line, &shaped)), &shaped, self.ink(ColourRole::TextTertiary));
            }
            ty = ty1;
        }
        self.y = ty.max(art_rect.y1) + self.tokens.space.get(SpaceRole::Sm);
    }
}

fn grant_kind_label(kind: GrantKind) -> &'static str {
    match kind {
        GrantKind::Speed => "Speed bonus",
        GrantKind::Cost => "Cost reduction",
    }
}

fn text_state_display(state: &TextState, fallback: &str) -> (String, Option<String>) {
    match state {
        TextState::Known(s) => (s.clone(), None),
        TextState::Partial { text, reason } => (text.clone(), Some(reason.clone())),
        TextState::NotRecorded(why) => (fallback.to_owned(), Some(why.clone())),
    }
}

fn draw_slot(c: &mut Composer<'_>, detail: &SlotDetail, effects: &EffectsState, focused: Option<Hit>) {
    let primary = c.ink(ColourRole::TextPrimary);
    let secondary = c.ink(ColourRole::TextSecondary);
    let tertiary = c.ink(ColourRole::TextTertiary);
    let positive = c.ink(ColourRole::TextPositive);
    let negative = c.ink(ColourRole::TextNegative);
    let missing_ink = c.ink(ColourRole::Missing);
    let indent = c.tokens.space.get(SpaceRole::Xl);

    let (heading, name_note) = text_state_display(&detail.name, &format!("Slot {}", detail.slot_index + 1));
    let folder_part = detail.folder_name.as_ref().and_then(TextState::display_text);
    let subtitle = match folder_part {
        Some(f) => format!("{} · Slot {} · {f}", detail.holder_tag, detail.slot_index + 1),
        None => format!("{} · Slot {}", detail.holder_tag, detail.slot_index + 1),
    };
    let mut meta = vec![format!("As of {}", widget_core::date::format_date_time(detail.as_of_hour))];
    if detail.read_hour != detail.as_of_hour {
        meta.push(format!("Last sampled {}", widget_core::date::format_date_time(detail.read_hour)));
    }
    if let Some(started) = detail.started_after_hour {
        meta.push(format!("Started after {}", widget_core::date::format_date_time(started)));
    } else if let Some(first_obs) = detail.first_observed_hour {
        meta.push(format!("First observed {}", widget_core::date::format_date_time(first_obs)));
    }
    c.hero(detail.art_handle.as_deref(), &heading, &heading, &subtitle, &meta);
    if let Some(note) = name_note {
        c.missing_box(&note);
    }
    if let Some(why) = &detail.assignment_missing {
        c.missing_box(why);
    }

    c.section("Progress & estimate");
    let frac = detail.progress_percent_thousandths.map(|pct| (pct as f32) / 100_000.0);
    c.progress_bar(frac, &[]);
    match detail.progress_percent_thousandths {
        Some(pct) => c.kv_row("Progress", &format!("{:.1}%", (pct as f64) / 1000.0), primary, None, 0.0),
        None => c.kv_row("Progress", "Not recorded", missing_ink, detail.progress_missing.as_deref(), 0.0),
    }
    match detail.days_left_at_hour {
        Some(days) => {
            let label = if days == 1 { "1 day left".to_owned() } else { format!("{days} days left") };
            let source_note = detail.estimate_source.map(|src| match src {
                EstimateSource::Modifiers => "Computed from recorded speed modifiers",
                EstimateSource::FreshSpeed => "Computed from recorded slot research speed",
            });
            c.kv_row("Remaining", &label, primary, source_note, 0.0);
        }
        None => c.kv_row("Remaining", "Not recorded", missing_ink, detail.estimate_missing.as_deref(), 0.0),
    }
    match detail.rate_raw {
        Some(rate) => c.kv_row("Daily rate", &format!("{} / day", format_fixed5(rate, 2)), primary, None, 0.0),
        None => c.kv_row("Daily rate", "Not recorded", missing_ink, detail.estimate_missing.as_deref(), 0.0),
    }
    match detail.base_cost_raw {
        Some(cost) => c.kv_row("Base cost", &format!("{} days", format_fixed5(cost, 1)), primary, None, 0.0),
        None => c.kv_row("Base cost", "Not recorded", missing_ink, detail.progress_missing.as_deref(), 0.0),
    }
    match detail.saved_credit_raw {
        Some(credit) => {
            let detail_note = match (detail.banked_days_raw, detail.applied_days_raw) {
                (Some(banked), Some(applied)) if banked > 0 || applied > 0 => {
                    Some(format!("{} banked · {} applied", format_days_fixed5(banked), format_days_fixed5(applied)))
                }
                (Some(banked), None) if banked > 0 => Some(format!("{} banked", format_days_fixed5(banked))),
                _ => None,
            };
            c.kv_row("Saved credit", &format_days_fixed5(credit), primary, detail_note.as_deref(), 0.0);
        }
        None => c.kv_row("Saved credit", "Not recorded", missing_ink, Some("Saved research credit operands were not recorded."), 0.0),
    }

    c.section("Speed modifiers");
    match &detail.modifiers {
        Ok(mods) => draw_modifier_breakdown(c, mods, detail.penalty_raw, detail.ahead_days, detail.floored, primary, positive, negative, indent),
        Err(why) => c.missing_box(why),
    }

    c.section("Applied bonuses");
    match &detail.applied_bonuses {
        Ok(list) if list.is_empty() => c.wrapped("No research bonus is applied to this slot.", TypeRole::Label, secondary, 0.0),
        Ok(list) => {
            for bonus in list {
                let title = bonus.name.as_deref().or(bonus.token.as_deref()).unwrap_or("Research bonus");
                let mut parts = Vec::new();
                if let Some(sp) = bonus.speed_bonus_raw {
                    parts.push(format!("{} speed", format_signed_percent_fixed5(sp)));
                }
                if let Some(ah) = bonus.ahead_reduction_years_raw {
                    parts.push(format!("-{} yr ahead", format_fixed5(ah, 2)));
                }
                if let Some(cr) = bonus.cost_reduction_raw {
                    parts.push(format!("-{} cost", format_percent_fixed5(cr)));
                }
                let summary = if parts.is_empty() { "Applied".to_owned() } else { parts.join(" · ") };
                c.kv_row(title, &summary, positive, None, 0.0);
            }
        }
        Err(why) => c.missing_box(why),
    }

    c.section("Country research grants");
    if let Some(why) = &detail.grants.unavailable {
        c.missing_box(why);
    } else if detail.grants.grants.is_empty() {
        c.wrapped("No country research grants recorded at this hour.", TypeRole::Label, secondary, 0.0);
    } else {
        for grant in &detail.grants.grants {
            draw_grant(c, grant, primary, positive, tertiary, indent);
        }
    }

    if !matches!(effects, EffectsState::Idle) {
        c.section("Technology effects");
        match effects {
            EffectsState::Idle => {}
            EffectsState::Wanted | EffectsState::Asked => {
                c.wrapped(EFFECTS_LOADING, TypeRole::Label, secondary, 0.0);
            }
            EffectsState::Failed(why) => {
                c.missing_box(why);
                c.button(RETRY, Hit::RetryEffects, focused);
            }
            EffectsState::Ready(EffectsData::Technology(read)) => {
                if let Some(why) = &read.unavailable {
                    c.missing_box(why);
                } else {
                    let lines = format_runs_lines(&read.runs);
                    if lines.is_empty() {
                        c.wrapped("No effects described for this technology.", TypeRole::Label, secondary, 0.0);
                    } else {
                        for (line, tone) in lines {
                            let col = tone_colour(tone.as_deref(), c.tokens);
                            c.wrapped(&line, TypeRole::Body, col, 0.0);
                        }
                    }
                    for (why, count) in &read.refusals {
                        let word = if *count == 1 { "clause" } else { "clauses" };
                        c.missing_box(&format!("{count} {word} not shown: {why}"));
                    }
                }
            }
            EffectsState::Ready(EffectsData::Doctrine(_)) => {}
        }
    }
}

#[expect(clippy::too_many_arguments, reason = "renders the modifier breakdown with ahead penalty, floor flag and theme colours")]
fn draw_modifier_breakdown(
    c: &mut Composer<'_>,
    mods: &ModifierBreakdown,
    penalty_raw: Option<i64>,
    ahead_days: Option<i64>,
    floored: bool,
    primary: Color,
    positive: Color,
    negative: Color,
    indent: f32,
) {
    let total_col = if mods.total_bonus_raw > 0 {
        positive
    } else if mods.total_bonus_raw < 0 {
        negative
    } else {
        primary
    };
    c.kv_row("Total speed bonus", &format_signed_percent_fixed5(mods.total_bonus_raw), total_col, None, 0.0);
    let penalty = penalty_raw.unwrap_or(0);
    let days_ahead = ahead_days.unwrap_or(0);
    if penalty != 0 || days_ahead > 0 {
        let note = (days_ahead > 0).then(|| format!("{days_ahead} days ahead of year {}", mods.year));
        c.kv_row("Ahead-of-time penalty", &format!("-{}", format_percent_fixed5(penalty.abs())), negative, note.as_deref(), 0.0);
    }
    for comp in &mods.components {
        let col = if comp.raw > 0 {
            positive
        } else if comp.raw < 0 {
            negative
        } else {
            primary
        };
        c.kv_row(comp.kind.label(), &format_signed_percent_fixed5(comp.raw), col, None, 0.0);
        for src in &comp.sources {
            let src_label = src.name.as_deref().or(src.token.as_deref()).unwrap_or("Source");
            let src_col = if src.raw > 0 {
                positive
            } else if src.raw < 0 {
                negative
            } else {
                primary
            };
            c.kv_row(src_label, &format_signed_percent_fixed5(src.raw), src_col, None, indent);
        }
    }
    let floor_note = floored.then_some("Effective speed is clamped to this floor");
    c.kv_row("Minimum speed floor", &format_percent_fixed5(mods.minimum_speed_raw), primary, floor_note, 0.0);
}

fn draw_grant(c: &mut Composer<'_>, grant: &ResearchGrant, primary: Color, positive: Color, tertiary: Color, indent: f32) {
    let name = grant.name.as_deref().unwrap_or(if grant.token.is_empty() { "Research grant" } else { grant.token.as_str() });
    let mut parts = vec![grant_kind_label(grant.kind).to_owned()];
    if let Some(sp) = grant.speed_bonus_raw {
        parts.push(format_signed_percent_fixed5(sp));
    }
    if let Some(ah) = grant.ahead_reduction_raw {
        parts.push(format!("-{} yr", format_fixed5(ah, 2)));
    }
    if let Some(cr) = grant.cost_reduction_raw {
        parts.push(format!("-{} cost", format_percent_fixed5(cr)));
    }
    let uses_note = match grant.active_claims {
        Some(claims) if claims > 0 => format!("{} uses ({claims} active)", grant.uses),
        _ => format!("{} uses", grant.uses),
    };
    c.kv_row(name, &parts.join(" · "), if grant.speed_bonus_raw.is_some() { positive } else { primary }, Some(&uses_note), 0.0);
    if !grant.technologies.is_empty() {
        let names: Vec<&str> = grant.technologies.iter().map(|t| t.name.as_deref().unwrap_or(t.token.as_str())).collect();
        c.wrapped(&format!("Technologies: {}", names.join(", ")), TypeRole::Label, tertiary, indent);
    }
    if !grant.categories.is_empty() {
        let names: Vec<&str> = grant.categories.iter().map(|t| t.name.as_deref().unwrap_or(t.token.as_str())).collect();
        c.wrapped(&format!("Categories: {}", names.join(", ")), TypeRole::Label, tertiary, indent);
    }
}

fn draw_doctrine(c: &mut Composer<'_>, detail: &DoctrineTrackDetail, effects: &EffectsState, focused: Option<Hit>) {
    let primary = c.ink(ColourRole::TextPrimary);
    let secondary = c.ink(ColourRole::TextSecondary);
    let positive = c.ink(ColourRole::TextPositive);
    let warning = c.ink(ColourRole::TextWarning);
    let accent = c.ink(ColourRole::AccentInk);
    let missing_ink = c.ink(ColourRole::Missing);
    let indent = c.tokens.space.get(SpaceRole::Xl);

    let (heading, sub_note) = match &detail.sub_name {
        Some(state) => text_state_display(state, "Subdoctrine"),
        None => ("No subdoctrine chosen".to_owned(), None),
    };
    let mut ctx_parts = vec![detail.holder_tag.clone()];
    if let Some(f) = detail.folder_name.display_text() {
        ctx_parts.push(f.to_owned());
    }
    if let Some(g) = detail.grand_name.as_ref().and_then(TextState::display_text) {
        ctx_parts.push(g.to_owned());
    }
    if let Some(t) = detail.track_name.display_text() {
        ctx_parts.push(t.to_owned());
    }
    let meta = vec![format!("As of {}", widget_core::date::format_date_time(detail.as_of_hour))];
    c.hero(detail.art_handle.as_deref(), &heading, &heading, &ctx_parts.join(" · "), &meta);
    if let Some(note) = sub_note {
        c.missing_box(&note);
    }

    c.section("Mastery");
    let ceiling = detail.ceiling_fixed5.as_ref().ok().copied().flatten();
    let frac = match (&detail.mastery_fixed5, ceiling) {
        (Ok(m), Some(ceil)) if ceil > 0 => Some((*m as f32) / (ceil as f32)),
        _ => None,
    };
    let ticks: Vec<f32> = match (&detail.steps, ceiling) {
        (Ok(steps), Some(ceil)) if ceil > 0 => steps
            .iter()
            .filter_map(|s| s.cumulative_fixed5.as_ref().ok().copied().map(|at| (at as f32) / (ceil as f32)))
            .collect(),
        _ => Vec::new(),
    };
    c.progress_bar(frac, &ticks);

    match (&detail.mastery_fixed5, &detail.ceiling_fixed5) {
        (Ok(m), Ok(Some(ceil))) => c.kv_row("Mastery", &format!("{} / {}", format_mastery_fixed5(*m), format_mastery_fixed5(*ceil)), primary, None, 0.0),
        (Ok(m), Ok(None)) => c.kv_row("Mastery", &format_mastery_fixed5(*m), primary, None, 0.0),
        (Ok(m), Err(why)) => c.kv_row("Mastery", &format_mastery_fixed5(*m), primary, Some(why), 0.0),
        (Err(why), _) => c.kv_row("Mastery", "Not recorded", missing_ink, Some(why), 0.0),
    }
    match (&detail.unlocked_count, &detail.steps) {
        (Ok(u), Ok(steps)) => c.kv_row("Unlocked steps", &format!("{u} of {}", steps.len()), primary, None, 0.0),
        (Ok(u), Err(_)) => c.kv_row("Unlocked steps", &u.to_string(), primary, None, 0.0),
        (Err(why), _) => c.kv_row("Unlocked steps", "Not recorded", missing_ink, Some(why), 0.0),
    }
    match &detail.remaining_for_next_fixed5 {
        Ok(Some(rem)) => c.kv_row("Next step needs", &format!("{} more mastery", format_mastery_fixed5(*rem)), primary, None, 0.0),
        Ok(None) => c.kv_row("Next step", "All steps unlocked", positive, None, 0.0),
        Err(why) => c.kv_row("Next step", "Not recorded", missing_ink, Some(why), 0.0),
    }
    match &detail.effective_daily_fixed5 {
        Ok(eff) => {
            let sign = if *eff > 0 { "+" } else { "" };
            let col = if *eff > 0 { positive } else { primary };
            c.kv_row("Effective daily gain", &format!("{sign}{} / day", format_mastery_fixed5(*eff)), col, None, 0.0);
        }
        Err(why) => c.kv_row("Effective daily gain", "Not recorded", missing_ink, Some(why), 0.0),
    }
    match &detail.daily_fixed5 {
        Ok(daily) => {
            let sign = if *daily > 0 { "+" } else { "" };
            c.kv_row("Units’ daily gain", &format!("{sign}{} / day", format_mastery_fixed5(*daily)), primary, None, 0.0);
        }
        Err(why) => c.kv_row("Units’ daily gain", "Not recorded", missing_ink, Some(why), 0.0),
    }
    match &detail.bank_fixed5 {
        Ok(bank) => c.kv_row("Banked mastery", &format_mastery_fixed5(*bank), primary, None, 0.0),
        Err(why) => c.kv_row("Banked mastery", "Not recorded", missing_ink, Some(why), 0.0),
    }

    c.section("Mastery steps");
    let rewards_read = match effects {
        EffectsState::Ready(EffectsData::Doctrine(read)) => Some(read),
        _ => None,
    };
    match &detail.steps {
        Err(why) => c.missing_box(why),
        Ok(steps) if steps.is_empty() => c.wrapped("This subdoctrine has no mastery reward steps.", TypeRole::Label, secondary, 0.0),
        Ok(steps) => {
            if matches!(effects, EffectsState::Wanted | EffectsState::Asked) {
                c.wrapped(EFFECTS_LOADING, TypeRole::Label, secondary, 0.0);
            }
            for step in steps {
                let (step_name, step_name_note) = text_state_display(&step.name, &step.token);
                let label = format!("Step {} · {step_name}", step.ordinal + 1);
                let (status_word, status_col, status_why) = match &step.status {
                    StepStatus::Unlocked => ("Unlocked", positive, None),
                    StepStatus::Next => ("Next", accent, None),
                    StepStatus::Locked => ("Locked", secondary, None),
                    StepStatus::Unknown(why) => ("Unknown", warning, Some(why.as_str())),
                };
                let (threshold_text, threshold_why) = match &step.cumulative_fixed5 {
                    Ok(at) => (format!("{status_word} · {}", format_mastery_fixed5(*at)), None),
                    Err(why) => (format!("{status_word} · threshold missing"), Some(why.as_str())),
                };
                c.kv_row(&label, &threshold_text, status_col, step_name_note.as_deref(), 0.0);
                if let Some(why) = status_why {
                    c.missing_box(why);
                }
                if let Some(why) = threshold_why {
                    c.missing_box(why);
                }
                if let Some(read) = rewards_read
                    && let Some(benefit) = read.rewards.iter().find(|r| r.token == step.token)
                {
                    if let Some(desc) = &benefit.description {
                        c.wrapped(desc, TypeRole::Label, primary, indent);
                    }
                    for (why, count) in &benefit.refusals {
                        let word = if *count == 1 { "clause" } else { "clauses" };
                        c.missing_box(&format!("{count} {word} not shown: {why}"));
                    }
                }
            }
            match effects {
                EffectsState::Failed(why) => {
                    c.missing_box(why);
                    c.button(RETRY, Hit::RetryEffects, focused);
                }
                EffectsState::Ready(EffectsData::Doctrine(read)) => {
                    if let Some(why) = &read.unavailable {
                        c.missing_box(why);
                    }
                    for warn in &read.warnings {
                        c.missing_box(warn);
                    }
                }
                _ => {}
            }
        }
    }
}

fn lay(held: &Held, size: (f32, f32), ppp: f32, tokens: &Tokens, text: &dyn TextMeasure, art: &dyn ArtAtlas) -> (scene_marks::Build, Laid) {
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let (w, h) = size;
    let header = HEADER * ppp;
    let pad = tokens.space.get(SpaceRole::Md);
    let panel_r = tokens.radius.get(RadiusRole::Panel);
    let hair = tokens.stroke.get(StrokeRole::Hairline).max(1.0);
    let focus_w = tokens.stroke.get(StrokeRole::Focus);
    let scroll_w = tokens.space.get(SpaceRole::Xs);

    let mut b = SceneBuilder::new();
    let mut hits = Vec::new();
    let mut nodes = Vec::new();

    b.rect(
        Key::of("research panel"),
        Rect::new(0.0, 0.0, w, h),
        &RectStyle::fill(ink(ColourRole::GlassPanelFlat)).radius(panel_r).stroke(hair, ink(ColourRole::HairlineStrong)),
    );
    b.rect(
        Key::of("research header"),
        Rect::new(0.0, 0.0, w, header),
        &RectStyle::fill(ink(ColourRole::FillControl)).radius(panel_r),
    );
    let close = Rect::new(w - header, 0.0, w, header);
    let title_style = tokens.type_scale.get(TypeRole::BodyStrong);
    let title_room = (close.x0 - pad - pad).max(0.0);
    let shaped_title = text.shape(&held.title, &title_style, Some(title_room));
    b.text(
        key(Hit::Title),
        Point::new(pad, widget_core::ctx::baseline(0.0, header, &shaped_title)),
        &shaped_title,
        ink(ColourRole::TextPrimary),
    );
    if held.focus == Some(Hit::Close) {
        b.rect(
            Key::of("research close focus"),
            close,
            &RectStyle::fill(ink(ColourRole::FillControlHover)).stroke(focus_w, ink(ColourRole::FocusRing)),
        );
    }
    let cross = text.shape("×", &title_style, None);
    b.text(
        key(Hit::Close),
        Point::new(close.x0 + (close.width() - cross.width) * 0.5, widget_core::ctx::baseline(0.0, header, &cross)),
        &cross,
        ink(ColourRole::TextSecondary),
    );
    nodes.push(crate::access::Node {
        key: key(Hit::Title),
        parent: None,
        role: egui::accesskit::Role::Label,
        actionable: false,
        name: held.title.clone(),
        value: None,
        bounds: Rect::new(0.0, 0.0, close.x0, header),
    });
    nodes.push(crate::access::Node {
        key: key(Hit::Close),
        parent: None,
        role: egui::accesskit::Role::Button,
        actionable: true,
        name: CLOSE.to_owned(),
        value: None,
        bounds: close,
    });
    hits.push((Rect::new(0.0, 0.0, close.x0, header), Hit::Title));
    hits.push((close, Hit::Close));

    let body = Rect::new(0.0, header, w, (h - pad).max(header));
    hits.push((body, Hit::Body));
    let clip = b.clip(body);
    b.set_clip(clip);

    let start_y = body.y0 + pad - held.scroll;
    let inner_w = (w - pad - pad - scroll_w - tokens.space.get(SpaceRole::Xs)).max(0.0);
    let mut composer = Composer {
        b: &mut b,
        tokens,
        text,
        art,
        hits: &mut hits,
        nodes: &mut nodes,
        body,
        left: pad,
        width: inner_w,
        y: start_y,
        seq: 0,
    };

    match &held.data {
        LoadState::Wanted | LoadState::Asked => {
            composer.wrapped(LOADING, TypeRole::Body, ink(ColourRole::TextSecondary), 0.0);
        }
        LoadState::Failed(why) => {
            composer.missing_box(why);
            composer.button(RETRY, Hit::Retry, held.focus);
        }
        LoadState::Ready(Data::Slot(detail)) => draw_slot(&mut composer, detail, &held.effects, held.focus),
        LoadState::Ready(Data::Doctrine(detail)) => draw_doctrine(&mut composer, detail, &held.effects, held.focus),
    }

    let content = (composer.y - start_y + pad + pad).max(0.0);
    let body_h = body.height();
    if content > body_h && body_h > 0.0 {
        let thumb_h = (body_h * (body_h / content)).max(tokens.space.get(SpaceRole::Xxl)).min(body_h);
        let max_scroll = (content - body_h).max(1.0);
        let ratio = (held.scroll / max_scroll).clamp(0.0, 1.0);
        let ty = body.y0 + ratio * (body_h - thumb_h);
        let tx = w - tokens.space.get(SpaceRole::Xs) - scroll_w;
        b.rect(
            Key::of("research scrollbar"),
            Rect::new(tx, ty, tx + scroll_w, ty + thumb_h),
            &RectStyle::fill(ink(ColourRole::HairlineStrong)).radius(tokens.radius.get(RadiusRole::Round)),
        );
    }

    b.set_clip(scene_marks::ClipId::WIDGET);
    (b.finish(), Laid { hits, nodes, body, content })
}
