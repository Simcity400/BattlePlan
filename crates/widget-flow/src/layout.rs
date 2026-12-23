use widget_core::Resolve;
use widget_core::hash::{HashMap, HashSet};
use std::sync::Arc;

use scene_marks::{BandEdges, Color, Key, Point, Rect, ShapedText, Stamp, Tween};
use scene_style::RadiusRole;
use widget_core::art::unshown;
use widget_core::ctx::{FlagSet, baseline};
use widget_core::fit::{Priority, Slot, allocate};
use widget_core::model::{Paint, RowKey};
use widget_core::series::{Dealt, SeriesColours};
use widget_core::legend_at::{self, LegendAt};
use widget_core::paint::{LegendEntry, legend_fit, legend_height};
use widget_core::stamp::row_stamp;
use widget_core::{Art, Ctx, Drawn, Formatted, ListState, Look, Previous, Rows, Shown, Value};

use crate::facts::{Cols, Index, Unaccounted, compose_edge, compose_node, ends_named, glides, name_of, others_label, shown_of, title};
use crate::family::Flow;
use crate::model::{FlowModel, Form, Side, Tint};
use crate::plan::{End, Entry, EntryRead, Geo, LinkGeo, NodeGeo, Order, Plan, Reading, Sizes, ends_of, fold, geometry, in_order, node_reads, read, slots};
use crate::ribbon::{Curve, Ends};


pub use widget_core::Size;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FlowTarget {
    Node(End),
    Ribbon(End, End),
    Legend(Arc<str>),
}

impl FlowTarget {
    pub fn id(&self) -> Arc<str> {
        match self {
            FlowTarget::Node(e) => Arc::from(e.id()),
            FlowTarget::Ribbon(a, b) => Arc::from(crate::model::joined(&a.id(), &b.id())),
            FlowTarget::Legend(id) => Arc::from(crate::model::generated(&format!("legend:{id}"))),
        }
    }

