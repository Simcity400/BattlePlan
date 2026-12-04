use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use app_state::details::{DetailId, Details, Fit, Window};
use scene_marks::{Color, Fades, Key, Point, Rect, RectStyle, Scene, SceneBuilder, TextMeasure};
use scene_render::{Layer, Placement, Renderer, WidgetId};
use scene_style::{ColourRole, FamilyStyles, SpaceRole, Tokens, TypeRole};
use viewer::game_windows::{
    self as games, Art, Asked, Composition, Facts, GameWindowError, GameWindowRegion, GameWindowScroll, GameWindowScrollControl, Panel, Service, View,
};

use super::Spec;
use crate::headless::draw::PixelClip;
use viewer::embed::reader_frames::Frames;

pub const HEADER: f32 = app_state::details::HEADER;
pub const FOLLOW: &str = "Follow";
pub const FOLLOW_NAME: &str = "Follow playback";
pub const FOLLOWING: &str = "following playback";
pub const PAUSED: &str = "held at its date";
pub const READING: &str = crate::missing::BUSY;
pub const WINDOW: &str = "Game window";
pub const NO_FOLDERS: &str = "Choose the game and user folders in Settings: a game window draws with the installed game's art.";
pub const NO_READER: &str = "The campaign reader isn’t ready yet.";
pub const NOT_BAKED: &str = "The game window can’t be read until this campaign’s tables are built.";
pub const NO_FRAMES: &str = "The game windows read only through the recording’s reader.";
pub const LIST: &str = "List";
pub const UNAVAILABLE: &str = "unavailable";

pub type Read = fn(&Reading<'_>, &AtomicBool) -> Result<Facts, GameWindowError>;

pub struct Reading<'a> {
    pub asked: &'a Asked,
    pub store: Option<&'a Mutex<dashboard_engine::store::Store>>,
    pub replay: Option<&'a replay::campaign::Replay>,
    pub frames: Option<&'a Arc<Frames>>,
}

pub struct Kind {
    pub spec: Spec,
    pub title: &'static str,
    pub read: Read,
    pub window: &'static dyn games::Window,
}

pub const DESIGNER: &str = native_production::designs_view::DETAIL;
pub const ORGANISATION: &str = native_production::organisations_view::DETAIL;
pub const AGENCY: &str = native_intelligence::agency_comparison::DETAIL;
pub const ENDPOINTS: [&str; 3] = [DESIGNER, ORGANISATION, AGENCY];

pub const KINDS: &[Kind] = &[
    Kind { spec: spec_of(DESIGNER, (960.0, 720.0)), title: "Equipment designer", read: through_reader, window: &games::equipment_designer::DESIGNER },
    Kind { spec: spec_of(ORGANISATION, (960.0, 720.0)), title: "Military industrial organisation", read: through_reader, window: &games::industrial_organisation::ORGANISATION },
    Kind { spec: spec_of(AGENCY, (880.0, 680.0)), title: "Intelligence agency", read: through_reader, window: &games::intelligence_agency::AGENCY },
];

fn through_reader(reading: &Reading<'_>, _cancel: &AtomicBool) -> Result<Facts, GameWindowError> {
    let frames = reading.frames.ok_or_else(|| GameWindowError::refused(NO_FRAMES))?;
    Ok(Facts::new(reading.asked.clone(), None, games::facts::Reads(Arc::clone(frames)), Vec::new()))
}

pub const fn spec_of(endpoint: &'static str, size: (f32, f32)) -> Spec {
    Spec { endpoint, size, fit: Fit::Centred, pauses: false, facts: false }
}

pub fn kind(endpoint: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|kind| kind.spec.endpoint == endpoint)
}

pub fn spec(endpoint: &str) -> Option<&'static Spec> {
    kind(endpoint).map(|kind| &kind.spec)
}

pub fn title(endpoint: &str) -> Option<&'static str> {
    kind(endpoint).map(|kind| kind.title)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Title,
    Close,
    Follow,
    Body,
    Notes,
    Region(usize),
}

pub fn key(hit: Hit) -> Key {
    match hit {
        Hit::Title => Key::of("game title"),
        Hit::Close => Key::of("game close"),
        Hit::Follow => Key::of("game follow"),
        Hit::Body => Key::of("game body"),
        Hit::Notes => Key::of("game notes"),
        Hit::Region(at) => Key::of(("game region", at)),
    }
}

fn region_key(region: &GameWindowRegion) -> Key {
    Key::of(("game region", region.path.as_str()))
}

#[derive(Clone, Debug, PartialEq)]
pub enum Control {
    Close,
    View(String),
    Scroll(GameWindowScroll),
    Note,
}

pub fn control(region: &GameWindowRegion) -> Option<Control> {
    if region.close {
        return Some(Control::Close);
    }
    if let Some(scroll) = &region.scroll {
        return Some(Control::Scroll(scroll.clone()));
    }
    if let Some(view) = &region.view {
        return Some(Control::View(view.clone()));
    }
    region.tooltip.as_ref().map(|_| Control::Note)
}

pub fn actionable(region: &GameWindowRegion) -> bool {
    !region.disabled
        && match control(region) {
            Some(Control::Close | Control::View(_)) => true,
            Some(Control::Scroll(scroll)) => matches!(scroll.control, GameWindowScrollControl::List | GameWindowScrollControl::Step { .. }),
            Some(Control::Note) | None => false,
        }
}

pub fn scrolled(scroll: &GameWindowScroll, by: f32) -> f32 {
    (scroll.position + by).clamp(0.0, scroll.range.max(0.0))
}

pub fn page(scroll: &GameWindowScroll) -> f32 {
    scroll.page.max(1.0) * scroll.step.max(1.0)
}

fn decode_base64(text: &str) -> Vec<u8> {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut held, mut bits) = (0u32, 0u32);
    for byte in text.bytes() {
        let Some(value) = TABLE.iter().position(|entry| *entry == byte) else { continue };
        held = (held << 6) | value as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
            held &= (1 << bits) - 1;
        }
    }
    out
}

pub fn covers(region: &GameWindowRegion, at: [f32; 2]) -> bool {
    let inside = |[x, y, w, h]: [f32; 4]| at[0] >= x && at[1] >= y && at[0] < x + w && at[1] < y + h;
    if !inside(region.rect) || region.clip.is_some_and(|clip| !inside(clip)) {
        return false;
    }
    let Some(mask) = &region.alpha_mask else { return true };
    let (x, y) = ((at[0] - region.rect[0]).floor(), (at[1] - region.rect[1]).floor());
    if x < 0.0 || y < 0.0 || x >= mask.width as f32 || y >= mask.height as f32 {
        return false;
    }
    let index = y as usize * mask.width as usize + x as usize;
    decode_base64(&mask.bits_base64).get(index >> 3).is_some_and(|byte| byte >> (index & 7) & 1 == 1)
}

pub fn region_at(regions: &[GameWindowRegion], at: [f32; 2], wheel: bool) -> Option<usize> {
    let lists = wheel.then(|| regions.iter().rposition(|region| region.scroll.as_ref().is_some_and(|scroll| scroll.control == GameWindowScrollControl::List) && covers(region, at))).flatten();
    lists.or_else(|| regions.iter().rposition(|region| !region.passthrough && covers(region, at)))
}

pub fn handovers(details: &Details, kind_of: impl Fn(&str) -> bool) -> Vec<(DetailId, DetailId, (f32, f32))> {
    let windows = details.windows();
    let mut out = Vec::new();
    for (at, newer) in windows.iter().enumerate().rev() {
        if !kind_of(&newer.endpoint) || out.iter().any(|(old, _, _): &(DetailId, DetailId, (f32, f32))| *old == newer.id) {
            continue;
        }
        let newest = windows[at + 1..].iter().all(|window| window.endpoint != newer.endpoint);
        if !newest {
            continue;
        }
        for older in windows[..at].iter().filter(|window| window.endpoint == newer.endpoint && window.id < newer.id) {
            out.push((older.id, newer.id, (older.rect.x - newer.rect.x, older.rect.y - newer.rect.y)));
        }
    }
    out
}

