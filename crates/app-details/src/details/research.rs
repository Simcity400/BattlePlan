use std::collections::BTreeMap;
use std::sync::Arc;

use app_state::details::{DetailId, Details, Fit, Window};
use game_model::doctrines::DoctrineTrackDetail;
use game_model::research::{SlotDetail, TextState};
use scene_marks::{Fades, Key, Rect, Scene, TextMeasure};
use scene_render::{Layer, Placement, Renderer, WidgetId};
use scene_style::Tokens;
use widget_data::ArtAtlas;

use super::Spec;
use super::reading::{Handle, Missing};
use app_base::draw_pass::PixelClip;

pub const SLOT: &str = native_research::detail::slot::DETAIL;
pub const DOCTRINE: &str = native_research::detail::doctrine::DETAIL;
pub const ENDPOINTS: [&str; 2] = [SLOT, DOCTRINE];
pub const SLOT_SIZE: (f32, f32) = (460.0, 560.0);
pub const DOCTRINE_SIZE: (f32, f32) = (480.0, 560.0);
pub const SLOT_SPEC: Spec = Spec { endpoint: SLOT, size: SLOT_SIZE, fit: Fit::Anchored, pauses: false, facts: false };
pub const DOCTRINE_SPEC: Spec = Spec { endpoint: DOCTRINE, size: DOCTRINE_SIZE, fit: Fit::Anchored, pauses: false, facts: false };

pub const HEADER: f32 = app_state::details::HEADER;
pub const SLOT_TITLE: &str = "Research Slot";
pub const DOCTRINE_TITLE: &str = "Doctrine Mastery";
pub const CLOSE: &str = "Close";
pub const ARTWORK_NOTE: &str = "Artwork from current installation";
pub const REWARDS_NOT_READ: &str = "doctrine reward descriptions are not read through the recording’s reader";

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
    Link(usize),
}

pub fn key(hit: Hit) -> Key {
    match hit {
        Hit::Title => Key::of("research title"),
        Hit::Close => Key::of("research close"),
        Hit::Body => Key::of("research body"),
        Hit::Link(at) => Key::of(("research link", at)),
    }
}

pub type Effects = Result<super::projects::Shown, Missing>;

