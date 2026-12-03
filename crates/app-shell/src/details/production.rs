use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

use app_state::details::{DetailId, Details, Fit};
use dashboard_engine::store::{Read as _, Store};
use game_model::production_detail::{
    CountryProducedSnapshot, FACTORS, LineBreakdownInputs, MEASURES, ProducedAmount, ProducedCount, ProducedDetailView, ProducedMeasure, ProductionLineBreakdown, evaluate_line_breakdown,
    evaluate_produced, format_fixed5_exact, format_ic_fixed5, format_units, sort_produced_models, window_back,
};
use native_production::detail::{line_breakdown, produced};
use scene_marks::{Build, ClipId, Color, Fades, Key, Point, Rect, RectStyle, Scene, SceneBuilder, TextMeasure};
use scene_render::{Layer, Placement, Renderer, WidgetId};
use scene_style::{ChromeStyle, ColourRole, SpaceRole, Tokens, TypeRole, TypeStyle};

use super::{Census, Spec};
use crate::headless::draw::PixelClip;

pub const PRODUCED: &str = native_production::produced_view::DETAIL;
pub const LINE: &str = native_production::lines_view::DETAIL;

pub const PRODUCED_SIZE: (f32, f32) = (460.0, 500.0);
pub const LINE_SIZE: (f32, f32) = (520.0, 540.0);

pub const PRODUCED_SPEC: Spec = Spec { endpoint: PRODUCED, size: PRODUCED_SIZE, fit: Fit::Anchored, pauses: false, facts: false };
pub const LINE_SPEC: Spec = Spec { endpoint: LINE, size: LINE_SIZE, fit: Fit::Anchored, pauses: false, facts: false };

pub const HEADER: f32 = app_state::details::HEADER;
pub const PRODUCED_TITLE: &str = "Equipment produced";
pub const LINE_TITLE: &str = "Production line";
pub const CLOSE: &str = "Close";
pub const RETRY: &str = "Retry";
pub const LOADING_PRODUCED: &str = "Loading produced equipment…";
pub const LOADING_LINE: &str = "Loading production line breakdown…";
pub const NOT_BAKED: &str = "This campaign's production tables have not been built yet.";
pub const NOT_A_TABLE: &str = "The production detail dataset was not read as a table.";

pub fn is_production(endpoint: &str) -> bool {
    matches!(endpoint, PRODUCED | LINE)
}