#[derive(Clone)]
pub struct Job {
    pub id: DetailId,
    pub endpoint: &'static str,
    pub asked: Asked,
    pub view: View,
    pub epoch: u64,
    pub cancel: Arc<AtomicBool>,
    pub frames: Option<Arc<Frames>>,
}

pub struct Reply {
    pub id: DetailId,
    pub epoch: u64,
    pub hour: i32,
    pub scale: f32,
    pub result: Result<Arc<Composition>, GameWindowError>,
}

pub enum Step {
    Compose(Job),
    Close(DetailId),
    Move { id: DetailId, dx: f32, dy: f32 },
}

struct Shown {
    composition: Arc<Composition>,
    epoch: u64,
    hour: i32,
    scale: f32,
    panel: Option<Panel>,
}

struct Thumb {
    region: usize,
    from: f32,
    position: f32,
}

pub struct Held {
    subject: String,
    pub follow: bool,
    hour: i32,
    view: View,
    epoch: u64,
    asked: Option<(u64, i32, f32, Arc<AtomicBool>)>,
    answered: Option<(u64, i32)>,
    shown: Option<Shown>,
    note: Option<String>,
    failed: Option<String>,
    pub focus: Option<Hit>,
    hover: Option<usize>,
    thumb: Option<Thumb>,
    widget: Option<WidgetId>,
    front: Option<WidgetId>,
    scene: Scene,
    front_scene: Scene,
    rect: Rect,
    laid: Option<Laid>,
    drawn: Option<u64>,
    frames: Option<Arc<Frames>>,
}

pub enum Press {
    Nothing,
    Close,
    Changed,
}

impl Held {
    fn new(subject: String, hour: i32) -> Self {
        Self {
            subject,
            follow: false,
            hour,
            view: View::default(),
            epoch: 0,
            asked: None,
            answered: None,
            shown: None,
            note: Some(READING.to_owned()),
            failed: None,
            focus: None,
            hover: None,
            thumb: None,
            widget: None,
            front: None,
            scene: Scene::new(),
            front_scene: Scene::new(),
            rect: Rect::new(0.0, 0.0, 0.0, 0.0),
            laid: None,
            drawn: None,
            frames: None,
        }
    }

    pub fn frames(&self) -> Option<&Arc<Frames>> {
        self.frames.as_ref()
    }

    pub fn hour(&self) -> i32 {
        self.hour
    }

    pub fn shown_hour(&self) -> Option<i32> {
        self.shown.as_ref().map(|shown| shown.composition.read_hour.unwrap_or(shown.hour))
    }

    pub fn composition(&self) -> Option<&Arc<Composition>> {
        self.shown.as_ref().map(|shown| &shown.composition)
    }

    pub fn regions(&self) -> &[GameWindowRegion] {
        self.shown.as_ref().map_or(&[][..], |shown| shown.composition.regions.as_slice())
    }

    pub fn view(&self) -> &View {
        &self.view
    }

    pub fn note(&self) -> Option<&str> {
        self.failed.as_deref().or(self.note.as_deref())
    }

    fn changed(&mut self) {
        self.epoch += 1;
        self.drawn = None;
    }

    pub fn follow_to(&mut self, hour: Option<i32>) -> bool {
        match hour {
            Some(hour) if self.follow && hour != self.hour => {
                self.hour = hour;
                true
            }
            _ => false,
        }
    }

    pub fn toggle_follow(&mut self, campaign: Option<i32>) {
        self.follow = !self.follow;
        if self.follow
            && let Some(hour) = campaign
        {
            self.hour = hour;
        }
        self.drawn = None;
    }

    pub fn scroll_to(&mut self, list: &str, position: f32) -> bool {
        let before = self.view.scroll.get(list).copied().unwrap_or(0.0);
        if (before - position).abs() < f32::EPSILON {
            return false;
        }
        self.view.scroll.insert(list.to_owned(), position);
        self.changed();
        true
    }

    pub fn scroll_by(&mut self, region: usize, steps: f32) -> bool {
        let Some(scroll) = self.regions().get(region).and_then(|region| region.scroll.clone()) else { return false };
        self.scroll_to(&scroll.list, scrolled(&scroll, steps * scroll.step.max(1.0)))
    }

    pub fn page_by(&mut self, region: usize, pages: f32) -> bool {
        let Some(scroll) = self.regions().get(region).and_then(|region| region.scroll.clone()) else { return false };
        self.scroll_to(&scroll.list, scrolled(&scroll, pages * page(&scroll)))
    }

    pub fn scroll_end(&mut self, region: usize, end: bool) -> bool {
        let Some(scroll) = self.regions().get(region).and_then(|region| region.scroll.clone()) else { return false };
        self.scroll_to(&scroll.list, if end { scroll.range.max(0.0) } else { 0.0 })
    }

    pub fn show_view(&mut self, view: &str) -> bool {
        if self.view.sub_view.as_deref() == Some(view) {
            return false;
        }
        self.view.sub_view = Some(view.to_owned());
        self.changed();
        true
    }

    pub fn press(&mut self, hit: Hit, campaign: Option<i32>, at: Option<[f32; 2]>) -> Press {
        match hit {
            Hit::Close => Press::Close,
            Hit::Follow => {
                self.toggle_follow(campaign);
                Press::Changed
            }
            Hit::Region(index) => {
                let Some(region) = self.regions().get(index).cloned() else { return Press::Nothing };
                if region.disabled {
                    return Press::Nothing;
                }
                match control(&region) {
                    Some(Control::Close) => Press::Close,
                    Some(Control::View(view)) => {
                        if self.show_view(&view) { Press::Changed } else { Press::Nothing }
                    }
                    Some(Control::Scroll(scroll)) => {
                        let moved = match scroll.control {
                            GameWindowScrollControl::Step { direction } => self.scroll_to(&scroll.list, scrolled(&scroll, direction as f32 * scroll.step.max(1.0))),
                            GameWindowScrollControl::Track => {
                                let toward = at.zip(self.thumb_of(&scroll)).map_or(1.0, |(at, thumb)| {
                                    let axis = usize::from(scroll.vertical);
                                    if at[axis] < thumb.rect[axis] { -1.0 } else { 1.0 }
                                });
                                self.scroll_to(&scroll.list, scrolled(&scroll, toward * page(&scroll)))
                            }
                            GameWindowScrollControl::Thumb { .. } => {
                                if let Some(at) = at {
                                    let axis = usize::from(scroll.vertical);
                                    self.thumb = Some(Thumb { region: index, from: at[axis], position: scroll.position });
                                }
                                false
                            }
                            GameWindowScrollControl::List => false,
                        };
                        if moved { Press::Changed } else { Press::Nothing }
                    }
                    Some(Control::Note) | None => Press::Nothing,
                }
            }
            Hit::Title | Hit::Body | Hit::Notes => Press::Nothing,
        }
    }

    fn thumb_of(&self, scroll: &GameWindowScroll) -> Option<&GameWindowRegion> {
        self.regions().iter().find(|region| region.scroll.as_ref().is_some_and(|other| other.list == scroll.list && matches!(other.control, GameWindowScrollControl::Thumb { .. })))
    }

    pub fn drag_thumb(&mut self, at: [f32; 2]) -> bool {
        let Some(thumb) = &self.thumb else { return false };
        let (index, from, start) = (thumb.region, thumb.from, thumb.position);
        let Some(scroll) = self.regions().get(index).and_then(|region| region.scroll.clone()) else { return false };
        let GameWindowScrollControl::Thumb { travel, thumb } = scroll.control else { return false };
        let axis = usize::from(scroll.vertical);
        let room = (travel - thumb).max(1) as f32;
        let position = (start + (at[axis] - from) * scroll.range.max(0.0) / room).clamp(0.0, scroll.range.max(0.0));
        self.scroll_to(&scroll.list, position)
    }

    pub fn release(&mut self) {
        self.thumb = None;
    }