    fn touches(&self, end: &End) -> bool {
        match self {
            FlowTarget::Node(e) => e == end,
            FlowTarget::Ribbon(a, b) => a == end || b == end,
            FlowTarget::Legend(_) => false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FlowState {
    pub list: ListState<FlowTarget>,
    pub legend_open: bool,
    pub others: Option<(Side, u16)>,
    pub order: Option<Order>,
    pub playing: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Rect { rect: Tween<Rect>, radius: f32, ink: Color },
    Band { x: (f32, f32), edges: Tween<BandEdges>, curvature: f32, ink: Color },
    Stripes { x: (f32, f32), edges: Tween<BandEdges>, curvature: f32 },
    Line { ends: Tween<(Point, Point)>, width: f32, ink: Color },
    Text { origin: Point, text: ShapedText, ink: Color },
    Art { rect: Rect, art: Art, radius: f32 },
    Follow(Option<Tween<Point>>),
    Shown { field: &'static str, shown: Shown },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sem {
    pub rect: Rect,
    pub name: String,
    pub printed: String,
    pub spoken: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub target: FlowTarget,
    pub subject: Arc<str>,
    pub group: Key,
    pub marks: Vec<Mark>,
    pub lit: Vec<Mark>,
    pub area: Option<Rect>,
    pub ring: Option<Rect>,
    pub sem: Sem,
    pub row: Option<RowKey>,
    pub edge: bool,
    pub unshown: Vec<Arc<str>>,
    pub said: widget_core::tooltip::Seen,
    pub enter: Option<Enter>,
    pub receded: bool,
    pub stamp: Stamp,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Enter {
    pub from: Rect,
    pub tint: Option<scene_marks::Tint>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stop {
    pub target: FlowTarget,
    pub span: (f32, f32),
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fixed {
    pub legend: Option<(Rect, Vec<LegendEntry>, Option<String>, Stamp)>,
    pub legend_at: LegendAt,
    pub legend_stops: Vec<(FlowTarget, Rect)>,
    pub headers: Option<(Vec<Mark>, Stamp)>,
    pub none: Option<(Vec<Mark>, Stamp)>,
}

#[derive(Clone, Debug)]
pub struct FlowLayout {
    pub body: Rect,
    pub cols: Cols,
    pub striped_parts: Vec<RowKey>,
    pub plan: Plan,
    pub natural: Vec<End>,
    pub stops: Vec<Stop>,
    pub content_top: f32,
    pub viewport: f32,
    pub extent: f32,
    pub fixed: Fixed,
    pub links: Vec<Placed>,
    pub nodes: Vec<Placed>,
    pub present: Vec<Key>,
    pub size: Size,
    pub max_aspect: f32,
}

impl FlowLayout {
    pub fn offset(&self) -> f32 {
        self.content_top
    }

    pub fn placed(&self, target: &FlowTarget) -> Option<&Placed> {
        self.links.iter().chain(&self.nodes).find(|p| &p.target == target)
    }

    pub fn rows<'a>(&'a self, model: &'a FlowModel) -> RowsOf<'a> {
        let _ = model;
        RowsOf { layout: self }
    }
}

pub struct RowsOf<'a> {
    layout: &'a FlowLayout,
}

impl Rows<FlowTarget> for RowsOf<'_> {
    fn len(&self) -> usize {
        self.layout.stops.len()
    }

    fn target(&self, index: usize) -> FlowTarget {
        self.layout.stops[index].target.clone()
    }

    fn position(&self, target: &FlowTarget) -> Option<usize> {
        if let FlowTarget::Legend(_) = target {
            return self.layout.fixed.legend_stops.iter().any(|(t, _)| t == target).then_some(0);
        }
        self.layout.stops.iter().position(|s| &s.target == target)
    }

    fn span(&self, index: usize) -> (f32, f32) {
        self.layout.stops.get(index).map_or((0.0, 0.0), |s| s.span)
    }

    fn name(&self, index: usize) -> &str {
        self.layout.stops.get(index).map_or("", |s| s.name.as_str())
    }

    fn viewport(&self) -> f32 {
        self.layout.viewport
    }

    fn extent(&self) -> f32 {
        self.layout.extent
    }
}

struct Columns {
    named: bool,
    names: (FlagSet, FlagSet),
    short: (bool, bool),
    left: f32,
    right: f32,
    centre: f32,
    left_label: f32,
    right_label: f32,
    cued: (bool, bool),
}

impl Columns {
    fn of_plan(body: Rect, centred: bool, named: bool, model: &FlowModel, cols: &Cols, plan: &Plan, now: &Reading, sparse: f32, cx: &Ctx<'_>) -> Self {
        let st = &cx.styles.flow;
        let name_style = cx.ty(st.name_font);
        let strong_style = cx.ty(st.name_strong_font);
        let fig_style = cx.ty(st.figure_font);
        let fmt = crate::facts::format_of(model, cols);

        let entry_info = |i: usize| -> (f32, [f32; 2], String, bool, bool) {
            let e = &plan.entries[i];
            let printed = widget_core::fact::printed_to_magnitude(&now.entries[i].figure, &fmt);
            let fig_w = [figure_text(&printed), short_figure(&printed, now.entries[i].figure.measured().map(|value| (value, &fmt)))].map(|text| cx.text.width(&text, &fig_style));
            match &e.end {
                End::Others(_) => {
                    let drawn = others_label(model, e.members.len());
                    (0.0, fig_w, drawn, false, false)
                }
                End::Node(k) => {
                    let Some(j) = model.nodes.position(k) else {
                        return (0.0, fig_w, k.as_str().to_owned(), false, false);
                    };
                    let art = model.nodes.cell(j, cols.art).art();
                    let flag_w = if art.is_some() { st.flag_w + st.flag_gap } else { 0.0 };
                    let drawn = model.nodes.cell(j, cols.name).text().map_or_else(|| k.as_str().to_owned(), |name| name_of(name).drawn);
                    (flag_w, fig_w, drawn, model.nodes.cell(j, cols.held).int().is_some_and(|h| h != 0), art.is_some_and(Art::is_flag))
                }
            }
        };

        let side_cued = |side: Side| plan.entries.iter().any(|e| e.side == side && drills(model, &e.end));
        let cued = (side_cued(Side::Left), side_cued(Side::Right));
        let mut wants = [[0.0f32; 2]; 2];
        let mut bares = [[0.0f32; 2]; 2];
        let mut left_indices = Vec::new();
        let mut right_indices = Vec::new();
        let mut flagged = Vec::new();
        for (i, e) in plan.entries.iter().enumerate() {
            let (at, indices) = match e.side {
                Side::Left => (0, &mut left_indices),
                Side::Right => (1, &mut right_indices),
                Side::Centre => continue,
            };
            let (flag_w, fig_w, drawn, held, flag) = entry_info(i);
            let name_w = if named || matches!(plan.entries[i].end, End::Others(_)) { cx.text.width(&drawn, if held { &strong_style } else { &name_style }) } else { 0.0 };
            let side_has_cue = if e.side == Side::Left { cued.0 } else { cued.1 };
            let cue = if side_has_cue { widget_core::paint::drill_cue_width(cx) } else { 0.0 };
            let chrome = fig_w.map(|fig_w| flag_w + fig_w + st.label_gap + st.label_gap + cue);
            for (form, chrome) in chrome.into_iter().enumerate() {
                wants[at][form] = wants[at][form].max(chrome + name_w);
                bares[at][form] = bares[at][form].max(if flag { chrome } else { chrome + name_w });
            }
            if flag {
                flagged.push((e.side, drawn, chrome, held));
            }
            indices.push(i);
        }

        let total = (body.width() - st.node_bar_width - st.node_bar_width).max(0.0);
        let ribbon_min = if centred { st.ribbon_centred_min_span } else { st.ribbon_min_span }.max((body.width() * st.ribbon_min_ratio).round());
        let side_slot = |has: bool, want: f32| {
            if has {
                let max = want.ceil().max(st.label_width_min).min(total);
                Slot { min: st.label_width_min, desired: want.ceil().max(st.label_width_min), max, priority: Priority::Primary, grow: false }
            } else {
                Slot { min: 0.0, desired: 0.0, max: 0.0, priority: Priority::Primary, grow: false }
            }
        };
        let ribbon_max = (sparse * st.ribbon_span_ratio).round().min(total).max(ribbon_min);
        let budget = (total - ribbon_min).max(0.0);
        let rooms = |want_left: f32, want_right: f32| {
            let (want_left, want_right) = match (left_indices.is_empty() || right_indices.is_empty(), want_left + want_right <= budget) {
                (false, false) if want_left <= want_right => (want_left, want_right.min((budget - want_left).max(f32::midpoint(budget, 0.0)))),
                (false, false) => (want_left.min((budget - want_right).max(f32::midpoint(budget, 0.0))), want_right),
                _ => (want_left, want_right),
            };
            let slots = [
                side_slot(!left_indices.is_empty(), want_left),
                Slot { min: ribbon_min, desired: ribbon_min, max: ribbon_max, priority: Priority::Secondary, grow: true },
                side_slot(!right_indices.is_empty(), want_right),
            ];
            match allocate(total, &slots).as_slice() {
                [left, ribbon, right] => (left.round(), ribbon.round(), right.round()),
                _ => (0.0, 0.0, 0.0),
            }
        };

        let fits_side = |side: Side, room: f32, form: usize| cx.flag_set_in(flagged.iter().filter(|(s, ..)| *s == side).map(|(_, name, chrome, held)| (name.as_str(), if *held { st.name_strong_font } else { st.name_font }, room - chrome[form]))).named();
        let named_at = |[left, right]: [usize; 2]| {
            let (left_room, _, right_room) = rooms(wants[0][left], wants[1][right]);
            [fits_side(Side::Left, left_room, left), fits_side(Side::Right, right_room, right)]
        };
        let forms = [[0, 0], [1, 0], [0, 1], [1, 1]];
        let both = forms.into_iter().find(|&form| named_at(form) == [true, true]);
        let form = both.unwrap_or([0, 0]);
        let names_shown = named_at(form);
        let wanted = |at: usize, form: usize| if names_shown[at] { wants[at][form] } else { bares[at][form] };
        let (left_room, _, right_room) = rooms(wanted(0, form[0]), wanted(1, form[1]));
        let form = [(0, left_room), (1, right_room)].map(|(at, room)| if wanted(at, form[at]) > room + 1.0 { 1 } else { form[at] });
        let (left_label, ribbon, right_label) = rooms(wanted(0, form[0]), wanted(1, form[1]));
        let spare = (total - left_label - ribbon - right_label).max(0.0);
        let x0 = body.x0 + f32::midpoint(spare, 0.0).floor();
        let left = x0 + left_label;
        let right = (x0 + total + st.node_bar_width - spare - right_label).max(left + st.node_bar_width);
        let centre = (f32::midpoint(left + st.node_bar_width, right) - f32::midpoint(st.centre_bar_width, 0.0)).round();
        let names = |side: Side, room: f32, form: usize| FlagSet::all(fits_side(side, room, form));
        Columns { named, names: (names(Side::Left, left_label, form[0]), names(Side::Right, right_label, form[1])), short: (form[0] > 0, form[1] > 0), left, right, centre, left_label, right_label, cued }
    }

    fn bar(&self, side: Side) -> f32 {
        match side {
            Side::Left => self.left,
            Side::Right => self.right,
            Side::Centre => self.centre,
        }
    }

    fn names(&self, side: Side) -> FlagSet {
        if side == Side::Right { self.names.1 } else { self.names.0 }
    }

    fn short(&self, side: Side) -> bool {
        if side == Side::Right { self.short.1 } else { self.short.0 }
    }

    fn cued(&self, side: Side) -> bool {
        match side {
            Side::Left => self.cued.0,
            Side::Right => self.cued.1,
            Side::Centre => false,
        }
    }

    fn label_room(&self, side: Side) -> f32 {
        match side {
            Side::Left => self.left_label,
            Side::Right => self.right_label,
            Side::Centre => 0.0,
        }
    }
}

fn drills(model: &FlowModel, end: &End) -> bool {
    matches!(end, End::Node(k) if model.spec.0.drill.as_ref().is_some_and(|d| d.part(k.as_str()).is_some()))
}

fn width_of(side: Side, cx: &Ctx<'_>) -> f32 {
    if side == Side::Centre { cx.styles.flow.centre_bar_width } else { cx.styles.flow.node_bar_width }
}

fn alpha(c: Color, opacity: f32) -> Color {
    c.with_alpha(f32::from(c.a()) / f32::from(u8::MAX) * opacity)
}

fn lens(state: &FlowState) -> Option<&FlowTarget> {
    let l = &state.list;
    l.hover.as_ref().filter(|target| !matches!(target, FlowTarget::Legend(_))).or_else(|| focused(state))
}

fn focused<'a>(state: &'a FlowState) -> Option<&'a FlowTarget> {
    let l = &state.list;
    if l.keyboard { l.focus.as_ref() } else { None }
}

struct Pen<'a, 'b> {
    cx: &'a Ctx<'b>,
    marks: Vec<Mark>,
    unshown: Vec<Arc<str>>,
    said: widget_core::tooltip::Seen,
}

impl Pen<'_, '_> {
    fn shows(&mut self, field: &'static str, shown: Shown) {
        self.marks.push(Mark::Shown { field, shown });
    }

    fn text(&mut self, x: f32, row: (f32, f32), text: ShapedText, ink: Color) -> f32 {
        let w = text.width;
        let y = baseline(row.0, row.1, &text);
        self.marks.push(Mark::Text { origin: Point::new(x.round(), y), text, ink });
        w
    }

    fn ground(&mut self, rect: impl Into<Tween<Rect>>) {
        let ink = self.cx.ink(self.cx.styles.missing.hatch_ground);
        self.marks.push(Mark::Rect { rect: rect.into(), radius: 0.0, ink });
    }
}

pub fn figure_text(f: &Formatted) -> String {
    f.drawn.clone()
}

fn short_figure(f: &Formatted, amount: Option<(widget_core::Fixed, &widget_core::Format)>) -> String {
    let short = amount.and_then(|(value, format)| widget_core::format::shorter_forms(value, format).pop());
    match short {
        Some(short) if f.drawn.ends_with(AT_LEAST) && !short.ends_with(AT_LEAST) => format!("{short}{AT_LEAST}"),
        Some(short) => short,
        None => f.drawn.clone(),
    }
}

const AT_LEAST: char = '+';

fn ink_of(f: &Formatted, normal: Color, cx: &Ctx<'_>) -> Color {
    if f.look.is_missing() { cx.ink(cx.styles.flow.missing_ink) } else { normal }
}

struct Label<'a> {
    name: Formatted,
    figure: Formatted,
    amount: Option<(widget_core::Fixed, &'a widget_core::Format)>,
    art: Option<&'a Art>,
    muted: bool,
    strong: bool,
    named: bool,
    names: FlagSet,
    short: bool,
    counted: Option<usize>,
    drills: bool,
    slot: bool,
}

fn label(pen: &mut Pen<'_, '_>, side: Side, bar_x: f32, row: (f32, f32), room: f32, l: &Label<'_>) {
    let cx = pen.cx;
    let st = &cx.styles.flow;
    let flag = if l.art.is_some() { st.flag_w + st.flag_gap } else { 0.0 };
    let cue = l.drills.then(|| widget_core::paint::drill_cue(cx));
    let cue_w = if l.slot || l.drills { widget_core::paint::drill_cue_width(cx) } else { 0.0 };
    let avail = (room - flag - st.label_gap - st.label_gap - cue_w).max(0.0);
    let min_name = st.name_min_width.min(avail);
    let fig_max = (avail - min_name).max(0.0);
    let room_beside = |figure: &ShapedText| (avail - figure.width).max(0.0);
    let figure = {
        let raw = cx.shape(&figure_text(&l.figure), st.figure_font, None);
        if !l.short && raw.width <= fig_max || l.figure.look.is_missing() {
            pen.said.shows(widget_core::tooltip::Of::field(crate::facts::FACT_FIGURE), figure_text(&l.figure));
            raw
        } else {
            let short = short_figure(&l.figure, l.amount);
            if short == l.figure.drawn {
                pen.said.shows(widget_core::tooltip::Of::field(crate::facts::FACT_FIGURE), short.clone());
            }
            cx.shape(&short, st.figure_font, None)
        }
    };
    let name_room = if l.named { room_beside(&figure) } else { 0.0 };
    let name_ink = if l.muted { cx.ink(st.muted_ink) } else { cx.ink(st.name_ink) };
    let font = if l.strong { st.name_strong_font } else { st.name_font };
    let name = match l.counted {
        Some(n) => cx.fit_entire(&l.name.drawn, font, name_room).or_else(|| cx.fit_entire(&format!("+{n}"), font, name_room)).unwrap_or_else(|| cx.fit_name("", font, 0.0, false, FlagSet::Named)),
        None => cx.fit_name(&l.name.drawn, font, name_room, l.art.is_some_and(widget_core::Art::is_flag), l.names),
    };
    let fig_ink = ink_of(&l.figure, cx.ink(st.figure_ink), cx);
    let name_ink = ink_of(&l.name, name_ink, cx);
    let flag_y = (f32::midpoint(row.0, row.0 + row.1) - f32::midpoint(st.flag_h, 0.0)).round();
    let picture = |pen: &mut Pen<'_, '_>, x: f32| {
        if let Some(a) = l.art {
            pen.marks.push(Mark::Art { rect: Rect::from_size(x, flag_y, st.flag_w, st.flag_h), art: a.clone(), radius: widget_core::art::flag_radius(pen.cx) });
            if let Some(n) = unshown(a, cx) {
                pen.unshown.push(n);
                pen.shows("art", Shown::Missing);
            }
        }
    };
    let (start, end) = match side {
        Side::Left => (bar_x - room, bar_x - st.label_gap),
        _ => (bar_x + width_of(side, cx) + st.label_gap, bar_x + width_of(side, cx) + room),
    };
    let mut x = start;
    if l.art.is_some() {
        picture(pen, x);
        x += st.flag_w + st.flag_gap;
    }
    if name.width > 0.0 {
        if !name.truncated && l.counted.is_none() {
            pen.said.shows(widget_core::tooltip::Of::name(), l.name.drawn.clone());
        }
        pen.text(x, row, name, name_ink);
    }
    if let Some((text, ink)) = cue {
        pen.text(end - text.width, row, text, ink);
    }
    pen.text(end - cue_w - figure.width, row, figure, fig_ink);
    pen.shows("name", Shown::of(l.name.look));
    pen.shows("figure", Shown::of(l.figure.look));
}

struct Ctxs<'a, 'b> {
    model: &'a FlowModel,
    cols: &'a Cols,
    ix: &'a Index,
    plan: &'a Plan,
    now: &'a Reading,
    geo: &'a Geo,
    then: Option<(&'a Geo, &'a Reading)>,
    columns: &'a Columns,
    cx: &'a Ctx<'b>,
    state: &'a FlowState,
    senders: &'a Dealt<RowKey>,
    alike: &'a [RowKey],
    followed: &'a [&'a End],
}

fn bar_rect(x: f32, w: f32, g: &NodeGeo, h: f32) -> Rect {
    Rect::from_size(x, g.bar.0, w, h)
}

fn place_node(c: &Ctxs<'_, '_>, i: usize) -> Placed {
    let cx = c.cx;
    let st = &cx.styles.flow;
    let e: &Entry = &c.plan.entries[i];
    let g = c.geo.nodes[i];
    let read = &c.now.entries[i];
    let x = c.columns.bar(e.side);
    let w = width_of(e.side, cx);
    let target = FlowTarget::Node(e.end.clone());
    let mut pen = Pen { cx, marks: Vec::new(), unshown: Vec::new(), said: widget_core::tooltip::Seen::new() };
    let radius = cx.radius(RadiusRole::Mark).min(f32::midpoint(w, 0.0));
    let (ink, muted) = match (&e.end, e.side) {
        (End::Others(_), _) => (cx.ink(st.others_mark), true),
        (_, Side::Centre) => (cx.ink(st.centre_mark), false),
        (_, Side::Left) if c.model.spec.0.tint == Tint::Sender => (band_ink(c, &e.end), false),
        _ => (cx.ink(st.node_mark), false),
    };
    let accounted = |g: &NodeGeo, u: &Unaccounted| if matches!(u, Unaccounted::Some(_)) { g.known.min(g.solid) } else { g.solid };
    let then = c.then.filter(|(_, r)| glides(&read.figure, &r.entries[i].figure) && matches!(r.entries[i].unaccounted, Unaccounted::Some(_)) == matches!(read.unaccounted, Unaccounted::Some(_))).map(|(t, r)| (t.nodes[i], &r.entries[i].unaccounted));
    let bar_state = shown_of(&read.figure);
    let solid = accounted(&g, &read.unaccounted);
    let glide = then.filter(|_| read.figure.measured().is_some() && solid > 0.0).map(|(t, u)| (t, accounted(&t, u)));
    if read.figure.measured().is_some() {
        if solid > 0.0 {
            let now = bar_rect(x, w, &g, solid);
            let to = glide.map_or(now, |(t, s)| bar_rect(x, w, &t, s));
            pen.marks.push(Mark::Rect { rect: Tween::new(now, to), radius, ink });
        }
    } else if read.figure.reason().is_some() && !matches!(read.figure, Value::NotApplicable(_)) {
        pen.ground(Rect::from_size(x, g.bar.0, w, g.bar.1.max(st.missing_ribbon_height)));
    }
    pen.shows("bar", bar_state);
    let rest = |g: &NodeGeo, u: &Unaccounted| {
        let top = g.bar.0 + accounted(g, u);
        let end = g.bar.0 + g.bar.1;
        let y0 = if end - top < st.missing_ribbon_height { (end - st.missing_ribbon_height).max(g.bar.0) } else { top };
        Rect::new(x, y0, x + w, (y0 + st.missing_ribbon_height).max(end))
    };
    match &read.unaccounted {
        Unaccounted::Some(v) => {
            let now = rest(&g, &read.unaccounted);
            pen.ground(Tween::new(now, then.map_or(now, |(t, u)| rest(&t, u))));
            pen.shows("unaccounted", shown_of(v));
        }
        Unaccounted::Withheld(_) => {
            if let Some(t) = g.total {
                let y = (g.bar.0 + t).round();
                pen.marks.push(Mark::Line { ends: Tween::from((Point::new(x - st.label_gap, y), Point::new(x + w + st.label_gap, y))), width: st.total_mark_width, ink: cx.ink(st.total_mark) });
            }
            pen.shows("unaccounted", Shown::Withheld);
        }
        Unaccounted::None => {}
    }
    let m = c.model;
    let format = crate::facts::format_of(m, c.cols);
    let mut amount = read.figure.measured().map(|value| (value, &format));
    let mut strong = false;
    let (name, art, spoken, printed) = match &e.end {
        End::Others(_) => {
            let label_text = others_label(m, e.members.len());
            let figure = widget_core::fact::printed_to_magnitude(&read.figure, &crate::facts::format_of(m, c.cols));
            let mut spoken = format!("{label_text}: {}", figure.spoken);
            for j in e.members.iter().filter_map(|k| m.nodes.position(k)) {
                spoken.push_str(", ");
                match m.nodes.cell(j, c.cols.name).text() {
                    Some(widget_core::TextValue::Known(t)) => spoken.push_str(t.as_str()),
                    Some(t) => spoken.push_str(&name_of(t).spoken),
                    None => {}
                }
            }
            let name = Formatted { look: Look::Figure, drawn: label_text.clone(), unabbreviated: label_text.clone(), exact: label_text.clone(), spoken: label_text };
            (name, None, spoken, figure)
        }
        End::Node(k) => {
            let j = m.nodes.position(k).expect("a planned node");
            let f = compose_node(m, c.cols, c.ix, j);
            let printed = f.figure().text().clone();
            let figure_format = f.figure().format();
            amount = f.figure().value().measured().map(|value| (value, figure_format));
            let art = if e.side == Side::Centre { None } else { f.art };
            strong = f.held;
            let mut facts = f;
            facts.unshown = art.and_then(|a| unshown(a, cx)).into_iter().collect();
            let country = facts.country.and_then(widget_core::TextValue::text).map(|t| t.as_str()).filter(|s| !s.is_empty());
            let named = widget_core::format::name_or_tag(facts.named(), country);
            (named, art, facts.speech(m), printed)
        }
    };
    let row = g.bar;
    let anchor = |g: &NodeGeo| Point::new(0.0, if e.side == Side::Centre { g.bar.0 } else { g.bar.0 + f32::midpoint(g.bar.1, 0.0) });
    let follows = c.then.map(|(t, _)| t.nodes[i]).filter(|_| glide.is_some());
    pen.marks.push(Mark::Follow(Some(Tween::new(anchor(&g), anchor(&follows.unwrap_or(g))))));
    if e.side == Side::Centre {
        let room = (c.columns.right - c.columns.left - st.node_bar_width).max(0.0);
        let text = cx.fit_whole(&name.drawn, st.name_strong_font, room);
        if !text.truncated && !text.glyphs.is_empty() {
            pen.said.shows(widget_core::tooltip::Of::name(), name.drawn.clone());
        }
        let tx = x + f32::midpoint(w, 0.0) - f32::midpoint(text.width, 0.0);
        let ink = ink_of(&name, cx.ink(st.name_ink), cx);
        pen.text(tx, (g.bar.0 - st.centre_label_gap - st.centre_label_height, st.centre_label_height), text, ink);
        pen.shows("name", Shown::of(name.look));
    } else {
        label(
            &mut pen,
            e.side,
            x,
            row,
            c.columns.label_room(e.side),
            &Label { name: name.clone(), figure: printed.clone(), amount, art, muted: muted || name.look.is_missing(), strong, named: c.columns.named || matches!(e.end, End::Others(_)), names: c.columns.names(e.side), short: c.columns.short(e.side), counted: matches!(e.end, End::Others(_)).then_some(e.members.len()), drills: drills(m, &e.end), slot: c.columns.cued(e.side) },
        );
    }
    pen.marks.push(Mark::Follow(None));
    let slot = Rect::new(
        if e.side == Side::Right { x } else { c.columns.left - c.columns.left_label },
        g.slot.0,
        match e.side {
            Side::Left => x + w,
            Side::Centre => x + w,
            Side::Right => x + w + c.columns.right_label,
        },
        g.slot.0 + g.slot.1,
    );
    let slot = if e.side == Side::Centre { Rect::new(x - st.label_gap, g.slot.0, x + w + st.label_gap, g.bar.0 + g.bar.1) } else { slot };
    let ring = (focused(c.state) == Some(&target)).then_some(slot);
    let row_key = match &e.end {
        End::Node(k) => Some(k.clone()),
        End::Others(_) => None,
    };
    let subject = target.id();
    Placed {
        group: Key::of(("flow", "node", &*subject)),
        target,
        subject,
        marks: pen.marks,
        lit: Vec::new(),
        area: Some(slot),
        ring,
        sem: Sem { rect: slot, name: name.spoken, printed: figure_text(&printed), spoken },
        row: row_key,
        edge: false,
        unshown: pen.unshown,
        said: pen.said,
        enter: None,
        receded: false,
        stamp: Stamp::fresh(),
    }
}

fn curve(c: &Ctxs<'_, '_>, from: Side, to: Side) -> Curve {
    let st = &c.cx.styles.flow;
    Curve {
        x0: c.columns.bar(from) + width_of(from, c.cx),
        x1: c.columns.bar(to),
        curvature: st.ribbon_curvature,
    }
}

fn senders(model: &FlowModel, cols: &Cols, plan: &Plan, cx: &Ctx<'_>) -> Dealt<RowKey> {
    if model.spec.0.tint != Tint::Sender {
        return Dealt::default();
    }
    let shown = plan.entries.iter().filter_map(|e| match &e.end {
        End::Node(k) => model.nodes.position(k).and_then(|i| model.nodes.cell(i, cols.paint).paint()).map(|p| (k.clone(), p)),
        End::Others(_) => None,
    });
    SeriesColours::new(cx.tokens).deal(shown.collect::<Vec<_>>())
}

fn alike(model: &FlowModel, cols: &Cols, plan: &Plan, senders: &Dealt<RowKey>, cx: &Ctx<'_>) -> Vec<RowKey> {
    let drawn: Vec<(RowKey, Paint)> = match model.spec.0.tint {
        Tint::Sender => plan
            .links
            .iter()
            .filter_map(|l| match &l.from {
                End::Node(k) => model.nodes.position(k).and_then(|i| model.nodes.cell(i, cols.paint).paint()).and_then(|p| senders.paint(k, p)).map(|p| (k.clone(), p)),
                End::Others(_) => None,
            })
            .collect(),
        Tint::Own => cols.parts.iter().filter_map(|&(_, p)| {
            let r = &model.parts.rows()[p];
            cols.part_paint(r).map(|paint| (r.key.clone(), paint))
        }).collect(),
    };
    let soft = model.spec.0.tint == Tint::Sender;
    let (mut kept, mut alike): (Vec<(RowKey, scene_style::Seen)>, Vec<RowKey>) = (Vec::new(), Vec::new());
    for (k, p) in drawn {
        if kept.iter().any(|(seen, _)| *seen == k) || alike.contains(&k) {
            continue;
        }
        let c = widget_core::paint::softened(p, soft, cx);
        let c = scene_style::Seen::of(scene_style::Srgb8::new(c.r(), c.g(), c.b()));
        if matches!(p, Paint::Recorded(_)) && kept.iter().any(|(_, seen)| !seen.apart(c)) {
            alike.push(k);
        } else {
            kept.push((k, c));
        }
    }
    alike
}

fn band_ink(c: &Ctxs<'_, '_>, from: &End) -> Color {
    let cx = c.cx;
    let soft = c.model.spec.0.tint == Tint::Sender;
    match from {
        End::Node(k) => c.model.nodes.position(k).and_then(|i| c.model.nodes.cell(i, c.cols.paint).paint()).and_then(|p| c.senders.paint(k, p)).map_or_else(|| cx.ink(cx.styles.flow.ribbon_mark), |p| widget_core::paint::softened(p, soft, cx)),
        End::Others(_) => cx.ink(cx.styles.flow.ribbon_mark),
    }
}

fn stripe_ink(c: &Ctxs<'_, '_>, from: &End, part: Option<scene_marks::Color>, n: usize) -> Color {
    let cx = c.cx;
    match c.model.spec.0.tint {
        Tint::Own => part.unwrap_or_else(|| cx.ink(cx.styles.flow.ribbon_mark)),
        Tint::Sender => {
            let base = band_ink(c, from);
            if n & 1 == 1 { widget_core::ctx::mix(base, cx.ink(cx.styles.time_chart.soft_tint), cx.styles.time_chart.soft_ratio) } else { base }
        }
    }
}

fn place_link(c: &Ctxs<'_, '_>, l: usize, next: Option<(&FlowModel, &Cols)>) -> Option<Placed> {
    let cx = c.cx;
    let st = &cx.styles.flow;
    let link = &c.plan.links[l];
    let value = &c.now.links[l];
    let g: LinkGeo = c.geo.links[l];
    if g.band <= 0.0 && !g.stub {
        return None;
    }
    let (fs, ts) = (c.plan.entries[link.at.0].side, c.plan.entries[link.at.1].side);
    let curve = curve(c, fs, ts);
    let target = FlowTarget::Ribbon(link.from.clone(), link.to.clone());
    let lit = lens(c.state).is_some_and(|t| t == &target || matches!(t, FlowTarget::Node(e) if target.touches(e)));
    let others = matches!(link.from, End::Others(_)) || matches!(link.to, End::Others(_));
    let unfollowed = lens(c.state).is_none() && !c.followed.is_empty() && !c.followed.iter().any(|f| *f == &link.from || *f == &link.to);
    let opacity = if unfollowed {
        st.ribbon_opacity
    } else if others {
        st.ribbon_opacity * st.others_opacity
    } else {
        let weight = (1.0 - g.band / st.flag_h).clamp(0.0, 1.0);
        st.ribbon_opacity + (st.ribbon_hover_opacity - st.ribbon_opacity) * weight
    };
    let lift = lit.then(|| ((st.ribbon_hover_opacity - opacity) / (1.0 - opacity).max(f32::EPSILON)).clamp(0.0, 1.0));
    let mut raised = Vec::new();
    let mut pen = Pen { cx, marks: Vec::new(), unshown: Vec::new(), said: widget_core::tooltip::Seen::new() };
    let now = Ends { a: g.a, b: g.b, width: g.band };
    let then = c.then.filter(|(_, r)| glides(value, &r.links[l])).map(|(t, _)| t.links[l]).map(|t| Ends { a: t.a, b: t.b, width: t.band });
    let single = (link.edges.len() == 1 && !others).then(|| c.model.edges.position(&link.edges[0])).flatten();
    let facts = single.map(|e| compose_edge(c.model, c.cols, e));
    let split = facts.as_ref().filter(|f| f.split_drawn());
    let x = curve.x();
    let k = curve.curvature;
    let next_parts: Option<(f64, Vec<f64>, bool)> = split.zip(next).zip(then.as_ref()).and_then(|((f, (nm, nc)), _)| {
        let Some(e) = nm.edges.position(&link.edges[0]) else { return Some((0.0, vec![0.0; f.parts.len()], false)) };
        let nf = compose_edge(nm, nc, e);
        let same = nf.parts.len() == f.parts.len() && nf.parts.iter().zip(&f.parts).all(|(a, b)| a.key == b.key && a.amount.amount().is_some() == b.amount.amount().is_some()) && nf.split_drawn();
        same.then(|| (nf.amount.amount().unwrap_or(0.0), nf.parts.iter().map(|p| p.amount.amount().unwrap_or(0.0)).collect(), nf.unattributed()))
    });
    let then = then.filter(|_| split.is_none() || next_parts.is_some());
    if g.band > 0.0 {
        match split {
            Some(f) => {
                let whole = f.amount.amount().unwrap_or(0.0);
                let share = |v: f64, of: f64| if of > 0.0 { (v / of) as f32 } else { 0.0 };
                let (mut off_now, mut off_then) = (0.0f32, 0.0f32);
                let moving = then.as_ref().zip(next_parts.as_ref());
                for (n, p) in f.parts.iter().enumerate() {
                    let Some(v) = p.amount.amount() else { continue };
                    let part_now = Ends { a: now.a + off_now, b: now.b + off_now, width: now.width * share(v, whole) };
                    off_now += part_now.width;
                    let part_then = moving.map(|(t, (of, vs, _))| {
                        let e = Ends { a: t.a + off_then, b: t.b + off_then, width: t.width * share(vs[n], *of) };
                        off_then += e.width;
                        e
                    });
                    let ink = stripe_ink(c, &link.from, p.paint.map(|pt| pt.resolve(cx.tokens)), n);
                    let edges = curve.tween(&part_now, part_then.as_ref());
                    pen.marks.push(Mark::Band { x, edges, curvature: k, ink: alpha(ink, opacity) });
                    raised.extend(lift.map(|lift| Mark::Band { x, edges, curvature: k, ink: alpha(ink, lift) }));
                    if c.model.spec.0.tint == Tint::Own && c.alike.contains(p.key) {
                        pen.marks.push(Mark::Stripes { x, edges: curve.tween(&part_now, part_then.as_ref()), curvature: k });
                    }
                }
                if f.unattributed() || moving.is_some_and(|(_, (_, _, grows))| *grows) {
                    let rest_now = Ends { a: now.a + off_now, b: now.b + off_now, width: (now.width - off_now).max(0.0) };
                    let rest_then = moving.map(|(t, _)| Ends { a: t.a + off_then, b: t.b + off_then, width: (t.width - off_then).max(0.0) });
                    pen.marks.push(Mark::Band { x, edges: curve.tween(&rest_now, rest_then.as_ref()), curvature: k, ink: cx.ink(cx.styles.missing.hatch_ground) });
                    pen.shows("rest", Shown::Exact);
                }
            }
            None => {
                let (edges, ink) = (curve.tween(&now, then.as_ref()), band_ink(c, &link.from));
                pen.marks.push(Mark::Band { x, edges, curvature: k, ink: alpha(ink, opacity) });
                raised.extend(lift.map(|lift| Mark::Band { x, edges, curvature: k, ink: alpha(ink, lift) }));
            }
        }
        if c.model.spec.0.tint == Tint::Sender && matches!(&link.from, End::Node(from) if c.alike.contains(from)) {
            pen.marks.push(Mark::Stripes { x, edges: curve.tween(&now, then.as_ref()), curvature: k });
        }
        if lens(c.state) == Some(&target) {
            let edge = cx.stroke(scene_style::StrokeRole::SeriesFocus).min(f32::midpoint(now.width, 0.0)).max(0.0);
            let ink = cx.ink(st.lit_edge_mark);
            let along = |ends: &Ends, inner: bool| if inner { Ends { a: ends.a + ends.width - edge, b: ends.b + ends.width - edge, width: edge } } else { Ends { width: edge, ..*ends } };
            for inner in [false, true] {
                raised.push(Mark::Band { x, edges: curve.tween(&along(&now, inner), then.as_ref().map(|t| along(t, inner)).as_ref()), curvature: k, ink });
            }
        }
    }
    let unread = st.missing_ribbon_height;
    if g.stub {
        pen.marks.push(Mark::Band { x, edges: curve.tween(&now.below(unread), None), curvature: k, ink: cx.ink(cx.styles.missing.hatch_ground) });
    }
    let bounds = curve.bounds(&Ends { width: g.band + if g.stub { unread } else { 0.0 }, ..now });
    pen.shows("amount", shown_of(value));
    if facts.as_ref().is_some_and(|f| f.split.is_some()) {
        pen.shows("split", Shown::Withheld);
    }
    let ring = (focused(c.state) == Some(&target)).then_some(bounds);
    let (from_name, to_name) = ends_names(c, link);
    let t = title(c.model, &from_name, &to_name);
    let printed = widget_core::fact::printed_to_magnitude(value, &crate::facts::format_of(c.model, c.cols));
    let named = c.columns.named && c.columns.names.0.named() && c.columns.names.1.named();
    if c.plan.links.len() == 1 && !named && g.band > 0.0 && !printed.look.is_missing() {
        let unit = c.model.spec.0.unit.as_deref().unwrap_or_default();
        let figure = figure_text(&printed);
        let said = if unit.is_empty() { format!("{t} \u{b7} {figure}") } else { format!("{t} \u{b7} {figure} {unit}") };
        let (x0, x1) = (c.columns.left - c.columns.left_label, c.columns.right + st.node_bar_width + c.columns.right_label);
        if let Some(shaped) = cx.fit_entire(&said, st.name_font, x1 - x0) {
            pen.said.shows(widget_core::tooltip::Of::name(), t.clone());
            pen.said.shows(widget_core::tooltip::Of::field(crate::facts::FACT_AMOUNT), if unit.is_empty() { figure } else { format!("{figure} {unit}") });
            let x = (bounds.centre().x - f32::midpoint(shaped.width, 0.0)).clamp(x0, (x1 - shaped.width).max(x0));
            pen.text(x, (bounds.y1 + st.label_gap, cx.ty(st.name_font).line_height), shaped, cx.ink(st.figure_ink));
        }
    }
    let spoken = match &facts {
        Some(f) => f.speech(&t),
        None => format!("{t}, {}", printed.spoken),
    };
    let subject = target.id();
    Some(Placed {
        group: Key::of(("flow", "ribbon", &*subject)),
        target,
        subject,
        marks: pen.marks,
        lit: raised,
        area: None,
        ring,
        sem: Sem { rect: bounds, name: t, printed: figure_text(&printed), spoken },
        row: single.map(|e| c.model.edges.rows()[e].key.clone()),
        edge: true,
        unshown: Vec::new(),
        said: pen.said,
        enter: None,
        receded: false,
        stamp: Stamp::fresh(),
    })
}

pub(crate) fn end_name(m: &FlowModel, cols: &Cols, plan: &Plan, end: &End) -> String {
    match end {
        End::Node(k) => m.nodes.position(k).and_then(|i| m.nodes.cell(i, cols.name).text()).map_or_else(|| k.as_str().to_owned(), |t| name_of(t).drawn),
        End::Others(_) => others_label(m, plan.position(end).map_or(0, |p| plan.entries[p].members.len())),
    }
}

fn ends_names(c: &Ctxs<'_, '_>, link: &crate::plan::Link) -> (String, String) {
    if link.edges.len() == 1
        && let Some(e) = c.model.edges.position(&link.edges[0])
        && !matches!(link.from, End::Others(_))
        && !matches!(link.to, End::Others(_))
    {
        let f = compose_edge(c.model, c.cols, e);
        let (a, b) = ends_named(c.model, c.cols, &f);
        return (a.drawn, b.drawn);
    }
    (end_name(c.model, c.cols, c.plan, &link.from), end_name(c.model, c.cols, c.plan, &link.to))
}

fn legend(model: &FlowModel, cols: &Cols, nodes: &[Placed], links: &[Placed], alike: &[RowKey], cx: &Ctx<'_>) -> Vec<LegendEntry> {
    let shown = |fields: &[&str], s: &[Shown]| nodes.iter().chain(links).any(|p| p.marks.iter().any(|m| matches!(m, Mark::Shown { field, shown } if fields.contains(field) && s.contains(shown))));
    let spec = &model.spec.0;
    let mut entries = Vec::new();
    if spec.legend.is_some() && spec.tint == Tint::Own && cols.parts.len() > 1 {
        let size = |c: usize| (0..model.edges.rows().len()).filter_map(|e| model.edges.cell(e, c).value().and_then(widget_core::Value::measured)).map(|f| f.approx_f64().abs()).sum::<f64>();
        for &(c, p) in &cols.parts {
            let r = &model.parts.rows()[p];
            let label = r.cells[cols.part_name].text().map_or_else(|| r.key.as_str().to_owned(), |t| crate::facts::text_of(t, "Part").drawn);
            let colour = cols.part_paint(r).map_or_else(|| cx.ink(cx.styles.flow.ribbon_mark), |p| p.resolve(cx.tokens));
            let pattern = crate::facts::part_pattern(&r.key, alike);
            let art = cols.part_art.and_then(|k| r.cells.get(k)?.art()).cloned();
            entries.push(LegendEntry { pattern, art, ..LegendEntry::new(label, colour) }.toggles(Arc::from(r.key.as_str()), &spec.hidden).sized(Some(size(c))));
        }
    }
    let ground = cx.ink(cx.styles.missing.hatch_ground);
    if shown(&["unaccounted", "rest"], &[Shown::Exact]) {
        entries.push(LegendEntry::new(crate::facts::UNACCOUNTED, ground));
    }
    let keyed = |e: &LegendEntry| e.label != crate::facts::UNACCOUNTED && (e.hidden || e.size != Some(0.0));
    if spec.hidden.is_empty() && entries.iter().filter(|e| keyed(e)).count() == 1 {
        entries.retain(|e| !keyed(e));
    }
    entries
}

pub fn heads(model: &FlowModel, size: Size) -> (String, String, Option<String>) {
    let s = &model.spec.0;
    let unit = s.unit.as_deref().unwrap_or_default();
    let with = |head: &str| if unit.is_empty() || head.is_empty() { head.to_owned() } else { format!("{head} \u{b7} {unit}") };
    match size {
        Size::Wide | Size::Medium => (with(&s.left), with(&s.right), None),
        Size::Compressed => (s.left.to_string(), s.right.to_string(), (!unit.is_empty()).then(|| unit.to_owned())),
        Size::Tiny => (String::new(), String::new(), (!unit.is_empty()).then(|| unit.to_owned())),
    }
}

fn headers(model: &FlowModel, body: Rect, top: f32, columns: &Columns, size: Size, cx: &Ctx<'_>) -> Option<Vec<Mark>> {
    let st = &cx.styles.flow;
    let (left, right, unit) = heads(model, size);
    if left.is_empty() && right.is_empty() && unit.is_none() {
        return None;
    }
    let mut pen = Pen { cx, marks: Vec::new(), unshown: Vec::new(), said: widget_core::tooltip::Seen::new() };
    let row = (top, st.header_height);
    let ink = cx.ink(st.header_ink);
    let half = f32::midpoint(body.width(), 0.0);
    let (x0, x1) = ((columns.left - columns.left_label).max(body.x0), (columns.right + st.node_bar_width + columns.right_label).min(body.x1));
    if !left.is_empty() {
        pen.text(x0, row, cx.fit_whole(&left, st.header_font, half), ink);
    }
    if let Some(u) = &unit {
        let t = cx.fit_whole(u, st.header_font, half);
        let mid = if model.spec.0.form == Form::Centred { columns.centre + f32::midpoint(st.centre_bar_width, 0.0) } else { f32::midpoint(x0, x1) };
        pen.text(mid - f32::midpoint(t.width, 0.0), row, t, ink);
    }
    if !right.is_empty() {
        let t = cx.fit_whole(&right, st.header_font, half);
        pen.text(x1 - t.width, row, t, ink);
    }
    Some(pen.marks)
}

fn compatible(model: &FlowModel, next: &FlowModel) -> bool {
    model.spec.0.form == next.spec.0.form && model.edges.columns() == next.edges.columns()
}

fn aligned(plan: &Plan, now: &Geo, next: &Plan, ngeo: &Geo, nread: &Reading) -> (Geo, Reading) {
    let mut nodes = Vec::with_capacity(plan.entries.len());
    let mut entries = Vec::with_capacity(plan.entries.len());
    for (i, e) in plan.entries.iter().enumerate() {
        match next.position(&e.end) {
            Some(j) => {
                nodes.push(ngeo.nodes[j]);
                entries.push(nread.entries[j].clone());
            }
            None => {
                let g = now.nodes[i];
                let mid = g.bar.0 + f32::midpoint(g.bar.1, 0.0);
                nodes.push(NodeGeo { bar: (mid, 0.0), solid: 0.0, flows: 0.0, known: 0.0, total: g.total.map(|_| 0.0), ..g });
                entries.push(EntryRead { figure: Value::Zero, unaccounted: Unaccounted::None });
            }
        }
    }
    let mut links = Vec::with_capacity(plan.links.len());
    let mut values = Vec::with_capacity(plan.links.len());
    for (l, link) in plan.links.iter().enumerate() {
        match next.links.iter().position(|k| k.from == link.from && k.to == link.to) {
            Some(k) => {
                links.push(ngeo.links[k]);
                values.push(nread.links[k].clone());
            }
            None => {
                let g = now.links[l];
                let half = f32::midpoint(g.band, 0.0);
                links.push(LinkGeo { a: g.a + half, b: g.b + half, band: 0.0, stub: false });
                values.push(Value::Zero);
            }
        }
    }
    (Geo { nodes, links, extent: ngeo.extent, scale: ngeo.scale }, Reading { entries, links: values })
}

fn keep(prev: Option<&HashMap<Arc<str>, &Placed>>, p: &mut Placed, model: &FlowModel, previous: Option<&FlowModel>) {
    let Some(&was) = prev.and_then(|m| m.get(&p.subject)) else { return };
    let context = was.marks == p.marks && was.enter == p.enter && was.area == p.area && was.ring == p.ring && was.sem == p.sem && was.row == p.row && was.unshown == p.unshown;
    p.stamp = match (&p.row, previous) {
        (Some(k), Some(pm)) => {
            let (t, pt) = if p.edge { (&model.edges, &pm.edges) } else { (&model.nodes, &pm.nodes) };
            match (t.position(k), pt.position(k)) {
                (Some(i), Some(j)) => row_stamp((t, i), Some(((pt, j), was.stamp)), None, context),
                _ => Stamp::fresh(),
            }
        }
        _ if context => was.stamp,
        _ => Stamp::fresh(),
    };
}

pub fn collapsed(r: Rect, cx: &Ctx<'_>) -> Rect {
    let mid = f32::midpoint(r.y0, r.y1);
    let half = f32::midpoint(cx.hairline(), 0.0);
    Rect::new(r.x0, mid - half, r.x1, mid + half)
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum Same {
    Node(String),
    Link(String, String),
}

fn who(model: &FlowModel, cols: &Cols, end: &End) -> Option<String> {
    let End::Node(k) = end else { return None };
    let i = model.nodes.position(k)?;
    model.nodes.cell(i, cols.country).text().and_then(widget_core::TextValue::text).map(|t| t.as_str().to_owned())
}

fn same(model: &FlowModel, cols: &Cols, target: &FlowTarget) -> Option<Same> {
    match target {
        FlowTarget::Node(e) => who(model, cols, e).map(Same::Node),
        FlowTarget::Ribbon(a, b) => Some(Same::Link(who(model, cols, a)?, who(model, cols, b)?)),
        FlowTarget::Legend(_) => None,
    }
}

pub fn ink(p: &Placed) -> Option<Color> {
    p.marks.iter().find_map(|m| match m {
        Mark::Rect { ink, .. } | Mark::Band { ink, .. } => Some(*ink),
        _ => None,
    })
}

fn clicked(was: &FlowModel, model: &FlowModel) -> Option<Arc<str>> {
    let last = model.spec.0.drill.as_ref()?.trail.last()?;
    was.spec.0.drill.as_ref()?.parts.iter().find(|(_, into)| into.ids == last.ids).map(|(key, _)| Arc::clone(key))
}

fn recede(lens: Option<&FlowTarget>, plan: &Plan, placed: &mut [&mut Placed]) {
    let kept: HashSet<&End> = match lens {
        Some(FlowTarget::Node(n)) => plan.links.iter().filter(|l| &l.from == n || &l.to == n).flat_map(|l| [&l.from, &l.to]).chain([n]).collect(),
        Some(FlowTarget::Ribbon(a, b)) => [a, b].into_iter().collect(),
        _ => return,
    };
    for p in placed.iter_mut() {
        p.receded = match (&p.target, lens) {
            (FlowTarget::Node(e), _) => !kept.contains(e),
            (FlowTarget::Ribbon(a, b), Some(FlowTarget::Node(n))) => a != n && b != n,
            (t, Some(lens)) => t != lens,
            _ => false,
        };
    }
}

fn entering(previous: &Previous<'_, Flow>, model: &FlowModel, cols: &Cols, present: &[Key], placed: &mut [&mut Placed], cx: &Ctx<'_>) {
    let (was, pl) = (previous.model, &previous.layout);
    let before: HashSet<Key> = pl.present.iter().copied().collect();
    let now: HashSet<Key> = present.iter().copied().collect();
    let clicked = clicked(was, model);
    let mut gone: HashMap<Same, &Placed> = HashMap::default();
    for p in pl.links.iter().chain(&pl.nodes).filter(|p| !now.contains(&p.group)) {
        let Some(s) = same(was, &pl.cols, &p.target) else { continue };
        if clicked.as_deref().is_some_and(|c| p.row.as_ref().is_some_and(|r| r.as_str() == c)) {
            gone.insert(s, p);
        } else {
            gone.entry(s).or_insert(p);
        }
    }
    for p in placed.iter_mut().filter(|p| !before.contains(&p.group)) {
        let old = same(model, cols, &p.target).and_then(|s| gone.get(&s).copied());
        p.enter = Some(match old {
            Some(o) => Enter { from: o.sem.rect, tint: ink(o).zip(ink(p)).filter(|(a, b)| a != b).map(|(a, b)| a.tint_over(b)) },
            None => Enter { from: collapsed(p.sem.rect, cx), tint: None },
        });
    }
}

pub fn layout(model: &FlowModel, next: Option<&FlowModel>, state: &FlowState, body: Rect, cx: &Ctx<'_>, previous: Option<Previous<'_, Flow>>) -> FlowLayout {
    let previous = match previous {
        Some(p) if p.body == body && p.state == state && p.model == model && p.next == next => return p.layout,
        p => p,
    };
    let st = &cx.styles.flow;
    let size = Size::breakdown(body, cx);
    let cols = Cols::of(model).dealt(model, cx.tokens);
    let ix = Index::of(model, &cols);
    let reads = node_reads(model, &cols, &ix);
    let centred = model.spec.0.form == Form::Centred;
    let parts = cols.parts.len() > 1 && model.spec.0.legend.is_some() && model.spec.0.tint == Tint::Own;
    let unsure = |t: &widget_core::model::Table| t.rows().iter().any(|r| r.cells.iter().any(|c| c.value().is_some_and(|v| shown_of(v) != Shown::Exact)));
    let (head_l, head_r, head_u) = heads(model, size);
    let header_h = if !head_l.is_empty() || !head_r.is_empty() || head_u.is_some() { st.header_height } else { 0.0 };
    let compact_routes = !centred && body.width() < cx.styles.frame.compact_width;
    let mut sizes = Sizes::of(cx, centred);
    if compact_routes {
        sizes.node_max = st.label_min + st.node_gap;
        sizes.min = st.ribbon_min.max(st.node_bar_width);
    }
    let top = if size == Size::Tiny || (parts && !centred && body.width() < cx.styles.frame.compact_width) {
        Some(model.spec.0.top.unwrap_or(st.tiny_top_count).min(st.tiny_top_count))
    } else {
        model.spec.0.top
    };
    let wide = widget_core::paint::wide(body, cx) && widget_core::paint::plot_beside_legend(body, cx);
    let at = model.spec.0.legend.unwrap_or_default().shown(wide);
    let lines = widget_core::paint::legend_lines(at, body.height(), cx);
    let gap = if at == LegendAt::Side { cx.styles.legend.entry_gap + widget_core::paint::drill_cue_width(cx) } else { st.body_gap };
    let pass = |strip: (f32, f32)| {
        let split = legend_at::split(body, at, wide, strip.0, strip.1, if strip.0 > 0.0 || strip.1 > 0.0 { gap } else { 0.0 });
        let plot = if strip.0 > 0.0 || strip.1 > 0.0 { split.plot } else { body };
        let viewport = (plot.y1 - (plot.y0 + header_h + st.body_gap) - sizes.top).max(0.0);
        let natural = fold(model, &cols, &ix, &reads, slots(viewport, cx), top, state.others);
        let folded_next = next.filter(|n| compatible(model, n)).map(|n| {
            let nc = Cols::of(n).dealt(n, cx.tokens);
            let nix = Index::of(n, &nc);
            let nreads = node_reads(n, &nc, &nix);
            let nplan = fold(n, &nc, &nix, &nreads, slots(viewport, cx), top, state.others);
            (n, nc, nreads, nplan)
        });
        let order = ends_of(&natural);
        let plan = match &state.order {
            Some(held) => in_order(natural, &held.ends, model, &cols),
            None => natural,
        };
        let now = read(&plan, model, &cols, &reads);
        let fit_routes = |plan: &Plan, reading: &Reading| {
            let geo = geometry(plan, reading, viewport, &sizes);
            if compact_routes && geo.extent > viewport + cx.styles.frame.fit_slack {
                return geometry(plan, reading, viewport, &Sizes { min: st.ribbon_min, ..sizes });
            }
            geo
        };
        let geo = fit_routes(&plan, &now);
        let sparse = if geo.extent + 1.0 < viewport { geo.extent } else { f32::INFINITY };
        let columns = Columns::of_plan(plot, centred, size.named(), model, &cols, &plan, &now, sparse, cx);
        let next_geo = folded_next.map(|(n, nc, nreads, nplan)| {
            let nplan = in_order(nplan, &ends_of(&plan), n, &nc);
            let nread = read(&nplan, n, &nc, &nreads);
            let ngeo = fit_routes(&nplan, &nread);
            let (g, r) = aligned(&plan, &geo, &nplan, &ngeo, &nread);
            (g, nc, r)
        });
        let senders = senders(model, &cols, &plan, cx);
        let alike = alike(model, &cols, &plan, &senders, cx);
        let followed: Vec<&End> = plan.entries.iter().filter(|e| matches!(&e.end, End::Node(k) if model.nodes.position(k).is_some_and(|i| model.nodes.cell(i, cols.held).int().is_some_and(|h| h != 0)))).map(|e| &e.end).collect();
        let c = Ctxs { model, cols: &cols, ix: &ix, plan: &plan, now: &now, geo: &geo, then: next_geo.as_ref().map(|g| (&g.0, &g.2)), columns: &columns, cx, state, senders: &senders, alike: &alike, followed: &followed };
        let next_pair = next.zip(next_geo.as_ref().map(|g| &g.1));
        let links: Vec<Placed> = (0..plan.links.len()).filter_map(|l| place_link(&c, l, next_pair)).collect();
        let nodes: Vec<Placed> = (0..plan.entries.len()).map(|i| place_node(&c, i)).collect();
        let side_w = cx.styles.legend.side_width;
        let entries = legend_fit(legend(model, &cols, &nodes, &links, &alike, cx), if at == LegendAt::Side { side_w } else { body.width() }, widget_core::paint::Fold { lines, open: state.legend_open }, None, at, cx);
        let band = if entries.is_empty() || at == LegendAt::Side { 0.0 } else { legend_height(&entries, body.width(), body.height(), None, cx) };
        let side = if entries.is_empty() || at != LegendAt::Side { 0.0 } else { side_w };
        let striped_parts = if model.spec.0.tint == Tint::Own { alike } else { Vec::new() };
        (plan, geo, columns, links, nodes, entries, (band, side), plot, split.legend, striped_parts, order)
    };
    let guess = if parts || unsure(&model.nodes) || unsure(&model.edges) { (cx.styles.legend.row_height, 0.0) } else { (0.0, 0.0) };
    let first = pass(guess);
    let (plan, geo, columns, mut all_links, mut all_nodes, entries, legend_wh, plot, legend_rect, striped_parts, natural) = if first.6 == guess { first } else { pass(first.6) };
    let legend_rect = match at {
        LegendAt::Side => Rect::new(legend_rect.x0, legend_rect.y0, legend_rect.x1, (legend_rect.y0 + entries.len() as f32 * cx.styles.legend.row_height).min(body.y1)),
        _ => legend_rect,
    };
    let header_top = plot.y0;
    let content_top = header_top + header_h + st.body_gap;
    let viewport = (plot.y1 - content_top).max(0.0);
    let extent = geo.extent;
    let mut stops: Vec<Stop> = Vec::with_capacity(all_nodes.len() + all_links.len());
    for (p, i) in all_nodes.iter().zip(0..) {
        let g = geo.nodes[i];
        stops.push(Stop { target: p.target.clone(), span: g.slot, name: p.sem.name.clone() });
    }
    for p in &all_links {
        stops.push(Stop { target: p.target.clone(), span: (p.sem.rect.y0, p.sem.rect.height()), name: p.sem.name.clone() });
    }
    let present: Vec<Key> = all_links.iter().chain(&all_nodes).map(|p| p.group).collect();
    recede(lens(state), &plan, &mut all_links.iter_mut().chain(all_nodes.iter_mut()).collect::<Vec<_>>());
    let visible = |r: &Rect| r.y1 >= 0.0 && r.y0 <= viewport;
    all_links.retain(|p| visible(&p.sem.rect));
    all_nodes.retain(|p| visible(&p.sem.rect));
    if let Some(prev) = &previous {
        let mut placed: Vec<&mut Placed> = all_links.iter_mut().chain(all_nodes.iter_mut()).collect();
        if prev.model == model {
            let entered: HashMap<Key, Option<Enter>> = prev.layout.links.iter().chain(&prev.layout.nodes).map(|p| (p.group, p.enter)).collect();
            for p in &mut placed {
                p.enter = entered.get(&p.group).copied().flatten();
            }
        } else {
            entering(prev, model, &cols, &present, &mut placed, cx);
        }
    }
    let prev_model = previous.as_ref().map(|p| p.model);
    let prev_layout = previous.as_ref().map(|p| &p.layout);
    let prev_map: Option<HashMap<Arc<str>, &Placed>> = prev_layout.map(|l| l.links.iter().chain(&l.nodes).map(|p| (p.subject.clone(), p)).collect());
    for p in all_links.iter_mut().chain(all_nodes.iter_mut()) {
        keep(prev_map.as_ref(), p, model, prev_model);
    }
    let fixed_prev = prev_layout.map(|l| &l.fixed);
    let note: Option<String> = None;
    let has_legend = !entries.is_empty() && (legend_wh.0 > 0.0 || legend_wh.1 > 0.0);
    let legend = has_legend.then(|| {
        let stamp = match fixed_prev.and_then(|f| f.legend.as_ref()) {
            Some((r, e, n, s)) if *r == legend_rect && *e == entries && *n == note => *s,
            _ => Stamp::fresh(),
        };
        (legend_rect, entries, note, stamp)
    });
    let header_marks = headers(model, plot, header_top, &columns, size, cx);
    let headers = header_marks.map(|marks| {
        let stamp = match fixed_prev.and_then(|f| f.headers.as_ref()) {
            Some((m, s)) if *m == marks => *s,
            _ => Stamp::fresh(),
        };
        (marks, stamp)
    });
    let none = plan.entries.is_empty().then(|| {
        let mut pen = Pen { cx, marks: Vec::new(), unshown: Vec::new(), said: widget_core::tooltip::Seen::new() };
        pen.shows("flows", Shown::Exact);
        let stamp = match fixed_prev.and_then(|f| f.none.as_ref()) {
            Some((m, s)) if *m == pen.marks => *s,
            _ => Stamp::fresh(),
        };
        (pen.marks, stamp)
    });
    FlowLayout { body: plot, cols, striped_parts, plan, natural, stops, content_top, viewport, extent, fixed: Fixed { legend_stops: legend.as_ref().map(|(r, e, n, _)| widget_core::legend_toggle::stops(e, &widget_core::paint::legend_places(e, *r, n.as_deref(), at, cx), FlowTarget::Legend)).unwrap_or_default(), legend, legend_at: at, headers, none }, links: all_links, nodes: all_nodes, present, size, max_aspect: cx.styles.flow.max_aspect }
}

pub fn drawn(layout: &FlowLayout) -> Vec<Drawn> {
    let mut out = Vec::new();
    if let Some((marks, _)) = &layout.fixed.none {
        out.extend(marks.iter().filter_map(|m| match m {
            Mark::Shown { field, shown } => Some(Drawn { subject: Arc::from("flow"), fact: (*field).to_owned(), shown: *shown }),
            _ => None,
        }));
    }
    for p in layout.links.iter().chain(&layout.nodes) {
        out.extend(p.marks.iter().filter_map(|m| match m {
            Mark::Shown { field, shown } => Some(Drawn { subject: p.subject.clone(), fact: (*field).to_owned(), shown: *shown }),
            _ => None,
        }));
    }
    out
}
