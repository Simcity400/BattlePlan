use std::collections::HashMap;
use std::sync::Arc;

use scene_marks::{Color, Corners, Key, Point, Rect, ShapedText, Stamp};
use scene_style::TypeRole;
use widget_core::ctx::{Ctx, baseline, mix, readable_on};
use widget_core::model::RowKey;
use widget_core::{Art, ListState, Previous, Rows, Shown as Seen, Value};

use crate::facts;
use crate::family::Breakdown;
use crate::level::{self, Colour, Level, Memory, Piece, Room, Rules, Shade, Shown, Step, Tree};
use crate::model::{BreakdownModel, Detail, Form, col};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Size {
    Tiny,
    Compressed,
    Medium,
    Wide,
}

impl Size {
    pub fn of(body: Rect, cx: &Ctx<'_>) -> Self {
        let st = &cx.styles.breakdown;
        let width = body.width() + cx.styles.frame.body_pad_x + cx.styles.frame.body_pad_x;
        if width >= st.wide_min {
            Size::Wide
        } else if width >= st.medium_min {
            Size::Medium
        } else if width >= st.compressed_min {
            Size::Compressed
        } else {
            Size::Tiny
        }
    }

    pub fn compact(self) -> bool {
        self < Size::Wide
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen2 {
    pub hour: i32,
    pub basis: Arc<str>,
    pub hierarchy: Arc<str>,
    pub form: Form,
    pub path: Vec<Step>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BreakdownState {
    pub list: ListState<Piece>,
    pub path: Vec<Step>,
    pub root: usize,
    pub root_label: Option<String>,
    pub held: usize,
    pub colours: Vec<(RowKey, u8)>,
    pub opened: Vec<RowKey>,
    pub seen: Option<Seen2>,
    pub legend_open: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Fill { key: Key, rect: Rect, colour: Color, radius: f32, corners: Corners },
    Hatch { key: Key, rect: Rect, radius: f32 },
    Sector { key: Key, centre: Point, radii: (f32, f32), angles: (f32, f32), gap: f32, colour: Color },
    Text { key: Key, origin: Point, text: ShapedText, ink: Color },
    Line { key: Key, from: Point, to: Point, width: f32, colour: Color },
    Art { key: Key, rect: Rect, art: Art, radius: f32 },
    Band { key: Key, rect: Rect, colour: Color, radius: f32 },
    Own(Option<Piece>),
    Area { piece: Piece, rect: Rect },
    Said { key: Key, rect: Rect, name: String, value: String },
    Outline { key: Key, rect: Rect, colour: Color, radius: f32 },
    Toggle { key: Key, rect: Rect, name: String, hidden: bool },
    Shown { subject: Arc<str>, fact: &'static str, shown: Seen },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub piece: Piece,
    pub name: String,
    pub span: (f32, f32),
}

#[derive(Clone, Debug)]
pub struct ListRow {
    pub piece: Piece,
    pub top: f32,
    pub height: f32,
    pub marks: Vec<Mark>,
    pub stamp: Stamp,
    pub slot: Key,
    pub group: Key,
    pub place: u32,
}

impl PartialEq for ListRow {
    fn eq(&self, o: &Self) -> bool {
        (&self.piece, self.top, self.height, &self.marks, self.slot, self.place) == (&o.piece, o.top, o.height, &o.marks, o.slot, o.place)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ListArea {
    pub rect: Rect,
    pub extent: f32,
    pub scroll: f32,
    pub rows: Vec<ListRow>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Drilled {
    pub title: String,
    pub parent: Option<String>,
    pub path: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct BreakdownLayout {
    pub body: Rect,
    pub size: Size,
    pub form: Form,
    pub level: Level,
    pub picture: Vec<Mark>,
    pub picture_stamp: Stamp,
    pub list: Option<ListArea>,
    pub entries: Vec<Entry>,
    pub index: HashMap<Piece, usize>,
    pub anchors: HashMap<Piece, Rect>,
    pub dial: Option<Rect>,
    pub drilled: Option<Drilled>,
    pub fresh: bool,
    pub missing_root: Option<String>,
    pub tip_parts: usize,
}

pub const NOT_IN_RECORDING: &str = "Is Not In This Recording";

impl BreakdownLayout {
    pub fn rows(&self) -> EntryRows<'_> {
        EntryRows { layout: self }
    }

    pub fn anchor(&self, piece: &Piece) -> Rect {
        if let Some(r) = self.anchors.get(piece) {
            return *r;
        }
        match (self.index.get(piece), &self.list) {
            (Some(&i), Some(l)) => {
                let (top, h) = self.entries[i].span;
                let y = l.rect.y0 + top - l.scroll;
                Rect::new(l.rect.x0, y, l.rect.x1, y + h)
            }
            _ => self.body,
        }
    }

    pub fn shown(&self, piece: &Piece) -> Option<&Shown> {
        self.level.parts.iter().flat_map(|p| std::iter::once(p).chain(p.own.iter())).find(|p| p.piece == *piece)
    }
}

pub struct EntryRows<'a> {
    layout: &'a BreakdownLayout,
}

impl Rows<Piece> for EntryRows<'_> {
    fn len(&self) -> usize {
        self.layout.entries.len()
    }

    fn target(&self, index: usize) -> Piece {
        self.layout.entries[index].piece.clone()
    }

    fn position(&self, target: &Piece) -> Option<usize> {
        self.layout.index.get(target).copied()
    }

    fn span(&self, index: usize) -> (f32, f32) {
        self.layout.entries.get(index).map_or((0.0, 0.0), |e| e.span)
    }

    fn name(&self, index: usize) -> &str {
        self.layout.entries.get(index).map_or("", |e| e.name.as_str())
    }

    fn viewport(&self) -> f32 {
        self.layout.list.as_ref().map_or(0.0, |l| l.rect.height())
    }

    fn extent(&self) -> f32 {
        self.layout.list.as_ref().map_or(0.0, |l| l.extent)
    }
}

pub struct Ink {
    pub primary: Color,
    pub secondary: Color,
    pub tertiary: Color,
    pub warn: Color,
}

impl Ink {
    pub fn of(cx: &Ctx<'_>) -> Self {
        let st = &cx.styles.breakdown;
        Ink { primary: cx.ink(st.primary_ink), secondary: cx.ink(st.secondary_ink), tertiary: cx.ink(st.tertiary_ink), warn: cx.ink(st.warn_mark) }
    }
}

pub fn resolve(c: Colour, cx: &Ctx<'_>) -> Color {
    match c {
        Colour::Recorded(col) => col,
        Colour::Slot(s) => widget_core::model::Paint::Series(s).resolve(cx.tokens),
        Colour::Other => cx.ink(cx.styles.breakdown.other_mark),
        Colour::Hatch => cx.ink(cx.styles.missing.hatch_ground),
    }
}

pub fn colour_of(s: &Shown, cx: &Ctx<'_>) -> Color {
    match s.shade {
        Some(Shade { base, step }) => {
            let panel: Color = cx.tokens.glass(scene_style::GlassTier::Flat, scene_style::GlassSurface::Panel).tint.into();
            let steps = &cx.styles.breakdown.shade_ratios;
            mix(resolve(base, cx), panel.with_alpha(1.0), steps[usize::from(step) % steps.len()])
        }
        None => resolve(s.colour, cx),
    }
}

pub fn on_fill(fill: Color, cx: &Ctx<'_>) -> Color {
    let st = &cx.styles.breakdown;
    readable_on(fill, cx.ink(st.fill_ink_light), cx.ink(st.fill_ink_dark))
}

pub fn dimmed(c: Color, on: bool, cx: &Ctx<'_>) -> Color {
    if on { c.with_alpha(cx.styles.breakdown.dim_opacity) } else { c }
}

pub fn text_mark(key: Key, x: f32, top: f32, height: f32, text: ShapedText, ink: Color) -> Mark {
    let y = baseline(top, height, &text);
    Mark::Text { key, origin: Point::new(x.round(), y), text, ink }
}

pub fn piece_key(p: &Piece) -> String {
    match p {
        Piece::Row(k) => k.as_str().to_owned(),
        Piece::Other { parent, from } => format!("~other:{}:{from}", parent.as_ref().map_or("", |k| k.as_str())),
        Piece::Unaccounted(parent) => format!("~rest:{}", parent.as_ref().map_or("", |k| k.as_str())),
        Piece::Whole => "~whole".to_owned(),
        Piece::Foot => "~foot".to_owned(),
        Piece::Crumb(d) => format!("~crumb:{d}"),
        Piece::Legend(k) => format!("~legend:{}", k.as_str()),
    }
}

pub fn key(kind: &'static str, p: &Piece) -> Key {
    Key::of(("breakdown", kind, piece_key(p).as_str()))
}

pub fn hovered(state: &BreakdownState) -> Option<&Piece> {
    state.list.pinned.as_ref().or(state.list.hover.as_ref()).or(if state.list.keyboard { state.list.focus.as_ref() } else { None })
}

pub fn share_drawn(s: &Shown) -> Option<String> {
    s.share.map(facts::share_text)
}

pub struct Cx<'a, 'b> {
    pub model: &'a BreakdownModel,
    pub state: &'a BreakdownState,
    pub cx: &'a Ctx<'b>,
    pub tree: Tree,
    pub size: Size,
    pub level: Level,
}

impl Cx<'_, '_> {
    pub fn compact(&self) -> bool {
        self.size.compact()
    }

    pub fn amount_text(&self, s: &Shown) -> facts::NameFigure {
        let f = facts::figure(&s.value, &self.model.spec.0.format, self.compact());
        facts::NameFigure { drawn: if f.look.is_missing() { facts::NOT_RECORDED.to_owned() } else { f.drawn } }
    }

    pub fn hover(&self) -> Option<&Piece> {
        hovered(self.state)
    }

    pub fn dim(&self, piece: &Piece) -> bool {
        self.hover().is_some_and(|h| h != piece && self.level.parts.iter().any(|p| p.piece == *h || p.own.iter().any(|o| o.piece == *h)))
    }
}

pub fn fresh_memory(model: &BreakdownModel, state: &BreakdownState, jump_hours: u32) -> bool {
    let spec = &model.spec.0;
    match &state.seen {
        None => true,
        Some(s) => s.basis != spec.basis || s.hierarchy != spec.hierarchy || s.form != spec.form || s.path != state.path || s.hour.abs_diff(model.hour) > jump_hours,
    }
}

pub fn room_rows(body: Rect, cx: &Ctx<'_>) -> usize {
    let st = &cx.styles.breakdown;
    let h = (body.height() - st.bar_height - st.bar_gap - st.foot_height).max(0.0);
    (h / st.row_height).floor().max(0.0) as usize
}

pub fn layout(model: &BreakdownModel, _next: Option<&BreakdownModel>, state: &BreakdownState, body: Rect, cx: &Ctx<'_>) -> BreakdownLayout {
    layout_from(model, state, body, cx, None)
}

pub fn relayout(model: &BreakdownModel, _next: Option<&BreakdownModel>, state: &BreakdownState, body: Rect, cx: &Ctx<'_>, previous: Previous<'_, Breakdown>) -> BreakdownLayout {
    if previous.body == body && previous.state == state && previous.model == model {
        return previous.layout;
    }
    let prior = previous.layout;
    layout_from(model, state, body, cx, Some(prior))
}

fn layout_from(model: &BreakdownModel, state: &BreakdownState, body: Rect, cx: &Ctx<'_>, prior: Option<BreakdownLayout>) -> BreakdownLayout {
    let tree = Tree::of(&model.rows);
    if state.root > 0 && level::resolve(model, &tree, &state.path).depth < state.root {
        let level = level::level(model, &tree, &[], &Memory { colours: &[], opened: &[] }, &Room { sub_rows: 0, small: false, rules: Rules::of(&cx.styles.breakdown) });
        let c = Cx { model, state, cx, tree, size: Size::of(body, cx), level };
        let mut l = empty_layout(&c, body);
        l.missing_root = Some(format!("{} {NOT_IN_RECORDING}", state.root_label.as_deref().unwrap_or("This Part")));
        return l;
    }
    let size = Size::of(body, cx);
    let fresh = fresh_memory(model, state, cx.tokens.followers.rank_cue.jump_hour_count);
    let memory = if fresh { Memory { colours: &[], opened: &state.opened } } else { Memory { colours: &state.colours, opened: &state.opened } };
    let rows = room_rows(body, cx);
    let small = match size {
        Size::Wide | Size::Medium => true,
        Size::Compressed => true,
        Size::Tiny => false,
    };
    let st = &cx.styles.breakdown;
    let level = level::level(model, &tree, &state.path, &memory, &Room { sub_rows: rows.max(st.min_sub_row_count as usize), small, rules: Rules::of(st) });
    let level = fit_small(level, rows, size);
    let c = Cx { model, state, cx, tree, size, level };
    let drilled = drilled(&c);
    let mut l = match model.spec.0.form {
        Form::Parts => crate::parts::layout(&c, body),
        Form::Ring => crate::ring::layout(&c, body),
        Form::Mosaic => crate::mosaic::layout(&c, body),
    };
    l.drilled = drilled;
    l.fresh = fresh;
    l.index = l.entries.iter().enumerate().map(|(i, e)| (e.piece.clone(), i)).collect();
    l.picture_stamp = match &prior {
        Some(p) if p.picture == l.picture => p.picture_stamp,
        _ => Stamp::fresh(),
    };
    if let (Some(p), Some(list)) = (prior.as_ref().and_then(|p| p.list.as_ref()), l.list.as_mut()) {
        for row in &mut list.rows {
            if let Some(old) = p.rows.iter().find(|r| r.piece == row.piece && r.marks == row.marks && r.height == row.height) {
                row.stamp = old.stamp;
            }
        }
    }
    l
}

fn fit_small(mut level: Level, rows: usize, size: Size) -> Level {
    if size != Size::Compressed {
        return level;
    }
    let need: usize = level.parts.iter().map(|p| 1 + if p.listed && !p.open { p.own.len() } else { 0 }).sum();
    if need > rows {
        for p in &mut level.parts {
            if !p.open {
                p.listed = false;
            }
        }
    }
    level
}

fn drilled(c: &Cx<'_, '_>) -> Option<Drilled> {
    drilled_of(c.model, c.state)
}

pub fn drilled_of(model: &BreakdownModel, state: &BreakdownState) -> Option<Drilled> {
    if state.path.len() <= state.root {
        return None;
    }
    let tree = Tree::of(&model.rows);
    let depth = level::resolve(model, &tree, &state.path).depth;
    if depth <= state.root {
        return None;
    }
    let crumbs = level::crumbs(model, &tree, &state.path);
    let titled = |name: &str, row: Option<usize>| row.and_then(|i| level::text_of(&model.rows, i, col::TITLE).map(str::to_owned)).unwrap_or_else(|| name.to_owned());
    let (name, row, _) = crumbs.last()?.clone();
    let title = titled(&name, row);
    let below: Vec<&(String, Option<usize>, usize)> = crumbs.iter().filter(|(_, _, d)| *d > state.root).collect();
    let parent = below.iter().rev().nth(1).map(|(n, r, _)| titled(n, *r));
    let mut path = if state.root == 0 { vec![model.spec.0.title.to_string()] } else { Vec::new() };
    path.extend(below.iter().map(|(n, _, _)| n.clone()));
    Some(Drilled { title, parent, path })
}

pub struct FootPlan {
    pub left: Option<(String, Option<String>)>,
    pub crumbs: Vec<(String, Option<u16>)>,
    pub right: Vec<(String, bool)>,
    pub dot: Option<String>,
}

pub fn shown_whole<'a>(model: &'a BreakdownModel, level: &'a Level) -> &'a Value {
    if level.depth > 0 { &level.whole } else { &model.spec.0.whole }
}

fn drawn_whole(c: &Cx<'_, '_>) -> Value {
    let whole = shown_whole(c.model, &c.level).clone();
    let hidden = &c.model.spec.0.hidden;
    c.level
        .parts
        .iter()
        .filter(|s| !hidden.is_empty() && crate::mosaic::hidden(c.model, s))
        .try_fold(whole, |left, s| left.difference(&s.value))
        .unwrap_or_else(|_| Value::NotRecorded(widget_core::Reason::new(facts::UNSUMMED).expect("a fixed reason")))
}

pub fn foot_plan(c: &Cx<'_, '_>) -> FootPlan {
    let spec = &c.model.spec.0;
    let ink_words = |s: &str| (s.to_owned(), false);
    let drawn = drawn_whole(c);
    let whole = &drawn;
    let mut right = Vec::new();
    let dot = facts::lower(whole).filter(|_| facts::at_least(whole) || matches!(whole, Value::Partial { .. })).map(str::to_owned);
    right.push(ink_words(facts::TOTAL));
    let missing = whole.measured().is_none();
    if missing {
        right.push(ink_words(facts::NOT_RECORDED));
    } else {
        let f = facts::figure(whole, &spec.format, c.compact());
        let figure = if facts::at_least(whole) { format!("\u{2265} {}", f.drawn) } else { f.drawn };
        right.push((figure, true));
        if let Some(unit) = spec.unit.as_deref() {
            right.push(ink_words(unit));
        }
    }
    let mut crumbs = Vec::new();
    let root = c.state.root;
    let left = if c.state.path.len() > root && c.level.depth > root {
        if c.size != Size::Tiny && root == 0 {
            crumbs.push((spec.title.to_string(), Some(0)));
        }
        let all: Vec<(String, Option<usize>, usize)> = level::crumbs(c.model, &c.tree, &c.state.path).into_iter().filter(|(_, _, d)| *d >= root.max(1) || root == 0).collect();
        let last = all.len().saturating_sub(1);
        for (n, (name, _, depth)) in all.into_iter().enumerate() {
            crumbs.push((name, (n < last).then(|| u16::try_from(depth).unwrap_or(u16::MAX))));
        }
        if let Some((name, _)) = crumbs.last_mut()
            && let Some(s) = drilled_share(c)
        {
            *name = format!("{name} \u{b7} {}", facts::share_text(s));
        }
        None
    } else if let Some(&i) = c.level.skipped.first() {
        let name = level::plain_name(&c.model.rows, i);
        Some((name, level::text_of(&c.model.rows, i, col::NOTE).map(str::to_owned)))
    } else {
        spec.since.as_ref().map(|(date, why)| (format!("Since {date}"), Some(why.to_string())))
    };
    FootPlan { left, crumbs, right, dot }
}

fn drilled_share(c: &Cx<'_, '_>) -> Option<f64> {
    let whole = level::amount(&c.model.spec.0.whole).filter(|w| *w > 0.0)?;
    let here = level::amount(&c.level.whole)?;
    Some((here / whole).clamp(0.0, 1.0))
}

pub fn foot(c: &Cx<'_, '_>, rect: Rect, marks: &mut Vec<Mark>) {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let ink = Ink::of(cx);
    let mut plan = foot_plan(c);
    if !cx.offers(widget_core::frame::FOOT_TOTAL) {
        plan.right.clear();
        plan.dot = None;
    }
    if !cx.offers(widget_core::frame::FOOT_PATH) {
        plan.left = None;
        plan.crumbs.clear();
    }
    let (top, h) = (rect.y0, rect.height());
    let k = |s: &'static str| Key::of(("breakdown", "foot", s));
    let mut x = rect.x1;
    let mut parts: Vec<(ShapedText, Color)> = Vec::new();
    for (i, (text, strong)) in plan.right.iter().enumerate() {
        let font = if *strong { st.foot_figure_font } else { st.foot_font };
        let shaped = cx.shape(text, font, None);
        let colour = if *strong { ink.secondary } else { ink.tertiary };
        let _ = i;
        parts.push((shaped, colour));
    }
    let gap = st.dot_gap;
    let dot_w = if plan.dot.is_some() { st.dot_size + gap } else { 0.0 };
    x -= dot_w;
    let total_w: f32 = parts.iter().map(|(t, _)| t.width).sum::<f32>() + gap * parts.len().saturating_sub(1) as f32;
    let start = (x - total_w).max(rect.x0);
    let mut at = start;
    marks.push(Mark::Own(Some(Piece::Whole)));
    for (i, (t, colour)) in parts.into_iter().enumerate() {
        let w = t.width;
        marks.push(text_mark(k("total").child(i), at, top, h, t, colour));
        at += w + gap;
    }
    marks.push(Mark::Own(None));
    let total_rect = Rect::new(start, top, rect.x1, top + h);
    if !plan.right.is_empty() {
        marks.push(Mark::Area { piece: Piece::Whole, rect: total_rect });
    }
    if plan.dot.is_some() {
        let d = st.dot_size;
        let r = Rect::from_size((rect.x1 - d).round(), (top + f32::midpoint(h, 0.0) - f32::midpoint(d, 0.0)).round(), d, d);
        marks.push(Mark::Fill { key: k("dot"), rect: r, colour: ink.warn, radius: d, corners: Corners::ROUND });
    }
    if !plan.right.is_empty() {
        let said_total = plan.right.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>().join(" ");
        marks.push(Mark::Said { key: k("said total"), rect: total_rect, name: facts::TOTAL.to_owned(), value: said_total });
    }
    if !plan.crumbs.is_empty() {
        crumbs(c, &plan.crumbs, Rect::new(rect.x0, top, (start - st.foot_gap).max(rect.x0), top + h), marks);
    }
    if let Some((text, why)) = plan.left {
        let room = (start - rect.x0 - st.foot_gap).max(0.0);
        if room > st.name_min {
            let t = cx.fit_label(&text, st.foot_font, room);
            let r = Rect::new(rect.x0, top, rect.x0 + t.width, top + h);
            if why.is_some() {
                marks.push(Mark::Area { piece: Piece::Foot, rect: r });
            }
            marks.push(text_mark(k("path"), rect.x0, top, h, t, ink.tertiary));
            marks.push(Mark::Said { key: k("said path"), rect: r, name: text, value: String::new() });
        }
    }
}

fn crumbs(c: &Cx<'_, '_>, all: &[(String, Option<u16>)], rect: Rect, marks: &mut Vec<Mark>) {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let ink = Ink::of(cx);
    let sep = " \u{203a} ";
    let sep_w = cx.text.width(sep, &cx.ty(st.foot_font));
    let width = |s: &str| cx.text.width(s, &cx.ty(st.foot_font));
    let mut from = 0;
    while from + 1 < all.len() && all[from..].iter().map(|(t, _)| width(t)).sum::<f32>() + sep_w * (all.len() - from - 1) as f32 > rect.width() {
        from += 1;
    }
    let mut x = rect.x0;
    let (top, h) = (rect.y0, rect.height());
    let mut said = Vec::new();
    for (n, (text, depth)) in all[from..].iter().enumerate() {
        if n > 0 {
            let s = cx.shape(sep, st.foot_font, None);
            marks.push(text_mark(Key::of(("breakdown", "crumb sep", n)), x, top, h, s, ink.tertiary));
            x += sep_w;
        }
        let room = (rect.x1 - x).max(0.0);
        let t = cx.fit_label(text, st.foot_font, room);
        let w = t.width;
        let hovered = depth.is_some_and(|d| c.hover() == Some(&Piece::Crumb(d)));
        let colour = if hovered { ink.primary } else if depth.is_some() { ink.secondary } else { ink.tertiary };
        marks.push(text_mark(Key::of(("breakdown", "crumb", n)), x, top, h, t, colour));
        if let Some(d) = depth {
            marks.push(Mark::Area { piece: Piece::Crumb(*d), rect: Rect::new(x, top, x + w, top + h) });
        }
        said.push(text.clone());
        x += w;
        if x >= rect.x1 {
            break;
        }
    }
    marks.push(Mark::Said { key: Key::of(("breakdown", "foot", "said path")), rect, name: said.join(sep), value: String::new() });
}

pub fn outside(c: &Cx<'_, '_>, rect: Rect, marks: &mut Vec<Mark>) {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let ink = Ink::of(cx);
    let words: Vec<String> = c
        .model
        .spec
        .0
        .outside
        .iter()
        .map(|o| {
            let f = facts::figure(&o.value, &c.model.spec.0.format, c.compact());
            let fig = if f.look.is_missing() { facts::NOT_RECORDED.to_owned() } else { f.drawn };
            format!("{} {fig} {}", o.name, o.unit)
        })
        .collect();
    if words.is_empty() {
        return;
    }
    let t = cx.fit_label(&words.join(" \u{b7} "), st.foot_font, rect.width());
    marks.push(text_mark(Key::of(("breakdown", "outside")), rect.x0, rect.y0, rect.height(), t, ink.tertiary));
}

pub fn split_foot(c: &Cx<'_, '_>, body: Rect, marks: &mut Vec<Mark>) -> Rect {
    let st = &c.cx.styles.breakdown;
    let fh = st.foot_height.min(body.height());
    let foot_rect = Rect::new(body.x0, body.y1 - fh, body.x1, body.y1);
    foot(c, foot_rect, marks);
    let mut bottom = foot_rect.y0;
    if !c.model.spec.0.outside.is_empty() {
        let r = Rect::new(body.x0, (bottom - st.outside_height).max(body.y0), body.x1, bottom);
        outside(c, r, marks);
        bottom = r.y0;
    }
    Rect::new(body.x0, body.y0, body.x1, bottom.max(body.y0))
}

pub struct Columns {
    pub amount: bool,
    pub share: bool,
}

pub fn columns(size: Size, form: Form) -> Columns {
    match (form, size) {
        (_, Size::Wide) => Columns { amount: true, share: true },
        (Form::Ring, Size::Medium) => Columns { amount: true, share: false },
        (_, Size::Medium) => Columns { amount: true, share: true },
        (Form::Ring, Size::Compressed) => Columns { amount: false, share: true },
        (_, Size::Compressed) => Columns { amount: true, share: false },
        (_, Size::Tiny) => Columns { amount: false, share: true },
    }
}

pub struct RowSpec<'a> {
    pub shown: &'a Shown,
    pub sub: bool,
    pub bold: bool,
}

pub fn list_rows<'a>(c: &'a Cx<'_, '_>) -> Vec<RowSpec<'a>> {
    let mut out = Vec::new();
    for p in &c.level.parts {
        out.push(RowSpec { shown: p, sub: false, bold: p.open });
        if p.open || p.listed {
            for o in &p.own {
                out.push(RowSpec { shown: o, sub: true, bold: false });
            }
        }
    }
    out
}

pub fn art_of(c: &Cx<'_, '_>, s: &Shown) -> Option<(Art, bool)> {
    art_of_row(c.model, s)
}

pub fn art_of_row(model: &BreakdownModel, s: &Shown) -> Option<(Art, bool)> {
    let i = s.row?;
    let t = &model.rows;
    let art = t.column(col::ART).and_then(|k| match t.cell(i, k) {
        widget_core::model::Cell::Art(a) => Some(a.clone()),
        _ => None,
    })?;
    Some((art, level::is_country(t, i)))
}

pub fn list(c: &Cx<'_, '_>, rect: Rect, cols: &Columns) -> (ListArea, Vec<Entry>) {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let ink = Ink::of(cx);
    let specs = list_rows(c);
    let mut tops = Vec::with_capacity(specs.len());
    let mut y = 0.0;
    for s in &specs {
        let h = if s.sub { st.sub_row_height } else { st.row_height };
        tops.push((y, h));
        y += h;
    }
    let extent = y;
    let scroll = widget_core::list::clamp_scroll(c.state.list.scroll, &Fixed { extent, viewport: rect.height() });
    let format = &c.model.spec.0.format;
    let amounts: Vec<String> = specs.iter().map(|s| c.amount_text(s.shown).drawn).collect();
    let value_w = amounts.iter().zip(&specs).filter(|(_, s)| s.shown.amount.is_some()).map(|(a, s)| cx.text.width(a, &cx.ty(if s.sub { st.sub_value_font } else { st.value_font }))).fold(0.0f32, f32::max);
    let _ = format;
    let share_x1 = rect.x1;
    let share_w = if cols.share { st.share_width } else { 0.0 };
    let amount_x1 = if cols.share { share_x1 - share_w - f32::midpoint(st.value_gap, 0.0) } else { share_x1 };
    let count_label = c.model.spec.0.count_label.as_deref();
    let mut rows = Vec::with_capacity(specs.len());
    let mut entries = Vec::with_capacity(specs.len());
    let first_visible = tops.partition_point(|(t, h)| t + h < scroll);
    let last_visible = tops.partition_point(|(t, _)| *t < scroll + rect.height());
    for (n, (s, &(top, h))) in specs.iter().zip(&tops).enumerate() {
        entries.push(Entry { piece: s.shown.piece.clone(), name: s.shown.name.clone(), span: (top, h) });
        if n < first_visible.saturating_sub(1) || n > last_visible {
            continue;
        }
        let mut marks = Vec::new();
        let p = &s.shown.piece;
        marks.push(Mark::Area { piece: p.clone(), rect: Rect::new(rect.x0, 0.0, rect.x1, h) });
        if c.hover() == Some(p) {
            marks.push(Mark::Band { key: key("band", p), rect: Rect::new(rect.x0 - st.hover_band_outset, 0.0, rect.x1 + st.hover_band_outset, h), colour: cx.ink(st.hover_band), radius: cx.radius(scene_style::RadiusRole::Control) });
        }
        let mut x = rect.x0 + if s.sub { st.sub_indent } else { 0.0 };
        let sw = st.swatch;
        let sr = Rect::from_size(x.round(), (f32::midpoint(h, 0.0) - f32::midpoint(sw, 0.0)).round(), sw, sw);
        if s.shown.colour == Colour::Hatch || s.shown.missing() {
            marks.push(Mark::Hatch { key: key("swatch", p), rect: sr, radius: st.swatch_radius });
        } else {
            marks.push(Mark::Fill { key: key("swatch", p), rect: sr, colour: colour_of(s.shown, cx), radius: st.swatch_radius, corners: Corners::ROUND });
        }
        x = sr.x1 + st.swatch_gap;
        if let Some((art, country)) = art_of(c, s.shown) {
            let (w, ah) = if country { (st.flag_w, st.flag_h) } else { (st.art_w, st.art_h) };
            let ar = Rect::from_size(x.round(), (f32::midpoint(h, 0.0) - f32::midpoint(ah, 0.0)).round(), w, ah);
            marks.push(Mark::Art { key: key("art", p), rect: ar, art, radius: if country { st.flag_radius } else { 0.0 } });
            x = ar.x1 + st.art_gap;
        }
        let amount = &amounts[n];
        let missing = s.shown.missing();
        let value_font = if s.sub { st.sub_value_font } else { st.value_font };
        let mut right_edge = rect.x1;
        let mut figures: Vec<Mark> = Vec::new();
        if cols.share
            && let Some(sh) = share_drawn(s.shown).filter(|_| !missing)
        {
            let t = cx.shape(&sh, st.share_font, None);
            let tx = share_x1 - t.width;
            figures.push(text_mark(key("share", p), tx, 0.0, h, t, ink.tertiary));
            right_edge = share_x1 - share_w;
        }
        if cols.amount || missing {
            let (font, colour) = if missing { (st.share_font, ink.tertiary) } else { (value_font, if s.sub { ink.secondary } else { ink.primary }) };
            let t = cx.shape(amount, font, None);
            let tx = amount_x1 - t.width;
            right_edge = right_edge.min(tx);
            figures.push(text_mark(key("amount", p), tx, 0.0, h, t, colour));
        }
        if let (Some(label), Some(i)) = (count_label, s.shown.row)
            && let Some(units) = c.model.rows.column(col::COUNT).and_then(|k| c.model.rows.cell(i, k).value())
            && c.size >= Size::Medium
        {
            let f = facts::figure(units, &widget_core::Format::Integer, c.compact());
            let text = if f.look.is_missing() { format!("{label} {}", facts::NOT_RECORDED) } else { format!("{} {label}", f.drawn) };
            let t = cx.shape(&text, st.share_font, None);
            let ux = amount_x1 - value_w - st.units_gap - t.width;
            if ux > x + st.name_min {
                right_edge = right_edge.min(ux);
                figures.push(text_mark(key("units", p), ux, 0.0, h, t, ink.tertiary));
            }
        }
        let name_room = (right_edge - st.value_gap - x).max(0.0);
        let partial = s.shown.row.and_then(|i| level::name_of(&c.model.rows, i)).and_then(facts::partial_name).is_some() || facts::lower(&s.shown.value).is_some();
        let dot_room = if partial { st.dot_size + st.dot_gap } else { 0.0 };
        let font = if s.bold { st.open_name_font } else { st.name_font };
        let t = cx.fit_label(&s.shown.name, font, (name_room - dot_room).max(0.0));
        let unnamed = s.shown.row.and_then(|i| level::name_of(&c.model.rows, i)).and_then(facts::unnamed).is_some();
        let name_ink = if unnamed { ink.tertiary } else if s.sub { ink.secondary } else { ink.primary };
        let nw = t.width;
        marks.push(text_mark(key("name", p), x, 0.0, h, t, name_ink));
        if partial {
            let d = st.dot_size;
            let dr = Rect::from_size((x + nw + st.dot_gap).round(), (f32::midpoint(h, 0.0) - f32::midpoint(d, 0.0)).round(), d, d);
            marks.push(Mark::Fill { key: key("dot", p), rect: dr, colour: ink.warn, radius: d, corners: Corners::ROUND });
        }
        marks.extend(figures);
        let said = [Some(amount.clone()), share_drawn(s.shown)].into_iter().flatten().collect::<Vec<_>>().join(" ");
        marks.push(Mark::Said { key: key("said", p), rect: Rect::new(rect.x0, 0.0, rect.x1, h), name: s.shown.full.clone(), value: said });
        rows.push(ListRow {
            piece: p.clone(),
            top,
            height: h,
            marks,
            stamp: Stamp::fresh(),
            slot: key("slot", p),
            group: key("group", p),
            place: u32::try_from(n).unwrap_or(u32::MAX),
        });
    }
    (ListArea { rect, extent, scroll, rows }, entries)
}

struct Fixed {
    extent: f32,
    viewport: f32,
}

impl Rows<Piece> for Fixed {
    fn len(&self) -> usize {
        0
    }
    fn target(&self, _: usize) -> Piece {
        Piece::Whole
    }
    fn position(&self, _: &Piece) -> Option<usize> {
        None
    }
    fn span(&self, _: usize) -> (f32, f32) {
        (0.0, 0.0)
    }
    fn name(&self, _: usize) -> &str {
        ""
    }
    fn viewport(&self) -> f32 {
        self.viewport
    }
    fn extent(&self) -> f32 {
        self.extent
    }
}

pub fn missing_whole(c: &Cx<'_, '_>, rect: Rect, marks: &mut Vec<Mark>) {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let ink = Ink::of(cx);
    let bar = Rect::new(rect.x0, rect.y0, rect.x1, rect.y0 + st.bar_height);
    marks.push(Mark::Hatch { key: Key::of(("breakdown", "whole missing")), rect: bar, radius: st.bar_radius });
    let line = Rect::new(rect.x0, bar.y1 + st.bar_gap, rect.x1, bar.y1 + st.bar_gap + st.row_height);
    let t = cx.shape(facts::NOT_RECORDED_HOUR, st.name_font, Some(rect.width()));
    let tw = t.width;
    marks.push(text_mark(Key::of(("breakdown", "whole missing text")), line.x0, line.y0, line.height(), t, ink.secondary));
    let d = cx.shape(facts::DETAILS, TypeRole::Label, None);
    let dx = line.x0 + tw + st.value_gap;
    if dx + d.width <= rect.x1 {
        let dr = Rect::new(dx, line.y0, dx + d.width, line.y1);
        marks.push(Mark::Area { piece: Piece::Whole, rect: dr });
        marks.push(text_mark(Key::of(("breakdown", "whole missing details")), dx, line.y0, line.height(), d, ink.tertiary));
    }
}

pub fn says_nothing(model: &BreakdownModel) -> bool {
    let zero = model.spec.0.whole.measured().is_some_and(|f| f.is_zero());
    if model.rows.is_empty() {
        return model.spec.0.empty.is_some() && (zero || model.spec.0.whole.measured().is_none() && model.spec.0.details.is_empty()) || zero;
    }
    zero && (0..model.rows.len()).all(|i| level::value_of(&model.rows, i).measured().is_some_and(widget_core::Fixed::is_zero))
}

pub fn details_of<'a>(c: &'a Cx<'_, '_>) -> Vec<&'a Detail> {
    if c.level.other.is_some() {
        return Vec::new();
    }
    let at = c.level.parent.map(|p| c.model.rows.rows()[p].key.clone());
    c.model.spec.0.details_at(at.as_ref())
}

pub fn segments<'a>(c: &'a Cx<'_, '_>) -> Vec<&'a Shown> {
    let mut out = Vec::new();
    for p in &c.level.parts {
        if p.open && !p.own.is_empty() {
            out.extend(p.own.iter());
        } else {
            out.push(p);
        }
    }
    out
}

pub fn empty_layout(c: &Cx<'_, '_>, body: Rect) -> BreakdownLayout {
    BreakdownLayout {
        body,
        size: c.size,
        form: c.model.spec.0.form,
        level: c.level.clone(),
        picture: Vec::new(),
        picture_stamp: Stamp::fresh(),
        list: None,
        entries: Vec::new(),
        index: HashMap::new(),
        anchors: HashMap::new(),
        dial: None,
        drilled: None,
        fresh: false,
        missing_root: None,
        tip_parts: c.cx.styles.breakdown.tip_parts_count as usize,
    }
}

pub fn shown_marks(c: &Cx<'_, '_>, marks: &mut Vec<Mark>) {
    for s in segments(c) {
        let subject: Arc<str> = Arc::from(piece_key(&s.piece).as_str());
        let look = if s.missing() { Seen::Missing } else { Seen::Exact };
        marks.push(Mark::Shown { subject, fact: "value", shown: look });
    }
}
