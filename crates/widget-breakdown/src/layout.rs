use std::collections::HashMap;
use std::sync::Arc;

use scene_marks::{Color, Corners, Key, Point, Rect, ShapedText, Stamp, Tween};
use widget_core::ctx::{Ctx, baseline, mix};
use widget_core::model::{Cell, RowKey, Table};
use widget_core::paint::missing_stub;
use widget_core::stamp::unchanged;
use widget_core::{Art, Format, Formatted, ListState, Look, Previous, Rows, Shown, Value};

use crate::facts::{self, Cols, Item, Split, Tree, Whole};
use crate::family::Breakdown;
use crate::model::{BreakdownModel, Form, Tint};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Piece {
    Whole,
    Rest,
    Row(RowKey),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BreakdownState {
    pub list: ListState<Piece>,
    pub toggled: Vec<(RowKey, bool)>,
}

impl BreakdownState {
    pub fn toggle(&self, key: &RowKey) -> Option<bool> {
        self.toggled.iter().find(|(k, _)| k == key).map(|(_, on)| *on)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Band { key: Key, rect: Rect, colour: Color },
    Focus { key: Key, rect: Rect },
    Fill { key: Key, rect: Tween<Rect>, colour: Color, radius: f32, corners: Corners },
    Outline { key: Key, rect: Tween<Rect>, colour: Color, width: f32, radius: f32 },
    Hatch { key: Key, rect: Tween<Rect>, radius: f32 },
    Sector { key: Key, centre: Point, radii: (f32, f32), angles: Tween<(f32, f32)>, gap: f32, colour: Color },
    Text { key: Key, origin: Point, text: ShapedText, ink: Color },
    Line { key: Key, from: Point, to: Point, width: f32, colour: Color },
    Art { key: Key, rect: Rect, art: Art },
    Shown { subject: Arc<str>, fact: &'static str, shown: Shown },
    Own(Option<Piece>),
    Area { piece: Piece, rect: Tween<Rect> },
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Spoken {
    pub name: String,
    pub printed: String,
    pub spoken: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub piece: Piece,
    pub name: Option<widget_core::TextValue>,
    pub span: (f32, f32),
    pub node: Option<(Rect, Spoken)>,
}

#[derive(Clone, Debug)]
pub struct ListRow {
    pub piece: Piece,
    pub line: crate::list::Line,
    pub row: Option<usize>,
    pub top: f32,
    pub height: f32,
    pub marks: Vec<Mark>,
    pub spoken: Spoken,
    pub stamp: Stamp,
    pub group: Key,
    pub slot: Key,
}

impl PartialEq for ListRow {
    fn eq(&self, o: &Self) -> bool {
        (&self.piece, self.row, self.top, self.height, &self.marks, &self.spoken, self.group, self.slot) == (&o.piece, o.row, o.top, o.height, &o.marks, &o.spoken, o.group, o.slot)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ListArea {
    pub rect: Rect,
    pub extent: f32,
    pub scroll: f32,
    pub tops: Vec<(f32, f32)>,
    pub pieces: Vec<Piece>,
    pub rows: Vec<ListRow>,
    pub tab_reserve: (bool, bool),
    pub columns: (f32, f32, f32, f32),
    pub use_tags: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Slice {
    pub piece: Piece,
    pub radii: (f32, f32),
    pub a0: f32,
    pub a1: f32,
    pub then: (f32, f32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct RingGeo {
    pub centre: Point,
    pub inner: (f32, f32),
    pub outer: (f32, f32),
    pub slices: Vec<Slice>,
    pub bounds: Rect,
}

#[derive(Clone, Debug)]
pub struct BreakdownLayout {
    pub body: Rect,
    pub form: Form,
    pub narrow: bool,
    pub cols: Cols,
    pub picture: Vec<Mark>,
    pub picture_stamp: Stamp,
    pub whole_rect: Rect,
    pub list: Option<ListArea>,
    pub entries: Vec<Entry>,
    pub unlisted: Vec<(Piece, usize)>,
    pub ring: Option<RingGeo>,
    pub open: Vec<RowKey>,
    pub expandable: Vec<RowKey>,
    pub composition: Composition,
    pub index: HashMap<Piece, (usize, bool)>,
}

pub type Composition = (Option<widget_core::value::Reason>, Option<widget_core::value::Reason>, Option<Value>);

impl BreakdownLayout {
    pub fn rows<'a>(&'a self) -> EntryRows<'a> {
        EntryRows { layout: self }
    }

    pub fn entry(&self, piece: &Piece) -> Option<&Entry> {
        visit(piece);
        self.index.get(piece).filter(|(_, listed)| *listed).map(|&(i, _)| &self.entries[i])
    }

    pub fn list_row(&self, piece: &Piece) -> Option<&ListRow> {
        self.list.as_ref().and_then(|l| l.rows.iter().find(|r| &r.piece == piece))
    }

    pub fn anchor(&self, piece: &Piece) -> Rect {
        match (self.entry(piece), &self.list) {
            (Some(Entry { node: Some((r, _)), .. }), _) => *r,
            (Some(Entry { node: None, span: (top, h), .. }), Some(l)) => {
                let y = l.rect.y0 + top - l.scroll;
                Rect::new(l.rect.x0, y, l.rect.x1, y + h)
            }
            _ if *piece == Piece::Whole => self.whole_rect,
            _ => self.body,
        }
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
        visit(target);
        self.layout.index.get(target).map(|&(i, _)| i)
    }

    fn span(&self, index: usize) -> (f32, f32) {
        self.layout.entries.get(index).map_or((0.0, 0.0), |e| e.span)
    }

    fn name(&self, index: usize) -> &str {
        self.layout.entries.get(index).and_then(|e| e.name.as_ref()).and_then(widget_core::TextValue::text).map_or("", |t| t.as_str())
    }

    fn viewport(&self) -> f32 {
        self.layout.list.as_ref().map_or(0.0, |l| l.rect.height())
    }

    fn extent(&self) -> f32 {
        self.layout.list.as_ref().map_or(0.0, |l| l.extent)
    }
}

fn visit<T>(_: &T) {
    #[cfg(test)]
    crate::work::add(&crate::work::VISITS, 1);
}

pub fn amount(v: &Value) -> Option<f64> {
    v.measured().map(widget_core::Fixed::approx_f64)
}

pub fn positive(v: &Value) -> Option<f64> {
    amount(v).filter(|a| *a > 0.0)
}

pub fn exact(look: Look) -> bool {
    matches!(look, Look::Figure | Look::Zero)
}

pub fn qualified(look: Look) -> bool {
    matches!(look, Look::Partial | Look::AtLeast)
}

pub fn printed(v: &Value, format: &Format) -> Formatted {
    widget_core::fact::printed(v, format)
}

pub struct Ink {
    pub primary: Color,
    pub secondary: Color,
    pub missing: Color,
    pub other: Color,
}

impl Ink {
    pub fn of(cx: &Ctx<'_>) -> Self {
        let st = &cx.styles.breakdown;
        Ink { primary: cx.ink(st.primary_ink), secondary: cx.ink(st.secondary_ink), missing: cx.ink(st.missing_ink), other: cx.ink(st.other_mark) }
    }
}

pub fn on_fill(fill: Color, cx: &Ctx<'_>) -> Color {
    let st = &cx.styles.breakdown;
    widget_core::ctx::readable_on(fill, cx.ink(st.fill_ink_light), cx.ink(st.fill_ink_dark))
}

pub fn inner_rect(body: Rect, narrow: bool, cx: &Ctx<'_>) -> Rect {
    let st = &cx.styles.breakdown;
    let px = if narrow { 0.0 } else { st.pad_x };
    let pt = if narrow { st.pad_top_narrow } else { st.pad_top };
    let x0 = (body.x0 + px).min(body.x1);
    let x1 = (body.x1 - px).max(x0);
    let y0 = (body.y0 + pt).min(body.y1);
    Rect::new(x0, y0, x1, body.y1)
}

pub fn comparison_drawn(cf: &Formatted, unit: Option<&str>) -> String {
    match unit {
        Some(u) if !cf.look.is_missing() => format!("{} {u}", cf.drawn),
        _ => cf.drawn.clone(),
    }
}

pub fn part_colour(t: &Table, cols: &Cols, i: usize, cx: &Ctx<'_>) -> Color {
    t.cell(i, cols.paint).paint().map_or_else(|| cx.ink(cx.styles.breakdown.other_mark), |p| p.resolve(cx.tokens))
}

pub fn tint_of(t: &Table, cols: &Cols, i: usize) -> Tint {
    match t.cell(i, cols.tint) {
        Cell::Int(k) => Tint::Of(u8::try_from(*k).unwrap_or(u8::MAX)),
        _ => Tint::Neutral,
    }
}

pub fn child_colour(parent: Color, tint: Tint, ratios: &[f32], cx: &Ctx<'_>) -> Color {
    match tint {
        Tint::Neutral => cx.ink(cx.styles.breakdown.other_mark),
        Tint::Of(k) => mix(parent, cx.ink(cx.styles.breakdown.child_tint), ratios.get(usize::from(k) % ratios.len().max(1)).copied().unwrap_or(0.0)),
    }
}

pub fn row_colour(t: &Table, cols: &Cols, tree: &Tree, i: usize, ratios: &[f32], cx: &Ctx<'_>) -> Color {
    match tree.parent[i] {
        None => part_colour(t, cols, i, cx),
        Some(p) => child_colour(row_colour(t, cols, tree, p, ratios, cx), tint_of(t, cols, i), ratios, cx),
    }
}

pub fn text_mark(key: Key, x: f32, top: f32, height: f32, text: ShapedText, ink: Color) -> Mark {
    let y = baseline(top, height, &text);
    Mark::Text { key, origin: Point::new(x.round(), y), text, ink }
}

pub fn tab(key: Key, x: f32, middle: f32, cx: &Ctx<'_>) -> (Mark, f32) {
    let t = &cx.styles.table;
    let r = Rect::from_size(x.round(), (middle - f32::midpoint(t.partial_tab_h, 0.0)).round(), t.partial_tab_w, t.partial_tab_h);
    (Mark::Hatch { key, rect: Tween::from(r), radius: cx.radius(scene_style::RadiusRole::Mark).min(t.partial_tab_w) }, t.partial_tab_w)
}

pub fn missing_marks(key: Key, slot: Rect, label: &Formatted, right: bool, cx: &Ctx<'_>, marks: &mut Vec<Mark>) {
    let stub = missing_stub(slot, label, right, cx);
    if let Some(r) = stub.hatch {
        marks.push(Mark::Hatch { key, rect: Tween::from(r), radius: cx.radius(cx.styles.missing.stub_radius) });
    }
    if let Some((x, text, ink)) = stub.words {
        marks.push(text_mark(key.child("words"), x, slot.y0, slot.height(), text, ink));
    }
}

pub fn spoken_name(item: &Item<'_>) -> String {
    facts::name_of(item.name).spoken
}

pub fn shown(marks: &mut Vec<Mark>, subject: &Arc<str>, fact: &'static str, look: Look) {
    marks.push(Mark::Shown { subject: subject.clone(), fact, shown: Shown::of(look) });
}

pub fn shown_as(marks: &mut Vec<Mark>, subject: &Arc<str>, fact: &'static str, s: Shown) {
    marks.push(Mark::Shown { subject: subject.clone(), fact, shown: s });
}

pub fn same_table(a: &Table, b: &Table) -> bool {
    a.columns() == b.columns() && a.len() == b.len() && (0..a.len()).all(|i| unchanged(Some((a, i)), Some((b, i)), None))
}

pub fn same_next(a: Option<&BreakdownModel>, b: Option<&BreakdownModel>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.spec == b.spec && same_table(&a.rows, &b.rows),
        _ => false,
    }
}

pub struct Prior<'a> {
    pub model: &'a BreakdownModel,
    pub layout: BreakdownLayout,
    pub same: bool,
}

pub struct Ctx2<'a, 'b> {
    pub model: &'a BreakdownModel,
    pub next: Option<&'a BreakdownModel>,
    pub state: &'a BreakdownState,
    pub cx: &'a Ctx<'b>,
    pub cols: Cols,
    pub tree: Tree,
    pub whole: Whole<'a>,
}

impl<'a> Ctx2<'a, '_> {
    pub fn item(&self, i: usize) -> Item<'a> {
        let mut it = facts::item(&self.model.rows, &self.cols, &self.tree, &self.model.spec.0, &self.whole, i);
        it.art = facts::art_of(&self.model.rows, &self.cols, i).and_then(|a| widget_core::art::unshown(a, self.cx));
        it
    }

    pub fn subject(&self, i: usize) -> Arc<str> {
        self.model.rows.rows()[i].key.0.clone()
    }

    pub fn kids(&self, i: usize) -> Vec<usize> {
        facts::shown_children(&self.model.rows, &self.cols, &self.tree, i)
    }

    pub fn value(&self, i: usize) -> std::borrow::Cow<'a, Value> {
        facts::cell_value(&self.model.rows, i, self.cols.value)
    }

    pub fn split(&self, i: usize) -> Split {
        let kids = self.kids(i);
        facts::split_of(&self.model.rows, &self.cols, &self.value(i), &kids)
    }

    pub fn look(&self, v: &Value) -> Look {
        printed(v, &self.model.spec.0.format).look
    }

    pub fn composition(&self) -> Composition {
        (self.whole.withheld.clone(), self.whole.unsplit.clone(), self.whole.rest.clone())
    }

    pub fn whole_look(&self) -> Look {
        self.whole.value.text().look
    }
}

pub fn layout(model: &BreakdownModel, next: Option<&BreakdownModel>, state: &BreakdownState, body: Rect, cx: &Ctx<'_>) -> BreakdownLayout {
    layout_from(model, next, state, body, cx, None)
}

pub fn relayout(model: &BreakdownModel, next: Option<&BreakdownModel>, state: &BreakdownState, body: Rect, cx: &Ctx<'_>, previous: Previous<'_, Breakdown>) -> BreakdownLayout {
    layout_from(model, next, state, body, cx, Some(previous))
}

fn layout_from(model: &BreakdownModel, next: Option<&BreakdownModel>, state: &BreakdownState, body: Rect, cx: &Ctx<'_>, previous: Option<Previous<'_, Breakdown>>) -> BreakdownLayout {
    if let Some(p) = &previous
        && p.body == body
        && p.state == state
        && p.model.hour == model.hour
        && p.model.spec == model.spec
        && same_table(&p.model.rows, &model.rows)
        && same_next(p.next, next)
    {
        return previous.expect("checked").layout;
    }
    let mut prior = previous.map(|p| {
        let same = p.body == body && p.state == state && p.model.spec == model.spec && p.model.rows.columns() == model.rows.columns() && same_next(p.next, next);
        Prior { model: p.model, layout: p.layout, same }
    });
    let cols = facts::Cols::of(&model.rows);
    let tree = Tree::of(&model.rows, &cols);
    let whole = facts::whole(&model.rows, &cols, &tree, &model.spec.0);
    let c = Ctx2 { model, next, state, cx, cols, tree, whole };
    let mut l = match model.spec.0.form {
        Form::Ring => crate::ring::layout(&c, body, prior.as_mut()),
        Form::Mosaic => crate::mosaic::layout(&c, body),
        Form::Parts => crate::list::layout(&c, body, prior.as_mut()),
    };
    l.composition = c.composition();
    if crate::marks::says_nothing(model) {
        l.picture.clear();
        l.entries.clear();
        l.unlisted.clear();
        l.list = None;
        l.ring = None;
        l.open.clear();
        l.expandable.clear();
        l.whole_rect = Rect::new(body.x0, body.y0, body.x0, body.y0);
    }
    l.index = index_of(&l.entries, &l.unlisted);
    l.picture_stamp = match &prior {
        Some(p) if p.layout.picture == l.picture && p.layout.ring == l.ring && p.layout.entries == l.entries => p.layout.picture_stamp,
        _ => Stamp::fresh(),
    };
    l
}

fn index_of(entries: &[Entry], unlisted: &[(Piece, usize)]) -> HashMap<Piece, (usize, bool)> {
    let mut index = HashMap::with_capacity(entries.len() + unlisted.len());
    for (i, e) in entries.iter().enumerate() {
        index.entry(e.piece.clone()).or_insert((i, true));
    }
    for (piece, at) in unlisted {
        index.entry(piece.clone()).or_insert((*at, false));
    }
    index
}

pub fn total_text(c: &Ctx2<'_, '_>) -> Formatted {
    c.whole.value.text().clone()
}

pub struct TotalLine {
    pub rect: Rect,
    pub figure: Rect,
}

pub fn total_line(c: &Ctx2<'_, '_>, rect: Rect, narrow: bool, marks: &mut Vec<Mark>) -> TotalLine {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let spec = &c.model.spec.0;
    let ink = Ink::of(cx);
    let k = |s: &'static str| Key::of(("breakdown", "total", s));
    let f = total_text(c);
    let (top, h) = (rect.y0, rect.height());
    let mut x = rect.x0;
    let subject: Arc<str> = Arc::from("");
    marks.push(Mark::Own(Some(Piece::Whole)));
    let mut fig_base = None;
    if f.look.is_missing() {
        let slot = Rect::new(x, top, rect.x1, top + h);
        x = missing_stub(slot, &f, false, cx).extent.x1;
        missing_marks(k("missing"), slot, &f, false, cx, marks);
    } else {
        let t = cx.shape(&f.drawn, st.total_font, None);
        let w = t.width;
        let base = baseline(top, h, &t);
        fig_base = Some(base);
        marks.push(Mark::Text { key: k("figure"), origin: Point::new(x.round(), base), text: t, ink: ink.primary });
        x += w;
        if let Some(u) = &spec.unit {
            let t = cx.shape(u, st.unit_font, None);
            x += st.unit_gap;
            let w = t.width;
            marks.push(Mark::Text { key: k("unit"), origin: Point::new(x.round(), base), text: t, ink: ink.secondary });
            x += w;
        }
        if qualified(f.look) {
            let tab_mid = base - f32::midpoint(cx.styles.table.partial_tab_h, 0.0);
            let (m, w) = tab(k("tab"), x + st.partial_gap, tab_mid, cx);
            marks.push(m);
            x += st.partial_gap + w;
        }
    }
    marks.push(Mark::Own(None));
    shown(marks, &subject, "whole", f.look);
    let figure = Rect::new(rect.x0, top, x, top + h);
    let mut right = rect.x1;
    let place_inline = |key: Key, x: f32, text: ShapedText, ink: Color| match fig_base {
        Some(base) => Mark::Text { key, origin: Point::new(x.round(), base), text, ink },
        None => text_mark(key, x, top, h, text, ink),
    };
    if !narrow && let Some(cmp) = &c.whole.comparison {
        let cf = cmp.text();
        let v = cx.shape(&comparison_drawn(cf, spec.unit.as_deref()), st.value_font, None);
        let lab = cx.shape(cmp.label, st.period_font, None);
        let tab_w = if qualified(cf.look) { st.partial_gap + cx.styles.table.partial_tab_w } else { 0.0 };
        let need = lab.width + st.legend_gap + v.width + tab_w;
        if right - need > x + st.period_gap {
            let vx = right - tab_w - v.width;
            if tab_w > 0.0 {
                let mid = fig_base.map_or_else(|| f32::midpoint(top, top + h), |b| b - f32::midpoint(cx.styles.table.partial_tab_h, 0.0));
                let (m, _) = tab(k("comparison-tab"), right - cx.styles.table.partial_tab_w, mid, cx);
                marks.push(m);
            }
            marks.push(place_inline(k("comparison-label"), vx - st.legend_gap - lab.width, lab, ink.secondary));
            marks.push(place_inline(k("comparison"), vx, v, if cf.look.is_missing() { ink.missing } else { ink.primary }));
            shown(marks, &subject, "comparison", cf.look);
            right -= need + st.period_gap;
        }
    }
    let note = composition_note(c).filter(|_| !qualified(f.look) || c.whole.unsplit.is_some());
    let words: Vec<String> = [spec.period.as_ref().map(|p| facts::name_of(p).drawn), note.map(str::to_owned)].into_iter().flatten().collect();
    if !narrow && !words.is_empty() && right > x + st.period_gap + st.period_gap {
        let t = cx.shape(&words.join(" · "), st.period_font, Some(right - x - st.period_gap));
        marks.push(place_inline(k("period"), x + st.period_gap, t, ink.secondary));
    }
    composition_shown(c, marks);
    TotalLine { rect, figure }
}

pub const SHARES_WITHHELD: &str = "Shares withheld";
pub const NOT_SPLIT: &str = "Breakdown not recorded";

pub fn composition_note<'a>(c: &Ctx2<'_, '_>) -> Option<&'a str> {
    if c.whole.unsplit.is_some() {
        Some(NOT_SPLIT)
    } else if c.whole.withheld.is_some() {
        Some(SHARES_WITHHELD)
    } else {
        None
    }
}

pub fn composition_shown(c: &Ctx2<'_, '_>, marks: &mut Vec<Mark>) {
    let subject: Arc<str> = Arc::from("");
    if c.whole.unsplit.is_some() {
        shown_as(marks, &subject, "composition", Shown::Missing);
    } else if c.whole.withheld.is_some() {
        shown_as(marks, &subject, "composition", Shown::Withheld);
    }
}

pub fn whole_spoken(c: &Ctx2<'_, '_>) -> Spoken {
    let f = total_text(c);
    Spoken { name: c.model.spec.0.label.to_string(), printed: f.drawn, spoken: c.whole.speech(c.model.spec.0.unit.as_deref()) }
}

pub fn item_spoken(c: &Ctx2<'_, '_>, it: &Item<'_>) -> Spoken {
    let mut printed = it.value.text().drawn.clone();
    if let Some(s) = &it.share
        && it.value.value().measured().is_some()
        && !s.text().look.is_missing()
    {
        printed = format!("{printed} {}", s.text().drawn);
    }
    let _ = c;
    Spoken { name: spoken_name(it), printed, spoken: it.speech() }
}

pub fn rest_spoken(c: &Ctx2<'_, '_>, rest: &Value) -> Spoken {
    let f = printed(rest, &c.model.spec.0.format);
    Spoken { name: facts::REST.to_owned(), printed: f.drawn, spoken: format!("{}, {}", f.spoken, facts::REST_REASON) }
}