    pub fn wheel(&mut self, at: [f32; 2], notches: f32) -> bool {
        let Some(index) = region_at(self.regions(), at, true) else { return false };
        let is_list = self.regions().get(index).and_then(|region| region.scroll.as_ref()).is_some_and(|scroll| scroll.control == GameWindowScrollControl::List);
        is_list && self.scroll_by(index, -notches.signum())
    }

    pub fn hover_at(&mut self, at: Option<[f32; 2]>) -> bool {
        let next = at.and_then(|at| region_at(self.regions(), at, false)).filter(|index| self.regions().get(*index).is_some_and(|region| region.tooltip.is_some()));
        let changed = next != self.hover;
        self.hover = next;
        changed
    }

    pub fn key(&mut self, key: egui::Key) -> bool {
        use egui::Key;
        let Some(Hit::Region(index)) = self.focus else { return false };
        let list = self.regions().get(index).and_then(|region| region.scroll.as_ref()).is_some_and(|scroll| scroll.control == GameWindowScrollControl::List);
        if !list {
            return false;
        }
        match key {
            Key::ArrowUp | Key::ArrowLeft => self.scroll_by(index, -1.0),
            Key::ArrowDown | Key::ArrowRight => self.scroll_by(index, 1.0),
            Key::PageUp => self.page_by(index, -1.0),
            Key::PageDown => self.page_by(index, 1.0),
            Key::Home => self.scroll_end(index, false),
            Key::End => self.scroll_end(index, true),
            _ => false,
        }
    }

    pub fn focus_order(&self) -> Vec<Hit> {
        let mut order = vec![Hit::Close, Hit::Follow];
        order.extend(self.regions().iter().enumerate().filter(|(_, region)| actionable(region) && !matches!(control(region), Some(Control::Close))).map(|(at, _)| Hit::Region(at)));
        order
    }

    pub fn focus_next(&mut self, back: bool) -> bool {
        let order = self.focus_order();
        let at = self.focus.and_then(|focus| order.iter().position(|hit| *hit == focus));
        let next = match (at, back) {
            (None, false) => Some(0),
            (None, true) => order.len().checked_sub(1),
            (Some(at), false) => (at + 1 < order.len()).then_some(at + 1),
            (Some(at), true) => at.checked_sub(1),
        };
        self.focus = next.map(|at| order[at]);
        self.drawn = None;
        self.focus.is_some()
    }

    fn wanted(&self, scale: f32) -> Option<(u64, i32, f32)> {
        if self.asked.is_some() {
            return None;
        }
        let now = (self.epoch, self.hour);
        let drawn = self.shown.as_ref().is_some_and(|shown| (shown.epoch, shown.hour) == now && (shown.scale - scale).abs() < f32::EPSILON);
        let refused = self.shown.is_none() && self.answered == Some(now);
        (!drawn && !refused).then_some((self.epoch, self.hour, scale))
    }

    fn body(&self) -> Option<Rect> {
        self.laid.as_ref().map(|laid| laid.body)
    }

    fn origin(&self) -> Option<([i32; 2], f32)> {
        let shown = self.shown.as_ref()?;
        let [x, y] = panel_origin(self.body()?, shown.composition.logical_size, shown.scale);
        Some(([x as i32, y as i32], shown.scale))
    }

    pub fn at_point(&self, px: [f32; 2]) -> Option<[f32; 2]> {
        self.local([px[0] - self.rect.x0, px[1] - self.rect.y0])
    }

    pub fn thumb_at(&self, hit: Hit) -> bool {
        match hit {
            Hit::Region(at) => self.regions().get(at).and_then(|region| region.scroll.as_ref()).is_some_and(|scroll| matches!(scroll.control, GameWindowScrollControl::Thumb { .. })),
            _ => false,
        }
    }

    pub fn local(&self, px: [f32; 2]) -> Option<[f32; 2]> {
        let ([x, y], scale) = self.origin()?;
        Some([(px[0] - x as f32) / scale, (px[1] - y as f32) / scale])
    }
}

pub fn panel_origin(body: Rect, logical: [u32; 2], scale: f32) -> [f32; 2] {
    let width = logical[0] as f32 * scale;
    [(body.x0 + ((body.width() - width) / 2.0).max(0.0)).round(), body.y0.round()]
}

pub fn fit(logical: [u32; 2], body: Rect, ppp: f32) -> f32 {
    let [w, h] = logical.map(|side| (side as f32 * ppp).max(1.0));
    ppp * (body.width() / w).min(body.height() / h).min(1.0)
}

struct Laid {
    hits: Vec<(Rect, Hit)>,
    nodes: Vec<crate::access::Node>,
    body: Rect,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Census {
    pub windows: usize,
    pub targets: usize,
    pub gpu_bytes: u64,
    pub cpu_bytes: u64,
}

pub struct Games {
    pub pressed: Option<(DetailId, Hit)>,
    kinds: &'static [Kind],
    held: BTreeMap<DetailId, Held>,
    viewport: Option<Rect>,
    service: Option<Arc<Service>>,
    art: Arc<Mutex<Option<(ArtKey, Arc<Art>)>>>,
}

impl Default for Games {
    fn default() -> Self {
        Self::with_kinds(KINDS)
    }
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

pub struct Pane<'a> {
    pub id: DetailId,
    pub widget: WidgetId,
    pub clip: PixelClip,
    pub body: Option<(Pass<'a>, PixelClip)>,
    pub front: Option<(WidgetId, PixelClip)>,
}

impl Games {
    pub fn with_kinds(kinds: &'static [Kind]) -> Self {
        Self { pressed: None, kinds, held: BTreeMap::new(), viewport: None, service: None, art: Arc::new(Mutex::new(None)) }
    }

    pub fn kind(&self, endpoint: &str) -> Option<&'static Kind> {
        self.kinds.iter().find(|kind| kind.spec.endpoint == endpoint)
    }

    pub fn has(&self, id: DetailId) -> bool {
        self.held.contains_key(&id)
    }

    pub fn get(&self, id: DetailId) -> Option<&Held> {
        self.held.get(&id)
    }

    pub fn get_mut(&mut self, id: DetailId) -> Option<&mut Held> {
        self.held.get_mut(&id)
    }

