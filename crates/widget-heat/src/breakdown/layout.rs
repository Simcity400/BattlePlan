use widget_core::Resolve;
use std::collections::HashMap;
use std::sync::Arc;

use scene_marks::{Color, Corners, Key, Point, Rect, ShapedText, Stamp};
use scene_style::TypeRole;
use widget_core::ctx::{Ctx, baseline, readable_on};
use widget_core::model::RowKey;
use widget_core::{Art, ListState, Previous, Rows, Shown as Seen, Value};

use crate::breakdown::facts;
use crate::breakdown::family::Breakdown;
use crate::breakdown::level::{self, Colour, Level, Memory, Piece, Room, Rules, Shade, Shown, Step, Tree};
use crate::breakdown::model::{BreakdownModel, BreakdownSpec, Detail, Form, Kind, col};
use widget_core::model::Spec;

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
    pub every: bool,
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
    Said { key: Key, rect: Rect, name: String, value: String, amount: String },
    Outline { key: Key, rect: Rect, colour: Color, radius: f32 },
    Partial { key: Key, rect: Rect, colour: Color },
    Toggle { key: Key, rect: Rect, name: String, id: Arc<str>, hidden: bool },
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
    pub whole: f32,
    pub rows: Vec<ListRow>,
    pub cut: Vec<Piece>,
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
    pub refused: Vec<Form>,
    pub tip_parts: usize,
    pub more: Option<widget_core::paint::LegendEntry>,
    pub natural: widget_core::natural::Natural,
    pub cut: Vec<Piece>,
}

pub const NOT_IN_RECORDING: &str = "Is Not In This Recording";

impl BreakdownLayout {
    pub fn shows_whole(&self, piece: &Piece) -> bool {
        !self.cut.iter().chain(self.list.iter().flat_map(|l| &l.cut)).any(|p| p == piece)
    }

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
        Colour::Recorded(col) => widget_core::model::Paint::Recorded(col).resolve(cx.tokens),
        Colour::Slot(s) => widget_core::model::Paint::Series(s).resolve(cx.tokens),
        Colour::Other => cx.ink(cx.styles.breakdown.other_mark),
        Colour::Hatch => cx.ink(cx.styles.missing.hatch_ground),
    }
}

pub fn colour_of(s: &Shown, cx: &Ctx<'_>) -> Color {
    match s.shade {
        Some(Shade { base, step }) => level::shades(base, Rules::of(&cx.styles.breakdown, cx.tokens), cx.tokens).get(usize::from(step)).copied().unwrap_or_else(|| resolve(Colour::Other, cx)),
        None => resolve(s.colour, cx),
    }
}

pub fn on_fill(fill: Color, cx: &Ctx<'_>) -> Color {
    let st = &cx.styles.breakdown;
    readable_on(fill, cx.ink(st.fill_ink_light), cx.ink(st.fill_ink_dark))
}

pub fn ground(cx: &Ctx<'_>) -> Color {
    cx.ink(scene_style::ColourRole::GlassPanelFlat)
}

pub fn drawn_over(fill: Color, dim: bool, under: Color, cx: &Ctx<'_>) -> Color {
    widget_core::ctx::over(dimmed(fill, dim, cx), under)
}

pub fn ink_on(fill: Color, dim: bool, cx: &Ctx<'_>) -> Color {
    on_fill(drawn_over(fill, dim, ground(cx), cx), cx)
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
        Piece::Legend(k) => format!("~legend:{}", k.as_str()),
    }
}

pub fn key(kind: &'static str, p: &Piece) -> Key {
    Key::of(("breakdown", kind, piece_key(p).as_str()))
}

pub fn hovered(state: &BreakdownState) -> Option<&Piece> {
    state.list.hover.as_ref().or(if state.list.keyboard { state.list.focus.as_ref() } else { None })
}

pub fn share_drawn(s: &Shown) -> Option<String> {
    s.share.map(facts::share_text)
}

pub struct Cx<'a, 'b> {
    pub model: &'a BreakdownModel,
    pub state: &'a BreakdownState,
    pub cx: &'a Ctx<'b>,
    pub size: Size,
    pub level: Level,
    pub form: Form,
}

