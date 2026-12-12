use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use app_state::details::{DetailId, Details, Fit, Window};
use game_model::production_detail::{
    CountryProducedSnapshot, FACTORS, LineBreakdownInputs, ProducedAmount, ProducedCount, ProducedMeasure, ProducedUnknown, format_ic_fixed5, format_units, window_back,
};
use native_production::detail::{line_breakdown, produced};
use scene_marks::{Build, Fades, Key, Rect, Scene, TextMeasure};
use scene_render::{Layer, Placement, Renderer, WidgetId};
use scene_style::{FamilyStyles, Tokens, TypeStyle};

use super::reading::{Handle, Missing};
use super::{Census, Spec};
use app_base::draw_pass::PixelClip;
use crate::missing::{DASH, NOT_RECORDED, RECORDING_GAP};

pub const PRODUCED: &str = native_production::produced_view::DETAIL;
pub const LINE: &str = native_production::lines_view::DETAIL;

pub const PRODUCED_SIZE: (f32, f32) = (460.0, 500.0);
pub const LINE_SIZE: (f32, f32) = (520.0, 540.0);

pub const PRODUCED_SPEC: Spec = Spec { endpoint: PRODUCED, size: PRODUCED_SIZE, fit: Fit::Anchored, pauses: false, facts: false };
pub const LINE_SPEC: Spec = Spec { endpoint: LINE, size: LINE_SIZE, fit: Fit::Anchored, pauses: false, facts: false };

pub const HEADER: f32 = app_state::details::HEADER;
pub const PRODUCED_TITLE: &str = "Equipment Produced";
pub const LINE_TITLE: &str = "Production Line";
pub const CLOSE: &str = "Close";
pub const ENDPOINTS: [&str; 2] = [PRODUCED, LINE];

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

fn produced_at(handle: &Handle, subject: &str, hours: &[i32]) -> Result<Vec<Option<CountryProducedSnapshot>>, Missing> {
    let query = &produced::PRODUCED_MODELS;
    let instance = query.instance(query.defaults());
    let asks: Vec<(dataset::Instance, i32)> = hours.iter().map(|&hour| (instance.clone(), hour)).collect();
    let mut out = Vec::with_capacity(hours.len());
    for (at, (&hour, state)) in hours.iter().zip(handle.read_hours(&asks)).enumerate() {
        let state = state?;
        out.push(produced::read_country_snapshot(&state, subject, hour, at > 0).map_err(Missing::Refused)?);
    }
    Ok(out)
}

pub fn read_produced_detail(handle: Option<&Handle>, subject: &str, hour: i32, measure: ProducedMeasure, from_hour: Option<i32>) -> Result<ProducedRead, Missing> {
    let before_hour = if measure == ProducedMeasure::Total { from_hour } else { window_back(measure, hour) };
    let handle = handle.ok_or_else(|| Missing::Refused(super::reading::NO_READER.to_owned()))?;
    let hours: Vec<i32> = std::iter::once(hour).chain(before_hour).collect();
    let mut read = produced_at(handle, subject, &hours)?.into_iter();
    let now = read.next().flatten();
    let before = read.next().flatten();
    Ok(ProducedRead { now, before, before_hour })
}

pub fn read_line_detail(handle: Option<&Handle>, subject: &str, hour: i32) -> Result<LineBreakdownInputs, Missing> {
    let handle = handle.ok_or_else(|| Missing::Refused(super::reading::NO_READER.to_owned()))?;
    let query = &line_breakdown::LINE_BREAKDOWN;
    let state = handle.read(&[query.instance(query.defaults())], hour).remove(0)?;
    line_breakdown::read_line_breakdown_inputs(&state, subject, hour).map_err(Missing::Refused)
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
        Hit::Row(idx) => Key::of(("prod detail row", idx)),
    }
}

pub enum Wanted {
    Produced { id: DetailId, seq: u64, subject: String, hour: i32, measure: ProducedMeasure, from_hour: Option<i32>, handle: Option<Arc<Handle>> },
    Line { id: DetailId, seq: u64, subject: String, hour: i32, handle: Option<Arc<Handle>> },
}

