use std::collections::BTreeMap;
use std::sync::Arc;

use app_state::details::{DetailId, Details, Fit, Window};
use game_model::doctrines::{DoctrineTrackDetail, StepStatus, format_mastery_fixed5};
use game_model::research::{
    EstimateSource, GrantKind, ModifierBreakdown, ResearchGrant, SlotDetail, TextState, format_days_fixed5, format_fixed5,
    format_percent_fixed5, format_signed_percent_fixed5,
};
use scene_marks::{Color, Fades, Key, Point, Rect, RectStyle, Scene, SceneBuilder, TextMeasure};
use scene_render::{Layer, Placement, Renderer, WidgetId};
use scene_style::{ColourRole, RadiusRole, SpaceRole, StrokeRole, Tokens, TypeRole, TypeStyle};
use widget_data::ArtAtlas;

use super::Spec;
use super::reading::{Handle, Missing};
use app_base::draw_pass::PixelClip;
use crate::missing::{BUSY, DASH, NOT_RECORDED, RECORDING_GAP};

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

struct Laid {
    hits: Vec<(Rect, Hit)>,
    nodes: Vec<crate::access::Node>,
    body: Rect,
    content: f32,
    wants: Vec<(Arc<str>, scene_marks::ArtSize)>,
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

struct Composer<'a> {
    b: &'a mut SceneBuilder,
    tokens: &'a Tokens,
    text: &'a dyn TextMeasure,
    art: &'a dyn ArtAtlas,
    nodes: &'a mut Vec<crate::access::Node>,
    body: Rect,
    left: f32,
    width: f32,
    y: f32,
    seq: u64,
    links: Vec<(Rect, usize)>,
    wants: Vec<(Arc<str>, scene_marks::ArtSize)>,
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
        let h = style.line_height;
        let y0 = self.y;
        let y1 = y0 + h;
        let k = self.next_key("res sec");
        if self.visible(y0, y1) {
            let shaped = self.text.shape(heading, &style, Some(self.width));
            self.b.text(k, Point::new(self.left, widget_data::ctx::baseline(y0, h, &shaped)), &shaped, self.ink(ColourRole::TextSecondary));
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
            let y1 = y0 + style.line_height;
            if !line.is_empty() && self.visible(y0, y1) {
                let shaped = self.text.shape(line, &style, Some(max_w));
                let k = self.next_key("res line");
                self.b.text(k, Point::new(self.left + indent_px, widget_data::ctx::baseline(y0, style.line_height, &shaped)), &shaped, colour);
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

    fn missing(&mut self) {
        self.boxed(NOT_RECORDED);
    }

    fn boxed(&mut self, why: &str) {
        let pad = self.tokens.space.get(SpaceRole::Sm);
        let style = self.tokens.type_scale.get(TypeRole::Label);
        let inner_w = (self.width - pad - pad).max(style.size);
        let lines = wrap_lines(why, &style, inner_w, self.text);
        let box_h = pad + pad + style.line_height * (lines.len().max(1) as f32);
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
                self.b.text(lk, Point::new(self.left + pad, widget_data::ctx::baseline(ly, style.line_height, &shaped)), &shaped, miss_ink);
                ly += style.line_height;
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
        let row_h = label_style.line_height.max(val_style.line_height);
        let y0 = self.y;
        let y1 = y0 + row_h;
        let val_shaped = self.text.shape(value, &val_style, None);
        let label_w = (self.width - indent_px - val_shaped.width - gap).max(label_style.size);
        let k = self.next_key("res kv");
        if self.visible(y0, y1) {
            let label_shaped = self.text.shape(label, &label_style, Some(label_w));
            self.b.text(k, Point::new(self.left + indent_px, widget_data::ctx::baseline(y0, row_h, &label_shaped)), &label_shaped, self.ink(ColourRole::TextSecondary));
            let vk = self.next_key("res kv val");
            self.b.text(vk, Point::new(self.left + self.width - val_shaped.width, widget_data::ctx::baseline(y0, row_h, &val_shaped)), &val_shaped, value_colour);
        }
        let mut total_y1 = y1;
        if let Some(note_text) = note {
            let note_w = (self.width - indent_px).max(note_style.size);
            let lines = wrap_lines(note_text, &note_style, note_w, self.text);
            let mut ny = y1;
            let quiet = self.ink(ColourRole::TextTertiary);
            for line in &lines {
                let ny1 = ny + note_style.line_height;
                if self.visible(ny, ny1) {
                    let shaped = self.text.shape(line, &note_style, Some(note_w));
                    let nk = self.next_key("res kv note");
                    self.b.text(nk, Point::new(self.left + indent_px, widget_data::ctx::baseline(ny, note_style.line_height, &shaped)), &shaped, quiet);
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

    fn link_row(&mut self, kind: &str, title: &str, at: usize, focused: bool, indent_px: f32) {
        let start = self.y;
        let colour = self.ink(ColourRole::Accent);
        self.kv_row(kind, title, colour, None, indent_px);
        let rect = Rect::new(self.left + indent_px, start, self.left + self.width, self.y);
        if focused && self.visible(rect.y0, rect.y1) {
            let ring = self.tokens.stroke.get(StrokeRole::Focus);
            let k = self.next_key("res link focus");
            self.b.rect(k, rect, &RectStyle::fill(Color::TRANSPARENT).stroke(ring, self.ink(ColourRole::FocusRing)));
        }
        if let Some(node) = self.nodes.last_mut() {
            node.key = key(Hit::Link(at));
            node.role = egui::accesskit::Role::Link;
            node.actionable = true;
        }
        self.links.push((rect, at));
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

    fn hero(&mut self, art_handle: Option<&str>, short_label: &str, heading: &str, subtitle: &str, meta_lines: &[String]) {
        let tile = self.tokens.space.get(SpaceRole::Xxxl) + self.tokens.space.get(SpaceRole::Lg);
        let gap = self.tokens.space.get(SpaceRole::Md);
        let title_style = self.tokens.type_scale.get(TypeRole::Title);
        let sub_style = self.tokens.type_scale.get(TypeRole::Label);
        let text_left = self.left + tile + gap;
        let text_w = (self.width - tile - gap).max(title_style.size);
        let y0 = self.y;

        let art_rect = Rect::new(self.left, y0, self.left + tile, y0 + tile);
        let size = widget_data::art::pixels(art_rect);
        let art_rect = widget_data::art::snapped(art_rect);
        let found = art_handle.and_then(|handle| self.art.sprite(handle, size));
        if let (None, Some(handle)) = (found, art_handle) {
            self.wants.push((Arc::from(handle), size));
        }
        let sprite = found.filter(|&id| !self.art.placeholder(id));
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
                    Point::new(art_rect.x0 + ((tile - shaped.width) * 0.5).max(0.0), widget_data::ctx::baseline(art_rect.y0, tile, &shaped)),
                    &shaped,
                    self.ink(ColourRole::TextSecondary),
                );
            }
        }

        let mut ty = y0;
        let title_lines = wrap_lines(heading, &title_style, text_w, self.text);
        let tk_first = self.next_key("res hero title");
        for line in &title_lines {
            let ty1 = ty + title_style.line_height;
            if self.visible(ty, ty1) {
                let shaped = self.text.shape(line, &title_style, Some(text_w));
                let lk = self.next_key("res hero tl");
                self.b.text(lk, Point::new(text_left, widget_data::ctx::baseline(ty, title_style.line_height, &shaped)), &shaped, self.ink(ColourRole::TextPrimary));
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
                let ty1 = ty + sub_style.line_height;
                if self.visible(ty, ty1) {
                    let shaped = self.text.shape(&line, &sub_style, Some(text_w));
                    let lk = self.next_key("res hero sub");
                    self.b.text(lk, Point::new(text_left, widget_data::ctx::baseline(ty, sub_style.line_height, &shaped)), &shaped, self.ink(ColourRole::TextSecondary));
                }
                ty = ty1;
            }
        }
        for meta in meta_lines {
            for line in wrap_lines(meta, &sub_style, text_w, self.text) {
                let ty1 = ty + sub_style.line_height;
                if self.visible(ty, ty1) {
                    let shaped = self.text.shape(&line, &sub_style, Some(text_w));
                    let lk = self.next_key("res hero meta");
                    self.b.text(lk, Point::new(text_left, widget_data::ctx::baseline(ty, sub_style.line_height, &shaped)), &shaped, self.ink(ColourRole::TextTertiary));
                }
                ty = ty1;
            }
        }
        if sprite.is_some() {
            let note_style = self.tokens.type_scale.get(TypeRole::Micro);
            let ty1 = ty + note_style.line_height;
            if self.visible(ty, ty1) {
                let shaped = self.text.shape(ARTWORK_NOTE, &note_style, Some(text_w));
                let nk = self.next_key("res hero artnote");
                self.b.text(nk, Point::new(text_left, widget_data::ctx::baseline(ty, note_style.line_height, &shaped)), &shaped, self.ink(ColourRole::TextTertiary));
            }
            ty = ty1;
        }
        self.y = ty.max(art_rect.y1) + self.tokens.space.get(SpaceRole::Sm);
    }
}

fn grant_kind_label(kind: GrantKind) -> &'static str {
    match kind {
        GrantKind::Speed => "Speed Bonus",
        GrantKind::Cost => "Cost Reduction",
    }
}

fn text_state_display(state: &TextState, fallback: &str) -> String {
    match state {
        TextState::Known(s) | TextState::Partial { text: s, .. } => s.clone(),
        TextState::NotRecorded(_) => fallback.to_owned(),
    }
}

fn draw_slot(c: &mut Composer<'_>, detail: &SlotDetail, effects: &Effects, focus: Option<Hit>) {
    let primary = c.ink(ColourRole::TextPrimary);
    let secondary = c.ink(ColourRole::TextSecondary);
    let tertiary = c.ink(ColourRole::TextTertiary);
    let positive = c.ink(ColourRole::TextPositive);
    let negative = c.ink(ColourRole::TextNegative);
    let missing_ink = c.ink(ColourRole::Missing);
    let indent = c.tokens.space.get(SpaceRole::Xl);

    let heading = text_state_display(&detail.name, &format!("Slot {}", detail.slot_index + 1));
    let folder_part = detail.folder_name.as_ref().and_then(TextState::display_text);
    let subtitle = match folder_part {
        Some(f) => format!("{} · Slot {} · {f}", detail.holder_tag, detail.slot_index + 1),
        None => format!("{} · Slot {}", detail.holder_tag, detail.slot_index + 1),
    };
    let mut meta = vec![format!("As of {}", widget_data::date::format_date_time(detail.as_of_hour))];
    if detail.read_hour != detail.as_of_hour {
        meta.push(format!("Last sampled {}", widget_data::date::format_date_time(detail.read_hour)));
    }
    if let Some(started) = detail.started_after_hour {
        meta.push(format!("Started after {}", widget_data::date::format_date_time(started)));
    } else if let Some(first_obs) = detail.first_observed_hour {
        meta.push(format!("First observed {}", widget_data::date::format_date_time(first_obs)));
    }
    c.hero(detail.art_handle.as_deref(), &heading, &heading, &subtitle, &meta);

    c.section("Progress & Estimate");
    let frac = detail.progress_percent_thousandths.map(|pct| (pct as f32) / 100_000.0);
    c.progress_bar(frac, &[]);
    match detail.progress_percent_thousandths {
        Some(pct) => c.kv_row("Progress", &format!("{:.1}%", (pct as f64) / 1000.0), primary, None, 0.0),
        None => c.kv_row("Progress", DASH, missing_ink, None, 0.0),
    }
    match detail.remaining_days {
        Some(days) => {
            let label = if days == 1 { "1 day left".to_owned() } else { format!("{days} days left") };
            let source_note = detail.estimate_source.map(|src| match src {
                EstimateSource::Modifiers => "Computed from recorded speed modifiers",
                EstimateSource::FreshSpeed => "Computed from recorded slot research speed",
            });
            c.kv_row("Remaining", &label, primary, source_note, 0.0);
        }
        None => c.kv_row("Remaining", DASH, missing_ink, None, 0.0),
    }
    match detail.rate_raw {
        Some(rate) => c.kv_row("Daily Rate", &format!("{} / day", format_fixed5(rate, 2)), primary, None, 0.0),
        None => c.kv_row("Daily Rate", DASH, missing_ink, None, 0.0),
    }
    match detail.base_cost_raw {
        Some(cost) => c.kv_row("Base Cost", &format!("{} days", format_fixed5(cost, 1)), primary, None, 0.0),
        None => c.kv_row("Base Cost", DASH, missing_ink, None, 0.0),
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
            c.kv_row("Saved Credit", &format_days_fixed5(credit), primary, detail_note.as_deref(), 0.0);
        }
        None => c.kv_row("Saved Credit", DASH, missing_ink, None, 0.0),
    }

    c.section("Speed Modifiers");
    match &detail.modifiers {
        Ok(mods) => draw_modifier_breakdown(c, mods, detail.penalty_raw, detail.ahead_days, detail.floored, primary, positive, negative, indent),
        Err(_) => c.missing(),
    }

    c.section("Applied Bonuses");
    match &detail.applied_bonuses {
        Ok(list) if list.is_empty() => c.wrapped("No research bonus is applied to this slot.", TypeRole::Label, secondary, 0.0),
        Ok(list) => {
            for bonus in list {
                let title = bonus.name.as_deref().or(bonus.token.as_deref()).unwrap_or("Research Bonus");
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
        Err(_) => c.missing(),
    }

    c.section("Country Research Grants");
    if detail.grants.unavailable.is_some() {
        c.missing();
    } else if detail.grants.grants.is_empty() {
        c.wrapped("No country research grants recorded at this hour.", TypeRole::Label, secondary, 0.0);
    } else {
        for grant in &detail.grants.grants {
            draw_grant(c, grant, primary, positive, tertiary, indent);
        }
    }

    c.section("Technology Effects");
    match effects {
        Ok(shown) => draw_effects(c, shown, focus, primary, secondary),
        Err(_) => c.missing(),
    }
}

fn draw_effects(c: &mut Composer<'_>, shown: &super::projects::Shown, focus: Option<Hit>, primary: Color, secondary: Color) {
    let indent = c.tokens.space.get(SpaceRole::Md);
    for (at, row) in shown.rows.iter().enumerate() {
        if let Some(link) = shown.links.iter().position(|(row_at, _)| *row_at == at) {
            c.link_row(&row.label, &plain(&row.value), link, focus == Some(Hit::Link(link)), indent);
        } else if let widget_data::tooltip::TipValue::Partial { figure, .. } = &row.value {
            c.kv_row(&row.label, figure, secondary, None, indent);
        } else {
            c.wrapped(&row.label, TypeRole::Body, primary, indent);
        }
    }
}

fn plain(value: &widget_data::tooltip::TipValue) -> String {
    match value {
        widget_data::tooltip::TipValue::Text(text) | widget_data::tooltip::TipValue::Figure(text) => text.clone(),
        _ => DASH.to_owned(),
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
    c.kv_row("Total Speed Bonus", &format_signed_percent_fixed5(mods.total_bonus_raw), total_col, None, 0.0);
    let penalty = penalty_raw.unwrap_or(0);
    let days_ahead = ahead_days.unwrap_or(0);
    if penalty != 0 || days_ahead > 0 {
        let note = (days_ahead > 0).then(|| format!("{days_ahead} days ahead of year {}", mods.year));
        c.kv_row("Ahead-of-time Penalty", &format!("-{}", format_percent_fixed5(penalty.abs())), negative, note.as_deref(), 0.0);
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
    c.kv_row("Minimum Speed Floor", &format_percent_fixed5(mods.minimum_speed_raw), primary, floor_note, 0.0);
}

fn draw_grant(c: &mut Composer<'_>, grant: &ResearchGrant, primary: Color, positive: Color, tertiary: Color, indent: f32) {
    let name = grant.name.as_deref().unwrap_or(if grant.token.is_empty() { "Research Grant" } else { grant.token.as_str() });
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

fn draw_doctrine(c: &mut Composer<'_>, detail: &DoctrineTrackDetail) {
    let primary = c.ink(ColourRole::TextPrimary);
    let secondary = c.ink(ColourRole::TextSecondary);
    let positive = c.ink(ColourRole::TextPositive);
    let warning = c.ink(ColourRole::TextWarning);
    let accent = c.ink(ColourRole::AccentInk);
    let missing_ink = c.ink(ColourRole::Missing);

    let heading = match &detail.sub_name {
        Some(state) => text_state_display(state, DASH),
        None => DASH.to_owned(),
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
    let meta = vec![format!("As of {}", widget_data::date::format_date_time(detail.as_of_hour))];
    c.hero(detail.art_handle.as_deref(), &heading, &heading, &ctx_parts.join(" · "), &meta);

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
        (Ok(m), Err(_)) => c.kv_row("Mastery", &format_mastery_fixed5(*m), primary, None, 0.0),
        (Err(_), _) => c.kv_row("Mastery", DASH, missing_ink, None, 0.0),
    }
    match (&detail.unlocked_count, &detail.steps) {
        (Ok(u), Ok(steps)) => c.kv_row("Unlocked Steps", &format!("{u} of {}", steps.len()), primary, None, 0.0),
        (Ok(u), Err(_)) => c.kv_row("Unlocked Steps", &u.to_string(), primary, None, 0.0),
        (Err(_), _) => c.kv_row("Unlocked Steps", DASH, missing_ink, None, 0.0),
    }
    match &detail.remaining_for_next_fixed5 {
        Ok(Some(rem)) => c.kv_row("Next step needs", &format!("{} more mastery", format_mastery_fixed5(*rem)), primary, None, 0.0),
        Ok(None) => c.kv_row("Next Step", "All steps unlocked", positive, None, 0.0),
        Err(_) => c.kv_row("Next Step", DASH, missing_ink, None, 0.0),
    }
    match &detail.effective_daily_fixed5 {
        Ok(eff) => {
            let sign = if *eff > 0 { "+" } else { "" };
            let col = if *eff > 0 { positive } else { primary };
            c.kv_row("Effective Daily Gain", &format!("{sign}{} / day", format_mastery_fixed5(*eff)), col, None, 0.0);
        }
        Err(_) => c.kv_row("Effective Daily Gain", DASH, missing_ink, None, 0.0),
    }
    match &detail.daily_fixed5 {
        Ok(daily) => {
            let sign = if *daily > 0 { "+" } else { "" };
            c.kv_row("Units’ Daily Gain", &format!("{sign}{} / day", format_mastery_fixed5(*daily)), primary, None, 0.0);
        }
        Err(_) => c.kv_row("Units’ Daily Gain", DASH, missing_ink, None, 0.0),
    }
    match &detail.bank_fixed5 {
        Ok(bank) => c.kv_row("Banked Mastery", &format_mastery_fixed5(*bank), primary, None, 0.0),
        Err(_) => c.kv_row("Banked Mastery", DASH, missing_ink, None, 0.0),
    }

    c.section("Mastery Steps");
    match &detail.steps {
        Err(_) => c.missing(),
        Ok(steps) => {
            for step in steps {
                let step_name = text_state_display(&step.name, DASH);
                let label = format!("Step {} · {step_name}", step.ordinal + 1);
                let (status_word, status_col) = match &step.status {
                    StepStatus::Unlocked => ("Unlocked", positive),
                    StepStatus::Next => ("Next", accent),
                    StepStatus::Locked => ("Locked", secondary),
                    StepStatus::Unknown(_) => (DASH, warning),
                };
                let threshold = step.cumulative_fixed5.as_ref().map_or_else(|_| DASH.to_owned(), |at| format_mastery_fixed5(*at));
                c.kv_row(&label, &format!("{status_word} · {threshold}"), status_col, None, 0.0);
            }
        }
    }
    c.section("Rewards");
    c.missing();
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
        Point::new(pad, widget_data::ctx::baseline(0.0, header, &shaped_title)),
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
        Point::new(close.x0 + (close.width() - cross.width) * 0.5, widget_data::ctx::baseline(0.0, header, &cross)),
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
        nodes: &mut nodes,
        body,
        left: pad,
        width: inner_w,
        y: start_y,
        seq: 0,
        links: Vec::new(),
        wants: Vec::new(),
    };

    match &held.data {
        LoadState::Wanted | LoadState::Asked => {
            composer.wrapped(BUSY, TypeRole::Body, ink(ColourRole::TextSecondary), 0.0);
        }
        LoadState::Failed(Missing::Gap { first, last }) => {
            composer.wrapped(&format!("{RECORDING_GAP} · {} – {}", widget_data::date::format_date_time(*first), widget_data::date::format_date_time(*last)), TypeRole::Body, ink(ColourRole::Missing), 0.0);
        }
        LoadState::Failed(Missing::Refused(_)) => composer.missing(),
        LoadState::Ready(Data::Slot(detail, effects)) => draw_slot(&mut composer, detail, effects, held.focus),
        LoadState::Ready(Data::Doctrine(detail)) => draw_doctrine(&mut composer, detail),
    }

    let links = std::mem::take(&mut composer.links);
    let wants = std::mem::take(&mut composer.wants);
    let content = (composer.y - start_y + pad + pad).max(0.0);
    for (rect, at) in links {
        if let Some(rect) = meet(rect, body) {
            hits.push((rect, Hit::Link(at)));
        }
    }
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
    (b.finish(), Laid { hits, nodes, body, content, wants })
}