impl Cx<'_, '_> {
    pub fn compact(&self) -> bool {
        self.size.compact()
    }

    pub fn amount_text(&self, s: &Shown) -> facts::NameFigure {
        self.amount_in(s, self.compact())
    }

    pub fn amount_in(&self, s: &Shown, compact: bool) -> facts::NameFigure {
        let f = facts::figure(&s.value, &self.model.spec.0.format, compact);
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
    let h = (body.height() - st.bar_height - st.bar_gap).max(0.0);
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

#[cfg(test)]
thread_local! {
    pub(crate) static CHECKED: std::cell::RefCell<Vec<Form>> = const { std::cell::RefCell::new(Vec::new()) };
}

struct Fitting<'a, 'b> {
    model: &'a BreakdownModel,
    sizing: &'a BreakdownModel,
    tree: &'a Tree,
    memory: Memory<'a>,
    rows: usize,
    size: Size,
    small: bool,
    rules: Rules,
    body: Rect,
    cx: &'a Ctx<'b>,
}

impl Fitting<'_, '_> {
    fn room(&self, named: usize) -> Room<'_> {
        let st = &self.cx.styles.breakdown;
        Room { sub_rows: self.rows.max(st.min_sub_row_count as usize), small: self.small, rules: Rules { named, ..self.rules }, tokens: self.cx.tokens }
    }

    fn fit(&self, state: &BreakdownState, form: Form) -> (usize, Option<widget_core::natural::Natural>) {
        let (sizing, size) = (self.sizing, self.size);
        let mut named = self.rules.colours;
        let mut given_up = None;
        loop {
            let level = level::level(sizing, self.tree, &state.path, &self.memory, &self.room(named));
            let c = Cx { model: sizing, state, cx: self.cx, size, level: fit_small(level, self.rows, state.every), form };
            let laid = form_layout(&c, self.body);
            let folds = |s: &&Shown| match s.piece {
                Piece::Other { .. } => true,
                Piece::Row(_) => s.row.is_some_and(|i| level::kind_of(&sizing.rows, i) == Kind::Part),
                _ => false,
            };
            let shown = c.level.parts.iter().filter(folds).filter(|s| matches!(s.piece, Piece::Row(_))).count();
            let cut = c.level.parts.iter().filter(folds).filter(|s| !laid.shows_whole(&s.piece)).count();
            let other = c.level.parts.iter().any(|s| matches!(s.piece, Piece::Other { .. }));
            let next = shown.saturating_sub(cut).max(1);
            if cut == 0 || (cut == 1 && !other) || next >= named.min(shown) {
                return (named, given_up);
            }
            given_up = Some(laid.natural);
            named = next;
        }
    }

    fn listed(&self, state: &BreakdownState, form: Form, named: Option<usize>) -> bool {
        #[cfg(test)]
        CHECKED.with(|checked| checked.borrow_mut().push(form));
        let shut = match named.filter(|_| !state.legend_open) {
            Some(named) => named,
            None => self.fit(&BreakdownState { legend_open: false, ..state.clone() }, form).0,
        };
        outweighs(&level::level(self.model, self.tree, &state.path, &self.memory, &self.room(shut)), self.model)
    }
}

fn fitting<R>(model: &BreakdownModel, state: &BreakdownState, body: Rect, cx: &Ctx<'_>, tree: &Tree, then: impl FnOnce(&Fitting<'_, '_>) -> R) -> R {
    let size = Size::of(body, cx);
    let fresh = fresh_memory(model, state, cx.tokens.followers.rank_cue.jump_hour_count);
    let memory = if fresh { Memory { colours: &[], opened: &state.opened } } else { Memory { colours: &state.colours, opened: &state.opened } };
    let unhidden = (!model.spec.0.hidden.is_empty()).then(|| BreakdownModel { spec: Spec(BreakdownSpec { hidden: Vec::new(), ..model.spec.0.clone() }), ..model.clone() });
    let small = size != Size::Tiny;
    then(&Fitting { model, sizing: unhidden.as_ref().unwrap_or(model), tree, memory, rows: room_rows(body, cx), size, small, rules: Rules::of(&cx.styles.breakdown, cx.tokens), body, cx })
}

fn missing_root(model: &BreakdownModel, state: &BreakdownState, tree: &Tree) -> bool {
    state.root > 0 && level::resolve(model, tree, &state.path).depth < state.root
}

pub fn refused_others(model: &BreakdownModel, state: &BreakdownState, body: Rect, cx: &Ctx<'_>) -> Vec<Form> {
    let tree = Tree::of(&model.rows);
    if missing_root(model, state, &tree) {
        return Vec::new();
    }
    let chosen = model.spec.0.form;
    fitting(model, state, body, cx, &tree, |f| [Form::Ring, Form::Mosaic].into_iter().filter(|&form| form != chosen && f.listed(state, form, None)).collect())
}

fn layout_from(model: &BreakdownModel, state: &BreakdownState, body: Rect, cx: &Ctx<'_>, prior: Option<BreakdownLayout>) -> BreakdownLayout {
    let tree = Tree::of(&model.rows);
    if missing_root(model, state, &tree) {
        let level = level::level(model, &tree, &[], &Memory { colours: &[], opened: &[] }, &Room { sub_rows: 0, small: false, rules: Rules::of(&cx.styles.breakdown, cx.tokens), tokens: cx.tokens });
        let c = Cx { model, state, cx, size: Size::of(body, cx), level, form: model.spec.0.form };
        let mut l = empty_layout(&c, body);
        l.missing_root = Some(format!("{} {NOT_IN_RECORDING}", state.root_label.as_deref().unwrap_or("This Part")));
        return l;
    }
    let chosen = model.spec.0.form;
    let fresh = fresh_memory(model, state, cx.tokens.followers.rank_cue.jump_hour_count);
    let (mut l, c_drilled, given_up, listed) = fitting(model, state, body, cx, &tree, |f| {
        let (named, given_up) = f.fit(&BreakdownState { legend_open: false, ..state.clone() }, chosen);
        let listed = f.listed(state, chosen, Some(named));
        let level = level::level(model, &tree, &state.path, &f.memory, &f.room(named));
        let c = match listed {
            false => Cx { model, state, cx, size: f.size, level: fit_small(level, f.rows, state.every), form: chosen },
            true => {
                let every = Room { rules: Rules { every: true, ..f.rules }, ..f.room(named) };
                Cx { model, state, cx, size: f.size, level: fit_small(level::level(model, &tree, &state.path, &f.memory, &every), f.rows, state.every), form: Form::Parts }
            }
        };
        (form_layout(&c, body), drilled(&c), given_up, listed)
    });
    l.refused = if listed && chosen != Form::Parts { vec![chosen] } else { Vec::new() };
    l.natural = given_up.unwrap_or(l.natural);
    l.drilled = c_drilled;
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

fn outweighs(level: &Level, model: &BreakdownModel) -> bool {
    let named = level.parts.iter().filter(|s| s.row.is_some_and(|i| level::kind_of(&model.rows, i) == Kind::Part)).filter_map(|s| s.amount);
    let smallest = named.fold(f64::INFINITY, f64::min);
    level.parts.iter().any(|s| matches!(s.piece, Piece::Other { .. }) && s.amount.is_some_and(|a| a > smallest))
}

fn form_layout(c: &Cx<'_, '_>, body: Rect) -> BreakdownLayout {
    match c.form {
        Form::Parts => crate::breakdown::parts::layout(c, body),
        Form::Ring => crate::breakdown::ring::layout(c, body),
        Form::Mosaic => crate::breakdown::mosaic::layout(c, body),
    }
}

fn fit_small(mut level: Level, rows: usize, every: bool) -> Level {
    if every {
        for p in level.parts.iter_mut().filter(|p| !p.own.is_empty()) {
            p.listed = true;
        }
        return level;
    }
    let need: usize = level.parts.iter().map(|p| 1 + if p.listed { p.own.len() } else { 0 }).sum();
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

pub fn shown_whole<'a>(model: &'a BreakdownModel, level: &'a Level) -> &'a Value {
    if level.depth > 0 { &level.whole } else { &model.spec.0.whole }
}

pub(crate) fn drawn_whole(model: &BreakdownModel, level: &Level) -> Value {
    let whole = shown_whole(model, level).clone();
    let hidden = &model.spec.0.hidden;
    level
        .parts
        .iter()
        .filter(|s| !hidden.is_empty() && crate::breakdown::mosaic::hidden(model, s))
        .try_fold(whole, |left, s| left.difference(&s.value))
        .unwrap_or_else(|_| Value::NotRecorded(widget_core::Reason::new(facts::UNSUMMED).expect("a fixed reason")))
}

pub fn foot_of(model: &BreakdownModel, state: &BreakdownState, cx: &Ctx<'_>) -> widget_core::frame::Foot {
    let tree = Tree::of(&model.rows);
    if state.root > 0 && level::resolve(model, &tree, &state.path).depth < state.root {
        return widget_core::frame::Foot::default();
    }
    let level = level::level(model, &tree, &state.path, &Memory { colours: &[], opened: &[] }, &Room { sub_rows: 0, small: false, rules: Rules::of(&cx.styles.breakdown, cx.tokens), tokens: cx.tokens });
    foot_from(model, state, &level)
}

pub fn foot_from(model: &BreakdownModel, state: &BreakdownState, level: &Level) -> widget_core::frame::Foot {
    use widget_core::frame::{Foot, Scope, Total};
    let spec = &model.spec.0;
    let total = Total { value: drawn_whole(model, level), format: spec.format.clone(), unit: spec.unit.clone(), out: None };
    let drilled = state.path.len() > state.root && level.depth > state.root;
    let scope = if drilled {
        None
    } else if let Some(&i) = level.skipped.first() {
        Some(Scope::said(level::plain_name(&model.rows, i)).noted(level::text_of(&model.rows, i, col::NOTE).map(str::to_owned)))
    } else {
        spec.since.as_ref().map(|(date, why)| Scope::said(format!("{SINCE} {date}")).noted(Some(why.to_string())))
    };
    let share = drilled.then(|| drilled_share(model, level)).flatten().map(facts::share_text);
    Foot { scope, total: Some(total), all: None, share, part: None, dash: None }
}

pub const SINCE: &str = "Since";

fn drilled_share(model: &BreakdownModel, level: &Level) -> Option<f64> {
    let whole = level::amount(&model.spec.0.whole).filter(|w| *w > 0.0)?;
    let here = level::amount(&level.whole)?;
    Some((here / whole).clamp(0.0, 1.0))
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

pub fn split_outside(c: &Cx<'_, '_>, body: Rect, marks: &mut Vec<Mark>) -> Rect {
    if c.model.spec.0.outside.is_empty() {
        return body;
    }
    let st = &c.cx.styles.breakdown;
    let r = Rect::new(body.x0, (body.y1 - st.outside_height).max(body.y0), body.x1, body.y1);
    outside(c, r, marks);
    Rect::new(body.x0, body.y0, body.x1, r.y0.max(body.y0))
}

pub struct Columns {
    pub amount: bool,
    pub share: bool,
}

pub fn columns(size: Size, form: Form) -> Columns {
    let (amount, share) = match (form, size) {
        (_, Size::Wide) => (true, true),
        (Form::Ring, Size::Medium) => (true, false),
        (_, Size::Medium) => (true, true),
        (Form::Ring, Size::Compressed) => (false, true),
        (_, Size::Compressed) => (true, true),
        (_, Size::Tiny) => (false, true),
    };
    Columns { amount, share }
}

pub struct RowSpec<'a> {
    pub shown: &'a Shown,
    pub sub: bool,
    pub bold: bool,
}

pub fn list_rows<'a>(c: &'a Cx<'_, '_>) -> Vec<RowSpec<'a>> {
    let mut out = Vec::new();
    for p in &c.level.parts {
        let heads = (p.open || p.listed) && !p.own.is_empty();
        out.push(RowSpec { shown: p, sub: false, bold: heads });
        if heads {
            for o in &p.own {
                out.push(RowSpec { shown: o, sub: true, bold: false });
            }
        }
    }
    out
}

pub fn flag_of(c: &Cx<'_, '_>, s: &Shown) -> Option<Art> {
    art_of_row(c.model, s).filter(|_| s.row.is_some_and(|i| level::is_country(&c.model.rows, i)))
}

pub fn art_of_row(model: &BreakdownModel, s: &Shown) -> Option<Art> {
    let i = s.row?;
    let t = &model.rows;
    t.column(col::ART).and_then(|k| match t.cell(i, k) {
        widget_core::model::Cell::Art(a) => Some(a.clone()),
        _ => None,
    })
}

pub fn wide_floor(cx: &Ctx<'_>) -> f32 {
    cx.styles.breakdown.wide_min - cx.styles.frame.body_pad_x - cx.styles.frame.body_pad_x
}

pub fn list_natural(c: &Cx<'_, '_>, cols: &Columns) -> (f32, f32) {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let specs = list_rows(c);
    let value_w = specs
        .iter()
        .filter(|s| s.shown.amount.is_some() || s.shown.missing())
        .map(|s| {
            let font = if s.shown.missing() { st.share_font } else if s.sub { st.sub_value_font } else { st.value_font };
            cx.text.width(&c.amount_text(s.shown).drawn, &cx.ty(font))
        })
        .fold(0.0f32, f32::max);
    let figures = if cols.amount { st.value_gap + value_w } else { 0.0 } + if cols.share { st.share_width + f32::midpoint(st.value_gap, 0.0) } else { 0.0 };
    let name_w = specs
        .iter()
        .map(|s| {
            let indent = if s.sub { st.sub_indent } else { 0.0 };
            let art = flag_of(c, s.shown).map_or(0.0, |_| st.flag_w + st.art_gap);
            let partial = s.shown.row.and_then(|i| level::name_of(&c.model.rows, i)).and_then(facts::partial_name).is_some();
            let dot = if partial { st.dot_size + st.dot_gap } else { 0.0 };
            let font = if s.bold { st.open_name_font } else { st.name_font };
            indent + st.swatch + st.swatch_gap + art + cx.text.width(&s.shown.name, &cx.ty(font)) + dot
        })
        .fold(0.0f32, f32::max);
    let height = specs.iter().map(|s| if s.sub { st.sub_row_height } else { st.row_height }).sum();
    ((name_w + figures + cue_room(c, &specs)).ceil(), height)
}

fn share_w_of(cols: &Columns, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.breakdown;
    if cols.share { st.share_width + f32::midpoint(st.value_gap, 0.0) } else { 0.0 }
}

fn name_need(c: &Cx<'_, '_>, s: &RowSpec<'_>) -> f32 {
    let st = &c.cx.styles.breakdown;
    let indent = if s.sub { st.sub_indent } else { 0.0 };
    let art = flag_of(c, s.shown).map_or(0.0, |_| st.flag_w + st.art_gap);
    let font = if s.bold { st.open_name_font } else { st.name_font };
    indent + st.swatch + st.swatch_gap + art + c.cx.text.width(&s.shown.name, &c.cx.ty(font))
}

fn column_figures(c: &Cx<'_, '_>, specs: &[RowSpec<'_>], room: f32) -> Vec<String> {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let format = &c.model.spec.0.format;
    let values: Vec<widget_core::Fixed> = specs.iter().filter_map(|s| s.shown.value.measured()).collect();
    let forms = widget_core::format::set_forms(&values, format);
    let widest = |form: Option<&widget_core::format::Shared>| -> (Vec<String>, f32) {
        let compact = form.is_some_and(widget_core::format::Shared::compacted);
        let texts: Vec<String> = specs.iter().map(|s| match (s.shown.value.measured(), form) {
            (Some(v), Some(form)) => widget_core::format::format_shared(v, format, form).unwrap_or_else(|_| c.amount_in(s.shown, compact).drawn),
            _ => c.amount_in(s.shown, compact).drawn,
        }).collect();
        let w = texts.iter().zip(specs).filter(|(_, s)| s.shown.amount.is_some()).map(|(t, s)| cx.text.width(t, &cx.ty(if s.sub { st.sub_value_font } else { st.value_font }))).fold(0.0f32, f32::max);
        (texts, w)
    };
    let (full, full_w) = widest(forms.first());
    let names = specs.iter().map(|s| name_need(c, s)).fold(0.0f32, f32::max);
    if !c.compact() || names + st.value_gap + full_w <= room {
        return full;
    }
    let (short, short_w) = widest(forms.iter().find(|f| f.compacted()));
    if full_w <= short_w + c.cx.styles.frame.fit_slack { full } else { short }
}

fn cue_room(c: &Cx<'_, '_>, specs: &[RowSpec<'_>]) -> f32 {
    if specs.iter().any(|s| s.shown.drills) { widget_core::paint::drill_cue_width(c.cx) } else { 0.0 }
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
    let (extent, _) = widget_core::list::stack(&mut tops, y, rect.height(), cx.styles.frame.row_tighten);
    let (scroll, whole) = {
        let track = widget_core::list::spans(&tops, extent, rect.height());
        let scroll = track.clamp(c.state.list.scroll.at());
        (scroll, track.window(scroll))
    };
    let cue_w = cue_room(c, &specs);
    let amounts = column_figures(c, &specs, rect.width() - share_w_of(cols, cx) - cue_w);
    let value_w = amounts.iter().zip(&specs).filter(|(_, s)| s.shown.amount.is_some()).map(|(a, s)| cx.text.width(a, &cx.ty(if s.sub { st.sub_value_font } else { st.value_font }))).fold(0.0f32, f32::max);
    let share_x1 = rect.x1 - cue_w;
    let share_w = if cols.share { st.share_width } else { 0.0 };
    let amount_x1 = if cols.share { share_x1 - share_w - f32::midpoint(st.value_gap, 0.0) } else { share_x1 };
    let count_label = c.model.spec.0.count_label.as_deref();
    let mut entries = Vec::with_capacity(specs.len());
    let first_visible = tops.partition_point(|(t, h)| t + h < scroll);
    let last_visible = tops.partition_point(|(t, _)| *t < scroll + whole);
    let drawn = first_visible.saturating_sub(1)..=last_visible;
    let mut pending = Vec::new();
    let mut flagged_names: Vec<(String, scene_style::TypeRole, f32)> = Vec::new();
    for (n, (s, &(top, h))) in specs.iter().zip(&tops).enumerate() {
        entries.push(Entry { piece: s.shown.piece.clone(), name: s.shown.name.clone(), span: (top, h) });
        let flag = flag_of(c, s.shown);
        if !drawn.contains(&n) && flag.is_none() {
            continue;
        }
        let mut marks = Vec::new();
        let p = &s.shown.piece;
        marks.push(Mark::Area { piece: p.clone(), rect: Rect::new(rect.x0, 0.0, rect.x1, h) });
        if c.hover() == Some(p) {
            marks.push(Mark::Band { key: key("band", p), rect: Rect::new(rect.x0 - st.hover_band_outset, 0.0, rect.x1 + st.hover_band_outset, h), colour: cx.ink(st.hover_band), radius: cx.radius(scene_style::RadiusRole::Control) });
        }
        if s.shown.drills && cue_w > 0.0 {
            let (cue, ink) = widget_core::paint::drill_cue(cx);
            marks.push(text_mark(key("drill", p), rect.x1 - cue.width, 0.0, h, cue, ink));
        }
        let mut x = rect.x0 + if s.sub { st.sub_indent } else { 0.0 };
        let sw = st.swatch;
        let sr = Rect::from_size(x.round(), (f32::midpoint(h, 0.0) - f32::midpoint(sw, 0.0)).round(), sw, sw);
        if s.shown.colour == Colour::Hatch || s.shown.missing() {
            marks.push(Mark::Hatch { key: key("swatch", p), rect: sr, radius: st.swatch_radius });
        } else {
            marks.push(Mark::Fill { key: key("swatch", p), rect: sr, colour: colour_of(s.shown, cx), radius: st.swatch_radius, corners: Corners::ROUND });
        }
        x += sw + st.swatch_gap;
        let amount = &amounts[n];
        let missing = s.shown.missing();
        let value_font = if s.sub { st.sub_value_font } else { st.value_font };
        let mut right_edge = if cols.share { share_x1 - share_w } else { share_x1 };
        let mut figures: Vec<Mark> = Vec::new();
        if cols.share
            && let Some(sh) = share_drawn(s.shown).filter(|_| !missing)
        {
            let t = cx.shape(&sh, st.share_font, None);
            let tx = share_x1 - t.width;
            figures.push(text_mark(key("share", p), tx, 0.0, h, t, ink.tertiary));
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
        let partial = s.shown.row.and_then(|i| level::name_of(&c.model.rows, i)).and_then(facts::partial_name).is_some();
        let dot_room = if partial { st.dot_size + st.dot_gap } else { 0.0 };
        let font = if s.bold { st.open_name_font } else { st.name_font };
        let flagged = flag.is_some();
        if let Some(art) = flag {
            let ar = Rect::from_size(x.round(), (f32::midpoint(h, 0.0) - f32::midpoint(st.flag_h, 0.0)).round(), st.flag_w, st.flag_h);
            marks.push(Mark::Art { key: key("art", p), rect: ar, art, radius: widget_core::art::flag_radius(c.cx) });
            x += st.flag_w + st.art_gap;
        }
        let name_room = (right_edge - st.value_gap - x - dot_room).max(0.0);
        if flagged {
            flagged_names.push((s.shown.name.clone(), font, name_room));
        }
        if drawn.contains(&n) {
            pending.push((n, s, top, h, marks, figures, x, name_room, font, flagged, partial, amount));
        }
    }
    let names = cx.flag_set_in(flagged_names.iter().map(|(name, font, room)| (name.as_str(), *font, *room)));
    let mut rows = Vec::with_capacity(pending.len());
    for (n, s, top, h, mut marks, figures, x, name_room, font, flagged, partial, amount) in pending {
        let p = &s.shown.piece;
        let t = cx.fit_name(&s.shown.name, font, name_room, flagged, names);
        let unnamed = s.shown.row.and_then(|i| level::name_of(&c.model.rows, i)).and_then(facts::unnamed).is_some();
        let name_ink = if unnamed { ink.tertiary } else if s.sub { ink.secondary } else { ink.primary };
        let nw = t.width;
        marks.push(text_mark(key("name", p), x, 0.0, h, t, name_ink));
        if partial {
            let d = st.dot_size;
            let dr = Rect::from_size((x + nw + st.dot_gap).round(), (f32::midpoint(h, 0.0) - f32::midpoint(d, 0.0)).round(), d, d);
            marks.push(Mark::Partial { key: key("dot", p), rect: dr, colour: ink.warn });
        }
        marks.extend(figures);
        let said = [Some(amount.clone()), share_drawn(s.shown)].into_iter().flatten().collect::<Vec<_>>().join(" ");
        marks.push(Mark::Said { key: key("said", p), rect: Rect::new(rect.x0, 0.0, rect.x1, h), name: s.shown.full.clone(), value: said, amount: amount.clone() });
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
    let mut cut: Vec<Piece> = Vec::new();
    let mut owner = None;
    for (s, &(top, h)) in specs.iter().zip(&tops) {
        if !s.sub {
            owner = Some(&s.shown.piece);
        }
        if let Some(o) = owner.filter(|o| top + h - rect.height() > f32::EPSILON && cut.last() != Some(*o)) {
            cut.push(o.clone());
        }
    }
    (ListArea { rect, extent, scroll, whole, rows, cut }, entries)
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

pub fn says_nothing_in(model: &BreakdownModel, l: &BreakdownLayout) -> bool {
    l.missing_root.is_some() || says_nothing(model)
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
        form: c.form,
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
        refused: Vec::new(),
        tip_parts: c.cx.styles.breakdown.tip_parts_count as usize,
        more: None,
        natural: widget_core::natural::Natural::FILLS,
        cut: Vec::new(),
    }
}

pub fn shown_marks(c: &Cx<'_, '_>, marks: &mut Vec<Mark>) {
    for s in segments(c) {
        let subject: Arc<str> = Arc::from(piece_key(&s.piece).as_str());
        let look = if s.missing() { Seen::Missing } else { Seen::Exact };
        marks.push(Mark::Shown { subject, fact: "value", shown: look });
    }
}