    pub fn bind(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Arc<Service> {
        Arc::clone(self.service.get_or_insert_with(|| Arc::new(Service::in_frame(device.clone(), queue.clone(), format))))
    }

    pub fn art(&self) -> Arc<Mutex<Option<(ArtKey, Arc<Art>)>>> {
        Arc::clone(&self.art)
    }

    pub fn follow(&mut self, details: &Details, renderer: &mut Renderer, campaign: Option<i32>, ppp: f32, shown: Option<(&str, &str, u64)>, frames: Option<&dyn Fn() -> Arc<Frames>>) -> Vec<Step> {
        let mut steps = Vec::new();
        let open: Vec<&Window> = details.windows().iter().filter(|window| self.kind(&window.endpoint).is_some()).collect();
        let gone: Vec<DetailId> = self.held.keys().filter(|id| !open.iter().any(|window| window.id == **id)).copied().collect();
        for id in gone {
            if let Some(held) = self.held.remove(&id) {
                if let Some((_, _, _, cancel)) = &held.asked {
                    cancel.store(true, Ordering::SeqCst);
                }
                for widget in [held.widget, held.front].into_iter().flatten() {
                    let _ = renderer.remove_widget(widget);
                }
            }
        }
        let kinds = self.kinds;
        for (old, new, (dx, dy)) in handovers(details, |endpoint| kinds.iter().any(|kind| kind.spec.endpoint == endpoint)) {
            steps.push(Step::Close(old));
            steps.push(Step::Move { id: new, dx, dy });
        }
        let Some((recording, revision, branch)) = shown else { return steps };
        for window in open {
            let Some(kind) = self.kind(&window.endpoint) else { continue };
            let held = self.held.entry(window.id).or_insert_with(|| Held::new(window.subject.clone(), window.hour));
            if held.frames.is_none()
                && let Some(made) = frames
            {
                held.frames = Some(made());
            }
            if held.follow_to(campaign) {
                held.drawn = None;
            }
            let scale = held.shown.as_ref().zip(held.body()).map_or(ppp, |(shown, body)| fit(shown.composition.logical_size, body, ppp));
            let Some((epoch, hour, scale)) = held.wanted(scale) else { continue };
            let cancel = Arc::new(AtomicBool::new(false));
            held.asked = Some((epoch, hour, scale, Arc::clone(&cancel)));
            steps.push(Step::Compose(Job {
                id: window.id,
                endpoint: kind.spec.endpoint,
                asked: Asked {
                    kind: kind.spec.endpoint.to_owned(),
                    subject: held.subject.clone(),
                    recording: recording.to_owned(),
                    revision: revision.to_owned(),
                    branch,
                    hour,
                },
                view: View { scale, ..held.view.clone() },
                epoch,
                cancel,
                frames: held.frames.clone(),
            }));
        }
        steps
    }

    pub fn composed(&mut self, reply: Reply) -> bool {
        let Some(held) = self.held.get_mut(&reply.id) else { return false };
        let Some((epoch, hour, scale, _)) = &held.asked else { return false };
        if (*epoch, *hour) != (reply.epoch, reply.hour) || (*scale - reply.scale).abs() >= f32::EPSILON {
            return false;
        }
        held.asked = None;
        if reply.epoch != held.epoch || matches!(reply.result, Err(GameWindowError::Cancelled)) {
            return true;
        }
        held.drawn = None;
        held.failed = None;
        held.answered = Some((reply.epoch, reply.hour));
        match reply.result {
            Ok(composition) => {
                let before = held.shown.as_ref().map_or(&[][..], |shown| shown.composition.warnings.as_slice());
                crate::missing::log_changed("game window", before, &composition.warnings);
                for (data, why) in &composition.withheld {
                    crate::missing::met(data, why, composition.read_hour.or(Some(reply.hour)));
                }
                let panel = held.shown.take().and_then(|shown| shown.panel);
                held.note = None;
                held.hover = None;
                held.shown = Some(Shown { composition, epoch: reply.epoch, hour: reply.hour, scale: reply.scale, panel });
            }
            Err(GameWindowError::Waiting(_)) => {
                held.shown = None;
                held.note = Some(crate::missing::BUSY.to_owned());
            }
            Err(GameWindowError::Refused(why)) => {
                crate::missing::met("Game window", &why, Some(reply.hour));
                held.shown = None;
                held.note = Some(crate::missing::DATA_MISSING.to_owned());
            }
            Err(why) => {
                held.shown = None;
                held.note = Some(why.to_string());
            }
        }
        true
    }

    pub fn panels(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) {
        for held in self.held.values_mut() {
            let Some(shown) = held.shown.as_mut() else { continue };
            let made = match shown.panel.as_mut() {
                Some(panel) if Arc::ptr_eq(panel.composition(), &shown.composition) => Ok(()),
                Some(panel) => panel.replace(device, queue, Arc::clone(&shown.composition)),
                None => Panel::new(device, queue, format, Arc::clone(&shown.composition)).map(|panel| {
                    shown.panel = Some(panel);
                }),
            };
            if let Err(why) = made {
                held.failed = Some(why.to_string());
                shown.panel = None;
            }
        }
    }

    pub fn waiting(&self) -> bool {
        self.held.values().any(|held| held.asked.is_some())
    }

    #[expect(clippy::too_many_arguments, reason = "one pass over every game window: its state, size, style and the shared renderer")]
    pub fn sync(&mut self, details: &Details, viewport: Rect, renderer: &mut Renderer, tokens: &Tokens, styles: &FamilyStyles, text: &dyn TextMeasure, ppp: f32, revision: u64) -> Result<(), String> {
        self.viewport = Some(viewport);
        for window in details.windows() {
            let Some(held) = self.held.get_mut(&window.id) else { continue };
            let rect = super::host::pixels(window.rect, ppp);
            let mut placed = |slot: &mut Option<WidgetId>| -> Result<WidgetId, String> {
                match *slot {
                    Some(widget) => Ok(widget),
                    None => {
                        let widget = renderer.add_widget(Placement { rect, layer: Layer::Detached }).map_err(|why| why.to_string())?;
                        *slot = Some(widget);
                        Ok(widget)
                    }
                }
            };
            let widget = placed(&mut held.widget)?;
            let front = placed(&mut held.front)?;
            if held.rect != rect {
                for widget in [widget, front] {
                    renderer.set_placement(widget, Placement { rect, layer: Layer::Detached }).map_err(|why| why.to_string())?;
                }
                held.rect = rect;
                held.drawn = None;
            }
            let stamp = stamp(window, held, rect, revision, ppp);
            if held.drawn == Some(stamp) {
                continue;
            }
            let look = Look { title: &window.title, held, ppp, tokens, styles, text };
            let (back, overlay, laid) = lay(&look, (rect.width(), rect.height()));
            held.scene.reconcile(back, Fades::NONE);
            renderer.apply(widget, &held.scene.patch()).map_err(|why| why.to_string())?;
            held.front_scene.reconcile(overlay, Fades::NONE);
            renderer.apply(front, &held.front_scene.patch()).map_err(|why| why.to_string())?;
            held.laid = Some(laid);
            held.drawn = Some(stamp);
        }
        Ok(())
    }

    pub fn at(&self, details: &Details, px: [f32; 2]) -> Option<(usize, DetailId, Hit)> {
        details.windows().iter().enumerate().rev().find_map(|(index, window)| {
            let held = self.held.get(&window.id)?;
            let r = self.viewport.map_or(Some(held.rect), |view| meet(held.rect, view))?;
            if !(px[0] >= r.x0 && px[0] < r.x1 && px[1] >= r.y0 && px[1] < r.y1) {
                return None;
            }
            let local = [px[0] - held.rect.x0, px[1] - held.rect.y0];
            let laid = held.laid.as_ref();
            let chrome = laid.and_then(|laid| laid.hits.iter().rev().find(|(hit, _)| local[0] >= hit.x0 && local[0] < hit.x1 && local[1] >= hit.y0 && local[1] < hit.y1).map(|(_, hit)| *hit));
            let hit = match chrome {
                Some(Hit::Body) => held.local(local).and_then(|at| region_at(held.regions(), at, false)).map_or(Hit::Body, Hit::Region),
                Some(hit) => hit,
                None => Hit::Body,
            };
            Some((index, window.id, hit))
        })
    }

    pub fn hit_of(&self, id: DetailId, key: Key) -> Option<Hit> {
        let held = self.held.get(&id)?;
        [Hit::Title, Hit::Close, Hit::Follow, Hit::Body, Hit::Notes]
            .into_iter()
            .find(|hit| self::key(*hit) == key)
            .or_else(|| held.regions().iter().position(|region| region_key(region) == key).map(Hit::Region))
    }

    pub fn panes<'a>(&'a mut self, details: &Details, size: [u32; 2]) -> Vec<Pane<'a>> {
        let viewport = self.viewport;
        let order: Vec<DetailId> = details.windows().iter().map(|window| window.id).collect();
        let mut held: BTreeMap<DetailId, &'a mut Held> = self.held.iter_mut().map(|(id, held)| (*id, held)).collect();
        let mut out = Vec::new();
        for id in order {
            let Some(held) = held.remove(&id) else { continue };
            let Some(widget) = held.widget else { continue };
            let Some(clip) = viewport.map_or(Some(held.rect), |view| meet(held.rect, view)).and_then(|rect| clip_of(rect, size)) else { continue };
            let body_px = held.body().map(|body| Rect::new(body.x0 + held.rect.x0, body.y0 + held.rect.y0, body.x1 + held.rect.x0, body.y1 + held.rect.y0));
            let body_clip = body_px.and_then(|body| viewport.map_or(Some(body), |view| meet(body, view))).and_then(|body| clip_of(body, size));
            let front = held.front.zip(body_clip);
            let origin = held.origin().map(|([x, y], scale)| ([x + held.rect.x0.round() as i32, y + held.rect.y0.round() as i32], scale));
            let body = match (body_clip, origin, held.failed.is_none()) {
                (Some(body_clip), Some((origin, scale)), true) => {
                    let Held { shown, failed, .. } = held;
                    shown.as_mut().and_then(|shown| shown.panel.as_mut()).map(|panel| (Pass { panel, origin, scale, failed }, body_clip))
                }
                _ => None,
            };
            out.push(Pane { id, widget, clip, body, front });
        }
        out
    }