pub enum Load<T> {
    Loading { seq: u64 },
    Ready { seq: u64, data: T },
    Error { seq: u64, missing: Missing },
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

pub enum Kind {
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

pub struct Laid {
    pub build: Build,
    pub hits: Vec<(Rect, Hit)>,
    pub nodes: Vec<crate::access::Node>,
    pub focus_order: Vec<Hit>,
    pub body: Rect,
    pub content: f32,
    pub rows: usize,
}

struct Held {
    handle: Option<Arc<Handle>>,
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
    fn new(endpoint: &str, subject: String, hour: i32, seq: u64, handle: Option<Handle>) -> Self {
        let kind = if endpoint == LINE {
            Kind::Line { factor: 0, state: Load::Loading { seq } }
        } else {
            Kind::Produced { count: ProducedCount::Ic, measure: ProducedMeasure::Total, refits: false, from_hour: None, state: Load::Loading { seq } }
        };
        Self {
            handle: handle.map(Arc::new),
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

    pub fn handle(&self, id: DetailId) -> Option<&Arc<Handle>> {
        self.held.get(&id)?.handle.as_ref()
    }

    pub fn follow(&mut self, details: &Details, retired: &mut Vec<WidgetId>, handle: &dyn Fn(&Window) -> Option<Handle>) -> Vec<Wanted> {
        let open: Vec<DetailId> = details.windows().iter().filter(|w| is_production(&w.endpoint)).map(|w| w.id).collect();
        let gone: Vec<DetailId> = self.held.keys().filter(|id| !open.contains(id)).copied().collect();
        for id in gone {
            if let Some(held) = self.held.remove(&id)
                && let Some(widget) = held.widget
            {
                retired.push(widget);
            }
        }
        let mut wanted = Vec::new();
        for window in details.windows().iter().filter(|w| is_production(&w.endpoint)) {
            let fresh = !self.held.contains_key(&window.id);
            if fresh {
                let seq = self.take_seq();
                self.held.insert(window.id, Held::new(&window.endpoint, window.subject.clone(), window.hour, seq, handle(window)));
            } else if self.held.get(&window.id).is_some_and(|held| held.needs_read) {
                let seq = self.take_seq();
                if let Some(held) = self.held.get_mut(&window.id) {
                    match &mut held.kind {
                        Kind::Produced { state, .. } => *state = Load::Loading { seq },
                        Kind::Line { state, .. } => *state = Load::Loading { seq },
                    }
                }
            } else {
                continue;
            }
            let Some(held) = self.held.get_mut(&window.id) else { continue };
            held.needs_read = false;
            held.bump();
            let reader = held.handle.clone();
            wanted.push(match &held.kind {
                Kind::Produced { measure, from_hour, state, .. } => {
                    Wanted::Produced { id: window.id, seq: state.seq(), subject: held.subject.clone(), hour: held.hour, measure: *measure, from_hour: *from_hour, handle: reader }
                }
                Kind::Line { state, .. } => Wanted::Line { id: window.id, seq: state.seq(), subject: held.subject.clone(), hour: held.hour, handle: reader },
            });
        }
        wanted
    }

    pub fn deliver_produced(&mut self, id: DetailId, seq: u64, result: Result<ProducedRead, Missing>) {
        let Some(held) = self.held.get_mut(&id) else { return };
        let Kind::Produced { state, .. } = &mut held.kind else { return };
        if state.seq() != seq {
            return;
        }
        *state = match result {
            Ok(data) => Load::Ready { seq, data },
            Err(missing) => Load::Error { seq, missing },
        };
        held.scroll = 0.0;
        held.bump();
    }

    pub fn deliver_line(&mut self, id: DetailId, seq: u64, result: Result<LineBreakdownInputs, Missing>) {
        let Some(held) = self.held.get_mut(&id) else { return };
        let Kind::Line { state, .. } = &mut held.kind else { return };
        if state.seq() != seq {
            return;
        }
        *state = match result {
            Ok(data) => Load::Ready { seq, data },
            Err(missing) => Load::Error { seq, missing },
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

    #[expect(clippy::too_many_arguments, reason = "matches details::Host::sync with shared tokens, styles and text measure")]
    pub fn sync(
        &mut self,
        details: &Details,
        viewport: Rect,
        renderer: &mut Renderer,
        tokens: &Tokens,
        styles: &FamilyStyles,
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
                let laid = lay_window(&window.title, held, size, ppp, tokens, styles, text);
                let max_scroll = (laid.content - laid.body.height()).max(0.0);
                if held.scroll > max_scroll {
                    held.scroll = max_scroll;
                    let clamped = lay_window(&window.title, held, size, ppp, tokens, styles, text);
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
                let title = resolved_title(&window.title, &held.kind);
                let nodes = laid
                    .nodes
                    .iter()
                    .filter(|node| node.bounds.y1 <= laid.body.y0 || (node.bounds.y1 > laid.body.y0 && node.bounds.y0 < laid.body.y1))
                    .map(|node| crate::access::Node { key: node.key, parent: None, role: node.role, actionable: node.actionable, name: node.name.clone(), value: node.value.clone(), bounds: node.bounds })
                    .collect();
                Some(crate::access::Window { id: window.id, stamp: window.stamp, title, rect, nodes, controls: Vec::new() })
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

pub fn resolved_title(fallback: &str, kind: &Kind) -> String {
    match kind {
        Kind::Produced { state: Load::Ready { data, .. }, .. } => match data.now.as_ref().and_then(|s| s.country_name.as_deref()) {
            Some(country) => format!("{PRODUCED_TITLE} — {country}"),
            None => fallback.to_owned(),
        },
        Kind::Line { state: Load::Ready { data, .. }, .. } => data.line_name.clone().unwrap_or_else(|| fallback.to_owned()),
        _ => fallback.to_owned(),
    }
}

pub fn wrap_lines(input: &str, style: &TypeStyle, max_width: f32, text: &dyn TextMeasure) -> Vec<String> {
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

pub fn format_produced_amount(amount: ProducedAmount, count: ProducedCount) -> (String, Option<&'static str>, bool) {
    match amount.value {
        Some(v) => {
            let shown = match count {
                ProducedCount::Ic => format!("{} IC", format_ic_fixed5(v)),
                ProducedCount::Units => format_units(v),
            };
            match amount.at_least() {
                true => (format!("at least {shown}"), amount.reason.map(ProducedUnknown::reason_text), false),
                false => (shown, None, false),
            }
        }
        None => (DASH.to_owned(), None, true),
    }
}

pub struct Paint<'a> {
    pub title: &'a str,
    pub hour: i32,
    pub kind: &'a Kind,
    pub scroll: f32,
    pub focus: Option<Hit>,
}

pub type LayFn = fn(&Paint<'_>, (f32, f32), f32, &Tokens, &FamilyStyles, &dyn TextMeasure) -> Laid;

static LAY_HOOK: std::sync::OnceLock<LayFn> = std::sync::OnceLock::new();

pub fn register_lay(f: LayFn) {
    let _ = LAY_HOOK.set(f);
}

fn lay_window(fallback_title: &str, held: &Held, size: (f32, f32), ppp: f32, tokens: &Tokens, styles: &FamilyStyles, text: &dyn TextMeasure) -> Laid {
    let f = LAY_HOOK.get().expect("production detail painter was not registered; call app_details_ui::install()");
    f(&Paint { title: fallback_title, hour: held.hour, kind: &held.kind, scroll: held.scroll, focus: held.focus }, size, ppp, tokens, styles, text)
}

pub fn missing_text(missing: &Missing) -> String {
    match missing {
        Missing::Gap { first, last } => format!("{RECORDING_GAP} · {} – {}", widget_data::date::format_date_time(*first), widget_data::date::format_date_time(*last)),
        Missing::Refused(_) => NOT_RECORDED.to_owned(),
    }
}

