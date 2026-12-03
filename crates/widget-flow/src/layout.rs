use std::collections::HashMap;
use std::sync::Arc;

use scene_marks::{BandEdges, Color, Key, Point, Rect, ShapedText, Stamp, Tween};
use scene_style::RadiusRole;
use widget_core::art::unshown;
use widget_core::ctx::baseline;
use widget_core::fit::{Priority, Slot, allocate, use_alt_for_group_with};
use widget_core::model::RowKey;
use widget_core::paint::LegendEntry;
use widget_core::stamp::row_stamp;
use widget_core::{Art, Ctx, Drawn, Formatted, ListState, Look, Previous, Rows, Shown, Value};

use crate::facts::{Cols, Index, Unaccounted, compose_edge, compose_node, ends_named, glides, name_of, others_label, shown_of, title};
use crate::family::Flow;
use crate::model::{FlowModel, Form, Side};
use crate::plan::{End, Entry, Geo, LinkGeo, NodeGeo, Plan, Reading, Sizes, fold, geometry, node_reads, read, slots};
use crate::ribbon::{Curve, Ends};

const AT_LEAST: &str = "\u{2265}";
const NOT_RECORDED: &str = "Not recorded";
const PARTLY: &str = "Partly recorded";
const UNACCOUNTED: &str = "Unaccounted";
pub const MEMBERSHIP: &str = "Which partners are folded is not known";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FlowTarget {
    Node(End),
    Ribbon(End, End),
}

impl FlowTarget {
    pub fn id(&self) -> Arc<str> {
        match self {
            FlowTarget::Node(e) => Arc::from(e.id()),
            FlowTarget::Ribbon(a, b) => Arc::from(crate::model::joined(&a.id(), &b.id())),
        }
    }