    pub fn access(&self, details: &Details, ppp: f32) -> Vec<crate::access::Window> {
        details
            .windows()
            .iter()
            .filter_map(|window| {
                let held = self.held.get(&window.id)?;
                let laid = held.laid.as_ref()?;
                let rect = egui::Rect::from_min_max(egui::pos2(held.rect.x0 / ppp, held.rect.y0 / ppp), egui::pos2(held.rect.x1 / ppp, held.rect.y1 / ppp));
                let nodes = laid.nodes.iter().map(|node| crate::access::Node { key: node.key, parent: None, role: node.role, actionable: node.actionable, name: node.name.clone(), value: node.value.clone(), bounds: node.bounds }).collect();
                Some(crate::access::Window { id: window.id, stamp: window.stamp, title: window.title.clone(), rect, nodes })
            })
            .collect()
    }

    pub fn census(&self) -> Census {
        let mut census = Census { windows: self.held.len(), ..Census::default() };
        let service = self.service.as_ref().map(|service| service.census()).unwrap_or_default();
        census.gpu_bytes += service.window_bytes;
        let mut counted = service.art;
        for held in self.held.values() {
            for scene in [&held.scene, &held.front_scene] {
                let (pool, order) = (scene.pool_len() as u64, scene.order_len() as u64);
                census.gpu_bytes += pool * 64 + order * 4;
                census.cpu_bytes += pool * 64 + order * 4 + scene.record_count() as u64 * 64;
            }
            if let Some(panel) = held.shown.as_ref().and_then(|shown| shown.panel.as_ref()) {
                let bytes = panel.bytes();
                census.gpu_bytes += bytes.gpu;
                census.cpu_bytes += bytes.cpu;
                let (pages, art) = panel.art();
                if !counted.contains(&pages) {
                    counted.push(pages);
                    census.gpu_bytes += art;
                }
            }
        }
        census
    }

    pub fn forget(&mut self) {
        for held in self.held.values_mut() {
            held.widget = None;
            held.front = None;
            held.laid = None;
            held.drawn = None;
            held.scene = Scene::new();
            held.front_scene = Scene::new();
            if let Some(shown) = held.shown.as_mut() {
                shown.panel = None;
            }
        }
        self.service = None;
    }

    pub fn drop_all(&mut self, renderer: &mut Renderer) {
        for (_, held) in std::mem::take(&mut self.held) {
            for widget in [held.widget, held.front].into_iter().flatten() {
                let _ = renderer.remove_widget(widget);
            }
        }
    }
}

pub struct Pass<'a> {
    pub panel: &'a mut Panel,
    pub origin: [i32; 2],
    pub scale: f32,
    pub failed: &'a mut Option<String>,
}

impl crate::headless::draw::PreparedPass for Pass<'_> {
    fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, _encoder: &mut wgpu::CommandEncoder, _target_size: [u32; 2], _layout: &crate::headless::draw::DrawLayout) -> Vec<wgpu::CommandBuffer> {
        match self.panel.prepare(device, queue, self.scale) {
            Ok(made) => made,
            Err(why) => {
                *self.failed = Some(why.to_string());
                Vec::new()
            }
        }
    }

    fn render(&mut self, _device: &wgpu::Device, _queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, target_size: [u32; 2], clip: Option<PixelClip>) {
        if self.failed.is_some() {
            return;
        }
        let clip = clip.unwrap_or(PixelClip { x: 0, y: 0, width: target_size[0], height: target_size[1] });
        if let Err(why) = self.panel.render(encoder, target, self.origin, [clip.x, clip.y, clip.width, clip.height], target_size) {
            *self.failed = Some(why.to_string());
        }
    }
}

fn stamp(window: &Window, held: &Held, rect: Rect, revision: u64, ppp: f32) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    window.title.hash(&mut hasher);
    [rect.width().to_bits(), rect.height().to_bits(), ppp.to_bits()].hash(&mut hasher);
    revision.hash(&mut hasher);
    held.follow.hash(&mut hasher);
    held.hour.hash(&mut hasher);
    held.focus.map(key).map(|key| key.0).hash(&mut hasher);
    held.hover.hash(&mut hasher);
    held.note().hash(&mut hasher);
    held.shown.as_ref().map(|shown| (Arc::as_ptr(&shown.composition) as usize, shown.scale.to_bits())).hash(&mut hasher);
    hasher.finish()
}

struct Look<'a> {
    title: &'a str,
    held: &'a Held,
    ppp: f32,
    tokens: &'a Tokens,
    styles: &'a FamilyStyles,
    text: &'a dyn TextMeasure,
}

pub fn hour_text(hour: i32) -> String {
    widget_core::date::format_date_time(hour)
}

fn tooltip_line(region: &GameWindowRegion) -> Option<String> {
    let tip = region.tooltip.as_ref()?;
    let parts: Vec<&str> = [Some(tip.title.as_str()), tip.body.as_deref(), tip.detail.as_deref()].into_iter().flatten().filter(|part| !part.trim().is_empty()).collect();
    (!parts.is_empty()).then(|| parts.join(" — "))
}

fn region_name(region: &GameWindowRegion, title: &str) -> String {
    match control(region) {
        Some(Control::Close) => format!("Close {title}"),
        Some(Control::Scroll(_)) if region.tooltip.is_none() => LIST.to_owned(),
        Some(Control::View(view)) if region.tooltip.is_none() => view,
        _ => region.tooltip.as_ref().map_or_else(|| region.path.clone(), |tip| tip.title.clone()),
    }
}

fn region_value(region: &GameWindowRegion) -> Option<String> {
    let mut parts = Vec::new();
    if region.disabled {
        parts.push(UNAVAILABLE.to_owned());
    }
    if let Some(scroll) = &region.scroll
        && scroll.control == GameWindowScrollControl::List
    {
        parts.push(format!("{} of {}", scroll.position.round(), scroll.range.round()));
    }
    if let Some(tip) = &region.tooltip {
        parts.extend([tip.body.clone(), tip.detail.clone()].into_iter().flatten().filter(|part| !part.trim().is_empty()));
    }
    (!parts.is_empty()).then(|| parts.join(", "))
}

fn role(region: &GameWindowRegion) -> egui::accesskit::Role {
    use egui::accesskit::Role;
    match control(region) {
        Some(Control::Close | Control::View(_)) => Role::Button,
        Some(Control::Scroll(scroll)) => match scroll.control {
            GameWindowScrollControl::List => Role::ScrollBar,
            GameWindowScrollControl::Step { .. } => Role::Button,
            GameWindowScrollControl::Track | GameWindowScrollControl::Thumb { .. } => Role::GenericContainer,
        },
        Some(Control::Note) | None => Role::Note,
    }
}

