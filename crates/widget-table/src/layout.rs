use std::collections::BTreeSet;
use std::sync::Arc;

use scene_marks::{Color, Point, Rect, ShapedText, Tween};
use scene_style::{ColourRole, Density, TableStyle, TypeRole};
use widget_core::ctx::{Ctx, baseline};
use widget_core::date::format_date_range;
use widget_core::model::RowKey;
use widget_core::value::Direction;
use widget_core::{Art, ListState, Rows, Text};

use crate::cells::{self, CellCx};
use crate::fit::{self, Col, Fit};
use crate::model::{Kind, TableModel};
use crate::order::{self, Line, LineKind, Ordered};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TableTarget {
    Row(RowKey),
    Cell(RowKey, u16),
    Toggle(RowKey),
    Head(u16),
    Loading(u32),
}

impl TableTarget {
    pub fn row(&self) -> Option<&RowKey> {
        match self {
            TableTarget::Row(k) | TableTarget::Cell(k, _) | TableTarget::Toggle(k) => Some(k),
            _ => None,
        }
    }

    pub fn column(&self) -> Option<usize> {
        match self {
            TableTarget::Cell(_, c) | TableTarget::Head(c) => Some(usize::from(*c)),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableState {
    pub list: ListState<TableTarget>,
    pub sort: Option<(u16, Direction)>,
    pub toggled: BTreeSet<RowKey>,
    pub top: Option<u32>,
    pub cell: Option<u16>,
    pub scroll_x: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Band { rect: Rect, role: ColourRole },
    Fill { rect: Tween<Rect>, colour: Color, radius: f32 },
    Ring { rect: Rect, colour: Color, width: f32, radius: f32 },
    Focus { rect: Rect },
    Rule { rect: Rect, role: ColourRole },
    Hatch { rect: Rect },
    Art { rect: Rect, art: Art, radius: f32 },
    Line { from: Point, to: Point, width: f32, colour: Color },
    Text { origin: Point, text: ShapedText, ink: Color },
}

impl Mark {
    pub fn is_text(&self) -> bool {
        matches!(self, Mark::Text { .. })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Spoken {
    pub column: usize,
    pub rect: Rect,
    pub label: String,
    pub printed: String,
    pub spoken: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CellOut {
    pub column: usize,
    pub pinned: bool,
    pub marks: Vec<Mark>,
    pub hits: Vec<(TableTarget, Rect)>,
    pub spoken: Option<Spoken>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlacedKind {
    Row,
    Group,
    Gap,
    Loading,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub line: usize,
    pub pane: usize,
    pub kind: PlacedKind,
    pub key: RowKey,
    pub row: Option<usize>,
    pub top: f32,
    pub height: f32,
    pub ghost: bool,
    pub marks: Vec<(u16, Mark)>,
    pub scrolled: Vec<(u16, Mark)>,
    pub hits: Vec<(TableTarget, Rect)>,
    pub outs: Vec<Arc<CellOut>>,
    pub name: String,
    pub rank: u32,
    pub level: u8,
    pub open: Option<bool>,
    pub hour: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Head {
    pub column: usize,
    pub rect: Rect,
    pub text: ShapedText,
    pub x: f32,
    pub ink: Color,
    pub sorted: Option<Direction>,
    pub sortable: bool,
    pub parts: Vec<(f32, ShapedText)>,
    pub hatch: Option<Rect>,
    pub scrolled: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Geometry {
    pub base: f32,
    pub specials: Vec<(u32, f32, f32)>,
    pub count: usize,
}

impl Geometry {
    fn special(&self, i: usize) -> Result<usize, usize> {
        self.specials.binary_search_by_key(&(i as u32), |s| s.0)
    }

    pub fn top(&self, i: usize) -> f32 {
        let before = match self.special(i) {
            Ok(k) | Err(k) => k,
        };
        let extra = before.checked_sub(1).map_or(0.0, |k| {
            let (_, h, cum) = self.specials[k];
            cum + h - self.base
        });
        i as f32 * self.base + extra
    }

    pub fn height(&self, i: usize) -> f32 {
        self.special(i).map_or(self.base, |k| self.specials[k].1)
    }

    pub fn extent(&self) -> f32 {
        self.top(self.count)
    }

    pub fn first_below(&self, y: f32) -> usize {
        let (mut lo, mut hi) = (0usize, self.count);
        while lo < hi {
            let mid = usize::midpoint(lo, hi);
            if self.top(mid) + self.height(mid) <= y {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PaneGeo {
    pub index: usize,
    pub x: f32,
    pub width: f32,
    pub lines: std::ops::Range<usize>,
    pub geo: Geometry,
    pub ghost: Option<usize>,
    pub title: Option<(ShapedText, Option<Art>, Color)>,
}

#[derive(Clone, Debug)]
pub struct TableLayout {
    pub body: Rect,
    pub hour: i32,
    pub order: Arc<Ordered>,
    pub fit: Fit,
    pub panes: Vec<PaneGeo>,
    pub head: Option<Rect>,
    pub heads: Vec<Head>,
    pub warnings: Vec<(Rect, ShapedText)>,
    pub rows_top: f32,
    pub viewport: f32,
    pub extent: f32,
    pub scroll: f32,
    pub scroll_x: f32,
    pub max_scroll_x: f32,
    pub window: Option<crate::model::Window>,
    pub placed: Vec<Placed>,
    pub sort: Option<(u16, Direction)>,
    pub nav: Vec<(usize, usize)>,
    pub end_note: Option<(Rect, ShapedText)>,
    pub density: Density,
}

impl Placed {
    pub fn cells(&self) -> impl Iterator<Item = &Spoken> {
        self.outs.iter().filter_map(|o| o.spoken.as_ref())
    }

    pub fn all_marks(&self) -> impl Iterator<Item = (u16, &Mark)> {
        let own = self.marks.iter().chain(&self.scrolled).map(|(t, m)| (*t, m));
        own.chain(self.outs.iter().flat_map(|o| o.marks.iter().map(move |m| (u16::try_from(o.column).unwrap_or(CELL), m))))
    }
}

impl TableLayout {
    pub fn placed(&self, key: &RowKey) -> Option<&Placed> {
        self.placed.iter().find(|p| &p.key == key)
    }

    pub fn row_rect(&self, nav: usize) -> Rect {
        let (top, h) = self.span(nav);
        let y = self.rows_top + top - self.scroll;
        Rect::new(self.body.x0, y, self.body.x1, y + h)
    }

    fn nav_line(&self, i: usize) -> Option<(usize, usize)> {
        if self.window.is_some() {
            return Some((0, i));
        }
        self.nav.get(i).copied()
    }

    fn line_key(&self, line: usize) -> TableTarget {
        match self.window {
            Some(w) => {
                let held = line.checked_sub(w.offset as usize).filter(|&h| h < self.order.lines.len());
                held.map_or(TableTarget::Loading(line as u32), |h| TableTarget::Row(self.order.lines[h].key.clone()))
            }
            None => {
                let l = &self.order.lines[line];
                match l.kind {
                    LineKind::Row => TableTarget::Row(l.key.clone()),
                    _ => TableTarget::Row(l.key.clone()),
                }
            }
        }
    }
}

impl Rows<TableTarget> for TableLayout {
    fn len(&self) -> usize {
        match self.window {
            Some(w) => w.total as usize,
            None => self.nav.len(),
        }
    }

    fn target(&self, index: usize) -> TableTarget {
        let line = self.nav_line(index).map_or(0, |(_, l)| l);
        self.line_key(line)
    }

    fn position(&self, target: &TableTarget) -> Option<usize> {
        let key = match target {
            TableTarget::Loading(i) => return self.window.map(|_| *i as usize),
            other => other.row()?,
        };
        let line = match self.order.lines.iter().position(|l| &l.key == key) {
            Some(l) => l,
            None => return None,
        };
        match self.window {
            Some(w) => Some(line + w.offset as usize),
            None => self.nav.iter().position(|&(_, l)| l == line),
        }
    }

    fn span(&self, index: usize) -> (f32, f32) {
        let Some((pane, line)) = self.nav_line(index) else { return (0.0, 0.0) };
        let p = &self.panes[pane];
        let local = line - p.lines.start;
        (p.geo.top(local), p.geo.height(local))
    }

    fn name(&self, index: usize) -> &str {
        let Some((_, line)) = self.nav_line(index) else { return "" };
        let line = match self.window {
            Some(w) => match line.checked_sub(w.offset as usize) {
                Some(h) => h,
                None => return "",
            },
            None => line,
        };
        self.order.lines.get(line).and_then(|l| l.name.as_ref()).map_or("", Text::as_str)
    }

    fn viewport(&self) -> f32 {
        self.viewport
    }

    fn extent(&self) -> f32 {
        self.extent
    }
}

pub fn row_height(model: &TableModel, st: &TableStyle) -> f32 {
    let d = model.spec().density;
    if model.spec().media { st.media_row_height.get(d) } else { st.row_height.get(d) }
}

fn line_height(model: &TableModel, line: &Line, st: &TableStyle, base: f32) -> f32 {
    match line.kind {
        LineKind::Group(_) => st.group_head_height,
        LineKind::Gap(_) => st.gap_row_height,
        LineKind::Row if line.level > 1 && model.rows.info(line.row as usize).parent.is_some() => st.child_row_height,
        LineKind::Row => base,
    }
}

fn live_end(model: &TableModel, lines: &[Line], i: usize) -> bool {
    let live = |l: &Line| l.is_row() && l.level == 1 && model.rows.info(l.row as usize).live;
    live(&lines[i]) && lines[i + 1..].iter().find(|l| l.level <= 1).is_some_and(|n| !live(n))
}

fn geometry(model: &TableModel, lines: &[Line], specials: &[u32], range: std::ops::Range<usize>, count: usize, st: &TableStyle, base: f32) -> Geometry {
    let mut list: Vec<(u32, f32)> = specials
        .iter()
        .map(|&s| s as usize)
        .filter(|s| range.contains(s) && *s - range.start < count)
        .map(|s| ((s - range.start) as u32, line_height(model, &lines[s], st, base)))
        .collect();
    if model.spec().log.is_some() {
        for i in range.clone().take(count) {
            if live_end(model, lines, i) {
                let local = (i - range.start) as u32;
                match list.binary_search_by_key(&local, |s| s.0) {
                    Ok(k) => list[k].1 += st.live_end_gap,
                    Err(k) => list.insert(k, (local, base + st.live_end_gap)),
                }
            }
        }
    }
    let mut cum = 0.0;
    let specials = list
        .into_iter()
        .map(|(i, h)| {
            let out = (i, h, cum);
            cum += h - base;
            out
        })
        .collect();
    Geometry { base, specials, count }
}

fn cut(model: &TableModel, lines: &[Line], range: std::ops::Range<usize>, top: Option<u32>) -> (usize, Option<usize>) {
    let len = range.len();
    let Some(n) = top else { return (len, None) };
    let mut rows = 0u32;
    for (k, l) in lines[range].iter().enumerate() {
        if l.is_row() && l.level == 1 && !model.rows.info(l.row as usize).total {
            if rows == n {
                return (k, Some(k));
            }
            rows += 1;
        }
    }
    (len, None)
}

pub fn layout(model: &TableModel, next: Option<&TableModel>, state: &TableState, body: Rect, cx: &Ctx<'_>) -> TableLayout {
    let st = &cx.styles.table;
    let spec = model.spec();
    let order = order::ordered(model, state.sort, &state.toggled);
    let sort = order.key.sort;
    let sorted = sort.map(|(c, _)| usize::from(c));
    let pane_count = spec.panes.len().max(1);
    let gutter = if pane_count > 1 { st.pane_gutter } else { 0.0 };
    let pane_w = ((body.width() - gutter * (pane_count - 1) as f32) / pane_count as f32).floor().max(1.0);
    let fit = fit::fit(model, pane_w, sorted, cx);
    let max_scroll_x = (fit.content - pane_w).max(0.0);
    let scroll_x = state.scroll_x.clamp(0.0, max_scroll_x);

    let mut y = body.y0;
    let mut warnings = Vec::new();
    for w in spec.warnings.iter() {
        let t = cx.shape(w, TypeRole::Label, Some(body.width()));
        warnings.push((Rect::new(body.x0, y, body.x1, y + st.warning_height), t));
        y += st.warning_height;
    }
    let titled = !spec.panes.is_empty();
    if titled {
        y += st.pane_title_height;
    }
    let head = spec.head.then(|| {
        let r = Rect::new(body.x0, y, body.x1, y + st.column_head_height);
        y += st.column_head_height;
        r
    });
    let end_note_h = if spec.end_note.is_some() { st.end_note_height } else { 0.0 };
    let rows_top = y;
    let viewport = (body.y1 - rows_top - end_note_h).max(1.0);
    let base = row_height(model, st);
    let top_n = state.top.or(spec.top);

    let mut panes = Vec::with_capacity(pane_count);
    for p in 0..pane_count {
        let range = order.panes.get(p).map_or(0..0, |r| r.start as usize..r.end as usize);
        let (count, ghost) = match spec.window {
            Some(w) => (w.total as usize, None),
            None => cut(model, &order.lines, range.clone(), top_n),
        };
        let geo = if spec.window.is_some() { Geometry { base, specials: Vec::new(), count } } else { geometry(model, &order.lines, &order.specials, range.clone(), count, st, base) };
        let x = body.x0 + p as f32 * (pane_w + gutter);
        let title = spec.panes.get(p).map(|pane| {
            let f = cells::name_of(&pane.title);
            let ink = if f.look.is_missing() { cx.ink(ColourRole::TextSecondary) } else { cx.ink(ColourRole::TextPrimary) };
            (cx.shape(&f.drawn, TypeRole::BodyStrong, Some(pane_w - st.flag_w - st.flag_gap)), pane.art.clone(), ink)
        });
        panes.push(PaneGeo { index: p, x, width: pane_w, lines: range.start..range.start + count.min(range.len()), geo, ghost, title });
    }
    let extent = panes.iter().map(|p| p.geo.extent()).fold(0.0, f32::max);
    let scroll = state.list.scroll.clamp(0.0, (extent - viewport).max(0.0));

    let mut nav = Vec::new();
    if spec.window.is_none() {
        for p in &panes {
            nav.extend(p.lines.clone().map(|l| (p.index, l)));
        }
    }

    let mut heads = Vec::new();
    if let Some(h) = head {
        for p in &panes {
            for c in &fit.cols {
                heads.push(head_cell(model, c, p.x, h, sort, scroll_x, fit.pinned_w, cx));
            }
        }
    }

    let next_order = next.map(|n| order::ordered(n, state.sort, &state.toggled));
    let l = &state.list;
    let pointed = l.pinned.clone().or_else(|| l.hover.clone()).or_else(|| if l.keyboard { l.focus.clone() } else { None });
    let prints = std::cell::RefCell::new(std::mem::take(&mut model.memo().prints));
    let mut placed = Vec::new();
    let overscan = st.overscan_rows_count as usize;
    for p in &panes {
        let first = p.geo.first_below(scroll).saturating_sub(overscan);
        let mut i = first;
        let limit = p.geo.count;
        let mut after = 0usize;
        while i < limit {
            let top = p.geo.top(i);
            if top >= scroll + viewport {
                after += 1;
                if after > overscan {
                    break;
                }
            }
            let g = LineCx { prints: &prints, model, next, next_order: next_order.as_deref(), order: &order, fit: &fit, pane: p, state, pointed: pointed.as_ref(), sort, scroll_x, cx };
            placed.push(place_line(&g, p.lines.start + i, i, top, p.geo.height(i), false));
            i += 1;
        }
        if let Some(gl) = p.ghost
            && gl < p.lines.len() + 1
            && p.lines.start + gl < order.lines.len()
        {
            let g = LineCx { prints: &prints, model, next, next_order: next_order.as_deref(), order: &order, fit: &fit, pane: p, state, pointed: pointed.as_ref(), sort, scroll_x, cx };
            let top = p.geo.top(gl);
            if top < scroll + viewport + base {
                placed.push(place_line(&g, p.lines.start + gl, gl, top, base, true));
            }
        }
    }

    model.memo().prints = prints.into_inner();
    let end_note = spec.end_note.as_ref().map(|n| {
        let r = Rect::new(body.x0, body.y1 - end_note_h, body.x1, body.y1);
        (r, cx.shape(n, TypeRole::Label, Some(body.width())))
    });

    TableLayout {
        body,
        hour: model.hour,
        order,
        fit,
        panes,
        head,
        heads,
        warnings,
        rows_top,
        viewport,
        extent,
        scroll,
        scroll_x,
        max_scroll_x,
        window: spec.window,
        placed,
        sort,
        nav,
        end_note,
        density: spec.density,
    }
}

pub fn titles_top(l: &TableLayout) -> f32 {
    let st_h = l.head.map_or(0.0, |h| h.height());
    l.rows_top - st_h
}

#[expect(clippy::too_many_arguments, reason = "a header cell reads the column, the pane and the scroll once")]
fn head_cell(model: &TableModel, c: &Col, pane_x: f32, h: Rect, sort: Option<(u16, Direction)>, scroll_x: f32, pinned_w: f32, cx: &Ctx<'_>) -> Head {
    let st = &cx.styles.table;
    let look = model.look(c.column);
    let col = &model.columns()[c.column];
    let shift = if c.pinned { 0.0 } else { scroll_x };
    let (x0, x1) = c.inner(st.cell_pad_x);
    let (x0, x1) = (pane_x + x0 - shift, pane_x + x1 - shift);
    let sorted = sort.filter(|(s, _)| usize::from(*s) == c.column).map(|(_, d)| d);
    let sortable = look.sortable && look.kind.sortable() && look.missing.is_none() && model.spec().window.is_none() && model.spec().order != crate::model::Order::Product;
    let label = if let Some(u) = &look.unit { format!("{} {u}", col.label) } else { col.label.to_string() };
    let arrow = if sortable { st.sort_arrow_width } else { 0.0 };
    let tab = if look.missing.is_some() { st.partial_tab_w + st.bar_gap } else { 0.0 };
    let text = cx.shape(&label, st.head_font, Some((x1 - x0 - arrow - tab).max(0.0)));
    let ink = if sorted.is_some() { cx.ink(ColourRole::TextPrimary) } else { cx.ink(ColourRole::TextSecondary) };
    let x = if c.end { x1 - text.width - if sorted.is_some() { arrow } else { 0.0 } } else { x0 };
    let hatch = look.missing.as_ref().map(|_| {
        let hx = if c.end { x - st.bar_gap - st.partial_tab_w } else { x + text.width + st.bar_gap };
        let mid = f32::midpoint(h.y0, h.y1);
        Rect::from_size(hx, (mid - f32::midpoint(st.partial_tab_h, 0.0)).round(), st.partial_tab_w, st.partial_tab_h)
    });
    let mut parts = Vec::new();
    if let Some(group) = &look.head {
        let labels: Vec<String> = match group {
            crate::model::HeadGroup::Pair(a, b) => vec![a.to_string(), b.to_string()],
            crate::model::HeadGroup::ShortOver => vec!["Short".to_owned(), "Over".to_owned()],
            crate::model::HeadGroup::Parts(p) => p.iter().map(|p| match &p.operator {
                Some(op) => format!("{op} {}", p.label),
                None => p.label.to_string(),
            }).collect(),
        };
        let n = labels.len().max(1) as f32;
        let slot = (x1 - x0) / n;
        for (k, l) in labels.into_iter().enumerate() {
            let t = cx.shape(&l, TypeRole::Micro, Some(slot.max(0.0)));
            let right = x0 + slot * (k as f32 + 1.0);
            parts.push(((right - t.width).round(), t));
        }
    }
    let rect = Rect::new(pane_x + c.x - shift, h.y0, pane_x + c.x + c.width - shift, h.y1);
    let _ = pinned_w;
    Head { column: c.column, rect, text, x: x.round(), ink, sorted, sortable, parts, hatch, scrolled: !c.pinned }
}

pub const ROW: u16 = u16::MAX;
pub const CELL: u16 = u16::MAX - 1;

type Geo = (f32, f32, f32, f32, f32);
type Flags = (bool, bool, u8, bool, bool, bool, bool, bool);

fn fingerprint(g: &LineCx<'_, '_>, c: &Col, next_row: Option<usize>, geo: Geo, flags: Flags) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for f in [geo.0, geo.1, geo.2, geo.3, geo.4] {
        f.to_bits().hash(&mut h);
    }
    flags.hash(&mut h);
    (c.end, c.bars, c.pinned).hash(&mut h);
    let model = g.model;
    if model.look(c.column).kind.numeric() {
        order::maximum(model, c.column).map(f64::to_bits).hash(&mut h);
        if let (Some(n), Some(r)) = (g.next, next_row) {
            n.rows.cell(r, c.column).hash(&mut h);
            order::maximum(n, c.column).map(f64::to_bits).hash(&mut h);
        }
    }
    let theme = (std::ptr::from_ref(g.cx.tokens) as usize, std::ptr::from_ref(g.cx.styles) as usize, std::ptr::from_ref(g.cx.text).cast::<u8>() as usize);
    (theme, g.cx.ink(ColourRole::TextPrimary).0, model.spec().density as u8).hash(&mut h);
    h.finish()
}

pub struct LineCx<'a, 'b> {
    pub prints: &'a std::cell::RefCell<order::Prints>,
    pub model: &'a TableModel,
    pub next: Option<&'a TableModel>,
    pub next_order: Option<&'a Ordered>,
    pub order: &'a Ordered,
    pub fit: &'a Fit,
    pub pane: &'a PaneGeo,
    pub state: &'a TableState,
    pub pointed: Option<&'a TableTarget>,
    pub sort: Option<(u16, Direction)>,
    pub scroll_x: f32,
    pub cx: &'a Ctx<'b>,
}

fn place_line(g: &LineCx<'_, '_>, line: usize, local: usize, top: f32, height: f32, ghost: bool) -> Placed {
    let cx = g.cx;
    let st = &cx.styles.table;
    let model = g.model;
    let x0 = g.pane.x;
    let x1 = g.pane.x + g.pane.width;
    let mut p = Placed {
        line,
        pane: g.pane.index,
        kind: PlacedKind::Row,
        key: RowKey::new(""),
        row: None,
        top,
        height,
        ghost,
        marks: Vec::new(),
        scrolled: Vec::new(),
        hits: Vec::new(),
        outs: Vec::new(),
        name: String::new(),
        rank: 0,
        level: 1,
        open: None,
        hour: model.hour,
    };
    let held = match model.spec().window {
        Some(w) => local.checked_sub(w.offset as usize).filter(|&h| h < g.order.lines.len()),
        None => Some(line),
    };
    let Some(held) = held else {
        p.kind = PlacedKind::Loading;
        p.key = RowKey::new(format!("loading:{local}"));
        p.name = "Loading".to_owned();
        let bar_h = cx.styles.frame.skeleton_bar_height;
        let mid = f32::midpoint(height, 0.0);
        let w = (x1 - x0) * cx.styles.frame.skeleton_name_ratio;
        p.marks.push((ROW, Mark::Fill { rect: Tween::from(Rect::from_size(x0 + st.row_margin_x + st.cell_pad_x, (mid - f32::midpoint(bar_h, 0.0)).round(), w, bar_h)), colour: cx.ink(ColourRole::FillControlHover), radius: cx.radius(scene_style::RadiusRole::Mark) }));
        p.hits.push((TableTarget::Loading(local as u32), Rect::new(x0, 0.0, x1, height)));
        return p;
    };
    let l = &g.order.lines[held];
    p.key = l.key.clone();
    p.level = l.level;
    match l.kind {
        LineKind::Group(gi) => {
            p.kind = PlacedKind::Group;
            let group = model.spec().groups.get(usize::from(gi));
            let label = group.map_or_else(|| "Other".to_owned(), |gr| cells::name_of(&gr.label).drawn);
            let count = g.order.lines[held + 1..].iter().take_while(|x| x.is_row()).filter(|x| x.level == 1).count();
            let text = cx.shape(&format!("{label} · {count}"), st.group_font, Some(x1 - x0));
            let y = baseline(0.0, height, &text);
            p.marks.push((ROW, Mark::Text { origin: Point::new((x0 + st.row_margin_x + st.cell_pad_x).round(), y), text, ink: cx.ink(ColourRole::TextSecondary) }));
            p.marks.push((ROW, Mark::Rule { rect: Rect::new(x0, height - cx.hairline(), x1, height), role: st.divider }));
            p.name = format!("{label}, {count} rows");
            return p;
        }
        LineKind::Gap(gi) => {
            p.kind = PlacedKind::Gap;
            let gap = &model.spec().gaps[usize::from(gi)];
            let last = gap.last.min(model.hour);
            let words = format!("Not recorded · {} · {}", format_date_range(gap.first, last), gap.reason);
            let inset = st.row_margin_x;
            let band = Rect::new(x0 + inset, cx.hairline(), x1 - inset, height - cx.hairline());
            p.marks.push((ROW, Mark::Hatch { rect: band }));
            let text = cx.shape(&words, st.missing_font, Some((band.width() - st.cell_pad_x - st.cell_pad_x).max(0.0)));
            p.marks.push((ROW, Mark::Text { origin: Point::new((band.x0 + st.cell_pad_x).round(), baseline(0.0, height, &text)), text, ink: cx.ink(st.missing_ink) }));
            p.hits.push((TableTarget::Row(l.key.clone()), Rect::new(x0, 0.0, x1, height)));
            p.name = words;
            return p;
        }
        LineKind::Row => {}
    }
    let row = l.row as usize;
    p.row = Some(row);
    p.rank = l.rank;
    let info = model.rows.info(row);
    if let Some(h) = info.hour {
        p.hour = h;
    }
    p.open = info.branch.then(|| order::is_open(&model.rows, row, &g.state.toggled));
    let name = cells::name_of(&info.name);
    p.name = name.spoken;
    let band = Rect::new(x0, 0.0, x1, height);
    let followed = model.spec().followed.as_ref() == Some(&l.key);
    let hovered = g.state.list.hover.as_ref().and_then(TableTarget::row) == Some(&l.key);
    let pinned = g.state.list.pinned.as_ref().and_then(TableTarget::row) == Some(&l.key);
    let focused = g.state.list.keyboard && g.state.list.focus.as_ref().and_then(TableTarget::row) == Some(&l.key);
    if followed || pinned {
        p.marks.push((ROW, Mark::Band { rect: band, role: st.selected_band }));
    } else if hovered {
        p.marks.push((ROW, Mark::Band { rect: band, role: st.hover_band }));
    }
    if followed {
        p.marks.push((ROW, Mark::Fill { rect: Tween::from(Rect::new(x0, 0.0, x0 + st.selected_edge, height)), colour: cx.ink(ColourRole::Accent), radius: 0.0 }));
    }
    let by_date = model.spec().log.is_some_and(|lg| lg.by_date);
    let day = |li: usize| -> Option<(i32, bool)> {
        let ln = g.order.lines.get(li)?;
        if !ln.is_row() || ln.level != 1 {
            return None;
        }
        let i = model.rows.info(ln.row as usize);
        i.hour.map(|h| (h.div_euclid(cells::hours_per_day()), i.live))
    };
    let me_day = day(held);
    let show_date = !(by_date && l.level == 1 && held > 0 && me_day.is_some() && day(held - 1) == me_day);
    let next_row = g.order.lines[held + 1..].iter().position(|x| x.level <= 1).map(|k| held + 1 + k);
    let day_end = me_day.is_some() && next_row.is_none_or(|n| day(n) != me_day);
    let rule = if by_date { day_end || info.live } else { true };
    if rule && !info.total {
        p.marks.push((ROW, Mark::Rule { rect: Rect::new(x0, height - cx.hairline(), x1, height), role: st.divider }));
    }
    if info.total {
        p.marks.push((ROW, Mark::Rule { rect: Rect::new(x0, height - cx.hairline(), x1, height), role: st.head_rule }));
    }
    if focused && g.state.cell.is_none() {
        p.marks.push((ROW, Mark::Focus { rect: band }));
    }
    p.hits.push((TableTarget::Row(l.key.clone()), band));

    if g.fit.rank_w > 0.0 && l.rank > 0 {
        let digits = g.order.lines.len().max(1).to_string().len();
        let text = cx.shape(&format!("{:\u{2007}>digits$}", l.rank), st.rank_font, None);
        let x = x0 + st.rank_width - f32::midpoint(st.cell_pad_x, 0.0) - text.width;
        p.marks.push((ROW, Mark::Text { origin: Point::new(x.round(), baseline(0.0, height, &text)), text, ink: cx.ink(st.rank_ink) }));
        if g.fit.markers
            && let Some(next) = g.next_order
            && let Some(nl) = g.next.and_then(|n| n.rows.position(&l.key)).and_then(|r| next.line_of(r))
            && next.lines[nl].rank > 0
            && next.lines[nl].rank != l.rank
        {
            let up = next.lines[nl].rank < l.rank;
            let delta = l.rank.abs_diff(next.lines[nl].rank);
            let colour = if up { cx.ink(ColourRole::Positive) } else { cx.ink(ColourRole::Negative) };
            let ink = if up { cx.ink(ColourRole::TextPositive) } else { cx.ink(ColourRole::TextNegative) };
            let s = st.marker_size;
            let mx = x0 + st.rank_width + f32::midpoint(s, 0.0);
            let my = f32::midpoint(height, 0.0);
            let (tip, foot) = if up { (my - f32::midpoint(s, 0.0), my + f32::midpoint(s, 0.0)) } else { (my + f32::midpoint(s, 0.0), my - f32::midpoint(s, 0.0)) };
            p.marks.push((ROW, Mark::Line { from: Point::new(mx - f32::midpoint(s, 0.0), foot), to: Point::new(mx, tip), width: cx.hairline() + cx.hairline(), colour }));
            p.marks.push((ROW, Mark::Line { from: Point::new(mx, tip), to: Point::new(mx + f32::midpoint(s, 0.0), foot), width: cx.hairline() + cx.hairline(), colour }));
            let t = cx.shape(&delta.to_string(), TypeRole::Micro, None);
            p.marks.push((ROW, Mark::Text { origin: Point::new((mx + s).round(), baseline(0.0, height, &t)), text: t, ink }));
        }
    }

    let tree = g.fit.cols.iter().position(|c| model.look(c.column).kind != Kind::Mark);
    let next_row_index = g.next.and_then(|n| n.rows.position(&l.key));
    let width = model.columns().len();
    for (ci, c) in g.fit.cols.iter().enumerate() {
        let shift = if c.pinned { 0.0 } else { g.scroll_x };
        let (a, b) = c.inner(st.cell_pad_x);
        let sorted = g.sort.is_some_and(|(s, _)| usize::from(s) == c.column);
        let tree_cell = Some(ci) == tree && (l.level > 1 || info.branch);
        let open = info.branch && order::is_open(&model.rows, row, &g.state.toggled);
        let (x0c, x1c, cx0, cx1) = (x0 + a - shift, x0 + b - shift, x0 + c.x - shift, x0 + c.x + c.width - shift);
        let cell_rect = Rect::new(cx0, 0.0, cx1, height);
        let print = fingerprint(g, c, next_row_index, (x0c, x1c, cx0, cx1, height), (tree_cell, open, l.level, info.muted, info.total, show_date, hovered, sorted));
        let cached = g.prints.borrow().out(row, c.column, width, print);
        let out = match cached {
            Some(out) => out,
            None => {
                let mut cc = CellCx {
                    prints: g.prints,
                    model,
                    row,
                    next: g.next.zip(next_row_index),
                    column: c.column,
                    col: c,
                    x0: x0c,
                    x1: x1c,
                    cell_x0: cx0,
                    cell_x1: cx1,
                    height,
                    indent: 0.0,
                    muted: info.muted,
                    strong: info.total,
                    show_date,
                    hover: hovered,
                    sorted,
                    cx,
                    marks: Vec::new(),
                    hits: Vec::new(),
                };
                if tree_cell {
                    let lane = st.tree_indent;
                    let indent = lane * f32::from(l.level.saturating_sub(1));
                    if info.branch {
                        let cxp = cc.x0 + indent + f32::midpoint(lane, 0.0);
                        let my = f32::midpoint(height, 0.0);
                        let s = st.chevron_size;
                        let ink = cx.ink(ColourRole::TextSecondary);
                        let w = cx.hairline() + cx.hairline();
                        let half = f32::midpoint(s, 0.0);
                        let (a, b, c2) = if open {
                            (Point::new(cxp - s, my - half), Point::new(cxp, my + half), Point::new(cxp + s, my - half))
                        } else {
                            (Point::new(cxp - half, my - s), Point::new(cxp + half, my), Point::new(cxp - half, my + s))
                        };
                        cc.marks.push(Mark::Line { from: a, to: b, width: w, colour: ink });
                        cc.marks.push(Mark::Line { from: b, to: c2, width: w, colour: ink });
                        cc.hits.push((TableTarget::Toggle(l.key.clone()), Rect::new(cc.x0 + indent - f32::midpoint(st.cell_pad_x, 0.0), 0.0, cc.x0 + indent + lane, height)));
                    }
                    cc.indent = indent + lane;
                }
                let spoken = cells::place(&mut cc);
                let CellCx { marks, mut hits, .. } = cc;
                hits.insert(0, (TableTarget::Cell(l.key.clone(), u16::try_from(c.column).unwrap_or(u16::MAX)), cell_rect));
                let spoken = spoken.map(|s| Spoken { rect: cell_rect, ..s });
                let out = Arc::new(CellOut { column: c.column, pinned: c.pinned, marks, hits, spoken });
                g.prints.borrow_mut().keep(row, c.column, width, print, out.clone());
                out
            }
        };
        let cell_focus = focused && g.state.cell.is_some_and(|k| usize::from(k) == c.column);
        let pointed_cell = matches!(g.pointed, Some(TableTarget::Cell(k, col)) if k == &l.key && usize::from(*col) == c.column);
        let target = if c.pinned { &mut p.marks } else { &mut p.scrolled };
        if cell_focus {
            target.push((CELL, Mark::Focus { rect: cell_rect }));
        } else if pointed_cell && hovered {
            let ring = cx.ink(ColourRole::TextPrimary).with_alpha(cx.styles.frame.held_opacity);
            target.push((CELL, Mark::Ring { rect: cell_rect, colour: ring, width: cx.hairline() + f32::midpoint(cx.hairline(), 0.0), radius: cx.radius(scene_style::RadiusRole::Control) }));
        }
        p.outs.push(out);
    }
    p
}