#[derive(Clone, Debug, PartialEq)]
pub enum Data {
    Slot(Box<SlotDetail>, Box<Effects>),
    Doctrine(Box<DoctrineTrackDetail>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum LoadState {
    Wanted,
    Asked,
    Ready(Data),
    Failed(Missing),
}

pub struct WantedData {
    pub id: DetailId,
    pub kind: Kind,
    pub subject: String,
    pub hour: i32,
    pub handle: Option<Arc<Handle>>,
}

pub fn read(handle: Option<&Handle>, kind: Kind, subject: &str, hour: i32) -> Result<Data, Missing> {
    let handle = handle.ok_or_else(|| Missing::Refused(super::reading::NO_READER.to_owned()))?;
    match kind {
        Kind::Slot => {
            let query = &native_research::detail::slot::SLOT_DETAILS;
            let state = handle.read(&[query.instance(query.defaults())], hour).remove(0)?;
            let detail = native_research::detail::slot::read_slot_detail(&state, subject, hour).map_err(Missing::Refused)?;
            let effects = effects(handle, &detail, hour);
            Ok(Data::Slot(Box::new(detail), Box::new(effects)))
        }
        Kind::Doctrine => {
            let state = handle.read(&[native_research::detail::doctrine::instance()], hour).remove(0)?;
            native_research::detail::doctrine::track_detail(&state, subject, hour).map(|detail| Data::Doctrine(Box::new(detail))).map_err(Missing::Refused)
        }
    }
}

fn effects(handle: &Handle, detail: &SlotDetail, hour: i32) -> Effects {
    let mut shown = super::projects::Shown::default();
    if detail.token.is_empty() {
        return Ok(shown);
    }
    let content = super::game_text::of(handle.facts()).map_err(Missing::Refused)?;
    let tables = super::game_text::technology_tables();
    let frame = handle.rows(&[(hour, tables.as_slice())]).pop().unwrap_or_else(|| Err(Missing::Refused(super::projects::NO_ROW.to_owned())))?;
    let described = content.technology(&frame, detail.holder_slot, &detail.token, detail.database_index);
    super::projects::effects_rows(&mut shown, &described, detail.holder_slot, hour);
    Ok(shown)
}

pub fn link(held: &Held, at: usize) -> Option<&super::projects::Link> {
    match &held.data {
        LoadState::Ready(Data::Slot(_, effects)) => effects.as_ref().as_ref().ok()?.links.get(at).map(|(_, link)| link),
        _ => None,
    }
}

fn link_count(held: &Held) -> usize {
    match &held.data {
        LoadState::Ready(Data::Slot(_, effects)) => effects.as_ref().as_ref().map_or(0, |shown| shown.links.len()),
        _ => 0,
    }
}

pub struct Held {
    pub kind: Kind,
    pub subject: String,
    pub hour: i32,
    pub title: String,
    pub data: LoadState,
    pub focus: Option<Hit>,
    handle: Option<Arc<Handle>>,
    scroll: f32,
    version: u64,
    widget: Option<WidgetId>,
    rect: Rect,
    scene: Scene,
    laid: Option<Laid>,
    drawn: Option<u64>,
}

impl Held {
    fn new(kind: Kind, subject: String, hour: i32, initial_title: String, handle: Option<Handle>) -> Self {
        Self {
            kind,
            subject,
            hour,
            title: initial_title,
            data: LoadState::Wanted,
            focus: None,
            handle: handle.map(Arc::new),
            scroll: 0.0,
            version: 1,
            widget: None,
            rect: Rect::new(0.0, 0.0, 0.0, 0.0),
            scene: Scene::new(),
            laid: None,
            drawn: None,
        }
    }

    pub fn handle(&self) -> Option<&Arc<Handle>> {
        self.handle.as_ref()
    }

    pub fn focus_next(&mut self, back: bool) -> bool {
        let order: Vec<Hit> = std::iter::once(Hit::Close).chain((0..link_count(self)).map(Hit::Link)).collect();
        let at = self.focus.and_then(|focus| order.iter().position(|hit| *hit == focus));
        self.focus = match (at, back) {
            (None, false) => order.first().copied(),
            (Some(at), false) => order.get(at + 1).copied(),
            (Some(at), true) => at.checked_sub(1).and_then(|before| order.get(before).copied()),
            (None, true) => None,
        };
        self.version += 1;
        self.focus.is_some()
    }
}

pub struct Laid {
    pub hits: Vec<(Rect, Hit)>,
    pub nodes: Vec<crate::access::Node>,
    pub body: Rect,
    pub content: f32,
    pub wants: Vec<(Arc<str>, scene_marks::ArtSize)>,
}

pub type LayFn = fn(&Held, f32, (f32, f32), f32, &Tokens, &dyn TextMeasure, &dyn ArtAtlas) -> (scene_marks::Build, Laid);

static LAY_HOOK: std::sync::OnceLock<LayFn> = std::sync::OnceLock::new();

pub fn register_lay(f: LayFn) {
    let _ = LAY_HOOK.set(f);
}

fn lay(held: &Held, size: (f32, f32), ppp: f32, tokens: &Tokens, text: &dyn TextMeasure, art: &dyn ArtAtlas) -> (scene_marks::Build, Laid) {
    let f = LAY_HOOK.get().expect("research detail painter was not registered; call app_details_ui::install()");
    f(held, held.scroll, size, ppp, tokens, text, art)
}

pub const RATE_DECIMALS: u32 = 2;
const STAND_IN_LETTERS: usize = 6;

pub fn stand_in_label(label: &str) -> String {
    label.chars().take(STAND_IN_LETTERS).collect()
}

pub fn progress_fraction(thousandths: i64) -> f32 {
    thousandths as f32 / 100_000.0
}

pub fn progress_text(thousandths: i64) -> String {
    format!("{:.1}%", thousandths as f64 / 1000.0)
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

pub fn meet(a: Rect, b: Rect) -> Option<Rect> {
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

    pub fn follow(&mut self, details: &Details, retired: &mut Vec<WidgetId>, handle: &dyn Fn(&Window) -> Option<Handle>) -> Vec<WantedData> {
        let open: Vec<&Window> = details.windows().iter().filter(|window| kind(&window.endpoint).is_some()).collect();
        let gone: Vec<DetailId> = self.held.keys().filter(|id| !open.iter().any(|window| window.id == **id)).copied().collect();
        for id in gone {
            if let Some(held) = self.held.remove(&id)
                && let Some(widget) = held.widget
            {
                retired.push(widget);
            }
        }
        let mut wanted = Vec::new();
        for window in open {
            let Some(kind) = kind(&window.endpoint) else { continue };
            let held = self.held.entry(window.id).or_insert_with(|| Held::new(kind, window.subject.clone(), window.hour, window.title.clone(), handle(window)));
            if held.data != LoadState::Wanted {
                continue;
            }
            held.version += 1;
            held.data = LoadState::Asked;
            wanted.push(WantedData { id: window.id, kind, subject: held.subject.clone(), hour: held.hour, handle: held.handle.clone() });
        }
        wanted
    }

    pub fn loaded(&mut self, id: DetailId, result: Result<Data, Missing>) {
        let Some(held) = self.held.get_mut(&id) else { return };
        match result {
            Ok(data) => {
                let named = match &data {
                    Data::Slot(detail, _) => detail.name.display_text().map(str::to_owned),
                    Data::Doctrine(detail) => detail.sub_name.as_ref().and_then(TextState::display_text).or_else(|| detail.track_name.display_text()).map(str::to_owned),
                };
                if let Some(named) = named {
                    held.title = named;
                }
                held.data = LoadState::Ready(data);
            }
            Err(missing) => held.data = LoadState::Failed(missing),
        }
        held.version += 1;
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
        let links = link_count(self.held.get(&id)?);
        std::iter::once(Hit::Close).chain((0..links).map(Hit::Link)).find(|&hit| self::key(hit) == target)
    }

    pub fn link(&self, id: DetailId, at: usize) -> Option<&super::projects::Link> {
        self::link(self.held.get(&id)?, at)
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
                Some(crate::access::Window { id: window.id, stamp: window.stamp, title: held.title.clone(), rect, nodes, controls: Vec::new() })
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