    fn touches(&self, end: &End) -> bool {
        match self {
            FlowTarget::Node(e) => e == end,
            FlowTarget::Ribbon(a, b) => a == end || b == end,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FlowState {
    pub list: ListState<FlowTarget>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Rect { rect: Tween<Rect>, radius: f32, ink: Color },
    Hatch { rect: Tween<Rect> },
    Band { x: (f32, f32), edges: Tween<BandEdges>, curvature: f32, ink: Color },
    BandHatch { x: (f32, f32), edges: Tween<BandEdges>, curvature: f32 },
    Line { ends: Tween<(Point, Point)>, width: f32, ink: Color },
    Text { origin: Point, text: ShapedText, ink: Color },
    Art { rect: Rect, art: Art, radius: f32 },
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
    pub area: Option<Rect>,
    pub ring: Option<Rect>,
    pub sem: Sem,
    pub row: Option<RowKey>,
    pub edge: bool,
    pub unshown: Vec<Arc<str>>,
    pub stamp: Stamp,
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
    pub headers: Option<(Vec<Mark>, Stamp)>,
    pub none: Option<(Vec<Mark>, Stamp)>,
}

#[derive(Clone, Debug)]
pub struct FlowLayout {
    pub body: Rect,
    pub cols: Cols,
    pub plan: Plan,
    pub stops: Vec<Stop>,
    pub content_top: f32,
    pub viewport: f32,
    pub extent: f32,
    pub scroll: f32,
    pub fixed: Fixed,
    pub links: Vec<Placed>,
    pub nodes: Vec<Placed>,
}

impl FlowLayout {
    pub fn offset(&self) -> f32 {
        self.content_top - self.scroll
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

pub fn layout(model: &FlowModel, next: Option<&FlowModel>, state: &FlowState, body: Rect, cx: &Ctx<'_>) -> FlowLayout {
    layout_from(model, next, state, body, cx, None)
}

pub fn relayout(model: &FlowModel, next: Option<&FlowModel>, state: &FlowState, body: Rect, cx: &Ctx<'_>, previous: Previous<'_, Flow>) -> FlowLayout {
    layout_from(model, next, state, body, cx, Some(previous))
}

struct Columns {
    left: f32,
    right: f32,
    centre: f32,
    left_label: f32,
    right_label: f32,
    use_tags_left: bool,
    use_tags_right: bool,
}

impl Columns {
    fn of_plan(body: Rect, centred: bool, model: &FlowModel, cols: &Cols, plan: &Plan, now: &Reading, cx: &Ctx<'_>) -> Self {
        let st = &cx.styles.flow;
        let tab_w = cx.styles.table.partial_tab_w;
        let name_style = cx.ty(st.name_font);
        let fig_style = cx.ty(st.figure_font);
        let at_least_w = cx.text.width(AT_LEAST, &fig_style);
        let fmt = crate::facts::format_of(model, cols);

        let entry_info = |i: usize| -> (f32, f32, f32, f32, String, bool, Option<&str>) {
            let e = &plan.entries[i];
            let printed = widget_core::fact::printed(&now.entries[i].figure, &fmt);
            let fig_w = cx.text.width(&figure_text(&printed), &fig_style);
            let bound = printed.look == Look::AtLeast;
            let partial = printed.look == Look::Partial;
            let extra = if bound { at_least_w + st.label_gap } else { 0.0 } + if partial { tab_w + st.label_gap } else { 0.0 };
            match &e.end {
                End::Others(_) => {
                    let drawn = others_label(model, e.members.len());
                    (0.0, fig_w, extra, 0.0, drawn, false, None)
                }
                End::Node(k) => {
                    let Some(j) = model.nodes.position(k) else {
                        return (0.0, fig_w, extra, 0.0, k.as_str().to_owned(), false, None);
                    };
                    let art = model.nodes.cell(j, cols.art).art();
                    let flag_w = if art.is_some() { st.flag_w + st.flag_gap } else { 0.0 };
                    let named = model.nodes.cell(j, cols.name).text().map(name_of);
                    let (drawn, missing, name_partial) = match named {
                        Some(f) => {
                            let m = f.look.is_missing();
                            let p = matches!(f.look, Look::Partial | Look::AtLeast);
                            (f.drawn, m, p)
                        }
                        None => (k.as_str().to_owned(), false, false),
                    };
                    let name_partial_w = if name_partial { tab_w + st.label_gap } else { 0.0 };
                    let tag = (!missing)
                        .then(|| model.nodes.cell(j, cols.country).text().and_then(widget_core::TextValue::text).map(|t| t.as_str()).filter(|s| !s.is_empty()))
                        .flatten();
                    (flag_w, fig_w, extra, name_partial_w, drawn, missing, tag)
                }
            }
        };

        let mut want = [(0.0f32, 0.0f32); 2];
        let mut left_indices = Vec::new();
        let mut right_indices = Vec::new();
        for (i, e) in plan.entries.iter().enumerate() {
            let side = match e.side {
                Side::Left => 0,
                Side::Right => 1,
                Side::Centre => continue,
            };
            let (flag_w, fig_w, extra, name_partial_w, drawn, missing, tag) = entry_info(i);
            let around = flag_w + name_partial_w + fig_w + extra + st.label_gap + st.label_gap;
            let named = cx.text.width(&drawn, &name_style);
            let tagged = tag.filter(|_| !missing).map_or(named, |t| cx.text.width(t, &name_style));
            want[side] = (want[side].0.max(around + named), want[side].1.max(around + tagged));
            if side == 0 { left_indices.push(i) } else { right_indices.push(i) }
        }

        let total = (body.width() - st.node_bar_width - st.node_bar_width).max(0.0);
        let ribbon_min = if centred { st.ribbon_centred_min_span } else { st.ribbon_min_span }.max((body.width() * st.ribbon_min_ratio).round());
        let side_slot = |has: bool, want: f32| {
            if has {
                Slot { min: st.label_width_min, desired: want.ceil().max(st.label_width_min), max: st.label_width_max, priority: Priority::Primary, grow: false }
            } else {
                Slot { min: 0.0, desired: 0.0, max: 0.0, priority: Priority::Primary, grow: false }
            }
        };
        let rooms = |want_left: f32, want_right: f32| {
            let slots = [
                side_slot(!left_indices.is_empty(), want_left),
                Slot { min: ribbon_min, desired: ribbon_min, max: total, priority: Priority::Secondary, grow: true },
                side_slot(!right_indices.is_empty(), want_right),
            ];
            let allocated = allocate(total, &slots);
            (allocated[0].round(), allocated[2].round())
        };

        let side_uses_tags = |indices: &[usize], room: f32| {
            use_alt_for_group_with(
                indices,
                indices.len(),
                |&i| {
                    let (_, _, _, _, drawn, missing, tag) = entry_info(i);
                    if missing || tag.is_none() { 0 } else { drawn.len().max(1) }
                },
                |&i| {
                    let (flag_w, fig_w, extra, name_partial_w, drawn, missing, tag) = entry_info(i);
                    let _ = tag?;
                    if missing {
                        return Some(true);
                    }
                    let avail = (room - flag_w - st.label_gap - st.label_gap - extra - name_partial_w).max(0.0);
                    let min_name = st.name_min_width.min(avail);
                    let fig_max = (avail - min_name).max(0.0);
                    let name_room = (avail - fig_w.min(fig_max)).max(0.0);
                    Some(cx.text.width(&drawn, &name_style) <= name_room)
                },
            )
        };
        let pick = |side: usize, tags: bool| if tags { want[side].1 } else { want[side].0 };
        let mut use_tags_left = side_uses_tags(&left_indices, rooms(want[0].0, want[1].1).0);
        let mut use_tags_right = side_uses_tags(&right_indices, rooms(want[0].1, want[1].0).1);
        let (mut left_label, mut right_label) = rooms(pick(0, use_tags_left), pick(1, use_tags_right));
        let squeezed_left = !use_tags_left && side_uses_tags(&left_indices, left_label);
        let squeezed_right = !use_tags_right && side_uses_tags(&right_indices, right_label);
        if squeezed_left || squeezed_right {
            use_tags_left |= squeezed_left;
            use_tags_right |= squeezed_right;
            (left_label, right_label) = rooms(pick(0, use_tags_left), pick(1, use_tags_right));
        }
        let left = body.x0 + left_label;
        let right = (body.x1 - right_label - st.node_bar_width).max(left + st.node_bar_width);
        let centre = (f32::midpoint(left + st.node_bar_width, right) - f32::midpoint(st.centre_bar_width, 0.0)).round();
        Columns { left, right, centre, left_label, right_label, use_tags_left, use_tags_right }
    }

    fn bar(&self, side: Side) -> f32 {
        match side {
            Side::Left => self.left,
            Side::Right => self.right,
            Side::Centre => self.centre,
        }
    }

    fn label_room(&self, side: Side) -> f32 {
        match side {
            Side::Left => self.left_label,
            Side::Right => self.right_label,
            Side::Centre => 0.0,
        }
    }

    fn use_tags(&self, side: Side) -> bool {
        match side {
            Side::Left => self.use_tags_left,
            Side::Right => self.use_tags_right,
            Side::Centre => false,
        }
    }
}

fn width_of(side: Side, cx: &Ctx<'_>) -> f32 {
    if side == Side::Centre { cx.styles.flow.centre_bar_width } else { cx.styles.flow.node_bar_width }
}

fn alpha(c: Color, opacity: f32) -> Color {
    c.with_alpha(f32::from(c.a()) / f32::from(u8::MAX) * opacity)
}

fn lens(state: &FlowState) -> Option<&FlowTarget> {
    let l = &state.list;
    l.hover.as_ref().or(l.pinned.as_ref()).or(if l.keyboard { l.focus.as_ref() } else { None })
}

fn focused<'a>(state: &'a FlowState) -> Option<&'a FlowTarget> {
    let l = &state.list;
    if l.keyboard { l.focus.as_ref() } else { None }
}

struct Pen<'a, 'b> {
    cx: &'a Ctx<'b>,
    marks: Vec<Mark>,
    unshown: Vec<Arc<str>>,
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

    fn hatch(&mut self, rect: impl Into<Tween<Rect>>) {
        self.marks.push(Mark::Hatch { rect: rect.into() });
    }

    fn tab(&mut self, x: f32, row: (f32, f32)) {
        let t = &self.cx.styles.table;
        self.hatch(Rect::from_size(x, (f32::midpoint(row.0, row.0 + row.1) - f32::midpoint(t.partial_tab_h, 0.0)).round(), t.partial_tab_w, t.partial_tab_h));
    }
}

pub fn figure_text(f: &Formatted) -> String {
    if f.look.is_missing() { widget_core::format::NOT_APPLICABLE_LABEL.to_owned() } else { f.drawn.clone() }
}

fn ink_of(f: &Formatted, normal: Color, cx: &Ctx<'_>) -> Color {
    if f.look.is_missing() { cx.ink(cx.styles.flow.missing_ink) } else { normal }
}

struct Label<'a> {
    name: Formatted,
    tag: Option<&'a str>,
    use_tags: bool,
    figure: Formatted,
    art: Option<&'a Art>,
    muted: bool,
}

fn label(pen: &mut Pen<'_, '_>, side: Side, bar_x: f32, row: (f32, f32), room: f32, l: &Label<'_>) {
    let cx = pen.cx;
    let st = &cx.styles.flow;
    let tab_w = cx.styles.table.partial_tab_w;
    let bound = l.figure.look == Look::AtLeast;
    let partial = l.figure.look == Look::Partial;
    let name_partial = matches!(l.name.look, Look::Partial | Look::AtLeast);
    let sign = bound.then(|| cx.shape(AT_LEAST, st.figure_font, None));
    let extra = sign.as_ref().map_or(0.0, |s| s.width + st.label_gap) + if partial { tab_w + st.label_gap } else { 0.0 };
    let name_partial_w = if name_partial { tab_w + st.label_gap } else { 0.0 };
    let flag = if l.art.is_some() { st.flag_w + st.flag_gap } else { 0.0 };
    let avail = (room - flag - st.label_gap - st.label_gap - extra - name_partial_w).max(0.0);
    let min_name = st.name_min_width.min(avail);
    let fig_max = (avail - min_name).max(0.0);
    let room_beside = |figure: &ShapedText| (avail - figure.width).max(0.0);
    let worded = l.figure.look.is_missing().then(|| cx.shape(NOT_RECORDED, st.figure_font, None)).filter(|w| w.width <= fig_max && cx.text.width(&l.name.drawn, &cx.ty(st.name_font)) <= room_beside(w));
    let figure = worded.unwrap_or_else(|| {
        let raw = cx.shape(&figure_text(&l.figure), st.figure_font, None);
        if raw.width <= fig_max { raw } else { cx.fit_label(&figure_text(&l.figure), st.figure_font, fig_max) }
    });
    let name_room = room_beside(&figure);
    let name_ink = if l.muted { cx.ink(st.muted_ink) } else { cx.ink(st.name_ink) };
    let name = cx.fit_group_label(&l.name.drawn, l.tag, l.use_tags, st.name_font, name_room);
    let fig_ink = ink_of(&l.figure, cx.ink(st.figure_ink), cx);
    let name_ink = ink_of(&l.name, name_ink, cx);
    let flag_y = (f32::midpoint(row.0, row.0 + row.1) - f32::midpoint(st.flag_h, 0.0)).round();
    let picture = |pen: &mut Pen<'_, '_>, x: f32| {
        if let Some(a) = l.art {
            pen.marks.push(Mark::Art { rect: Rect::from_size(x, flag_y, st.flag_w, st.flag_h), art: a.clone(), radius: st.flag_radius });
            if let Some(n) = unshown(a, cx) {
                pen.unshown.push(n);
                pen.shows("art", Shown::Missing);
            }
        }
    };
    match side {
        Side::Left => {
            let mut x = bar_x - st.label_gap;
            if partial {
                x -= tab_w;
                pen.tab(x, row);
                x -= st.label_gap;
            }
            x -= figure.width;
            pen.text(x, row, figure, fig_ink);
            if let Some(s) = sign {
                x -= st.label_gap + s.width;
                pen.text(x, row, s, cx.ink(st.muted_ink));
            }
            x -= st.label_gap + name.width;
            pen.text(x, row, name, name_ink);
            if name_partial {
                pen.tab(x - st.label_gap - tab_w, row);
                x -= st.label_gap + tab_w;
            }
            picture(pen, x - st.flag_gap - st.flag_w);
        }
        _ => {
            let mut x = bar_x + width_of(side, cx) + st.label_gap;
            if l.art.is_some() {
                picture(pen, x);
                x += st.flag_w + st.flag_gap;
            }
            x += pen.text(x, row, name, name_ink) + st.label_gap;
            if name_partial {
                pen.tab(x, row);
                x += tab_w + st.label_gap;
            }
            if let Some(s) = sign {
                x += pen.text(x, row, s, cx.ink(st.muted_ink)) + st.label_gap;
            }
            x += pen.text(x, row, figure, fig_ink);
            if partial {
                pen.tab(x + st.label_gap, row);
            }
        }
    }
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
    let mut pen = Pen { cx, marks: Vec::new(), unshown: Vec::new() };
    let radius = cx.radius(RadiusRole::Mark).min(f32::midpoint(w, 0.0));
    let (ink, muted) = match (&e.end, e.side) {
        (End::Others(_), _) => (cx.ink(st.others_mark), true),
        (_, Side::Centre) => (cx.ink(st.centre_mark), false),
        _ => (cx.ink(st.node_mark), false),
    };
    let accounted = |g: &NodeGeo, u: &Unaccounted| if matches!(u, Unaccounted::Some(_)) { g.known.min(g.solid) } else { g.solid };
    let then = c.then.filter(|(_, r)| glides(&read.figure, &r.entries[i].figure) && matches!(r.entries[i].unaccounted, Unaccounted::Some(_)) == matches!(read.unaccounted, Unaccounted::Some(_))).map(|(t, r)| (t.nodes[i], &r.entries[i].unaccounted));
    let bar_state = shown_of(&read.figure);
    let solid = accounted(&g, &read.unaccounted);
    let glide = then.filter(|_| read.figure.measured().is_some() && solid > 0.0).map(|(t, u)| (t, accounted(&t, u))).filter(|(_, s)| *s > 0.0);
    if read.figure.measured().is_some() {
        if solid > 0.0 {
            let now = bar_rect(x, w, &g, solid);
            let to = glide.map_or(now, |(t, s)| bar_rect(x, w, &t, s));
            pen.marks.push(Mark::Rect { rect: Tween::new(now, to), radius, ink });
        }
        if matches!(read.figure, Value::Partial { .. }) {
            let y0 = (g.bar.0 + g.solid - st.missing_ribbon_height).max(g.bar.0);
            pen.hatch(Rect::from_size(x, y0, w, st.missing_ribbon_height));
        }
    } else if read.figure.reason().is_some() && !matches!(read.figure, Value::NotApplicable(_)) {
        pen.hatch(Rect::from_size(x, g.bar.0, w, g.bar.1.max(st.missing_ribbon_height)));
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
            pen.hatch(Tween::new(now, then.map_or(now, |(t, u)| rest(&t, u))));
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
    let (name, tag, art, spoken, printed) = match &e.end {
        End::Others(_) => {
            let label_text = others_label(m, e.members.len());
            let figure = widget_core::fact::printed(&read.figure, &crate::facts::format_of(m, c.cols));
            let side = e.side;
            let unsure = c.plan.unsure.iter().find(|(s, _)| *s == side).map(|(_, r)| r);
            let mut spoken = format!("{label_text}: {}", figure.spoken);
            for j in e.members.iter().filter_map(|k| m.nodes.position(k)) {
                spoken.push_str(", ");
                match m.nodes.cell(j, c.cols.name).text() {
                    Some(widget_core::TextValue::Known(t)) => spoken.push_str(t.as_str()),
                    Some(t) => spoken.push_str(&name_of(t).spoken),
                    None => {}
                }
            }
            if let Some(r) = unsure {
                spoken.push_str(&format!(". {MEMBERSHIP}: {r}"));
            }
            if unsure.is_some() {
                pen.shows("membership", Shown::Withheld);
            }
            let name = Formatted { look: Look::Figure, drawn: label_text.clone(), exact: label_text.clone(), spoken: label_text, reason: None };
            (name, None, None, spoken, figure)
        }
        End::Node(k) => {
            let j = m.nodes.position(k).expect("a planned node");
            let f = compose_node(m, c.cols, c.ix, j);
            let printed = f.figure().text().clone();
            let art = if e.side == Side::Centre { None } else { f.art };
            let mut facts = f;
            facts.unshown = art.and_then(|a| unshown(a, cx)).into_iter().collect();
            let named = facts.named();
            let tag = (!named.look.is_missing())
                .then(|| facts.country.and_then(widget_core::TextValue::text).map(|t| t.as_str()).filter(|s| !s.is_empty()))
                .flatten();
            (named, tag, art, facts.speech(m), printed)
        }
    };
    let row = g.bar;
    if e.side == Side::Centre {
        let room = (c.columns.right - c.columns.left - st.node_bar_width).max(0.0);
        let text = cx.fit_label_or(&name.drawn, tag, st.name_font, room);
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
            &Label { name: name.clone(), tag, use_tags: c.columns.use_tags(e.side), figure: printed.clone(), art, muted: muted || name.look.is_missing() },
        );
    }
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
        area: Some(slot),
        ring,
        sem: Sem { rect: slot, name: name.spoken, printed: figure_text(&printed), spoken },
        row: row_key,
        edge: false,
        unshown: pen.unshown,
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

fn band_ink(c: &Ctxs<'_, '_>, from: &End) -> Color {
    let cx = c.cx;
    match from {
        End::Node(k) => c.model.nodes.position(k).and_then(|i| c.model.nodes.cell(i, c.cols.paint).paint()).map_or_else(|| cx.ink(cx.styles.flow.ribbon_mark), |p| p.resolve(cx.tokens)),
        End::Others(_) => cx.ink(cx.styles.flow.ribbon_mark),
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
    let opacity = if lit { st.ribbon_hover_opacity } else { st.ribbon_opacity } * if others { st.others_opacity } else { 1.0 };
    let mut pen = Pen { cx, marks: Vec::new(), unshown: Vec::new() };
    let now = Ends { a: g.a, b: g.b, width: g.band };
    let then = c.then.filter(|(_, r)| glides(value, &r.links[l])).map(|(t, _)| t.links[l]).map(|t| Ends { a: t.a, b: t.b, width: t.band });
    let single = (link.edges.len() == 1 && !others).then(|| c.model.edges.position(&link.edges[0])).flatten();
    let facts = single.map(|e| compose_edge(c.model, c.cols, e));
    let split = facts.as_ref().filter(|f| f.split_drawn());
    let x = curve.x();
    let k = curve.curvature;
    let next_parts: Option<(f64, Vec<f64>, bool)> = split.zip(next).zip(then.as_ref()).and_then(|((f, (nm, nc)), _)| {
        let e = nm.edges.position(&link.edges[0])?;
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
                    let ink = p.paint.map_or_else(|| cx.ink(st.ribbon_mark), |pt| pt.resolve(cx.tokens));
                    pen.marks.push(Mark::Band { x, edges: curve.tween(&part_now, part_then.as_ref()), curvature: k, ink: alpha(ink, opacity) });
                }
                if f.unattributed() || moving.is_some_and(|(_, (_, _, grows))| *grows) {
                    let rest_now = Ends { a: now.a + off_now, b: now.b + off_now, width: (now.width - off_now).max(0.0) };
                    let rest_then = moving.map(|(t, _)| Ends { a: t.a + off_then, b: t.b + off_then, width: (t.width - off_then).max(0.0) });
                    pen.marks.push(Mark::BandHatch { x, edges: curve.tween(&rest_now, rest_then.as_ref()), curvature: k });
                }
                if f.unattributed() {
                    pen.shows("split", Shown::Partial);
                }
            }
            None => pen.marks.push(Mark::Band { x, edges: curve.tween(&now, then.as_ref()), curvature: k, ink: alpha(band_ink(c, &link.from), opacity) }),
        }
    }
    let unread = st.missing_ribbon_height;
    if g.stub {
        pen.marks.push(Mark::BandHatch { x, edges: curve.tween(&now.below(unread), None), curvature: k });
    }
    let bounds = curve.bounds(&Ends { width: g.band + if g.stub { unread } else { 0.0 }, ..now });
    pen.shows("amount", shown_of(value));
    if facts.as_ref().is_some_and(|f| f.split.is_some()) {
        pen.shows("split", Shown::Withheld);
    }
    let ring = (focused(c.state) == Some(&target)).then_some(bounds);
    let (from_name, to_name) = ends_names(c, link);
    let t = title(c.model, &from_name, &to_name);
    let printed = widget_core::fact::printed(value, &crate::facts::format_of(c.model, c.cols));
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
        area: None,
        ring,
        sem: Sem { rect: bounds, name: t, printed: figure_text(&printed), spoken },
        row: single.map(|e| c.model.edges.rows()[e].key.clone()),
        edge: true,
        unshown: Vec::new(),
        stamp: Stamp::fresh(),
    })
}

