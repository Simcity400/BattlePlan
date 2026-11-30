use std::collections::HashMap;
use std::sync::Arc;

use scene_marks::{Color, Rect, ShapedText, Stamp, Tween};
use scene_style::{RampKind, TypeRole};
use widget_core::art::unshown;
use widget_core::model::RowKey;
use widget_core::stamp::{row_stamp, unchanged};
use widget_core::{Art, Ctx, ListState, Look, Previous, Rows, Shown, TextValue};

use crate::legend::{self, Entry, Legend, Sample};
use crate::matrix::facts::{self, Census, CellFacts, Said};
use crate::matrix::model::{MCell, MatrixModel, col};
use crate::matrix::family::HeatMatrix;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum MatrixTarget {
    Row(RowKey),
    Cell(RowKey, Arc<str>),
    Margin(RowKey),
}

impl MatrixTarget {
    pub fn row(&self) -> &RowKey {
        match self {
            MatrixTarget::Row(k) | MatrixTarget::Cell(k, _) | MatrixTarget::Margin(k) => k,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MatrixState {
    pub list: ListState<MatrixTarget>,
    pub scroll_x: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CellLook {
    Ramp { t: Tween<f32>, hatch: bool },
    Hatch,
    Fill(Color),
    Track,
    Nothing,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlacedCell {
    pub column: Arc<str>,
    pub rect: Rect,
    pub look: CellLook,
    pub own: bool,
    pub shown: Shown,
    pub name: String,
    pub printed: String,
    pub spoken: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlacedMargin {
    pub rect: Rect,
    pub bar: Option<Rect>,
    pub hatch: Option<Rect>,
    pub text: Option<(f32, ShapedText)>,
    pub tab: Option<f32>,
    pub shown: Shown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlacedRow {
    pub index: usize,
    pub key: RowKey,
    pub y: f32,
    pub head: Rect,
    pub art: Option<(Rect, Art)>,
    pub stripe: Option<(Rect, Color)>,
    pub name: Option<(f32, ShapedText, Color)>,
    pub name_tab: Option<f32>,
    pub name_shown: Shown,
    pub art_unshown: Option<Arc<str>>,
    pub divider: bool,
    pub cells: Vec<PlacedCell>,
    pub trailing: Option<(f32, ShapedText, Shown)>,
    pub margin: Option<PlacedMargin>,
    pub spoken: (String, String, String),
    pub stamp: Stamp,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlacedColumn {
    pub key: Arc<str>,
    pub x: f32,
    pub art: Option<(Rect, Art)>,
    pub code: Option<(f32, ShapedText, Color)>,
    pub stripe: Option<(Rect, Color)>,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Band {
    pub x0: f32,
    pub x1: f32,
    pub label: Option<(f32, ShapedText)>,
    pub divider: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Geo {
    pub body: Rect,
    pub top: f32,
    pub band_h: f32,
    pub grid: Rect,
    pub margin: Option<Rect>,
    pub legend: Option<Rect>,
    pub cw: f32,
    pub ch: f32,
    pub gutter: f32,
    pub names: bool,
    pub flags: bool,
    pub trailing: f32,
    pub extent_x: f32,
    pub extent_y: f32,
}

#[derive(Clone, Debug)]
pub struct MatrixLayout {
    pub geo: Geo,
    pub scroll_x: f32,
    pub scroll_y: f32,
    pub cols: (usize, usize),
    pub rows_window: (usize, usize),
    pub census: Census,
    pub next_census: Option<Census>,
    pub legend: Legend,
    pub legend_marks: Vec<legend::Mark>,
    pub corner: Option<(f32, ShapedText)>,
    pub margin_head: Option<(f32, ShapedText)>,
    pub columns: Vec<PlacedColumn>,
    pub bands: Vec<Band>,
    pub visible: Vec<PlacedRow>,
    pub chrome: Stamp,
    pub heads: Stamp,
    pub overlay: Stamp,
    pub most: Option<f64>,
    widest: f32,
    widest_trailing: f32,
}

impl MatrixLayout {
    pub fn rows<'a>(&'a self, model: &'a MatrixModel) -> MatrixRows<'a> {
        MatrixRows { model, layout: self }
    }

    pub fn placed(&self, key: &RowKey) -> Option<&PlacedRow> {
        self.visible.iter().find(|p| &p.key == key)
    }

    pub fn cell_rect(&self, model: &MatrixModel, row: &RowKey, column: &str) -> Option<Rect> {
        let r = model.rows.position(row)? as f32;
        let c = model.columns.position(&RowKey::from(column))? as f32;
        let g = &self.geo;
        let x = g.grid.x0 - self.scroll_x + c * g.cw;
        let y = g.grid.y0 - self.scroll_y + r * g.ch;
        Some(Rect::new(x, y, x + g.cw, y + g.ch))
    }

    pub fn head_rect(&self, model: &MatrixModel, row: &RowKey) -> Option<Rect> {
        let r = model.rows.position(row)? as f32;
        let g = &self.geo;
        let y = g.grid.y0 - self.scroll_y + r * g.ch;
        Some(Rect::new(g.body.x0, y, g.grid.x0, y + g.ch))
    }
}

pub struct MatrixRows<'a> {
    model: &'a MatrixModel,
    layout: &'a MatrixLayout,
}

impl Rows<MatrixTarget> for MatrixRows<'_> {
    fn len(&self) -> usize {
        self.model.rows.len()
    }

    fn target(&self, index: usize) -> MatrixTarget {
        MatrixTarget::Row(self.model.rows.rows()[index].key.clone())
    }

    fn position(&self, target: &MatrixTarget) -> Option<usize> {
        let i = self.model.rows.position(target.row())?;
        let valid = match target {
            MatrixTarget::Row(_) => true,
            MatrixTarget::Cell(_, c) => self.model.columns.position(&RowKey(c.clone())).is_some(),
            MatrixTarget::Margin(_) => self.layout.geo.margin.is_some(),
        };
        valid.then_some(i)
    }

    fn span(&self, index: usize) -> (f32, f32) {
        (index as f32 * self.layout.geo.ch, self.layout.geo.ch)
    }

    fn name(&self, index: usize) -> &str {
        let at = self.model.rows.column(col::NAME);
        at.and_then(|c| self.model.rows.get(index, c)).map(MCell::base).and_then(|c| c.text()).and_then(TextValue::text).map_or("", |t| t.as_str())
    }

    fn viewport(&self) -> f32 {
        self.layout.geo.grid.height()
    }

    fn extent(&self) -> f32 {
        self.layout.geo.extent_y
    }
}

fn clamp(v: f32, lo: f32, hi: f32) -> f32 {
    v.max(lo).min(hi)
}

fn fits(v: f32) -> f32 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

fn has_art<C>(t: &widget_core::model::Table<C>, base: impl Fn(&C) -> &widget_core::model::Cell) -> bool {
    let Some(a) = t.column(col::ART) else { return false };
    t.rows().iter().any(|r| r.cells.get(a).is_some_and(|c| base(c).art().is_some()))
}

fn has_groups<C>(t: &widget_core::model::Table<C>, base: impl Fn(&C) -> &widget_core::model::Cell) -> bool {
    let Some(a) = t.column(col::GROUP) else { return false };
    t.rows().iter().any(|r| r.cells.get(a).is_some_and(|c| base(c).key().is_some()))
}

fn widest_name(model: &MatrixModel, cx: &Ctx<'_>) -> f32 {
    let style = cx.ty(TypeRole::Body);
    (0..model.rows.len()).map(|i| cx.text.width(&facts::row_head(model, i).name.drawn, &style)).fold(0.0, f32::max)
}

fn widest_trailing(model: &MatrixModel, cx: &Ctx<'_>) -> f32 {
    let style = cx.ty(TypeRole::Label);
    let Some(t) = model.rows.column(col::TRAILING) else { return 0.0 };
    model.rows.rows().iter().filter_map(|r| r.cells[t].base().text()).map(|v| cx.text.width(&facts::name_of(v).drawn, &style)).fold(0.0, f32::max)
}

fn geometry(model: &MatrixModel, body: Rect, legend: &Legend, widest: f32, trailing: f32, cx: &Ctx<'_>) -> Geo {
    let st = &cx.styles.heat_matrix;
    let spec = &model.spec.0;
    let width = fits(body.width());
    let legend_h = if legend.is_empty() { 0.0 } else { st.legend_height };
    let band_h = if has_groups(&model.columns, |c| c) { st.group_band_height } else { 0.0 };
    let flags = has_art(&model.rows, MCell::base) || has_art(&model.columns, |c| c);
    let names = width >= if spec.wide { st.wide_compact_below } else { st.compact_below };
    let flag_part = if flags { st.flag_w + st.flag_gap } else { 0.0 };
    let gutter = if names {
        (st.pad + flag_part + widest.ceil() + st.pad).min(st.name_width).max(flag_part + st.pad)
    } else {
        st.pad + if flags { st.flag_w } else { st.code_width } + st.pad
    };
    let gutter = gutter.min(width);
    let margin_w = if spec.margin.is_some() && width >= st.margin_min_width { st.margin_width } else { 0.0 };
    let trailing_w = if trailing > 0.0 { trailing.ceil() + st.trailing_gap + st.pad } else { 0.0 };
    let top = body.y0;
    let head_h = band_h + st.column_head_height;
    let grid_x0 = body.x0 + gutter;
    let grid_x1 = (body.x1 - margin_w).max(grid_x0);
    let grid_y0 = (top + head_h).min(body.y1);
    let grid_y1 = (body.y1 - legend_h).max(grid_y0);
    let (rows, cols) = (model.rows.len().max(1) as f32, model.columns.len().max(1) as f32);
    let avail_w = fits(grid_x1 - grid_x0 - trailing_w);
    let avail_h = fits(grid_y1 - grid_y0);
    let fit_w = (avail_w / cols).floor();
    let fit_h = (avail_h / rows).floor();
    let (cw, ch) = if spec.wide {
        (clamp(fit_w, st.wide_cell_min, st.wide_cell_max), clamp(fit_h, st.wide_row_min, st.row_height))
    } else {
        let side = clamp(fit_w.min(fit_h), st.cell_min, st.cell_max);
        (side, side)
    };
    let extent_x = model.columns.len() as f32 * cw + trailing_w;
    let extent_y = model.rows.len() as f32 * ch;
    Geo {
        body,
        top,
        band_h,
        grid: Rect::new(grid_x0, grid_y0, grid_x1, grid_y1),
        margin: (margin_w > 0.0).then(|| Rect::new(grid_x1, grid_y0, body.x1, grid_y1)),
        legend: (legend_h > 0.0).then(|| Rect::new(body.x0 + st.pad, grid_y1, body.x1 - st.pad, body.y1)),
        cw,
        ch,
        gutter,
        names,
        flags,
        trailing: trailing_w,
        extent_x,
        extent_y,
    }
}

fn legend_of(model: &MatrixModel, census: &Census, cx: &Ctx<'_>) -> Legend {
    let st = &cx.styles.heat_matrix;
    let spec = &model.spec.0;
    let mut entries: Vec<Entry> = spec.categories.iter().map(|c| Entry { label: c.label.to_string(), look: c.paint.map_or(Sample::Fill(cx.ink(st.track_ground)), |p| Sample::Fill(p.resolve(cx.tokens))) }).collect();
    entries.extend(census.words.iter().map(|w| Entry { label: w.to_string(), look: Sample::Fill(cx.ink(st.track_ground)) }));
    if let Some(own) = &spec.own {
        entries.push(Entry { label: own.to_string(), look: Sample::Outline(cx.ink(st.own_line)) });
    }
    legend::states(&census.seen, &mut entries);
    let ramp = (census.span.known() || census.seen.missing || census.seen.partial || model.rows.is_empty()).then(|| legend::ramp_key(&census.span, &spec.scale.format));
    Legend { ramp, unit: spec.scale.unit.as_deref().map(str::to_owned), entries }
}

fn look_of(cell: &CellFacts<'_>, now: &Census, next: Option<(&CellFacts<'_>, &Census)>, cx: &Ctx<'_>) -> (CellLook, Shown) {
    match &cell.said {
        Said::Figure(f) => {
            let shown = Shown::of(f.text().look);
            let at = |c: &Census, f: &widget_core::Fact<'_>| f.value().measured().and_then(|v| c.span.position(v));
            let t = at(now, f);
            match (shown, t) {
                (Shown::Exact | Shown::Partial | Shown::AtLeast, Some(t)) => {
                    let to = next.and_then(|(n, c)| match &n.said {
                        Said::Figure(g) if matches!(Shown::of(g.text().look), Shown::Exact | Shown::Partial | Shown::AtLeast) && c.span.ramp == now.span.ramp => at(c, g),
                        _ => None,
                    });
                    (CellLook::Ramp { t: Tween::new(t, to.unwrap_or(t)), hatch: shown != Shown::Exact }, shown)
                }
                (Shown::Withheld, _) => (CellLook::Nothing, Shown::Withheld),
                _ => (CellLook::Hatch, Shown::Missing),
            }
        }
        Said::Word(_) => (CellLook::Track, Shown::Exact),
        Said::Category(c) => (c.paint.map_or(CellLook::Track, |p| CellLook::Fill(p.resolve(cx.tokens))), Shown::Exact),
    }
}

struct Frame<'a> {
    model: &'a MatrixModel,
    next: Option<&'a MatrixModel>,
    geo: &'a Geo,
    cols: (usize, usize),
    census: &'a Census,
    next_census: Option<&'a Census>,
    most: Option<f64>,
}

fn place_row(f: &Frame<'_>, i: usize, cx: &Ctx<'_>) -> PlacedRow {
    let st = &cx.styles.heat_matrix;
    let (m, g) = (f.model, f.geo);
    let key = m.rows.rows()[i].key.clone();
    let y = i as f32 * g.ch;
    let half = f32::midpoint(st.cell_gap, 0.0);
    let mut rf = facts::row(m, i);
    let head = Rect::new(g.body.x0, y, g.grid.x0, y + g.ch);
    let mut x = g.body.x0 + st.pad;
    let art = rf.head.art.filter(|_| g.flags).map(|a| {
        let h = st.flag_h.min(g.ch - st.cell_gap).max(0.0);
        let w = if st.flag_h > 0.0 { st.flag_w * h / st.flag_h } else { 0.0 };
        let r = Rect::from_size(x, (y + f32::midpoint(g.ch, -h)).round(), w, h);
        x += w + st.flag_gap;
        (r, a.clone())
    });
    rf.art = art.as_ref().and_then(|(_, a)| unshown(a, cx));
    let paint = m.rows.column(col::PAINT).and_then(|c| m.rows.get(i, c)).and_then(|c| c.base().paint());
    let stripe = paint.map(|p| (Rect::new(g.grid.x0 - half - st.stripe_width, y + half, g.grid.x0 - half, y + g.ch - half), p.resolve(cx.tokens)));
    let name_right = g.grid.x0 - st.pad;
    let name_look = rf.head.name.look;
    let ink = if name_look.is_missing() { cx.ink(st.muted_ink) } else { cx.ink(st.name_ink) };
    let shown_text = if g.names { Some(rf.head.name.drawn.clone()) } else if g.flags && art.is_some() { None } else { Some(rf.head.short.map_or_else(|| rf.head.name.drawn.clone(), str::to_owned)) };
    let partial_name = matches!(name_look, Look::Partial | Look::AtLeast);
    let tab_room = if partial_name { st.partial_tab_gap + cx.styles.table.partial_tab_w } else { 0.0 };
    let name = shown_text.map(|s| {
        let t = cx.shape(&s, TypeRole::Body, Some(fits(name_right - x - tab_room)));
        (x, t, ink)
    });
    let name_tab = partial_name.then(|| name.as_ref().map_or(x, |(x, t, _)| x + t.width) + st.partial_tab_gap);
    let name_shown = Shown::of(name_look);
    let group_at = m.rows.column(col::GROUP);
    let group = |j: usize| group_at.and_then(|c| m.rows.get(j, c)).and_then(|c| c.base().key().cloned());
    let divider = i > 0 && group(i) != group(i - 1);

    let next_row = f.next.and_then(|n| n.rows.position(&key).map(|j| (n, j)));
    let mut cells = Vec::with_capacity(f.cols.1.saturating_sub(f.cols.0));
    for c in f.cols.0..f.cols.1 {
        let column = m.columns.rows()[c].key.0.clone();
        let cf = facts::cell(m, i, &column);
        let nf = next_row.map(|(n, j)| facts::cell(n, j, &column));
        let (look, shown) = look_of(&cf, f.census, nf.as_ref().zip(f.next_census), cx);
        let x = c as f32 * g.cw;
        let rect = Rect::new(x + half, y + half, x + g.cw - half, y + g.ch - half);
        let col_name = facts::column_head(m, c).name.drawn;
        cells.push(PlacedCell { column, rect, look, own: cf.own, shown, name: format!("{} → {col_name}", rf.head.name.drawn), printed: cf.printed(), spoken: cf.spoken() });
    }
    let trailing = rf.trailing.as_ref().map(|t| {
        let x = m.columns.len() as f32 * g.cw + st.trailing_gap;
        (x, cx.shape(&t.drawn, TypeRole::Label, None), Shown::of(t.look))
    });
    let margin = g.margin.zip(rf.margin.as_ref()).map(|(r, fact)| {
        let rect = Rect::new(r.x0, y, r.x1, y + g.ch);
        let middle = f32::midpoint(y, y + g.ch);
        let fig_x1 = r.x1 - st.pad;
        let bar_x0 = r.x0 + st.pad;
        let bar_max = fits(fig_x1 - st.margin_figure_width - st.margin_gap - bar_x0);
        let look = fact.text().look;
        let shown = Shown::of(look);
        let bar_rect = |w: f32| Rect::from_size(bar_x0, (middle - f32::midpoint(st.margin_bar_height, 0.0)).round(), w, st.margin_bar_height);
        let text = rf.margin_printed().map(|s| {
            let t = cx.shape(&s, TypeRole::Data, Some(st.margin_figure_width));
            (fig_x1 - t.width, t)
        });
        match (shown, fact.amount(), f.most) {
            (Shown::Missing | Shown::Withheld, ..) => PlacedMargin { rect, bar: None, hatch: (shown == Shown::Missing).then(|| bar_rect(bar_max)), text: (shown == Shown::Withheld).then_some(text).flatten(), tab: None, shown },
            (_, Some(a), Some(most)) if most > 0.0 => {
                let w = (bar_max * (a / most).clamp(0.0, 1.0) as f32).max(0.0);
                let partial = shown != Shown::Exact;
                PlacedMargin { rect, bar: Some(bar_rect(w)), hatch: partial.then(|| bar_rect(bar_max)), tab: partial.then(|| text.as_ref().map_or(fig_x1, |(x, _)| *x) - st.partial_tab_gap - cx.styles.table.partial_tab_w), text, shown }
            }
            _ => {
                let partial = shown != Shown::Exact;
                PlacedMargin { rect, bar: None, hatch: partial.then(|| bar_rect(bar_max)), tab: partial.then(|| text.as_ref().map_or(fig_x1, |(x, _)| *x) - st.partial_tab_gap - cx.styles.table.partial_tab_w), text, shown }
            }
        }
    });
    let printed = rf.margin_printed().unwrap_or_default();
    let spoken = (rf.head.name.spoken.clone(), printed, rf.speech());
    PlacedRow { index: i, key, y, head, art, stripe, name, name_tab, name_shown, art_unshown: rf.art, divider, cells, trailing, margin, spoken, stamp: Stamp::fresh() }
}

fn place_columns(model: &MatrixModel, geo: &Geo, cols: (usize, usize), cx: &Ctx<'_>) -> (Vec<PlacedColumn>, Vec<Band>) {
    let st = &cx.styles.heat_matrix;
    let half = f32::midpoint(st.cell_gap, 0.0);
    let head_y0 = geo.top + geo.band_h;
    let mut out = Vec::new();
    for c in cols.0..cols.1 {
        let h = facts::column_head(model, c);
        let x = c as f32 * geo.cw;
        let art = h.art.filter(|_| geo.flags).map(|a| {
            let (w, fh) = (st.flag_w.min(geo.cw - st.cell_gap).max(0.0), st.flag_h.min(st.column_head_height).max(0.0));
            (Rect::from_size((x + f32::midpoint(geo.cw, -w)).round(), (head_y0 + f32::midpoint(st.column_head_height, -fh)).round(), w, fh), a.clone())
        });
        let code = art.is_none().then(|| {
            let s = h.short.map_or_else(|| h.name.drawn.clone(), str::to_owned);
            let t = cx.shape(&s, TypeRole::Label, Some(fits(geo.cw - st.cell_gap)));
            let ink = if h.name.look.is_missing() { cx.ink(st.muted_ink) } else { cx.ink(st.name_ink) };
            ((x + f32::midpoint(geo.cw, -t.width)).round(), t, ink)
        });
        let paint = model.columns.column(col::PAINT).and_then(|p| model.columns.get(c, p)).and_then(|p| p.paint());
        let stripe = paint.map(|p| (Rect::new(x + half, geo.grid.y0 - half - st.stripe_width, x + geo.cw - half, geo.grid.y0 - half), p.resolve(cx.tokens)));
        out.push(PlacedColumn { key: h.key.0.clone(), x, art, code, stripe, name: h.name.spoken.clone() });
    }
    let mut bands: Vec<Band> = Vec::new();
    if geo.band_h > 0.0 {
        let mut c = 0;
        while c < model.columns.len() {
            let g = facts::column_head(model, c).group.map(|(k, l)| (k.clone(), l.to_owned()));
            let mut e = c + 1;
            while e < model.columns.len() && facts::column_head(model, e).group.map(|(k, _)| k.clone()) == g.as_ref().map(|(k, _)| k.clone()) {
                e += 1;
            }
            if e > cols.0 && c < cols.1 {
                let (x0, x1) = (c as f32 * geo.cw, e as f32 * geo.cw);
                let label = g.map(|(_, l)| {
                    let t = cx.shape(&l, TypeRole::Label, Some(fits(x1 - x0 - st.pad)));
                    (x0 + f32::midpoint(st.pad, 0.0), t)
                });
                bands.push(Band { x0, x1, label, divider: c > 0 });
            }
            c = e;
        }
    }
    (out, bands)
}

#[derive(Clone, Copy, PartialEq)]
struct Context {
    geo: Geo,
    cols: (usize, usize),
}

pub fn layout(model: &MatrixModel, next: Option<&MatrixModel>, state: &MatrixState, body: Rect, cx: &Ctx<'_>) -> MatrixLayout {
    layout_from(model, next, state, body, cx, None)
}

pub fn relayout(model: &MatrixModel, next: Option<&MatrixModel>, state: &MatrixState, body: Rect, cx: &Ctx<'_>, previous: Previous<'_, HeatMatrix>) -> MatrixLayout {
    layout_from(model, next, state, body, cx, Some(previous))
}

fn most_of(model: &MatrixModel) -> Option<f64> {
    let (m, c) = (model.rows.column(col::MARGIN)?, model.rows.column(col::CAP)?);
    model.rows.rows().iter().filter_map(|r| r.cells[c].base().value().or_else(|| r.cells[m].base().value())).filter_map(|v| v.measured()).map(|v| v.approx_f64()).reduce(f64::max)
}

fn layout_from(model: &MatrixModel, next: Option<&MatrixModel>, state: &MatrixState, body: Rect, cx: &Ctx<'_>, previous: Option<Previous<'_, HeatMatrix>>) -> MatrixLayout {
    let previous = match previous {
        Some(p) if p.model == model && p.next == next && p.state == state && p.body == body => return p.layout,
        other => other,
    };
    let st = &cx.styles.heat_matrix;
    let same_rows = |a: &MatrixModel, b: &MatrixModel| a.spec == b.spec && a.rows == b.rows && a.columns == b.columns;
    let prior = previous.map(|p| {
        let held = same_rows(p.model, model);
        let next_held = match (p.next, next) {
            (Some(a), Some(b)) => same_rows(a, b),
            (None, None) => true,
            _ => false,
        };
        (p, held, next_held)
    });
    let same_column = |a: &MatrixModel, name: &str| {
        let (x, y) = (a.rows.column(name), model.rows.column(name));
        x.is_some() && x == y && a.rows.len() == model.rows.len() && a.rows.rows().iter().zip(model.rows.rows()).all(|(r, q)| x.is_some_and(|c| r.cells[c] == q.cells[c]))
    };
    let (census, widest, trailing) = match &prior {
        Some((p, true, _)) => (p.layout.census.clone(), p.layout.widest, p.layout.widest_trailing),
        Some((p, false, _)) => (
            facts::census(model),
            if same_column(p.model, col::NAME) { p.layout.widest } else { widest_name(model, cx) },
            if same_column(p.model, col::TRAILING) { p.layout.widest_trailing } else { widest_trailing(model, cx) },
        ),
        None => (facts::census(model), widest_name(model, cx), widest_trailing(model, cx)),
    };
    let next_census = match &prior {
        Some((p, _, true)) => p.layout.next_census.clone(),
        _ => next.map(facts::census),
    };
    let legend = legend_of(model, &census, cx);
    let geo = geometry(model, body, &legend, widest, trailing, cx);
    let viewport = (geo.grid.width(), geo.grid.height());
    let scroll_x = clamp(state.scroll_x, 0.0, fits(geo.extent_x - viewport.0));
    let scroll_y = clamp(state.list.scroll, 0.0, fits(geo.extent_y - viewport.1));
    let window = |scroll: f32, view: f32, size: f32, n: usize| {
        if size <= 0.0 || n == 0 {
            return (0, 0);
        }
        let first = ((scroll / size).floor() as usize).min(n);
        let end = (((scroll + view) / size).ceil() as usize).clamp(first, n);
        (first, end)
    };
    let cols = window(scroll_x, viewport.0, geo.cw, model.columns.len());
    let rows_window = window(scroll_y, viewport.1, geo.ch, model.rows.len());
    let most = most_of(model);
    let (columns, bands) = place_columns(model, &geo, cols, cx);
    let corner = model.spec.0.corner.as_ref().map(|c| (geo.body.x0 + st.pad, cx.shape(c, TypeRole::Label, Some(fits(geo.gutter - st.pad - st.pad)))));
    let margin_head = geo.margin.zip(model.spec.0.margin.as_ref()).map(|(r, mg)| {
        let t = cx.shape(&mg.header, TypeRole::Label, Some(fits(r.width() - st.pad - st.pad)));
        (r.x1 - st.pad - t.width, t)
    });
    let legend_marks = geo.legend.map(|r| legend::place(&legend, r, st.legend_step_width, cx)).unwrap_or_default();
    let ctx = Context { geo, cols };
    let mut old: HashMap<RowKey, PlacedRow> = HashMap::new();
    let mut stamps = (Stamp::fresh(), Stamp::fresh(), Stamp::fresh());
    let mut keep_ctx = false;
    let mut prev_model = None;
    let mut prev_next = None;
    if let Some((p, held, next_held)) = prior {
        let pl = p.layout;
        let same_ctx = Context { geo: pl.geo, cols: pl.cols } == ctx && pl.census.span == census.span && pl.next_census.as_ref().map(|c| &c.span) == next_census.as_ref().map(|c| &c.span) && pl.most == most;
        keep_ctx = same_ctx && p.model.spec == model.spec && p.model.columns == model.columns;
        if keep_ctx && pl.legend == legend && pl.corner == corner && pl.margin_head == margin_head && pl.legend_marks == legend_marks && pl.bands == bands {
            stamps.0 = pl.chrome;
        }
        if keep_ctx && pl.columns == columns && pl.bands == bands {
            stamps.1 = pl.heads;
        }
        if p.state == state && p.body == body && held && next_held {
            stamps.2 = pl.overlay;
        }
        old = pl.visible.into_iter().map(|r| (r.key.clone(), r)).collect();
        prev_model = Some(p.model);
        prev_next = p.next;
    }
    let frame = Frame { model, next, geo: &geo, cols, census: &census, next_census: next_census.as_ref(), most };
    let mut visible = Vec::with_capacity(rows_window.1 - rows_window.0);
    for i in rows_window.0..rows_window.1 {
        let key = &model.rows.rows()[i].key;
        if let (true, Some(pm), Some(p)) = (keep_ctx, prev_model, old.remove(key))
            && let Some(j) = pm.rows.position(key)
        {
            let group_at = model.rows.column(col::GROUP);
            let group = |t: &MatrixModel, j: usize| group_at.and_then(|c| t.rows.get(j, c)).and_then(|c| c.base().key().cloned());
            let same_divider = p.divider == (i > 0 && group(model, i) != group(model, i - 1));
            let next_same = unchanged(next.and_then(|n| n.rows.position(key).map(|k| (&n.rows, k))), prev_next.and_then(|n| n.rows.position(key).map(|k| (&n.rows, k))), None);
            let stamp = row_stamp((&model.rows, i), Some(((&pm.rows, j), p.stamp)), None, i == j && same_divider && next_same);
            if stamp == p.stamp {
                visible.push(p);
                continue;
            }
        }
        visible.push(place_row(&frame, i, cx));
    }
    MatrixLayout {
        geo,
        scroll_x,
        scroll_y,
        cols,
        rows_window,
        census,
        next_census,
        legend,
        legend_marks,
        corner,
        margin_head,
        columns,
        bands,
        visible,
        chrome: stamps.0,
        heads: stamps.1,
        overlay: stamps.2,
        most,
        widest,
        widest_trailing: trailing,
    }
}

pub fn ramp_kind(layout: &MatrixLayout) -> RampKind {
    legend::kind_of(layout.census.span.ramp)
}