pub fn title_for(endpoint: &str) -> Option<&'static str> {
    match endpoint {
        PRODUCED => Some(PRODUCED_TITLE),
        LINE => Some(LINE_TITLE),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProducedRead {
    pub now: Option<CountryProducedSnapshot>,
    pub before: Option<CountryProducedSnapshot>,
    pub before_hour: Option<i32>,
}

enum TableRead {
    Table(Arc<dataset::State>),
    Absent,
}

fn read_table(store: &Mutex<Store>, descriptor: &'static dataset::Descriptor, hour: i32) -> Result<TableRead, String> {
    let instance = descriptor.instance(descriptor.defaults());
    let request = dashboard_engine::Request { source: 0, hour, generation: 0, serial: 0, window: None };
    let delivery = store.lock().unwrap_or_else(std::sync::PoisonError::into_inner).read(&instance, &request);
    match delivery.found {
        dashboard_engine::Found::Reading { content: dashboard_engine::Content::Table(state), .. } => Ok(TableRead::Table(state)),
        dashboard_engine::Found::Reading { .. } => Err(NOT_A_TABLE.to_owned()),
        dashboard_engine::Found::Nothing | dashboard_engine::Found::Outside => Ok(TableRead::Absent),
        dashboard_engine::Found::Failed(why) | dashboard_engine::Found::Damaged { why, .. } => Err(why),
    }
}

pub fn read_produced_detail(store: &Mutex<Store>, subject: &str, hour: i32, measure: ProducedMeasure, from_hour: Option<i32>) -> Result<ProducedRead, String> {
    let state_now = match read_table(store, &produced::PRODUCED_MODELS, hour)? {
        TableRead::Table(state) => state,
        TableRead::Absent => return Err(NOT_BAKED.to_owned()),
    };
    let now = produced::read_country_snapshot(&state_now, subject, hour, false)?;
    let before_hour = if measure == ProducedMeasure::Total { from_hour } else { window_back(measure, hour) };
    let before = match before_hour {
        Some(prev) => match read_table(store, &produced::PRODUCED_MODELS, prev)? {
            TableRead::Table(state_prev) => produced::read_country_snapshot(&state_prev, subject, prev, true)?,
            TableRead::Absent => None,
        },
        None => None,
    };
    Ok(ProducedRead { now, before, before_hour })
}

pub fn read_line_detail(store: &Mutex<Store>, subject: &str, hour: i32) -> Result<LineBreakdownInputs, String> {
    let state = match read_table(store, &line_breakdown::LINE_BREAKDOWN, hour)? {
        TableRead::Table(state) => state,
        TableRead::Absent => return Err(NOT_BAKED.to_owned()),
    };
    line_breakdown::read_line_breakdown_inputs(&state, subject, hour)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hit {
    Title,
    Close,
    Body,
    Count(ProducedCount),
    Measure(ProducedMeasure),
    ToggleRefits,
    Factor(usize),
    Retry,
    Row(usize),
}

pub fn key(hit: Hit) -> Key {
    match hit {
        Hit::Title => Key::of("prod detail title"),
        Hit::Close => Key::of("prod detail close"),
        Hit::Body => Key::of("prod detail body"),
        Hit::Count(count) => Key::of(("prod detail count", count as u8)),
        Hit::Measure(measure) => Key::of(("prod detail measure", measure as u8)),
        Hit::ToggleRefits => Key::of("prod detail refits"),
        Hit::Factor(idx) => Key::of(("prod detail factor", idx)),
        Hit::Retry => Key::of("prod detail retry"),
        Hit::Row(idx) => Key::of(("prod detail row", idx)),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wanted {
    Produced { id: DetailId, seq: u64, subject: String, hour: i32, measure: ProducedMeasure, from_hour: Option<i32> },
    Line { id: DetailId, seq: u64, subject: String, hour: i32 },
}

enum Load<T> {
    Loading { seq: u64 },
    Ready { seq: u64, data: T },
    Error { seq: u64, message: String },
}

impl<T> Load<T> {
    fn seq(&self) -> u64 {
        match self {
            Self::Loading { seq } | Self::Ready { seq, .. } | Self::Error { seq, .. } => *seq,
        }
    }

    fn tag(&self) -> u8 {
        match self {
            Self::Loading { .. } => 0,
            Self::Ready { .. } => 1,
            Self::Error { .. } => 2,
        }
    }
}

enum Kind {
    Produced {
        count: ProducedCount,
        measure: ProducedMeasure,
        refits: bool,
        from_hour: Option<i32>,
        state: Load<ProducedRead>,
    },
    Line {
        factor: usize,
        state: Load<LineBreakdownInputs>,
    },
}

struct Laid {
    build: Build,
    hits: Vec<(Rect, Hit)>,
    nodes: Vec<crate::access::Node>,
    focus_order: Vec<Hit>,
    body: Rect,
    content: f32,
    rows: usize,
}

struct Held {
    subject: String,
    hour: i32,
    kind: Kind,
    needs_read: bool,
    scroll: f32,
    focus: Option<Hit>,
    widget: Option<WidgetId>,
    scene: Scene,
    rect: Rect,
    laid: Option<Laid>,
    drawn: Option<u64>,
    state_rev: u64,
}

impl Held {
    fn new(endpoint: &str, subject: String, hour: i32, seq: u64) -> Self {
        let kind = if endpoint == LINE {
            Kind::Line { factor: 0, state: Load::Loading { seq } }
        } else {
            Kind::Produced { count: ProducedCount::Ic, measure: ProducedMeasure::Total, refits: false, from_hour: None, state: Load::Loading { seq } }
        };
        Self {
            subject,
            hour,
            kind,
            needs_read: false,
            scroll: 0.0,
            focus: None,
            widget: None,
            scene: Scene::new(),
            rect: Rect::new(0.0, 0.0, 0.0, 0.0),
            laid: None,
            drawn: None,
            state_rev: 1,
        }
    }

    fn bump(&mut self) {
        self.state_rev = self.state_rev.wrapping_add(1);
    }

    fn stamp(&self, title: &str, size: (f32, f32), revision: u64) -> u64 {
        let mut h = DefaultHasher::new();
        title.hash(&mut h);
        size.0.to_bits().hash(&mut h);
        size.1.to_bits().hash(&mut h);
        self.scroll.to_bits().hash(&mut h);
        self.focus.hash(&mut h);
        revision.hash(&mut h);
        self.state_rev.hash(&mut h);
        match &self.kind {
            Kind::Produced { count, measure, refits, from_hour, state } => {
                0_u8.hash(&mut h);
                count.hash(&mut h);
                measure.hash(&mut h);
                refits.hash(&mut h);
                from_hour.hash(&mut h);
                state.seq().hash(&mut h);
                state.tag().hash(&mut h);
            }
            Kind::Line { factor, state } => {
                1_u8.hash(&mut h);
                factor.hash(&mut h);
                state.seq().hash(&mut h);
                state.tag().hash(&mut h);
            }
        }
        h.finish()
    }
}

#[derive(Default)]
pub struct ProductionDetails {
    held: BTreeMap<DetailId, Held>,
    viewport: Option<Rect>,
    next_seq: u64,
}

fn meet(a: Rect, b: Rect) -> Option<Rect> {
    let cut = Rect::new(a.x0.max(b.x0), a.y0.max(b.y0), a.x1.min(b.x1), a.y1.min(b.y1));
    (cut.x1 > cut.x0 && cut.y1 > cut.y0).then_some(cut)
}

fn clip_of(rect: Rect, size: [u32; 2]) -> Option<PixelClip> {
    let x0 = rect.x0.max(0.0) as u32;
    let y0 = rect.y0.max(0.0) as u32;
    let x1 = (rect.x1.max(0.0) as u32).min(size[0]);
    let y1 = (rect.y1.max(0.0) as u32).min(size[1]);
    (x1 > x0 && y1 > y0).then_some(PixelClip { x: x0, y: y0, width: x1 - x0, height: y1 - y0 })
}

impl ProductionDetails {
    fn take_seq(&mut self) -> u64 {
        self.next_seq = self.next_seq.wrapping_add(1);
        self.next_seq
    }

    pub fn has(&self, id: DetailId) -> bool {
        self.held.contains_key(&id)
    }

    pub fn forget(&mut self) {
        for held in self.held.values_mut() {
            held.widget = None;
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

    pub fn follow(&mut self, details: &Details, renderer: &mut Renderer) -> Vec<Wanted> {
        let open: Vec<DetailId> = details.windows().iter().filter(|w| is_production(&w.endpoint)).map(|w| w.id).collect();
        let gone: Vec<DetailId> = self.held.keys().filter(|id| !open.contains(id)).copied().collect();
        for id in gone {
            if let Some(held) = self.held.remove(&id)
                && let Some(widget) = held.widget
            {
                let _ = renderer.remove_widget(widget);
            }
        }
        let mut wanted = Vec::new();
        for window in details.windows().iter().filter(|w| is_production(&w.endpoint)) {
            if !self.held.contains_key(&window.id) {
                let seq = self.take_seq();
                let held = Held::new(&window.endpoint, window.subject.clone(), window.hour, seq);
                let ask = match &held.kind {
                    Kind::Produced { measure, from_hour, .. } => {
                        Wanted::Produced { id: window.id, seq, subject: window.subject.clone(), hour: window.hour, measure: *measure, from_hour: *from_hour }
                    }
                    Kind::Line { .. } => Wanted::Line { id: window.id, seq, subject: window.subject.clone(), hour: window.hour },
                };
                self.held.insert(window.id, held);
                wanted.push(ask);
            } else if self.held.get(&window.id).is_some_and(|h| h.needs_read) {
                let seq = self.take_seq();
                if let Some(held) = self.held.get_mut(&window.id) {
                    held.needs_read = false;
                    held.bump();
                    let ask = match &mut held.kind {
                        Kind::Produced { measure, from_hour, state, .. } => {
                            *state = Load::Loading { seq };
                            Wanted::Produced { id: window.id, seq, subject: held.subject.clone(), hour: held.hour, measure: *measure, from_hour: *from_hour }
                        }
                        Kind::Line { state, .. } => {
                            *state = Load::Loading { seq };
                            Wanted::Line { id: window.id, seq, subject: held.subject.clone(), hour: held.hour }
                        }
                    };
                    wanted.push(ask);
                }
            }
        }
        wanted
    }

    pub fn deliver_produced(&mut self, id: DetailId, seq: u64, result: Result<ProducedRead, String>) {
        let Some(held) = self.held.get_mut(&id) else { return };
        let Kind::Produced { state, .. } = &mut held.kind else { return };
        if state.seq() != seq {
            return;
        }
        *state = match result {
            Ok(data) => Load::Ready { seq, data },
            Err(message) => Load::Error { seq, message },
        };
        held.scroll = 0.0;
        held.bump();
    }

    pub fn deliver_line(&mut self, id: DetailId, seq: u64, result: Result<LineBreakdownInputs, String>) {
        let Some(held) = self.held.get_mut(&id) else { return };
        let Kind::Line { state, .. } = &mut held.kind else { return };
        if state.seq() != seq {
            return;
        }
        *state = match result {
            Ok(data) => Load::Ready { seq, data },
            Err(message) => Load::Error { seq, message },
        };
        held.scroll = 0.0;
        held.bump();
    }

    pub fn set_range(&mut self, id: DetailId, range_from: Option<i32>) -> bool {
        let Some(held) = self.held.get_mut(&id) else { return false };
        let Kind::Produced { measure, from_hour, .. } = &mut held.kind else { return false };
        if *from_hour == range_from && *measure == ProducedMeasure::Total {
            return false;
        }
        *measure = ProducedMeasure::Total;
        *from_hour = range_from;
        held.needs_read = true;
        held.scroll = 0.0;
        held.bump();
        true
    }

    pub fn press(&mut self, id: DetailId, hit: Hit) -> bool {
        let Some(held) = self.held.get_mut(&id) else { return false };
        match hit {
            Hit::Count(next) => {
                let Kind::Produced { count, .. } = &mut held.kind else { return false };
                held.focus = Some(hit);
                if *count != next {
                    *count = next;
                    held.scroll = 0.0;
                    held.bump();
                }
                true
            }
            Hit::Measure(next) => {
                let Kind::Produced { measure, from_hour, .. } = &mut held.kind else { return false };
                held.focus = Some(hit);
                if *measure != next || from_hour.is_some() {
                    *measure = next;
                    *from_hour = None;
                    held.needs_read = true;
                    held.scroll = 0.0;
                    held.bump();
                }
                true
            }
            Hit::ToggleRefits => {
                let Kind::Produced { refits, .. } = &mut held.kind else { return false };
                held.focus = Some(hit);
                *refits = !*refits;
                held.scroll = 0.0;
                held.bump();
                true
            }
            Hit::Factor(idx) => {
                let Kind::Line { factor, .. } = &mut held.kind else { return false };
                if idx >= FACTORS.len() {
                    return false;
                }
                held.focus = Some(hit);
                if *factor != idx {
                    *factor = idx;
                    held.scroll = 0.0;
                    held.bump();
                }
                true
            }
            Hit::Retry => {
                held.focus = Some(hit);
                held.needs_read = true;
                held.bump();
                true
            }
            Hit::Row(_) => {
                held.focus = Some(hit);
                held.bump();
                true
            }
            Hit::Title | Hit::Close | Hit::Body => false,
        }
    }

    pub fn scroll_by(&mut self, id: DetailId, by: f32) -> bool {
        let Some(held) = self.held.get_mut(&id) else { return false };
        let max_scroll = held.laid.as_ref().map_or(0.0, |l| (l.content - l.body.height()).max(0.0));
        let next = (held.scroll + by).clamp(0.0, max_scroll);
        if (next - held.scroll).abs() > f32::EPSILON {
            held.scroll = next;
            held.bump();
            true
        } else {
            false
        }
    }

    pub fn scroll_to(&mut self, id: DetailId, to: f32) {
        let Some(held) = self.held.get_mut(&id) else { return };
        let max_scroll = held.laid.as_ref().map_or(0.0, |l| (l.content - l.body.height()).max(0.0));
        held.scroll = to.clamp(0.0, max_scroll);
        held.bump();
    }

    pub fn focused(&self, id: DetailId) -> Option<Hit> {
        self.held.get(&id).and_then(|h| h.focus)
    }

    pub fn focus_next(&mut self, id: DetailId, backward: bool) -> bool {
        let Some(held) = self.held.get_mut(&id) else { return false };
        let Some(laid) = &held.laid else { return false };
        if laid.focus_order.is_empty() {
            return false;
        }
        let next = match held.focus.and_then(|cur| laid.focus_order.iter().position(|h| *h == cur)) {
            None if backward => Some(*laid.focus_order.last().unwrap()),
            None => Some(laid.focus_order[0]),
            Some(pos) if backward && pos == 0 => None,
            Some(pos) if backward => Some(laid.focus_order[pos - 1]),
            Some(pos) if pos + 1 < laid.focus_order.len() => Some(laid.focus_order[pos + 1]),
            Some(_) => None,
        };
        held.focus = next;
        held.bump();
        next.is_some()
    }

    pub fn step_row(&mut self, id: DetailId, delta: isize, line_height: f32) -> bool {
        let Some(held) = self.held.get_mut(&id) else { return false };
        let rows = held.laid.as_ref().map_or(0, |l| l.rows);
        if rows == 0 {
            return false;
        }
        let target = match held.focus {
            Some(Hit::Row(cur)) => {
                if delta < 0 {
                    cur.saturating_sub(delta.unsigned_abs())
                } else {
                    (cur + delta as usize).min(rows - 1)
                }
            }
            _ if delta < 0 => rows - 1,
            _ => 0,
        };
        held.focus = Some(Hit::Row(target));
        let max_scroll = held.laid.as_ref().map_or(0.0, |l| (l.content - l.body.height()).max(0.0));
        held.scroll = ((target as f32 - 1.0).max(0.0) * line_height).clamp(0.0, max_scroll);
        held.bump();
        true
    }

    #[expect(clippy::too_many_arguments, reason = "matches details::Host::sync with shared chrome tokens and text measure")]
    pub fn sync(
        &mut self,
        details: &Details,
        viewport: Rect,
        renderer: &mut Renderer,
        tokens: &Tokens,
        chrome: &ChromeStyle,
        text: &dyn TextMeasure,
        ppp: f32,
        revision: u64,
    ) -> Result<(), String> {
        self.viewport = Some(viewport);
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
            let size = (rect.width(), rect.height());
            let stamp = held.stamp(&window.title, size, revision);
            if held.drawn != Some(stamp) {
                let laid = lay_window(&window.title, held, size, ppp, tokens, chrome, text);
                let max_scroll = (laid.content - laid.body.height()).max(0.0);
                if held.scroll > max_scroll {
                    held.scroll = max_scroll;
                    let clamped = lay_window(&window.title, held, size, ppp, tokens, chrome, text);
                    held.scene.reconcile(clamped.build.clone(), Fades::NONE);
                    renderer.apply(widget, &held.scene.patch()).map_err(|why| why.to_string())?;
                    held.laid = Some(clamped);
                    held.drawn = Some(held.stamp(&window.title, size, revision));
                } else {
                    held.scene.reconcile(laid.build.clone(), Fades::NONE);
                    renderer.apply(widget, &held.scene.patch()).map_err(|why| why.to_string())?;
                    held.laid = Some(laid);
                    held.drawn = Some(stamp);
                }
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
                let visible = self.viewport.map_or(Some(held.rect), |view| meet(held.rect, view))?;
                clip_of(visible, size).map(|clip| (window.id, widget, clip))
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
            let hit = held
                .laid
                .as_ref()
                .and_then(|laid| laid.hits.iter().rev().find(|(hit, _)| local[0] >= hit.x0 && local[0] < hit.x1 && local[1] >= hit.y0 && local[1] < hit.y1).map(|(_, hit)| *hit));
            Some((index, window.id, hit.unwrap_or(Hit::Body)))
        })
    }

    pub fn hit_of(&self, id: DetailId, target: Key) -> Option<Hit> {
        let laid = self.held.get(&id)?.laid.as_ref()?;
        laid.hits.iter().find(|(_, hit)| key(*hit) == target).map(|(_, hit)| *hit)
    }

    pub fn access(&self, details: &Details, ppp: f32) -> Vec<crate::access::Window> {
        details
            .windows()
            .iter()
            .filter_map(|window| {
                let held = self.held.get(&window.id)?;
                let laid = held.laid.as_ref()?;
                let rect = egui::Rect::from_min_max(egui::pos2(held.rect.x0 / ppp, held.rect.y0 / ppp), egui::pos2(held.rect.x1 / ppp, held.rect.y1 / ppp));
                let title = resolved_title(&window.title, held);
                let nodes = laid
                    .nodes
                    .iter()
                    .filter(|node| node.bounds.y1 <= laid.body.y0 || (node.bounds.y1 > laid.body.y0 && node.bounds.y0 < laid.body.y1))
                    .map(|node| crate::access::Node { key: node.key, parent: None, role: node.role, actionable: node.actionable, name: node.name.clone(), value: node.value.clone(), bounds: node.bounds })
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

fn resolved_title(fallback: &str, held: &Held) -> String {
    match &held.kind {
        Kind::Produced { state: Load::Ready { data, .. }, .. } => match data.now.as_ref().and_then(|s| s.country_name.as_deref()) {
            Some(country) => format!("{PRODUCED_TITLE} — {country}"),
            None => fallback.to_owned(),
        },
        Kind::Line { state: Load::Ready { data, .. }, .. } => data.line_name.clone().unwrap_or_else(|| fallback.to_owned()),
        _ => fallback.to_owned(),
    }
}

fn wrap_lines(input: &str, style: &TypeStyle, max_width: f32, text: &dyn TextMeasure) -> Vec<String> {
    if max_width <= 0.0 || input.is_empty() {
        return vec![input.to_owned()];
    }
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in input.split_whitespace() {
        if current.is_empty() {
            current.push_str(word);
            continue;
        }
        let mut candidate = String::with_capacity(current.len() + 1 + word.len());
        candidate.push_str(&current);
        candidate.push(' ');
        candidate.push_str(word);
        if text.width(&candidate, style) <= max_width {
            current = candidate;
        } else {
            lines.push(current);
            current = word.to_owned();
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

fn format_produced_amount(amount: ProducedAmount, count: ProducedCount) -> (String, Option<&'static str>, bool) {
    match amount.value {
        Some(v) => match count {
            ProducedCount::Ic => (format!("{} IC", format_ic_fixed5(v)), None, false),
            ProducedCount::Units => (format_units(v), None, false),
        },
        None => (widget_core::format::NOT_RECORDED_LABEL.to_owned(), amount.reason.map(|r| r.reason_text()), true),
    }
}

#[expect(clippy::too_many_arguments, reason = "draws one selectable chip with focus ring, hit rect and accessibility node")]
fn draw_chip(
    b: &mut SceneBuilder,
    rect: Rect,
    label: &str,
    spoken: &str,
    hit: Hit,
    selected: bool,
    focused: bool,
    tokens: &Tokens,
    chrome: &ChromeStyle,
    text: &dyn TextMeasure,
    hits: &mut Vec<(Rect, Hit)>,
    nodes: &mut Vec<crate::access::Node>,
    focus_order: &mut Vec<Hit>,
) {
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let radius = tokens.radii.get(chrome.chip_radius);
    let fill = ink(if selected { ColourRole::FillControlSelected } else { ColourRole::FillControl });
    let mut style = RectStyle::fill(fill).radius(radius);
    if focused {
        style = style.stroke(chrome.focus_stroke, ink(ColourRole::FocusRing));
    } else if selected {
        style = style.stroke(chrome.control_stroke, ink(ColourRole::Accent));
    } else {
        style = style.stroke(chrome.control_stroke, ink(ColourRole::Hairline));
    }
    b.rect(Key::of(("prod chip bg", key(hit).0)), rect, &style);
    let font = tokens.type_scale.get(chrome.tab_font);
    let shaped = text.shape(label, &font, Some((rect.width() - chrome.tab_pad_x).max(0.0)));
    let text_ink = ink(if selected { ColourRole::TextPrimary } else { ColourRole::TextSecondary });
    let x = rect.x0 + (rect.width() - shaped.width) * 0.5;
    b.text(key(hit), Point::new(x, widget_core::ctx::baseline(rect.y0, rect.height(), &shaped)), &shaped, text_ink);
    hits.push((rect, hit));
    focus_order.push(hit);
    nodes.push(crate::access::Node {
        key: key(hit),
        parent: None,
        role: egui::accesskit::Role::Button,
        actionable: true,
        name: spoken.to_owned(),
        value: Some(if selected { "Selected".to_owned() } else { "Unselected".to_owned() }),
        bounds: rect,
    });
}

fn lay_window(fallback_title: &str, held: &Held, size: (f32, f32), ppp: f32, tokens: &Tokens, chrome: &ChromeStyle, text: &dyn TextMeasure) -> Laid {
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let (w, h) = size;
    let header = HEADER * ppp;
    let pad = tokens.space.get(SpaceRole::Sm);
    let gap = tokens.space.get(SpaceRole::Xs);
    let panel_radius = tokens.radii.get(chrome.overlay_radius);
    let title = resolved_title(fallback_title, held);

    let mut b = SceneBuilder::new();
    let frame = Rect::new(0.0, 0.0, w, h);
    b.rect(Key::of("prod panel"), frame, &RectStyle::fill(ink(ColourRole::GlassPanelFlat)).radius(panel_radius).stroke(chrome.control_stroke.max(1.0), ink(ColourRole::HairlineStrong)));
    b.rect(Key::of("prod header"), Rect::new(0.0, 0.0, w, header), &RectStyle::fill(ink(ColourRole::FillControl)).radius(panel_radius));

    let close = Rect::new(w - header, 0.0, w, header);
    let title_style = tokens.type_scale.get(TypeRole::BodyStrong);
    let shaped_title = text.shape(&title, &title_style, Some((close.x0 - pad - pad).max(0.0)));
    b.text(key(Hit::Title), Point::new(pad, widget_core::ctx::baseline(0.0, header, &shaped_title)), &shaped_title, ink(ColourRole::TextPrimary));

    if held.focus == Some(Hit::Close) {
        b.rect(Key::of("prod close focus"), close, &RectStyle::fill(ink(ColourRole::FillControlHover)).stroke(chrome.focus_stroke, ink(ColourRole::FocusRing)));
    }
    let cross = text.shape("×", &title_style, None);
    b.text(key(Hit::Close), Point::new(close.x0 + (close.width() - cross.width) * 0.5, widget_core::ctx::baseline(0.0, header, &cross)), &cross, ink(ColourRole::TextSecondary));

    let date_text = widget_core::date::format_date_time(held.hour);
    let mut hits = vec![(close, Hit::Close), (Rect::new(0.0, 0.0, close.x0, header), Hit::Title)];
    let mut focus_order = vec![Hit::Close];
    let mut nodes = vec![
        crate::access::Node { key: key(Hit::Title), parent: None, role: egui::accesskit::Role::Label, actionable: false, name: title, value: Some(date_text.clone()), bounds: Rect::new(0.0, 0.0, close.x0, header) },
        crate::access::Node { key: key(Hit::Close), parent: None, role: egui::accesskit::Role::Button, actionable: true, name: CLOSE.to_owned(), value: None, bounds: close },
    ];

    let mut top = header + gap;
    let label_style = tokens.type_scale.get(TypeRole::Label);
    let meta_h = chrome.tab_height;
    let meta_line = match &held.kind {
        Kind::Produced { measure, from_hour, .. } => {
            let period = match (*measure, from_hour) {
                (ProducedMeasure::Total, Some(start)) => format!("From {}", widget_core::date::format_date_time(*start)),
                _ => MEASURES.iter().find(|(m, _, _)| m == measure).map_or("Since recording start", |(_, full, _)| *full).to_owned(),
            };
            format!("{date_text} · {period}")
        }
        Kind::Line { state, .. } => match state {
            Load::Ready { data, .. } => match &data.organisation {
                Some(org) => format!("{date_text} · {} · Line #{} · {org}", data.country_tag, data.handle),
                None => format!("{date_text} · {} · Line #{}", data.country_tag, data.handle),
            },
            _ => date_text.clone(),
        },
    };
    let shaped_meta = text.shape(&meta_line, &label_style, Some((w - pad - pad).max(0.0)));
    b.text(Key::of("prod meta"), Point::new(pad, widget_core::ctx::baseline(top, meta_h, &shaped_meta)), &shaped_meta, ink(ColourRole::TextSecondary));
    top += meta_h + gap;

    let tab_font = tokens.type_scale.get(chrome.tab_font);
    let chip_h = chrome.tab_height;
    let chip_gap = tokens.space.get(SpaceRole::Xs);
    match &held.kind {
        Kind::Produced { count, measure, refits, .. } => {
            let mut x = pad;
            for (choice, label) in [(ProducedCount::Ic, "Factory IC"), (ProducedCount::Units, "Units")] {
                let cw = text.width(label, &tab_font) + chrome.tab_pad_x + chrome.tab_pad_x;
                let rect = Rect::new(x, top, (x + cw).min(w - pad), top + chip_h);
                let hit = Hit::Count(choice);
                draw_chip(&mut b, rect, label, label, hit, *count == choice, held.focus == Some(hit), tokens, chrome, text, &mut hits, &mut nodes, &mut focus_order);
                x = rect.x1 + chip_gap;
            }
            let refit_label = if *refits { "Refits: On" } else { "Refits: Off" };
            let rw = text.width(refit_label, &tab_font) + chrome.tab_pad_x + chrome.tab_pad_x;
            let refit_rect = Rect::new((w - pad - rw).max(x + chip_gap), top, w - pad, top + chip_h);
            draw_chip(
                &mut b,
                refit_rect,
                refit_label,
                "Include refit output",
                Hit::ToggleRefits,
                *refits,
                held.focus == Some(Hit::ToggleRefits),
                tokens,
                chrome,
                text,
                &mut hits,
                &mut nodes,
                &mut focus_order,
            );
            top += chip_h + chip_gap;

            let mut mx = pad;
            for &(m, full, short) in MEASURES {
                let mw = text.width(short, &tab_font) + chrome.tab_pad_x + chrome.tab_pad_x;
                let rect = Rect::new(mx, top, (mx + mw).min(w - pad), top + chip_h);
                let hit = Hit::Measure(m);
                draw_chip(&mut b, rect, short, full, hit, *measure == m, held.focus == Some(hit), tokens, chrome, text, &mut hits, &mut nodes, &mut focus_order);
                mx = rect.x1 + chip_gap;
            }
            top += chip_h + gap;
        }
        Kind::Line { factor, .. } => {
            let mut cx = pad;
            let right = w - pad;
            for (idx, &(_, full, short)) in FACTORS.iter().enumerate() {
                let cw = text.width(short, &tab_font) + chrome.tab_pad_x + chrome.tab_pad_x;
                if cx > pad && cx + cw > right {
                    cx = pad;
                    top += chip_h + chip_gap;
                }
                let rect = Rect::new(cx, top, (cx + cw).min(right), top + chip_h);
                let hit = Hit::Factor(idx);
                draw_chip(&mut b, rect, short, full, hit, *factor == idx, held.focus == Some(hit), tokens, chrome, text, &mut hits, &mut nodes, &mut focus_order);
                cx = rect.x1 + chip_gap;
            }
            top += chip_h + gap;
        }
    }

    b.rect(Key::of("prod controls divider"), Rect::new(pad, top, w - pad, top + chrome.control_stroke.max(1.0)), &RectStyle::fill(ink(ColourRole::Hairline)));
    top += gap;

    let body = Rect::new(0.0, top, w, (h - pad).max(top));
    hits.push((body, Hit::Body));
    let clip = b.clip(body);
    b.set_clip(clip);

    let (content, rows) = match &held.kind {
        Kind::Produced { count, measure, refits, from_hour, state } => match state {
            Load::Loading { .. } => lay_message(&mut b, body, held.scroll, LOADING_PRODUCED, ColourRole::TextSecondary, false, held.focus, tokens, chrome, text, &mut hits, &mut nodes, &mut focus_order),
            Load::Error { message, .. } => lay_message(&mut b, body, held.scroll, message, ColourRole::TextWarning, true, held.focus, tokens, chrome, text, &mut hits, &mut nodes, &mut focus_order),
            Load::Ready { data, .. } => match &data.now {
                None => {
                    let msg = format!("Production was not recorded for this country at {date_text}.");
                    lay_message(&mut b, body, held.scroll, &msg, ColourRole::TextSecondary, false, held.focus, tokens, chrome, text, &mut hits, &mut nodes, &mut focus_order)
                }
                Some(snap) => {
                    let mut view = evaluate_produced(snap, data.before.as_ref(), *measure, *refits, *from_hour);
                    sort_produced_models(&mut view.models, *count);
                    lay_produced_body(&mut b, body, held.scroll, &view, *count, &date_text, held.focus, tokens, chrome, text, &mut hits, &mut nodes, &mut focus_order)
                }
            },
        },
        Kind::Line { factor, state } => match state {
            Load::Loading { .. } => lay_message(&mut b, body, held.scroll, LOADING_LINE, ColourRole::TextSecondary, false, held.focus, tokens, chrome, text, &mut hits, &mut nodes, &mut focus_order),
            Load::Error { message, .. } => lay_message(&mut b, body, held.scroll, message, ColourRole::TextWarning, true, held.focus, tokens, chrome, text, &mut hits, &mut nodes, &mut focus_order),
            Load::Ready { data, .. } => {
                let factor_id = FACTORS.get(*factor).map_or("efficiency", |(id, _, _)| *id);
                let reply = evaluate_line_breakdown(data, factor_id);
                lay_line_body(&mut b, body, held.scroll, &reply, held.focus, tokens, chrome, text, &mut hits, &mut nodes, &mut focus_order)
            }
        },
    };

    b.set_clip(ClipId::WIDGET);
    Laid { build: b.finish(), hits, nodes, focus_order, body, content, rows }
}

#[expect(clippy::too_many_arguments, reason = "shared body state painter for loading, empty and retryable error states")]
fn lay_message(
    b: &mut SceneBuilder,
    body: Rect,
    scroll: f32,
    message: &str,
    tone: ColourRole,
    retry: bool,
    focused: Option<Hit>,
    tokens: &Tokens,
    chrome: &ChromeStyle,
    text: &dyn TextMeasure,
    hits: &mut Vec<(Rect, Hit)>,
    nodes: &mut Vec<crate::access::Node>,
    focus_order: &mut Vec<Hit>,
) -> (f32, usize) {
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let pad = tokens.space.get(SpaceRole::Sm);
    let gap = tokens.space.get(SpaceRole::Sm);
    let style = tokens.type_scale.get(TypeRole::Body);
    let line_h = chrome.row_height;
    let lines = wrap_lines(message, &style, (body.width() - pad - pad).max(0.0), text);
    let mut y = body.y0 + pad - scroll;
    for (idx, line) in lines.iter().enumerate() {
        let shaped = text.shape(line, &style, Some((body.width() - pad - pad).max(0.0)));
        if y + line_h > body.y0 && y < body.y1 {
            b.text(Key::of(("prod msg", idx)), Point::new(pad, widget_core::ctx::baseline(y, line_h, &shaped)), &shaped, ink(tone));
        }
        y += line_h;
    }
    nodes.push(crate::access::Node {
        key: Key::of("prod message"),
        parent: None,
        role: egui::accesskit::Role::Label,
        actionable: false,
        name: message.to_owned(),
        value: None,
        bounds: Rect::new(pad, body.y0 + pad - scroll, body.width() - pad, y),
    });
    if retry {
        y += gap;
        let btn_font = tokens.type_scale.get(chrome.button_font);
        let bw = text.width(RETRY, &btn_font) + chrome.button_pad_x + chrome.button_pad_x;
        let rect = Rect::new(pad, y, (pad + bw).min(body.width() - pad), y + chrome.button_small_height);
        draw_chip(b, rect, RETRY, RETRY, Hit::Retry, false, focused == Some(Hit::Retry), tokens, chrome, text, hits, nodes, focus_order);
        y = rect.y1 + pad;
    } else {
        y += pad;
    }
    ((y - (body.y0 - scroll)).max(0.0), 0)
}

#[expect(clippy::too_many_arguments, reason = "renders window #12 produced-models rows with viewport culling and exact amounts")]
fn lay_produced_body(
    b: &mut SceneBuilder,
    body: Rect,
    scroll: f32,
    view: &ProducedDetailView,
    count: ProducedCount,
    date_text: &str,
    focused: Option<Hit>,
    tokens: &Tokens,
    chrome: &ChromeStyle,
    text: &dyn TextMeasure,
    hits: &mut Vec<(Rect, Hit)>,
    nodes: &mut Vec<crate::access::Node>,
    focus_order: &mut Vec<Hit>,
) -> (f32, usize) {
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let pad = tokens.space.get(SpaceRole::Sm);
    let gap = tokens.space.get(SpaceRole::Xs);
    let w = body.width();
    let row_h = chrome.row_height;
    let body_style = tokens.type_scale.get(TypeRole::Body);
    let strong_style = tokens.type_scale.get(TypeRole::BodyStrong);
    let fig_style = tokens.type_scale.get(TypeRole::Figure);
    let quiet_style = tokens.type_scale.get(TypeRole::Label);
    let transparent = Color::TRANSPARENT;

    if !view.recorded {
        let msg = format!("Production was not recorded for this country at {date_text}.");
        return lay_message(b, body, scroll, &msg, ColourRole::TextSecondary, false, focused, tokens, chrome, text, hits, nodes, focus_order);
    }

    let mut y = body.y0 - scroll;

    if view.partial_interval {
        let notice = match view.observation {
            Some(obs) => format!("Partial window: observation began at {}.", widget_core::date::format_date_time(obs)),
            None => "Partial window: observation began inside this period.".to_owned(),
        };
        let lines = wrap_lines(&notice, &quiet_style, (w - pad - pad).max(0.0), text);
        let box_h = lines.len() as f32 * chrome.tab_height + gap;
        if y + box_h > body.y0 && y < body.y1 {
            let mut ly = y + gap * 0.5;
            for (idx, line) in lines.iter().enumerate() {
                let shaped = text.shape(line, &quiet_style, Some((w - pad - pad).max(0.0)));
                b.text(Key::of(("prod partial", idx)), Point::new(pad, widget_core::ctx::baseline(ly, chrome.tab_height, &shaped)), &shaped, ink(ColourRole::TextWarning));
                ly += chrome.tab_height;
            }
        }
        y += box_h;
    }

    let total_amount = match count {
        ProducedCount::Ic => view.ic_total,
        ProducedCount::Units => view.units_total,
    };
    let (total_text, total_reason, total_missing) = format_produced_amount(total_amount, count);
    let total_h = if total_reason.is_some() { row_h + chrome.tab_height } else { row_h };
    if y + total_h > body.y0 && y < body.y1 {
        let shaped_val = text.shape(&total_text, &fig_style, None);
        let val_ink = ink(if total_missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary });
        b.text(Key::of("prod total val"), Point::new(w - pad - shaped_val.width, widget_core::ctx::baseline(y, row_h, &shaped_val)), &shaped_val, val_ink);
        let shaped_lbl = text.shape("Total", &strong_style, Some((w - pad - pad - pad - shaped_val.width).max(0.0)));
        b.text(Key::of("prod total lbl"), Point::new(pad, widget_core::ctx::baseline(y, row_h, &shaped_lbl)), &shaped_lbl, ink(ColourRole::TextPrimary));
        if let Some(why) = total_reason {
            let shaped_why = text.shape(why, &quiet_style, Some((w - pad - pad).max(0.0)));
            b.text(Key::of("prod total why"), Point::new(pad, widget_core::ctx::baseline(y + row_h, chrome.tab_height, &shaped_why)), &shaped_why, ink(ColourRole::TextSecondary));
        }
        b.rect(Key::of("prod total div"), Rect::new(pad, y + total_h - chrome.control_stroke.max(1.0), w - pad, y + total_h), &RectStyle::fill(ink(ColourRole::Hairline)));
    }
    nodes.push(crate::access::Node {
        key: Key::of("prod total"),
        parent: None,
        role: egui::accesskit::Role::ListItem,
        actionable: false,
        name: "Total".to_owned(),
        value: Some(match total_reason {
            Some(why) => format!("{total_text}, {why}"),
            None => total_text,
        }),
        bounds: Rect::new(0.0, y, w, y + total_h),
    });
    y += total_h;

    if view.models.is_empty() {
        let empty = format!("Nothing delivered at {date_text}.");
        let shaped = text.shape(&empty, &body_style, Some((w - pad - pad).max(0.0)));
        if y + row_h > body.y0 && y < body.y1 {
            b.text(Key::of("prod empty"), Point::new(pad, widget_core::ctx::baseline(y + gap, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
        }
        nodes.push(crate::access::Node {
            key: Key::of("prod empty node"),
            parent: None,
            role: egui::accesskit::Role::Label,
            actionable: false,
            name: empty,
            value: None,
            bounds: Rect::new(pad, y + gap, w - pad, y + gap + row_h),
        });
        y += gap + row_h + pad;
        return ((y - (body.y0 - scroll)).max(0.0), 0);
    }

    for (idx, model) in view.models.iter().enumerate() {
        let amount = match count {
            ProducedCount::Ic => model.ic,
            ProducedCount::Units => model.units,
        };
        let (val_text, val_reason, val_missing) = format_produced_amount(amount, count);
        let design_name = model.name.as_deref().unwrap_or(widget_core::format::NOT_RECORDED_LABEL);
        let type_suffix = match (model.type_recorded, model.type_name.as_deref()) {
            (true, Some(t)) => format!(" · {t}"),
            _ => " · Type not recorded".to_owned(),
        };
        let full_label = format!("{design_name}{type_suffix}");
        let note = val_reason.or(model.name_reason.as_deref()).or(model.type_reason.as_deref());
        let rh = if note.is_some() { row_h + chrome.tab_height } else { row_h };
        let rect = Rect::new(0.0, y, w, y + rh);

        if rect.y1 > body.y0 && rect.y0 < body.y1 {
            let shaped_val = text.shape(&val_text, &fig_style, None);
            let val_ink = ink(if val_missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary });
            b.text(Key::of(("prod row val", idx)), Point::new(w - pad - shaped_val.width, widget_core::ctx::baseline(y, row_h, &shaped_val)), &shaped_val, val_ink);
            let lbl_ink = ink(if model.name.is_none() { ColourRole::TextTertiary } else { ColourRole::TextPrimary });
            let shaped_lbl = text.shape(&full_label, &body_style, Some((w - pad - pad - pad - shaped_val.width).max(0.0)));
            b.text(key(Hit::Row(idx)), Point::new(pad, widget_core::ctx::baseline(y, row_h, &shaped_lbl)), &shaped_lbl, lbl_ink);
            if let Some(why) = note {
                let shaped_why = text.shape(why, &quiet_style, Some((w - pad - pad).max(0.0)));
                b.text(Key::of(("prod row why", idx)), Point::new(pad, widget_core::ctx::baseline(y + row_h, chrome.tab_height, &shaped_why)), &shaped_why, ink(ColourRole::TextSecondary));
            }
            if focused == Some(Hit::Row(idx)) {
                b.rect(Key::of(("prod row focus", idx)), rect, &RectStyle::fill(transparent).stroke(chrome.focus_stroke, ink(ColourRole::FocusRing)));
            }
            hits.push((rect, Hit::Row(idx)));
        }
        focus_order.push(Hit::Row(idx));
        nodes.push(crate::access::Node {
            key: key(Hit::Row(idx)),
            parent: None,
            role: egui::accesskit::Role::ListItem,
            actionable: false,
            name: full_label,
            value: Some(match note {
                Some(why) => format!("{val_text}, {why}"),
                None => val_text,
            }),
            bounds: rect,
        });
        y += rh;
    }

    y += pad;
    ((y - (body.y0 - scroll)).max(0.0), view.models.len())
}

#[expect(clippy::too_many_arguments, reason = "renders window #13 line-breakdown group, parts, residuals, note and warnings")]
fn lay_line_body(
    b: &mut SceneBuilder,
    body: Rect,
    scroll: f32,
    reply: &ProductionLineBreakdown,
    focused: Option<Hit>,
    tokens: &Tokens,
    chrome: &ChromeStyle,
    text: &dyn TextMeasure,
    hits: &mut Vec<(Rect, Hit)>,
    nodes: &mut Vec<crate::access::Node>,
    focus_order: &mut Vec<Hit>,
) -> (f32, usize) {
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let pad = tokens.space.get(SpaceRole::Sm);
    let gap = tokens.space.get(SpaceRole::Xs);
    let w = body.width();
    let row_h = chrome.row_height;
    let body_style = tokens.type_scale.get(TypeRole::Body);
    let strong_style = tokens.type_scale.get(TypeRole::BodyStrong);
    let fig_style = tokens.type_scale.get(TypeRole::Figure);
    let quiet_style = tokens.type_scale.get(TypeRole::Label);
    let transparent = Color::TRANSPARENT;

    let mut y = body.y0 - scroll;
    let mut row_count = 0_usize;

    if reply.line_name.is_none()
        && let Some(why) = reply.line_name_reason.as_deref()
    {
        let lines = wrap_lines(why, &quiet_style, (w - pad - pad).max(0.0), text);
        for (idx, line) in lines.iter().enumerate() {
            if y + chrome.tab_height > body.y0 && y < body.y1 {
                let shaped = text.shape(line, &quiet_style, Some((w - pad - pad).max(0.0)));
                b.text(Key::of(("line name why", idx)), Point::new(pad, widget_core::ctx::baseline(y, chrome.tab_height, &shaped)), &shaped, ink(ColourRole::TextSecondary));
            }
            y += chrome.tab_height;
        }
    }

    match (&reply.group, &reply.missing) {
        (Some(group), _) => {
            let (total_text, total_missing) = match group.total_raw {
                Some(raw) => (format_fixed5_exact(i128::from(raw), group.decimals, &group.unit), false),
                None => ("Unproven".to_owned(), true),
            };
            if y + row_h > body.y0 && y < body.y1 {
                let shaped_val = text.shape(&total_text, &fig_style, None);
                let val_ink = ink(if total_missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary });
                b.text(Key::of("line total val"), Point::new(w - pad - shaped_val.width, widget_core::ctx::baseline(y, row_h, &shaped_val)), &shaped_val, val_ink);
                let shaped_lbl = text.shape(&group.label, &strong_style, Some((w - pad - pad - pad - shaped_val.width).max(0.0)));
                b.text(Key::of("line total lbl"), Point::new(pad, widget_core::ctx::baseline(y, row_h, &shaped_lbl)), &shaped_lbl, ink(ColourRole::TextPrimary));
                b.rect(Key::of("line total div"), Rect::new(pad, y + row_h - chrome.control_stroke.max(1.0), w - pad, y + row_h), &RectStyle::fill(ink(ColourRole::Hairline)));
            }
            nodes.push(crate::access::Node {
                key: Key::of("line group total"),
                parent: None,
                role: egui::accesskit::Role::ListItem,
                actionable: false,
                name: group.label.clone(),
                value: Some(total_text),
                bounds: Rect::new(0.0, y, w, y + row_h),
            });
            y += row_h;

            for (idx, part) in group.parts.iter().enumerate() {
                let is_other = part.label.is_none();
                let label = part.label.as_deref().unwrap_or("Other / not identified");
                let raw_fmt = format_fixed5_exact(part.raw, group.decimals, &group.unit);
                let val_text = if idx > 0 && part.raw > 0 { format!("+{raw_fmt}") } else { raw_fmt };
                let reason_lines = match part.unknown.as_deref() {
                    Some(why) => wrap_lines(why, &quiet_style, (w - pad - pad).max(0.0), text),
                    None => Vec::new(),
                };
                let rh = row_h + reason_lines.len() as f32 * chrome.tab_height;
                let rect = Rect::new(0.0, y, w, y + rh);

                if rect.y1 > body.y0 && rect.y0 < body.y1 {
                    let shaped_val = text.shape(&val_text, &fig_style, None);
                    let val_ink = ink(if is_other { ColourRole::TextSecondary } else { ColourRole::TextPrimary });
                    b.text(Key::of(("line part val", idx)), Point::new(w - pad - shaped_val.width, widget_core::ctx::baseline(y, row_h, &shaped_val)), &shaped_val, val_ink);
                    let lbl_ink = ink(if is_other { ColourRole::TextSecondary } else { ColourRole::TextPrimary });
                    let shaped_lbl = text.shape(label, &body_style, Some((w - pad - pad - pad - shaped_val.width).max(0.0)));
                    b.text(key(Hit::Row(idx)), Point::new(pad, widget_core::ctx::baseline(y, row_h, &shaped_lbl)), &shaped_lbl, lbl_ink);
                    let mut ry = y + row_h;
                    for (li, rline) in reason_lines.iter().enumerate() {
                        let shaped_r = text.shape(rline, &quiet_style, Some((w - pad - pad).max(0.0)));
                        b.text(Key::of(("line part why", idx, li)), Point::new(pad, widget_core::ctx::baseline(ry, chrome.tab_height, &shaped_r)), &shaped_r, ink(ColourRole::TextSecondary));
                        ry += chrome.tab_height;
                    }
                    if focused == Some(Hit::Row(idx)) {
                        b.rect(Key::of(("line part focus", idx)), rect, &RectStyle::fill(transparent).stroke(chrome.focus_stroke, ink(ColourRole::FocusRing)));
                    }
                    hits.push((rect, Hit::Row(idx)));
                }
                focus_order.push(Hit::Row(idx));
                nodes.push(crate::access::Node {
                    key: key(Hit::Row(idx)),
                    parent: None,
                    role: egui::accesskit::Role::ListItem,
                    actionable: false,
                    name: label.to_owned(),
                    value: Some(match part.unknown.as_deref() {
                        Some(why) => format!("{val_text}, {why}"),
                        None => val_text,
                    }),
                    bounds: rect,
                });
                y += rh;
                row_count += 1;
            }

            if !group.note.is_empty() {
                y += gap;
                if y > body.y0 && y < body.y1 {
                    b.rect(Key::of("line note div"), Rect::new(pad, y, w - pad, y + chrome.control_stroke.max(1.0)), &RectStyle::fill(ink(ColourRole::Hairline)));
                }
                y += gap;
                let note_lines = wrap_lines(&group.note, &quiet_style, (w - pad - pad).max(0.0), text);
                for (li, line) in note_lines.iter().enumerate() {
                    if y + chrome.tab_height > body.y0 && y < body.y1 {
                        let shaped = text.shape(line, &quiet_style, Some((w - pad - pad).max(0.0)));
                        b.text(Key::of(("line note", li)), Point::new(pad, widget_core::ctx::baseline(y, chrome.tab_height, &shaped)), &shaped, ink(ColourRole::TextSecondary));
                    }
                    y += chrome.tab_height;
                }
            }
        }
        (None, Some(why)) => {
            let factor_title = FACTORS.iter().find(|(id, _, _)| *id == reply.selected).map_or(reply.selected.as_str(), |(_, full, _)| *full);
            if y + row_h > body.y0 && y < body.y1 {
                let shaped_val = text.shape(widget_core::format::NOT_RECORDED_LABEL, &fig_style, None);
                b.text(Key::of("line miss val"), Point::new(w - pad - shaped_val.width, widget_core::ctx::baseline(y, row_h, &shaped_val)), &shaped_val, ink(ColourRole::TextTertiary));
                let shaped_lbl = text.shape(factor_title, &strong_style, Some((w - pad - pad - pad - shaped_val.width).max(0.0)));
                b.text(Key::of("line miss lbl"), Point::new(pad, widget_core::ctx::baseline(y, row_h, &shaped_lbl)), &shaped_lbl, ink(ColourRole::TextPrimary));
            }
            y += row_h + gap;
            let lines = wrap_lines(why, &body_style, (w - pad - pad).max(0.0), text);
            for (li, line) in lines.iter().enumerate() {
                if y + row_h > body.y0 && y < body.y1 {
                    let shaped = text.shape(line, &body_style, Some((w - pad - pad).max(0.0)));
                    b.text(Key::of(("line miss why", li)), Point::new(pad, widget_core::ctx::baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
                }
                y += row_h;
            }
            nodes.push(crate::access::Node {
                key: Key::of("line missing"),
                parent: None,
                role: egui::accesskit::Role::Label,
                actionable: false,
                name: factor_title.to_owned(),
                value: Some(format!("{}, {why}", widget_core::format::NOT_RECORDED_LABEL)),
                bounds: Rect::new(0.0, body.y0 - scroll, w, y),
            });
        }
        (None, None) => {
            let msg = "No breakdown data is available for this factor.";
            return lay_message(b, body, scroll, msg, ColourRole::TextSecondary, false, focused, tokens, chrome, text, hits, nodes, focus_order);
        }
    }

    for (wi, warning) in reply.warnings.iter().enumerate() {
        y += gap;
        let wlines = wrap_lines(warning, &quiet_style, (w - pad - pad).max(0.0), text);
        let start_y = y;
        for (li, line) in wlines.iter().enumerate() {
            if y + chrome.tab_height > body.y0 && y < body.y1 {
                let shaped = text.shape(line, &quiet_style, Some((w - pad - pad).max(0.0)));
                b.text(Key::of(("line warn", wi, li)), Point::new(pad, widget_core::ctx::baseline(y, chrome.tab_height, &shaped)), &shaped, ink(ColourRole::TextWarning));
            }
            y += chrome.tab_height;
        }
        nodes.push(crate::access::Node {
            key: Key::of(("line warn node", wi)),
            parent: None,
            role: egui::accesskit::Role::Label,
            actionable: false,
            name: warning.clone(),
            value: None,
            bounds: Rect::new(pad, start_y, w - pad, y),
        });
    }

    y += pad;
    ((y - (body.y0 - scroll)).max(0.0), row_count)
}