pub fn end_name(m: &FlowModel, cols: &Cols, plan: &Plan, end: &End) -> String {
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

fn legend(model: &FlowModel, cols: &Cols, nodes: &[Placed], links: &[Placed], cx: &Ctx<'_>) -> Vec<LegendEntry> {
    let shown = |fields: &[&str], s: &[Shown]| nodes.iter().chain(links).any(|p| p.marks.iter().any(|m| matches!(m, Mark::Shown { field, shown } if fields.contains(field) && s.contains(shown))));
    let mut entries = Vec::new();
    if cols.parts.len() > 1 {
        for &(_, p) in &cols.parts {
            let r = &model.parts.rows()[p];
            let label = r.cells[cols.part_name].text().map_or_else(|| r.key.as_str().to_owned(), |t| crate::facts::text_of(t, "Part").drawn);
            let colour = r.cells[cols.part_paint].paint().map_or_else(|| cx.ink(cx.styles.flow.ribbon_mark), |p| p.resolve(cx.tokens));
            entries.push(LegendEntry { label, colour, hatched: false });
        }
    }
    if shown(&["bar", "amount", "unaccounted"], &[Shown::Missing]) {
        entries.push(LegendEntry { label: NOT_RECORDED.into(), colour: Color::TRANSPARENT, hatched: true });
    }
    if shown(&["bar", "amount", "figure", "name", "unaccounted", "split"], &[Shown::Partial, Shown::AtLeast]) {
        entries.push(LegendEntry { label: PARTLY.into(), colour: Color::TRANSPARENT, hatched: true });
    }
    if shown(&["unaccounted"], &[Shown::Exact]) {
        entries.push(LegendEntry { label: UNACCOUNTED.into(), colour: Color::TRANSPARENT, hatched: true });
    }
    entries
}

fn headers(model: &FlowModel, body: Rect, top: f32, columns: &Columns, cx: &Ctx<'_>) -> Option<Vec<Mark>> {
    let st = &cx.styles.flow;
    let s = &model.spec.0;
    if s.left.is_empty() && s.right.is_empty() && s.unit.is_none() {
        return None;
    }
    let mut pen = Pen { cx, marks: Vec::new(), unshown: Vec::new() };
    let row = (top, st.header_height);
    let ink = cx.ink(st.header_ink);
    let half = f32::midpoint(body.width(), 0.0);
    if !s.left.is_empty() {
        pen.text(body.x0, row, cx.fit_label(&s.left, st.header_font, half), ink);
    }
    if let Some(u) = &s.unit {
        let t = cx.fit_label(u, st.header_font, half);
        let mid = if s.form == Form::Centred { columns.centre + f32::midpoint(st.centre_bar_width, 0.0) } else { f32::midpoint(body.x0, body.x1) };
        pen.text(mid - f32::midpoint(t.width, 0.0), row, t, ink);
    }
    if !s.right.is_empty() {
        let t = cx.fit_label(&s.right, st.header_font, half);
        pen.text(body.x1 - t.width, row, t, ink);
    }
    Some(pen.marks)
}

fn compatible(model: &FlowModel, next: &FlowModel, plan: &Plan, cols: &Cols) -> bool {
    model.spec.0.form == next.spec.0.form
        && model.edges.columns() == next.edges.columns()
        && plan.entries.iter().all(|e| {
            e.members.iter().all(|k| match (model.nodes.position(k), next.nodes.position(k)) {
                (Some(i), Some(j)) => model.nodes.cell(i, cols.side) == next.nodes.cell(j, cols.side),
                _ => false,
            })
        })
}

fn keep(prev: Option<&HashMap<Arc<str>, &Placed>>, p: &mut Placed, model: &FlowModel, previous: Option<&FlowModel>) {
    let Some(&was) = prev.and_then(|m| m.get(&p.subject)) else { return };
    let context = was.marks == p.marks && was.area == p.area && was.ring == p.ring && was.sem == p.sem && was.row == p.row && was.unshown == p.unshown;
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

fn layout_from(model: &FlowModel, next: Option<&FlowModel>, state: &FlowState, body: Rect, cx: &Ctx<'_>, previous: Option<Previous<'_, Flow>>) -> FlowLayout {
    let previous = match previous {
        Some(p) if p.body == body && p.state == state && p.model == model && p.next == next => return p.layout,
        p => p,
    };
    let st = &cx.styles.flow;
    let cols = Cols::of(model);
    let ix = Index::of(model, &cols);
    let reads = node_reads(model, &cols, &ix);
    let centred = model.spec.0.form == Form::Centred;
    let parts = cols.parts.len() > 1;
    let unsure = |t: &widget_core::model::Table| t.rows().iter().any(|r| r.cells.iter().any(|c| c.value().is_some_and(|v| shown_of(v) != Shown::Exact)));
    let s = &model.spec.0;
    let header_h = if !s.left.is_empty() || !s.right.is_empty() || s.unit.is_some() { st.header_height } else { 0.0 };
    let sizes = Sizes::of(cx, centred);
    let pass = |strip: f32| {
        let viewport = (body.y1 - (body.y0 + strip + header_h + st.body_gap) - sizes.top).max(0.0);
        let plan = fold(model, &cols, &reads, slots(viewport, cx));
        let now = read(&plan, model, &cols, &reads);
        let geo = geometry(&plan, &now, viewport, &sizes);
        let columns = Columns::of_plan(body, centred, model, &cols, &plan, &now, cx);
        let next_geo = next.filter(|n| compatible(model, n, &plan, &cols)).map(|n| {
            let nc = Cols::of(n);
            let nix = Index::of(n, &nc);
            let r = read(&plan, n, &nc, &node_reads(n, &nc, &nix));
            (geometry(&plan, &r, viewport, &sizes), nc, r)
        });
        let c = Ctxs { model, cols: &cols, ix: &ix, plan: &plan, now: &now, geo: &geo, then: next_geo.as_ref().map(|g| (&g.0, &g.2)), columns: &columns, cx, state };
        let next_pair = next.zip(next_geo.as_ref().map(|g| &g.1));
        let links: Vec<Placed> = (0..plan.links.len()).filter_map(|l| place_link(&c, l, next_pair)).collect();
        let nodes: Vec<Placed> = (0..plan.entries.len()).map(|i| place_node(&c, i)).collect();
        let entries = legend(model, &cols, &nodes, &links, cx);
        let note = (!plan.unsure.is_empty()).then(|| MEMBERSHIP.to_owned());
        let height = if entries.is_empty() && note.is_none() { 0.0 } else { widget_core::paint::legend_height(&entries, body.width(), body.height(), note.as_deref(), cx) };
        (plan, geo, columns, links, nodes, (entries, note), height)
    };
    let guess = if parts || unsure(&model.nodes) || unsure(&model.edges) { cx.styles.legend.row_height } else { 0.0 };
    let first = pass(guess);
    let (plan, geo, columns, mut all_links, mut all_nodes, (entries, note), legend_h) = if first.6 == guess { first } else { pass(first.6) };
    let header_top = body.y0 + legend_h;
    let content_top = header_top + header_h + st.body_gap;
    let viewport = (body.y1 - content_top).max(0.0);
    let extent = geo.extent;
    let scroll = state.list.scroll.clamp(0.0, (extent - viewport).max(0.0));
    let mut stops: Vec<Stop> = Vec::with_capacity(all_nodes.len() + all_links.len());
    for (p, i) in all_nodes.iter().zip(0..) {
        let g = geo.nodes[i];
        stops.push(Stop { target: p.target.clone(), span: g.slot, name: p.sem.name.clone() });
    }
    for p in &all_links {
        stops.push(Stop { target: p.target.clone(), span: (p.sem.rect.y0, p.sem.rect.height()), name: p.sem.name.clone() });
    }
    let visible = |r: &Rect| r.y1 >= scroll && r.y0 <= scroll + viewport;
    all_links.retain(|p| visible(&p.sem.rect));
    all_nodes.retain(|p| visible(&p.sem.rect));
    let prev_model = previous.as_ref().map(|p| p.model);
    let prev_layout = previous.as_ref().map(|p| &p.layout);
    let prev_map: Option<HashMap<Arc<str>, &Placed>> = prev_layout.map(|l| l.links.iter().chain(&l.nodes).map(|p| (p.subject.clone(), p)).collect());
    for p in all_links.iter_mut().chain(all_nodes.iter_mut()) {
        keep(prev_map.as_ref(), p, model, prev_model);
    }
    let legend_rect = Rect::new(body.x0, body.y0, body.x1, body.y0 + legend_h);
    let fixed_prev = prev_layout.map(|l| &l.fixed);
    let legend = (!entries.is_empty() || note.is_some()).then(|| {
        let stamp = match fixed_prev.and_then(|f| f.legend.as_ref()) {
            Some((r, e, n, s)) if *r == legend_rect && *e == entries && *n == note => *s,
            _ => Stamp::fresh(),
        };
        (legend_rect, entries, note, stamp)
    });
    let header_marks = headers(model, body, header_top, &columns, cx);
    let headers = header_marks.map(|marks| {
        let stamp = match fixed_prev.and_then(|f| f.headers.as_ref()) {
            Some((m, s)) if *m == marks => *s,
            _ => Stamp::fresh(),
        };
        (marks, stamp)
    });
    let none = plan.entries.is_empty().then(|| {
        let text = cx.wrap(&model.spec.0.none, st.none_font, body.width().max(0.0));
        let mut pen = Pen { cx, marks: Vec::new(), unshown: Vec::new() };
        let line = cx.ty(st.none_font).line_height;
        let mut y = f32::midpoint(body.y0, body.y1) - f32::midpoint(line * text.len() as f32, 0.0);
        for t in text {
            let x = f32::midpoint(body.x0, body.x1) - f32::midpoint(t.width, 0.0);
            pen.text(x, (y, line), t, cx.ink(st.muted_ink));
            y += line;
        }
        pen.shows("flows", Shown::Exact);
        let stamp = match fixed_prev.and_then(|f| f.none.as_ref()) {
            Some((m, s)) if *m == pen.marks => *s,
            _ => Stamp::fresh(),
        };
        (pen.marks, stamp)
    });
    FlowLayout { body, cols, plan, stops, content_top, viewport, extent, scroll, fixed: Fixed { legend, headers, none }, links: all_links, nodes: all_nodes }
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