fn lay(look: &Look<'_>, size: (f32, f32)) -> (scene_marks::Build, scene_marks::Build, Laid) {
    let Look { title, held, ppp, tokens, styles, text } = *look;
    let chrome = &styles.chrome;
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let (w, h) = size;
    let header = HEADER * ppp;
    let pad = tokens.space.get(SpaceRole::Sm);
    let mut b = SceneBuilder::new();
    let mut f = SceneBuilder::new();
    let mut hits = Vec::new();
    let mut nodes = Vec::new();
    let title_style = tokens.type_scale.get(TypeRole::BodyStrong);
    let label_style = tokens.type_scale.get(chrome.tooltip_font);
    let body_style = tokens.type_scale.get(TypeRole::Body);
    let ring = |b: &mut SceneBuilder, hit: Hit, rect: Rect| {
        if held.focus == Some(hit) {
            b.rect(Key::of(("game focus", key(hit).0)), rect, &RectStyle::fill(Color::hex(0x000000).with_alpha(0.0)).stroke(chrome.focus_stroke, ink(chrome.focus_line)));
        }
    };
    super::panel(&mut b, Key::of("game panel"), Rect::new(0.0, 0.0, w, h), pad, chrome.control_stroke, tokens);
    b.rect(Key::of("game header"), Rect::new(0.0, 0.0, w, header), &RectStyle::fill(ink(ColourRole::FillControl)).radius(pad));
    let close = Rect::new(w - header, 0.0, w, header);
    let follow = Rect::new(close.x0 - pad - chrome.game_follow_width, pad / 2.0, close.x0 - pad, header - pad / 2.0);
    let title_room = (follow.x0 - 2.0 * pad).max(0.0);
    let shaped = text.shape(title, &title_style, Some(title_room));
    b.text(key(Hit::Title), Point::new(pad, widget_core::ctx::baseline(0.0, header, &shaped)), &shaped, ink(ColourRole::TextPrimary));
    let dated = held.shown_hour().map(hour_text);
    nodes.push(crate::access::Node { key: key(Hit::Title), parent: None, role: egui::accesskit::Role::Label, actionable: false, name: title.to_owned(), value: dated, bounds: Rect::new(0.0, 0.0, title_room, header) });
    hits.push((Rect::new(0.0, 0.0, follow.x0, header), Hit::Title));
    b.rect(Key::of("game follow fill"), follow, &RectStyle::fill(ink(if held.follow { ColourRole::FillControlHover } else { ColourRole::FillControl })).radius(tokens.radius.get(chrome.control_radius)));
    let shaped = text.shape(FOLLOW, if held.follow { &title_style } else { &body_style }, Some(follow.width()));
    b.text(key(Hit::Follow), Point::new(follow.x0 + (follow.width() - shaped.width) / 2.0, widget_core::ctx::baseline(follow.y0, follow.height(), &shaped)), &shaped, ink(if held.follow { ColourRole::TextPrimary } else { ColourRole::TextSecondary }));
    ring(&mut b, Hit::Follow, follow);
    hits.push((follow, Hit::Follow));
    nodes.push(crate::access::Node { key: key(Hit::Follow), parent: None, role: egui::accesskit::Role::Switch, actionable: true, name: FOLLOW_NAME.to_owned(), value: Some(if held.follow { FOLLOWING } else { PAUSED }.to_owned()), bounds: follow });
    ring(&mut b, Hit::Close, close);
    let cross = text.shape("×", &title_style, None);
    b.text(key(Hit::Close), Point::new(close.x0 + (close.width() - cross.width) / 2.0, widget_core::ctx::baseline(0.0, header, &cross)), &cross, ink(ColourRole::TextSecondary));
    hits.push((close, Hit::Close));
    nodes.push(crate::access::Node { key: key(Hit::Close), parent: None, role: egui::accesskit::Role::Button, actionable: true, name: format!("Close {title}"), value: None, bounds: close });

    let notes_line = Rect::new(0.0, (h - chrome.game_notes_height).max(header), w, h);
    let body = Rect::new(0.0, header, w, notes_line.y0.max(header));
    let laid_body = body;
    let shown = held.shown.as_ref().filter(|_| held.failed.is_none());
    if shown.is_none() {
        b.rect(Key::of("game body"), body.inset(pad), &RectStyle::fill(ink(ColourRole::SurfaceCanvas)).radius(pad / 2.0));
    }
    let note = held.note().map(str::to_owned);
    if let (Some(note), None) = (&note, shown) {
        let shaped = text.shape(note, &body_style, Some((body.width() - 2.0 * pad).max(0.0)));
        b.text(key(Hit::Body).child("note"), Point::new(body.x0 + (body.width() - shaped.width) / 2.0, widget_core::ctx::baseline(body.y0, body.height(), &shaped)), &shaped, ink(ColourRole::TextSecondary));
    }
    hits.push((body, Hit::Body));
    nodes.push(crate::access::Node { key: key(Hit::Body), parent: None, role: egui::accesskit::Role::Group, actionable: false, name: WINDOW.to_owned(), value: note.filter(|_| shown.is_none()), bounds: body });

    if let Some(shown) = shown {
        let [ox, oy] = panel_origin(body, shown.composition.logical_size, shown.scale);
        let place = |rect: [f32; 4]| Rect::new(ox + rect[0] * shown.scale, oy + rect[1] * shown.scale, ox + (rect[0] + rect[2]) * shown.scale, oy + (rect[1] + rect[3]) * shown.scale);
        let clip = f.clip(body);
        f.set_clip(clip);
        for (at, placeholder) in shown.composition.placeholders.iter().enumerate() {
            let rect = place(placeholder.rect);
            f.rect(Key::of(("game placeholder", at)), rect, &RectStyle::fill(ink(chrome.placeholder_band)).stroke(chrome.control_stroke, ink(chrome.quiet_ink)));
            let shaped = text.shape(&placeholder.label, &label_style, Some(rect.width().max(0.0)));
            f.text(Key::of(("game placeholder label", at)), Point::new(rect.x0, widget_core::ctx::baseline(rect.y0, rect.height(), &shaped)), &shaped, ink(chrome.quiet_ink));
        }
        for (at, region) in shown.composition.regions.iter().enumerate() {
            if control(region).is_none() {
                continue;
            }
            let rect = place(region.rect);
            if held.focus == Some(Hit::Region(at)) {
                f.rect(Key::of(("game region focus", at)), rect, &RectStyle::fill(Color::hex(0x000000).with_alpha(0.0)).stroke(chrome.focus_stroke, ink(chrome.focus_line)));
            }
            if role(region) == egui::accesskit::Role::GenericContainer {
                continue;
            }
            nodes.push(crate::access::Node { key: region_key(region), parent: None, role: role(region), actionable: actionable(region), name: region_name(region, title), value: region_value(region), bounds: rect });
        }
        f.set_clip(scene_marks::ClipId::WIDGET);
        for (at, entry) in shown.composition.text.iter().enumerate() {
            let bounds = shown.composition.regions.iter().find(|region| region.path == entry.path).map_or(body, |region| place(region.rect));
            let value = match (&entry.value, &entry.missing) {
                (Some(value), _) => Some(value.clone()),
                (None, Some(_)) => Some(crate::missing::DASH.to_owned()),
                (None, None) => None,
            };
            nodes.push(crate::access::Node { key: Key::of(("game text", at)), parent: None, role: egui::accesskit::Role::Label, actionable: false, name: entry.label.clone(), value, bounds });
        }
    }

    let hovered = held.hover.or(match held.focus {
        Some(Hit::Region(at)) => Some(at),
        _ => None,
    });
    let tip = shown.and(hovered).and_then(|at| held.regions().get(at)).and_then(tooltip_line);
    let line = match (&tip, shown) {
        (Some(tip), _) => tip.clone(),
        (None, Some(shown)) => hour_text(held.shown_hour().unwrap_or(shown.hour)),
        (None, None) => hour_text(held.hour),
    };
    let shaped = text.shape(&line, &label_style, Some((w - 2.0 * pad).max(0.0)));
    b.text(key(Hit::Notes), Point::new(pad, widget_core::ctx::baseline(notes_line.y0, notes_line.height(), &shaped)), &shaped, ink(if tip.is_some() { ColourRole::TextPrimary } else { ColourRole::TextTertiary }));
    nodes.push(crate::access::Node { key: key(Hit::Notes), parent: None, role: egui::accesskit::Role::Label, actionable: false, name: line, value: None, bounds: notes_line });
    hits.push((notes_line, Hit::Notes));
    (b.finish(), f.finish(), Laid { hits, nodes, body: laid_body })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtKey {
    pub recording: String,
    pub revision: String,
    pub game: PathBuf,
    pub user: PathBuf,
}

pub struct Inputs {
    pub path: PathBuf,
    pub replay: Option<Arc<replay::campaign::Replay>>,
    pub reading: Option<Arc<viewer::embed::on_reader::OnReader>>,
    pub store: Option<Arc<Mutex<dashboard_engine::store::Store>>>,
    pub game: PathBuf,
    pub user: PathBuf,
    pub cache: PathBuf,
    pub service: Arc<Service>,
    pub art: Arc<Mutex<Option<(ArtKey, Arc<Art>)>>>,
}

fn resolve_art(job: &Job, inputs: &Inputs) -> Result<Arc<Art>, GameWindowError> {
    let key = ArtKey { recording: job.asked.recording.clone(), revision: job.asked.revision.clone(), game: inputs.game.clone(), user: inputs.user.clone() };
    if let Some((held, art)) = inputs.art.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
        && *held == key
    {
        return Ok(Arc::clone(art));
    }
    let resolve = content_reader_layers::ResolveOptions { game_dir: inputs.game.clone(), user_dir: inputs.user.clone(), cache_dir: inputs.cache.clone() };
    let replay = match (inputs.replay.clone(), &inputs.reading) {
        (Some(replay), _) => replay,
        (None, Some(on)) => {
            let content = on.content(&resolve).map_err(|error| GameWindowError::refused(format!("Could not resolve recorded content: {error}")))?;
            let identity = &on.recorded().identity;
            let mods: Vec<content_reader_layers::content::visual::RecordedMod> =
                identity.mods.iter().map(|entry| content_reader_layers::content::visual::RecordedMod { id: entry.id.clone(), name: entry.display_name.clone() }).collect();
            let language = identity.language.strip_prefix("l_").unwrap_or(&identity.language).to_owned();
            let art = Arc::new(Art::resolve(
                games::facts::Recorded { source_id: &job.asked.recording, revision: &job.asked.revision, content: Arc::new(content), resolve, mods: &mods, language },
                &[],
                &job.cancel,
            )?);
            *inputs.art.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((key, Arc::clone(&art)));
            return Ok(art);
        }
        (None, None) => return Err(GameWindowError::Waiting(NO_READER.to_owned())),
    };
    let source = dashboard_base::Source::from_replay(
        dashboard_base::SourceKey { source_id: job.asked.recording.clone(), revision: job.asked.revision.clone() },
        inputs.path.clone(),
        replay,
        &job.cancel,
    )
    .map_err(|error| GameWindowError::failed(format!("Couldn’t open the recording for its game windows: {error}")))?;
    let content = source.content(&resolve).map_err(|error| GameWindowError::refused(format!("Could not resolve recorded content: {error}")))?;
    let mods: Vec<content_reader_layers::content::visual::RecordedMod> = source
        .replay_ref()
        .identity
        .mods
        .iter()
        .map(|entry| content_reader_layers::content::visual::RecordedMod { id: entry.id.clone(), name: entry.display_name.clone() })
        .collect();
    let language = dashboard_base::content::recorded_language(source.replay_ref());
    let art = Arc::new(Art::resolve(
        games::facts::Recorded { source_id: &job.asked.recording, revision: &job.asked.revision, content, resolve, mods: &mods, language },
        &[],
        &job.cancel,
    )?);
    *inputs.art.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((key, Arc::clone(&art)));
    Ok(art)
}

pub fn run(job: &Job, inputs: &Inputs, kind: &Kind) -> Result<Arc<Composition>, GameWindowError> {
    crate::pool::off_frame();
    if job.cancel.load(Ordering::SeqCst) {
        return Err(GameWindowError::Cancelled);
    }
    let art = resolve_art(job, inputs)?;
    let reading = Reading { asked: &job.asked, store: inputs.store.as_deref(), replay: inputs.replay.as_deref(), frames: job.frames.as_ref() };
    let facts = (kind.read)(&reading, &job.cancel)?;
    if job.cancel.load(Ordering::SeqCst) {
        return Err(GameWindowError::Cancelled);
    }
    kind.window.compose(&inputs.service, &art, &facts, &job.view, &job.cancel).map(Arc::new)
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_state::Machine;
    use app_state::details::{Area, DetailsEvent, Opening, Origin, Shown as Bound};
    use app_state::session::RecordingId;
    use viewer::game_windows::{GameWindowTooltip, RegionAlphaMask};

    fn region(path: &str, rect: [f32; 4]) -> GameWindowRegion {
        GameWindowRegion { path: path.to_owned(), rect, clip: None, disabled: false, close: false, passthrough: false, view: None, tooltip: None, alpha_mask: None, scroll: None }
    }

    fn list(path: &str, control: GameWindowScrollControl, position: f32) -> GameWindowScroll {
        GameWindowScroll { list: path.to_owned(), vertical: true, position, range: 100.0, step: 10.0, page: 3.0, control }
    }

    #[test]
    fn a_region_is_a_button_a_note_or_a_scrollbar_and_a_disabled_one_never_acts() {
        let mut close = region("root.close", [0.0, 0.0, 10.0, 10.0]);
        close.close = true;
        let mut tab = region("root.tab", [0.0, 0.0, 10.0, 10.0]);
        tab.view = Some("policy".to_owned());
        let mut note = region("root.note", [0.0, 0.0, 10.0, 10.0]);
        note.tooltip = Some(GameWindowTooltip { title: "Funds".to_owned(), body: Some("12".to_owned()), detail: None, missing: Vec::new() });
        let mut scroll = region("root.list", [0.0, 0.0, 10.0, 10.0]);
        scroll.scroll = Some(list("root.list", GameWindowScrollControl::List, 0.0));
        scroll.passthrough = true;
        assert_eq!(role(&close), egui::accesskit::Role::Button);
        assert_eq!(role(&tab), egui::accesskit::Role::Button);
        assert_eq!(role(&note), egui::accesskit::Role::Note);
        assert_eq!(role(&scroll), egui::accesskit::Role::ScrollBar);
        assert!(actionable(&close) && actionable(&tab) && actionable(&scroll) && !actionable(&note));
        tab.disabled = true;
        tab.tooltip = Some(GameWindowTooltip { title: "Policy".to_owned(), body: None, detail: Some("Needs a design team".to_owned()), missing: Vec::new() });
        assert!(!actionable(&tab));
        assert_eq!(region_value(&tab).as_deref(), Some("unavailable, Needs a design team"));
        assert_eq!(region_name(&close, "Equipment designer"), "Close Equipment designer");
    }

    #[test]
    fn a_wheel_goes_to_the_list_under_the_pointer_and_a_click_to_the_art_above_it() {
        let mut button = region("root.row/button", [10.0, 10.0, 20.0, 10.0]);
        button.tooltip = Some(GameWindowTooltip { title: "Row".to_owned(), body: None, detail: None, missing: Vec::new() });
        let mut scroll = region("root.list", [0.0, 0.0, 100.0, 100.0]);
        scroll.scroll = Some(list("root.list", GameWindowScrollControl::List, 0.0));
        scroll.passthrough = true;
        let other = region("root.other", [200.0, 0.0, 10.0, 10.0]);
        let regions = [button, scroll, other];
        assert_eq!(region_at(&regions, [15.0, 15.0], false), Some(0), "a click reaches the row, not the list it sits in");
        assert_eq!(region_at(&regions, [15.0, 15.0], true), Some(1), "a wheel scrolls the list under the pointer");
        assert_eq!(region_at(&regions, [150.0, 5.0], true), None, "a list beside another is never scrolled by it");
    }

    #[test]
    fn an_alpha_mask_lets_a_click_through_the_transparent_corner() {
        let mut shaped = region("root.shield", [10.0, 10.0, 4.0, 2.0]);
        let bits = [0b0000_0001u8, 0b0000_0000];
        shaped.alpha_mask = Some(RegionAlphaMask { width: 4, height: 2, bits_base64: games::encode_base64(&bits) });
        assert!(covers(&shaped, [10.5, 10.5]));
        assert!(!covers(&shaped, [11.5, 10.5]));
        assert!(!covers(&shaped, [10.5, 11.5]));
        let mut clipped = region("root.cut", [0.0, 0.0, 10.0, 10.0]);
        clipped.clip = Some([0.0, 0.0, 5.0, 10.0]);
        assert!(covers(&clipped, [4.0, 4.0]) && !covers(&clipped, [6.0, 4.0]));
    }

    #[test]
    fn list_positions_are_clamped_and_paged_by_the_rows_the_list_shows() {
        let at = list("root.list", GameWindowScrollControl::List, 95.0);
        assert_eq!(scrolled(&at, 10.0), 100.0);
        assert_eq!(scrolled(&at, -200.0), 0.0);
        assert_eq!(page(&at), 30.0);
    }

    fn opening(endpoint: &str, subject: &str, shown: &Bound) -> Opening {
        Opening {
            endpoint: endpoint.to_owned(),
            subject: subject.to_owned(),
            title: subject.to_owned(),
            from: Origin::Chrome,
            source: None,
            size: (400.0, 300.0),
            fit: Fit::Centred,
            shown: shown.clone(),
            hour: 10,
            stamp: 0,
            parent: None,
            pauses: false,
            playing: false,
        }
    }

    #[test]
    fn a_second_window_of_one_kind_takes_the_first_ones_place_and_closes_it() {
        let shown = Bound { recording: RecordingId("campaign".to_owned()), revision: "rev-1".to_owned(), branch: 1 };
        let mut details = Details::default();
        let _ = details.step(DetailsEvent::Viewport(Area::new(0.0, 0.0, 1600.0, 900.0)));
        let _ = details.step(DetailsEvent::Shown(Some(shown.clone())));
        let _ = details.step(DetailsEvent::Open(opening("game:designer", "design:1", &shown)));
        let first = details.top().unwrap().id;
        let _ = details.step(DetailsEvent::Drag { id: first, dx: -300.0, dy: -100.0 });
        let moved = details.window(first).unwrap().rect;
        let _ = details.step(DetailsEvent::Open(opening("game:organisation", "mio:3", &shown)));
        let _ = details.step(DetailsEvent::Open(opening("game:designer", "design:2", &shown)));
        let second = details.top().unwrap().id;
        let is_game = |endpoint: &str| endpoint.starts_with("game:");
        let handed = handovers(&details, is_game);
        assert_eq!(handed.len(), 1, "only the same kind hands over: {handed:?}");
        let (old, new, (dx, dy)) = handed[0];
        assert_eq!((old, new), (first, second));
        let _ = details.step(DetailsEvent::Close(old));
        let _ = details.step(DetailsEvent::Drag { id: new, dx, dy });
        assert_eq!(details.window(second).unwrap().rect, moved, "the new window opens where the old one was left");
        assert!(details.window(first).is_none());
        assert!(handovers(&details, is_game).is_empty());
    }

    #[test]
    fn the_three_game_windows_are_registered_and_read_only_through_the_recordings_reader() {
        for endpoint in [DESIGNER, ORGANISATION, AGENCY] {
            assert!(kind(endpoint).is_some() && crate::details::spec(endpoint).is_some(), "{endpoint} is registered");
        }
        let asked = Asked { kind: DESIGNER.to_owned(), subject: "design:7".to_owned(), recording: "campaign".to_owned(), revision: "rev-1".to_owned(), branch: 1, hour: 10 };
        let reading = Reading { asked: &asked, store: None, replay: None, frames: None };
        for endpoint in [DESIGNER, ORGANISATION, AGENCY] {
            let read = (kind(endpoint).unwrap().read)(&reading, &AtomicBool::new(false));
            assert!(matches!(&read, Err(GameWindowError::Refused(why)) if why == NO_FRAMES), "{endpoint} without the reader is refused by name");
        }
        assert!(Held::new("design:7".to_owned(), 10).frames().is_none(), "a window holds the reader's frames only once the shell hands them over");
        assert_eq!(native_production::designs_view::SUBJECT, games::equipment_designer::SUBJECT, "a design row names the designer's subject");
        assert_eq!(native_production::organisations_view::SUBJECT, games::industrial_organisation::SUBJECT, "an organisation row names the organisation window's subject");
        assert_eq!(native_intelligence::agency_comparison::SUBJECT, games::intelligence_agency::SUBJECT, "an agency row names the agency window's subject");
        assert!(crate::details::withheld(true).is_empty(), "a new-format recording offers every row's window");
        assert_eq!(crate::details::withheld(false), ENDPOINTS, "an older-format recording offers no game window from a row");
        assert!(ENDPOINTS.iter().all(|endpoint| crate::details::withheld_from_rows(false).contains(endpoint)), "an older-format recording offers no game window from a row");
    }

    #[test]
    fn follow_moves_the_window_with_playback_and_pause_holds_its_date() {
        let mut held = Held::new("design:1".to_owned(), 10);
        assert!(!held.follow, "a game window opens held at the clicked date, as the old one did");
        assert!(!held.follow_to(Some(40)));
        assert_eq!(held.hour(), 10);
        held.toggle_follow(Some(40));
        assert!(held.follow);
        assert_eq!(held.hour(), 40, "following jumps to the campaign's hour");
        assert!(held.follow_to(Some(41)));
        assert_eq!(held.hour(), 41);
        held.toggle_follow(Some(50));
        assert!(!held.follow);
        assert!(!held.follow_to(Some(60)));
        assert_eq!(held.hour(), 41, "pause holds the date it was showing");
    }

    #[test]
    fn a_reply_for_a_replaced_view_is_rejected_and_the_newest_is_asked_for() {
        let id = DetailId(1);
        let mut held = Held::new("design:1".to_owned(), 10);
        assert_eq!(held.wanted(1.0), Some((0, 10, 1.0)));
        held.asked = Some((0, 10, 1.0, Arc::new(AtomicBool::new(false))));
        assert_eq!(held.wanted(1.0), None, "one compose in flight per window");
        let mut games = Games::with_kinds(KINDS);
        games.held.insert(id, held);
        let reply = |epoch: u64, why: &str| Reply { id, epoch, hour: 10, scale: 1.0, result: Err(GameWindowError::refused(why)) };
        let unheld = Arc::new(unheld::Unheld::default());
        let _entered = unheld.enter();
        assert!(games.composed(reply(0, "Hour 10 is not recorded on this branch")));
        assert_eq!(games.get(id).unwrap().note(), Some(crate::missing::DATA_MISSING), "a refused window says its data is missing");
        assert_eq!(
            unheld.groups(),
            [unheld::Group { cause: None, reason: "Hour 10 is not recorded on this branch".into(), data: vec![("Game window".into(), Some(10))] }],
            "the refusal is named to the recording's details"
        );
        assert_eq!(games.get(id).unwrap().wanted(1.0), None, "a refused hour is not asked again");
        assert!(!games.composed(reply(0, "again")), "a second reply for the same job is not taken");
        let held = games.get_mut(id).unwrap();
        assert!(held.show_view("policy"));
        assert_eq!(held.wanted(1.0), Some((1, 10, 1.0)));
        held.asked = Some((1, 10, 1.0, Arc::new(AtomicBool::new(false))));
        assert!(held.show_view("traits"));
        assert!(games.composed(reply(1, "a reply for the policy tab")));
        assert_eq!(games.get(id).unwrap().note(), Some(crate::missing::DATA_MISSING), "a reply for a replaced tab is rejected");
        assert_eq!(games.get(id).unwrap().wanted(1.0), Some((2, 10, 1.0)), "and the newest view is asked for");
        assert_eq!(unheld.len(), 1, "a rejected reply names nothing: {:?}", unheld.groups());
    }

    #[test]
    fn a_panel_sits_on_whole_pixels_and_a_region_is_hit_where_it_is_drawn() {
        let body = Rect::new(0.0, 40.0, 1001.0, 700.0);
        let scale = 1.25;
        let [ox, oy] = panel_origin(body, [400, 300], scale);
        assert_eq!([ox, oy], [251.0, 40.0], "the panel's origin is a whole device pixel, so its art and its regions share it");
        let button = region("root.button", [10.0, 20.0, 30.0, 12.0]);
        let drawn = [ox + 25.0 * scale, oy + 26.0 * scale];
        assert!(covers(&button, [(drawn[0] - ox) / scale, (drawn[1] - oy) / scale]));
        assert!(!covers(&button, [(ox - 1.0 - ox) / scale, (drawn[1] - oy) / scale]));
        assert!(fit([2000, 300], body, scale) < scale, "a game window wider than its body is drawn smaller, never cut");
        assert_eq!(fit([400, 300], body, scale), scale);
    }
}